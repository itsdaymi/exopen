//! The drawing surface: turns pointer input into objects, keeps the raster
//! layers in sync with the document and paints everything that sits on the
//! desktop (ink, text, selection, laser trail).

use crate::freehand;
use crate::model::{
    Bounds, Color, Document, FontFamily, Id, Object, Pt, Shape, StrokePoint, Style, snap_angle, snap_square,
};
use crate::render::{self, Layer};
use crate::settings::Settings;
use crate::theme::{self, c32};
use eframe::egui::{
    self, Align2, Color32, ColorImage, CornerRadius, CursorIcon, Event, FontId, Key, Order, PointerButton, Pos2, Rect,
    Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Click-through: the desktop underneath receives all input.
    Cursor,
    Select,
    Pen,
    Highlighter,
    Eraser,
    Laser,
    Rect,
    Diamond,
    Ellipse,
    Arrow,
    Line,
    Text,
    Screenshot,
}

impl Tool {
    pub fn is_box_shape(self) -> bool {
        matches!(self, Tool::Rect | Tool::Diamond | Tool::Ellipse)
    }
}

/// Things the canvas asks the application to do.
pub enum CanvasEvent {
    /// Capture this area of the display; `None` means the whole display.
    Shot(Option<Bounds>),
    /// The mouse wheel asked for a thicker (+1) or thinner (-1) tool.
    AdjustSize(f32),
}

/// Seconds a fading object takes to dissolve once its hold time is over.
const FADE_OUT: f32 = 0.6;
/// Seconds a laser trail sample stays visible.
const LASER_LIFE: f32 = 0.9;
const LASER_COLOR: Color = Color::rgb(255, 54, 54);
/// How close (logical px) the pointer must be to grab an object or handle.
const PICK_TOLERANCE: f32 = 6.0;
const HANDLE_REACH: f32 = 10.0;
const SELECTION_PAD: f32 = 6.0;

struct Fading {
    obj: Object,
    born: Instant,
    /// Seconds at full strength before the fade starts.
    hold: f32,
}

impl Fading {
    fn alpha(&self, now: Instant) -> f32 {
        let age = now.duration_since(self.born).as_secs_f32();
        (1.0 - (age - self.hold) / FADE_OUT).clamp(0.0, 1.0)
    }
}

enum Gesture {
    None,
    /// An object being drawn; it lives on the live layer until committed.
    Draw(Object),
    Erase,
    Marquee {
        start: Pt,
        cur: Pt,
        additive: bool,
    },
    Move {
        last: Pt,
    },
    Resize {
        anchor: Pt,
        grab: Pt,
        originals: Vec<Arc<Object>>,
    },
    Shot {
        start: Pt,
        cur: Pt,
    },
    Laser,
}

/// In-place text entry.
pub struct TextEditor {
    pos: Pt,
    text: String,
    /// Set when re-editing an existing text object.
    target: Option<Id>,
    style: Style,
    size: f32,
    font: FontFamily,
    needs_focus: bool,
}

/// What the canvas needs from the application each frame.
pub struct Frame<'a> {
    pub doc: &'a mut Document,
    pub tool: Tool,
    pub settings: &'a Settings,
    /// False while the UI is hidden (for example during a screenshot).
    pub interactive: bool,
}

pub struct Canvas {
    ink: Option<Layer>,
    ink_tex: Option<TextureHandle>,
    /// The ink layer no longer matches the document and must be rebuilt.
    ink_stale: bool,
    live: Option<Layer>,
    live_tex: Option<TextureHandle>,
    /// Region of the live layer to repaint this frame.
    live_dirty: Option<Bounds>,
    size_px: [u32; 2],
    scale: f32,

    gesture: Gesture,
    selection: Vec<Id>,
    /// Objects temporarily drawn on the live layer while being moved or resized.
    lifted: Vec<Id>,
    editor: Option<TextEditor>,
    /// The text editor closed itself this frame (it handles Escape on its own).
    editor_closed: bool,
    /// The canvas itself was pressed this frame.
    pressed: bool,
    /// Mouse wheel movement, in notches, not yet turned into size steps.
    wheel: f32,
    fading: Vec<Fading>,
    laser: Vec<(Pt, Instant)>,
    laser_bounds: Option<Bounds>,
    /// Latest stylus pressure, while a pen is touching.
    pen_force: Option<f32>,
    last_pointer: Option<Pt>,
    seed: u32,
}

fn pt(p: Pos2) -> Pt {
    Pt::new(p.x, p.y)
}

fn p2(p: Pt) -> Pos2 {
    pos2(p.x, p.y)
}

fn rect_of(b: &Bounds) -> Rect {
    Rect::from_min_max(p2(b.min), p2(b.max))
}

fn union(a: Option<Bounds>, b: Bounds) -> Option<Bounds> {
    Some(a.map_or(b, |a| a.union(&b)))
}

impl Canvas {
    pub fn new() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() ^ d.as_secs() as u32)
            .unwrap_or(0x9e37_79b9);
        Self {
            ink: None,
            ink_tex: None,
            ink_stale: true,
            live: None,
            live_tex: None,
            live_dirty: None,
            size_px: [0, 0],
            scale: 1.0,
            gesture: Gesture::None,
            selection: Vec::new(),
            lifted: Vec::new(),
            editor: None,
            editor_closed: false,
            pressed: false,
            wheel: 0.0,
            fading: Vec::new(),
            laser: Vec::new(),
            laser_bounds: None,
            pen_force: None,
            last_pointer: None,
            seed: seed | 1,
        }
    }

    fn next_seed(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.seed >> 1).max(1)
    }

    pub fn selection(&self) -> &[Id] {
        &self.selection
    }

    pub fn is_editing_text(&self) -> bool {
        self.editor.is_some()
    }

    /// True on the frame a press landed on the canvas rather than on the UI.
    pub fn was_pressed(&self) -> bool {
        self.pressed
    }

    /// True while a drag is in progress on the canvas.
    pub fn is_busy(&self) -> bool {
        !matches!(self.gesture, Gesture::None)
    }

    /// The document changed behind the canvas's back (undo, clear, style edit,
    /// display switch): rebuild the ink layer and drop stale selection.
    pub fn invalidate(&mut self, doc: &Document) {
        self.ink_stale = true;
        self.selection.retain(|id| doc.get(*id).is_some());
        self.lifted.clear();
        self.mark_live_all();
    }

    /// Forget everything tied to the current display.
    pub fn reset(&mut self) {
        self.gesture = Gesture::None;
        self.selection.clear();
        self.lifted.clear();
        self.editor = None;
        self.fading.clear();
        self.laser.clear();
        self.ink_stale = true;
        self.mark_live_all();
    }

    /// Drop fading ink and the laser trail (used by "clear screen").
    pub fn clear_transient(&mut self) {
        self.fading.clear();
        self.laser.clear();
        self.mark_live_all();
    }

    pub fn has_transient(&self) -> bool {
        !self.fading.is_empty() || !self.laser.is_empty()
    }

    pub fn select_all(&mut self, doc: &Document) {
        self.selection = doc.objects().iter().map(|o| o.id).collect();
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
    }

    fn mark_live(&mut self, b: Bounds) {
        self.live_dirty = union(self.live_dirty, b);
    }

    fn mark_live_all(&mut self) {
        self.mark_live(Bounds::from_points(Pt::new(-1e6, -1e6), Pt::new(1e6, 1e6)));
    }

    /// Finish whatever is in progress so a tool switch does not lose work.
    pub fn interrupt(&mut self, doc: &mut Document, settings: &Settings, painter: &egui::Painter) {
        self.commit_text(doc, settings, painter);
        self.finish_gesture(doc, settings, &mut Vec::new());
    }

    /// Handle Escape. Returns true if the canvas used it.
    pub fn escape(&mut self, doc: &mut Document, settings: &Settings, painter: &egui::Painter) -> bool {
        if self.editor.is_some() {
            self.commit_text(doc, settings, painter);
            return true;
        }
        if self.editor_closed {
            // The same key press already finished the text; do not also leave the tool.
            return true;
        }
        match std::mem::replace(&mut self.gesture, Gesture::None) {
            Gesture::None => {}
            Gesture::Draw(obj) => {
                self.mark_live(obj.paint_bounds());
                return true;
            }
            Gesture::Move { .. } | Gesture::Resize { .. } => {
                // Abandon the drag: put the objects back where they were.
                if !self.lifted.is_empty() {
                    doc.rollback();
                    self.invalidate(doc);
                }
                return true;
            }
            Gesture::Erase => {
                doc.discard_checkpoint_if_unchanged();
                return true;
            }
            _ => return true,
        }
        if !self.selection.is_empty() {
            self.selection.clear();
            return true;
        }
        false
    }

    /// Change the style of the selected objects. `key` groups successive
    /// edits of the same property into one undo step.
    pub fn restyle_selection(&mut self, doc: &mut Document, key: u64, f: impl FnMut(&mut Object)) {
        if self.selection.is_empty() {
            return;
        }
        doc.modify_coalesced(key, &self.selection, f);
        self.ink_stale = true;
    }

    pub fn delete_selection(&mut self, doc: &mut Document) {
        if self.selection.is_empty() {
            return;
        }
        let removed = doc.remove(&self.selection);
        self.selection.clear();
        self.repaint_ink_after_removal(doc, &removed);
    }

    /// Copy the selected objects, slightly offset, and select the copies.
    pub fn duplicate_selection(&mut self, doc: &mut Document) {
        if self.selection.is_empty() {
            return;
        }
        let mut seeds = Vec::new();
        for _ in 0..self.selection.len() {
            seeds.push(self.next_seed());
        }
        let mut seeds = seeds.into_iter();
        let copies = doc.duplicate(&self.selection, Pt::new(16.0, 16.0), || seeds.next().unwrap_or(1));
        if !copies.is_empty() {
            self.selection = copies;
            self.ink_stale = true;
        }
    }

    fn repaint_ink_after_removal(&mut self, doc: &Document, removed: &[Arc<Object>]) {
        let Some(region) = removed.iter().filter(|o| !o.is_text()).map(|o| o.paint_bounds()).reduce(|a, b| a.union(&b))
        else {
            return;
        };
        self.repaint_ink(doc, &region);
    }

    /// Rebuild `region` of the ink layer from the document.
    fn repaint_ink(&mut self, doc: &Document, region: &Bounds) {
        if self.ink_stale {
            return;
        }
        if let Some(ink) = &mut self.ink {
            let lifted = &self.lifted;
            ink.redraw(
                region,
                doc.objects().iter().filter(|o| !o.is_text() && !lifted.contains(&o.id)).map(|o| (o.as_ref(), 1.0)),
            );
        }
    }

    fn lift_selection(&mut self, doc: &Document) {
        self.lifted = self.selection.clone();
        if let Some(region) = self.lifted_bounds(doc) {
            self.repaint_ink(doc, &region);
            self.mark_live(region);
        }
    }

    fn drop_lifted(&mut self, doc: &Document) {
        let region = self.lifted_bounds(doc);
        self.lifted.clear();
        if let Some(region) = region {
            self.repaint_ink(doc, &region);
            self.mark_live(region);
        }
    }

    fn lifted_bounds(&self, doc: &Document) -> Option<Bounds> {
        doc.objects()
            .iter()
            .filter(|o| self.lifted.contains(&o.id))
            .map(|o| o.paint_bounds())
            .reduce(|a, b| a.union(&b))
    }

    // ---- gestures -------------------------------------------------------

    fn new_object(&mut self, doc: &mut Document, shape: Shape, style: Style) -> Object {
        Object { id: doc.alloc_id(), seed: self.next_seed(), style, shape }
    }

    fn begin_gesture(&mut self, f: &mut Frame, pos: Pt, shift: bool, painter: &egui::Painter) {
        let s = f.settings;
        self.last_pointer = Some(pos);
        match f.tool {
            Tool::Cursor => {}
            Tool::Pen | Tool::Highlighter => {
                let highlighter = f.tool == Tool::Highlighter;
                let real_pressure = !highlighter && s.pen_pressure && self.pen_force.is_some();
                let style = Style {
                    width: if highlighter { s.highlighter_width } else { s.pen_width },
                    opacity: if highlighter { 1.0 } else { s.style.opacity },
                    fill: None,
                    ..s.style
                };
                let point = StrokePoint { pos, pressure: self.pen_force.unwrap_or(0.5) };
                let obj =
                    self.new_object(f.doc, Shape::Stroke { points: vec![point], highlighter, real_pressure }, style);
                self.mark_live(obj.paint_bounds());
                self.gesture = Gesture::Draw(obj);
            }
            Tool::Rect | Tool::Diamond | Tool::Ellipse | Tool::Arrow | Tool::Line => {
                let shape = match f.tool {
                    Tool::Rect => Shape::Rect { a: pos, b: pos },
                    Tool::Diamond => Shape::Diamond { a: pos, b: pos },
                    Tool::Ellipse => Shape::Ellipse { a: pos, b: pos },
                    Tool::Arrow => Shape::Arrow { a: pos, b: pos },
                    _ => Shape::Line { a: pos, b: pos },
                };
                let style = if f.tool.is_box_shape() { s.style } else { Style { fill: None, ..s.style } };
                let obj = self.new_object(f.doc, shape, style);
                self.gesture = Gesture::Draw(obj);
            }
            Tool::Eraser => {
                f.doc.checkpoint();
                self.gesture = Gesture::Erase;
                self.erase_sweep(f.doc, pos, pos, s.eraser_size * 0.5);
            }
            Tool::Laser => {
                self.laser.push((pos, Instant::now()));
                self.gesture = Gesture::Laser;
            }
            Tool::Text => {
                self.commit_text(f.doc, s, painter);
                // Put the click on the middle of the first line.
                self.editor = Some(TextEditor {
                    pos: Pt::new(pos.x, pos.y - s.font_size * 0.6),
                    text: String::new(),
                    target: None,
                    style: Style { fill: None, ..s.style },
                    size: s.font_size,
                    font: s.font,
                    needs_focus: true,
                });
            }
            Tool::Screenshot => self.gesture = Gesture::Shot { start: pos, cur: pos },
            Tool::Select => self.begin_select(f.doc, pos, shift),
        }
    }

    fn begin_select(&mut self, doc: &mut Document, pos: Pt, shift: bool) {
        if let Some((anchor, grab)) = self.handle_at(doc, pos) {
            let originals = doc.objects().iter().filter(|o| self.selection.contains(&o.id)).cloned().collect();
            self.gesture = Gesture::Resize { anchor, grab, originals };
            return;
        }
        let in_selection_box = doc.bounds_of(&self.selection).is_some_and(|b| b.expand(SELECTION_PAD).contains(pos));
        match doc.hit_test(pos, PICK_TOLERANCE) {
            Some(id) if shift => {
                if let Some(i) = self.selection.iter().position(|s| *s == id) {
                    self.selection.remove(i);
                } else {
                    self.selection.push(id);
                }
            }
            Some(id) => {
                if !self.selection.contains(&id) {
                    self.selection = vec![id];
                }
                self.gesture = Gesture::Move { last: pos };
            }
            None if in_selection_box && !shift => self.gesture = Gesture::Move { last: pos },
            None => {
                if !shift {
                    self.selection.clear();
                }
                self.gesture = Gesture::Marquee { start: pos, cur: pos, additive: shift };
            }
        }
    }

    /// Corner handle under `pos`: returns (opposite corner, grabbed corner).
    fn handle_at(&self, doc: &Document, pos: Pt) -> Option<(Pt, Pt)> {
        let b = doc.bounds_of(&self.selection)?;
        let padded = b.expand(SELECTION_PAD);
        let corners = [
            (padded.min, b.min, b.max),
            (Pt::new(padded.max.x, padded.min.y), Pt::new(b.max.x, b.min.y), Pt::new(b.min.x, b.max.y)),
            (padded.max, b.max, b.min),
            (Pt::new(padded.min.x, padded.max.y), Pt::new(b.min.x, b.max.y), Pt::new(b.max.x, b.min.y)),
        ];
        corners
            .into_iter()
            .find(|(handle, _, _)| handle.dist(pos) <= HANDLE_REACH)
            .map(|(_, grab, anchor)| (anchor, grab))
    }

    fn update_gesture(&mut self, f: &mut Frame, pos: Pt, shift: bool) {
        let prev = self.last_pointer.unwrap_or(pos);
        self.last_pointer = Some(pos);
        match &mut self.gesture {
            Gesture::None => {}
            Gesture::Draw(obj) => {
                let before = obj.paint_bounds();
                let dirty = match &mut obj.shape {
                    Shape::Stroke { points, .. } => {
                        let last = points.last().map_or(pos, |p| p.pos);
                        let next = freehand::streamline(last, pos);
                        if next.dist(last) < 0.4 {
                            return;
                        }
                        points.push(StrokePoint { pos: next, pressure: self.pen_force.unwrap_or(0.5) });
                        // Only the tail changes: the last few samples are re-smoothed.
                        let tail = &points[points.len().saturating_sub(4)..];
                        Bounds::of(tail.iter().map(|p| p.pos)).map(|b| b.expand(obj.ink_reach() + 2.0))
                    }
                    Shape::Rect { a, b } | Shape::Diamond { a, b } | Shape::Ellipse { a, b } => {
                        *b = if shift { snap_square(*a, pos) } else { pos };
                        None
                    }
                    Shape::Line { a, b } | Shape::Arrow { a, b } => {
                        *b = if shift { snap_angle(*a, pos) } else { pos };
                        None
                    }
                    Shape::Text { .. } => None,
                };
                let dirty = dirty.unwrap_or_else(|| before.union(&obj.paint_bounds()));
                self.mark_live(dirty);
            }
            Gesture::Erase => self.erase_sweep(f.doc, prev, pos, f.settings.eraser_size * 0.5),
            Gesture::Marquee { cur, .. } | Gesture::Shot { cur, .. } => *cur = pos,
            Gesture::Laser => self.laser.push((pos, Instant::now())),
            Gesture::Move { last } => {
                let delta = pos - *last;
                if delta.x == 0.0 && delta.y == 0.0 {
                    return;
                }
                *last = pos;
                if self.lifted.is_empty() {
                    f.doc.checkpoint();
                    self.lift_selection(f.doc);
                }
                let before = self.lifted_bounds(f.doc);
                f.doc.modify_raw(&self.lifted, |o| o.translate(delta));
                self.mark_moved(f.doc, before);
            }
            Gesture::Resize { anchor, grab, originals } => {
                let (anchor, grab) = (*anchor, *grab);
                let span = grab - anchor;
                let ratio = |d: f32, full: f32| if full.abs() < 1.0 { 1.0 } else { d / full };
                let mut sx = ratio(pos.x - anchor.x, span.x);
                let mut sy = ratio(pos.y - anchor.y, span.y);
                if shift {
                    let s = sx.abs().max(sy.abs());
                    sx = s * sx.signum();
                    sy = s * sy.signum();
                }
                let keep = |s: f32| if s.abs() < 0.02 { 0.02 * if s < 0.0 { -1.0 } else { 1.0 } } else { s };
                let (sx, sy) = (keep(sx), keep(sy));
                let originals = originals.clone();
                if self.lifted.is_empty() {
                    f.doc.checkpoint();
                    self.lift_selection(f.doc);
                }
                let before = self.lifted_bounds(f.doc);
                f.doc.modify_raw(&self.lifted, |o| {
                    if let Some(orig) = originals.iter().find(|x| x.id == o.id) {
                        *o = (**orig).clone();
                        o.scale_about(anchor, sx, sy);
                    }
                });
                self.mark_moved(f.doc, before);
            }
        }
    }

    fn mark_moved(&mut self, doc: &Document, before: Option<Bounds>) {
        if let Some(b) = before {
            self.mark_live(b);
        }
        if let Some(b) = self.lifted_bounds(doc) {
            self.mark_live(b);
        }
    }

    fn erase_sweep(&mut self, doc: &mut Document, from: Pt, to: Pt, radius: f32) {
        let hits = doc.hit_sweep(from, to, radius);
        if hits.is_empty() {
            return;
        }
        let removed = doc.remove_raw(&hits);
        self.selection.retain(|id| !hits.contains(id));
        self.repaint_ink_after_removal(doc, &removed);
    }

    fn finish_gesture(&mut self, doc: &mut Document, settings: &Settings, events: &mut Vec<CanvasEvent>) {
        match std::mem::replace(&mut self.gesture, Gesture::None) {
            Gesture::None | Gesture::Laser => {}
            Gesture::Draw(mut obj) => {
                self.mark_live(obj.paint_bounds());
                if let (Shape::Stroke { points, .. }, Some(end)) = (&mut obj.shape, self.last_pointer) {
                    // Streamlining lags behind the pointer; land exactly where it stopped.
                    if points.last().is_some_and(|p| p.pos.dist(end) > 0.4) {
                        points.push(StrokePoint { pos: end, pressure: self.pen_force.unwrap_or(0.5) });
                    }
                }
                let g = obj.geometry_bounds();
                let too_small = match obj.shape {
                    Shape::Stroke { .. } => false,
                    Shape::Line { .. } | Shape::Arrow { .. } => g.width().hypot(g.height()) < 4.0,
                    _ => g.width() < 4.0 || g.height() < 4.0,
                };
                if !too_small {
                    self.commit(doc, settings, obj);
                }
            }
            Gesture::Erase => doc.discard_checkpoint_if_unchanged(),
            Gesture::Marquee { start, cur, additive } => {
                let area = Bounds::from_points(start, cur);
                let mut hits = doc.inside(&area);
                if additive {
                    hits.retain(|id| !self.selection.contains(id));
                    self.selection.extend(hits);
                } else {
                    self.selection = hits;
                }
            }
            Gesture::Move { .. } | Gesture::Resize { .. } => {
                if !self.lifted.is_empty() {
                    self.drop_lifted(doc);
                    doc.discard_checkpoint_if_unchanged();
                }
            }
            Gesture::Shot { start, cur } => {
                let area = Bounds::from_points(start, cur);
                // A plain click captures the whole display.
                let region = (area.width() >= 6.0 && area.height() >= 6.0).then_some(area);
                events.push(CanvasEvent::Shot(region));
            }
        }
    }

    /// Add a finished object: to the document, or to the fading list.
    fn commit(&mut self, doc: &mut Document, settings: &Settings, obj: Object) {
        if settings.fading_ink {
            self.mark_live(obj.paint_bounds());
            self.fading.push(Fading { obj, born: Instant::now(), hold: settings.fade_time.seconds() });
            return;
        }
        if !obj.is_text() {
            match &mut self.ink {
                // The common case: add the new object on top of what is already drawn.
                Some(ink) if !self.ink_stale => ink.draw(&obj, 1.0),
                // No layer yet (first object) or a full repaint is pending anyway.
                _ => self.ink_stale = true,
            }
        }
        doc.add(obj);
    }

    // ---- text -----------------------------------------------------------

    fn commit_text(&mut self, doc: &mut Document, settings: &Settings, painter: &egui::Painter) {
        let Some(ed) = self.editor.take() else { return };
        let text = ed.text.trim_end().to_owned();
        if text.trim().is_empty() {
            if let Some(id) = ed.target {
                doc.remove(&[id]);
            }
            return;
        }
        let galley = painter.layout_no_wrap(text.clone(), theme::text_font(ed.font, ed.size), Color32::WHITE);
        let extent = Pt::new(galley.size().x, galley.size().y);
        let shape = Shape::Text { pos: ed.pos, text, size: ed.size, font: ed.font, extent };
        match ed.target {
            Some(id) => doc.modify(&[id], |o| o.shape = shape.clone()),
            None => {
                let obj = Object { id: doc.alloc_id(), seed: self.next_seed(), style: ed.style, shape };
                self.commit(doc, settings, obj);
            }
        }
    }

    fn edit_existing_text(&mut self, doc: &Document, id: Id) {
        let Some(obj) = doc.get(id) else { return };
        if let Shape::Text { pos, text, size, font, .. } = &obj.shape {
            self.editor = Some(TextEditor {
                pos: *pos,
                text: text.clone(),
                target: Some(id),
                style: obj.style,
                size: *size,
                font: *font,
                needs_focus: true,
            });
            self.selection.clear();
        }
    }

    // ---- per-frame ------------------------------------------------------

    /// Process input, update layers and paint. Call once per frame on the
    /// root (background) ui.
    pub fn show(&mut self, ui: &mut Ui, mut f: Frame) -> Vec<CanvasEvent> {
        let ctx = ui.ctx().clone();
        let mut events = Vec::new();
        let screen = ctx.content_rect();
        self.editor_closed = false;
        self.pressed = false;
        // Whole notches were handed out last frame; keep only the remainder.
        self.wheel = self.wheel.fract();
        self.ensure_layers(&ctx, screen);
        let painter = ui.painter().clone();

        let drawing_enabled = f.interactive && f.tool != Tool::Cursor;
        let sense = if drawing_enabled { Sense::drag() } else { Sense::hover() };
        let resp = ui.interact(screen, egui::Id::new("exopen-canvas"), sense);

        // Gather this frame's pointer input in one pass.
        let (moves, press, shift, double_click, scroll) = ctx.input(|i| {
            let mut moves = Vec::new();
            for e in &i.events {
                match e {
                    Event::PointerMoved(p) => moves.push(pt(*p)),
                    // One step per wheel notch. (egui's smoothed scrolling
                    // would spread a single notch over many frames.)
                    Event::MouseWheel { unit, delta, .. } => match unit {
                        egui::MouseWheelUnit::Point => self.wheel += delta.y / 40.0,
                        _ => self.wheel += delta.y.signum(),
                    },
                    Event::Touch { force, phase, .. } => {
                        self.pen_force = match phase {
                            egui::TouchPhase::Start | egui::TouchPhase::Move => *force,
                            _ => None,
                        };
                    }
                    _ => {}
                }
            }
            (
                moves,
                i.pointer.press_origin().map(pt),
                i.modifiers.shift,
                i.pointer.button_double_clicked(PointerButton::Primary),
                self.wheel.trunc(),
            )
        });

        if !drawing_enabled && self.is_busy() {
            self.finish_gesture(f.doc, f.settings, &mut events);
        }

        if drawing_enabled {
            if resp.drag_started_by(PointerButton::Primary)
                && let Some(pos) = press
            {
                self.pressed = true;
                if f.tool != Tool::Text {
                    self.commit_text(f.doc, f.settings, &painter);
                }
                self.begin_gesture(&mut f, pos, shift, &painter);
            }
            if self.is_busy() {
                // Freehand tools use every sample for smooth ink; the rest only need the latest.
                let every_sample = matches!(self.gesture, Gesture::Draw(Object { shape: Shape::Stroke { .. }, .. }))
                    || matches!(self.gesture, Gesture::Erase | Gesture::Laser);
                if every_sample {
                    for &m in &moves {
                        self.update_gesture(&mut f, m, shift);
                    }
                } else if let Some(&m) = moves.last() {
                    self.update_gesture(&mut f, m, shift);
                }
                if resp.drag_stopped_by(PointerButton::Primary) || !ctx.input(|i| i.pointer.primary_down()) {
                    self.finish_gesture(f.doc, f.settings, &mut events);
                }
            }
            // A double click is reported when its second click is released, after
            // the gesture that click started has already ended above.
            if double_click
                && f.tool == Tool::Select
                && !self.is_busy()
                && let Some(pos) = self.last_pointer
                && let Some(id) = f.doc.hit_test(pos, PICK_TOLERANCE)
                && f.doc.get(id).is_some_and(|o| o.is_text())
            {
                self.edit_existing_text(f.doc, id);
            }
            if scroll != 0.0 && resp.hovered() && !self.is_busy() {
                for _ in 0..(scroll.abs() as usize).min(8) {
                    events.push(CanvasEvent::AdjustSize(scroll.signum()));
                }
            }
        }

        self.show_editor(&ctx, &mut f, screen, &painter);
        self.advance_transients(&ctx);
        self.sync_layers(&ctx, f.doc);
        self.paint(&painter, &ctx, &f, screen);
        self.paint_cursor(&ctx, &painter, &f, &resp);
        events
    }

    fn show_editor(&mut self, ctx: &egui::Context, f: &mut Frame, screen: Rect, painter: &egui::Painter) {
        let Some(ed) = &mut self.editor else { return };
        let font = theme::text_font(ed.font, ed.size);
        let color = c32(ed.style.stroke.with_alpha(ed.style.opacity));
        // Only as wide as the text plus room to keep typing, so a click beside
        // it lands on the canvas (and starts a new text) instead of in the editor.
        let typed = painter.layout_no_wrap(ed.text.clone(), font.clone(), color).size().x;
        let room = (screen.right() - ed.pos.x - 12.0).max(80.0);
        let width = (typed + ed.size * 2.0).min(room);
        let mut done = false;
        egui::Area::new(egui::Id::new("exopen-text-editor"))
            .order(Order::Middle)
            .fixed_pos(p2(ed.pos))
            .constrain(false)
            .show(ctx, |ui| {
                let edit = egui::TextEdit::multiline(&mut ed.text)
                    .font(font)
                    .text_color(color)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .desired_rows(1)
                    .desired_width(width)
                    .lock_focus(true);
                let r = ui.add(edit);
                if ed.needs_focus {
                    r.request_focus();
                    // The click that opened the editor also counts as a click
                    // away from it; keep claiming focus until that click is over.
                    ed.needs_focus = ui.input(|i| i.pointer.any_down() || i.pointer.any_released());
                } else if r.lost_focus() {
                    done = true;
                }
            });
        // Ctrl+Enter commits, like in Excalidraw. Escape is routed by the app.
        if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::Enter)) {
            done = true;
        }
        if done {
            self.commit_text(f.doc, f.settings, painter);
            self.editor_closed = true;
        }
    }

    /// Age fading ink and the laser trail, scheduling repaints as needed.
    fn advance_transients(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let mut dirty = None;
        self.fading.retain(|item| {
            let age = now.duration_since(item.born).as_secs_f32();
            if age >= item.hold + FADE_OUT {
                dirty = union(dirty, item.obj.paint_bounds());
                false
            } else {
                if age >= item.hold {
                    dirty = union(dirty, item.obj.paint_bounds());
                    ctx.request_repaint();
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f32(item.hold - age));
                }
                true
            }
        });
        if !self.laser.is_empty() || self.laser_bounds.is_some() {
            self.laser.retain(|(_, born)| now.duration_since(*born).as_secs_f32() < LASER_LIFE);
            let bounds = Bounds::of(self.laser.iter().map(|(p, _)| *p)).map(|b| b.expand(16.0));
            if let Some(b) = self.laser_bounds.take() {
                dirty = union(dirty, b);
            }
            if let Some(b) = bounds {
                dirty = union(dirty, b);
                ctx.request_repaint();
            }
            self.laser_bounds = bounds;
        }
        if let Some(b) = dirty {
            self.mark_live(b);
        }
    }

    fn ensure_layers(&mut self, ctx: &egui::Context, screen: Rect) {
        let scale = ctx.pixels_per_point();
        let size =
            [(screen.width() * scale).round().max(1.0) as u32, (screen.height() * scale).round().max(1.0) as u32];
        if size != self.size_px || (scale - self.scale).abs() > f32::EPSILON {
            self.size_px = size;
            self.scale = scale;
            self.ink = None;
            self.ink_tex = None;
            self.live = None;
            self.live_tex = None;
            self.ink_stale = true;
            self.mark_live_all();
        }
    }

    /// Bring the raster layers and their textures up to date.
    fn sync_layers(&mut self, ctx: &egui::Context, doc: &Document) {
        let [w, h] = self.size_px;
        let has_ink = doc.objects().iter().any(|o| !o.is_text());
        if self.ink_stale && (has_ink || self.ink.is_some()) {
            if self.ink.is_none() {
                self.ink = Layer::new(w, h, self.scale);
            }
            if let Some(ink) = &mut self.ink {
                ink.clear();
                for o in doc.objects().iter().filter(|o| !o.is_text() && !self.lifted.contains(&o.id)) {
                    ink.draw(o, 1.0);
                }
            }
        }
        self.ink_stale = false;

        let live_needed = matches!(self.gesture, Gesture::Draw(_))
            || !self.lifted.is_empty()
            || !self.laser.is_empty()
            || self.fading.iter().any(|f| !f.obj.is_text());
        if let Some(region) = self.live_dirty.take()
            && (live_needed || self.live.is_some())
        {
            if self.live.is_none() {
                self.live = Layer::new(w, h, self.scale);
            }
            let now = Instant::now();
            let (lifted, fading, gesture, laser) = (&self.lifted, &self.fading, &self.gesture, &self.laser);
            if let Some(live) = &mut self.live {
                live.redraw_with(&region, |pm, ts, clip| {
                    for o in doc.objects().iter().filter(|o| lifted.contains(&o.id)) {
                        render::draw_object(pm, o, ts, 1.0, Some(clip));
                    }
                    for item in fading {
                        render::draw_object(pm, &item.obj, ts, item.alpha(now), Some(clip));
                    }
                    if let Gesture::Draw(obj) = gesture {
                        render::draw_object(pm, obj, ts, 1.0, Some(clip));
                    }
                    draw_laser(pm, ts, clip, laser, now);
                });
            }
        }

        upload(ctx, &mut self.ink, &mut self.ink_tex, "exopen-ink");
        upload(ctx, &mut self.live, &mut self.live_tex, "exopen-live");
    }

    fn paint(&self, painter: &egui::Painter, ctx: &egui::Context, f: &Frame, screen: Rect) {
        let layer_rect = Rect::from_min_size(
            screen.min,
            vec2(self.size_px[0] as f32 / self.scale, self.size_px[1] as f32 / self.scale),
        );
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if let Some(tex) = &self.ink_tex {
            painter.image(tex.id(), layer_rect, uv, Color32::WHITE);
        }
        let editing = self.editor.as_ref().and_then(|e| e.target);
        for o in f.doc.objects().iter().filter(|o| Some(o.id) != editing) {
            paint_text(painter, o, 1.0);
        }
        if let Some(tex) = &self.live_tex {
            painter.image(tex.id(), layer_rect, uv, Color32::WHITE);
        }
        let now = Instant::now();
        for item in &self.fading {
            paint_text(painter, &item.obj, item.alpha(now));
        }

        // Selection chrome.
        if f.tool == Tool::Select && f.interactive {
            let stroke = Stroke::new(1.0, theme::SELECTION);
            for o in f.doc.objects().iter().filter(|o| self.selection.contains(&o.id)) {
                let r = rect_of(&o.geometry_bounds().expand(o.ink_reach() + 3.0));
                let faint = Stroke::new(1.0, theme::with_alpha(theme::SELECTION, 0.55));
                painter.rect_stroke(r, CornerRadius::same(2), faint, StrokeKind::Middle);
            }
            if let Some(b) = f.doc.bounds_of(&self.selection) {
                let r = rect_of(&b.expand(SELECTION_PAD));
                painter.rect_stroke(r, CornerRadius::ZERO, stroke, StrokeKind::Middle);
                for corner in [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()] {
                    let handle = Rect::from_center_size(corner, vec2(9.0, 9.0));
                    painter.rect_filled(handle, CornerRadius::same(2), Color32::WHITE);
                    painter.rect_stroke(
                        handle,
                        CornerRadius::same(2),
                        Stroke::new(1.5, theme::SELECTION),
                        StrokeKind::Middle,
                    );
                }
            }
        }
        match &self.gesture {
            Gesture::Marquee { start, cur, .. } => {
                let r = rect_of(&Bounds::from_points(*start, *cur));
                painter.rect_filled(r, CornerRadius::ZERO, theme::with_alpha(theme::SELECTION, 0.10));
                painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.0, theme::SELECTION), StrokeKind::Middle);
            }
            Gesture::Shot { start, cur } => {
                paint_shot_selection(painter, ctx, screen, rect_of(&Bounds::from_points(*start, *cur)))
            }
            _ => {}
        }
        if f.tool == Tool::Screenshot && f.interactive && !matches!(self.gesture, Gesture::Shot { .. }) {
            painter.rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(70));
            painter.text(
                screen.center_top() + vec2(0.0, 64.0),
                Align2::CENTER_CENTER,
                "Drag to capture an area  ·  click to capture the whole display  ·  Esc to cancel",
                FontId::new(14.0, theme::semibold()),
                Color32::WHITE,
            );
        }
    }

    /// Draw the tool cursor (ink dot, eraser ring) and pick the OS cursor.
    fn paint_cursor(&self, ctx: &egui::Context, painter: &egui::Painter, f: &Frame, resp: &egui::Response) {
        if !f.interactive || f.tool == Tool::Cursor {
            return;
        }
        let over_canvas = resp.hovered() || self.is_busy();
        if !over_canvas {
            return;
        }
        let Some(pos) = ctx.pointer_latest_pos() else { return };
        let s = f.settings;
        match f.tool {
            Tool::Pen | Tool::Highlighter => {
                ctx.set_cursor_icon(CursorIcon::None);
                let (r, alpha) = if f.tool == Tool::Pen {
                    ((s.pen_width * 0.6).max(2.0), s.style.opacity)
                } else {
                    (s.highlighter_width * 0.5, crate::model::HIGHLIGHTER_ALPHA + 0.2)
                };
                painter.circle_filled(pos, r, c32(s.style.stroke.with_alpha(alpha)));
                painter.circle_stroke(pos, r + 1.0, Stroke::new(1.0, Color32::from_black_alpha(90)));
            }
            Tool::Eraser => {
                ctx.set_cursor_icon(CursorIcon::None);
                let r = s.eraser_size * 0.5;
                painter.circle_filled(pos, r, Color32::from_white_alpha(28));
                painter.circle_stroke(pos, r, Stroke::new(1.5, Color32::WHITE));
                painter.circle_stroke(pos, r + 1.5, Stroke::new(1.0, Color32::from_black_alpha(120)));
            }
            Tool::Laser => {
                ctx.set_cursor_icon(CursorIcon::None);
                painter.circle_filled(pos, 7.0, c32(LASER_COLOR.with_alpha(0.3)));
                painter.circle_filled(pos, 3.5, c32(LASER_COLOR));
            }
            Tool::Text => ctx.set_cursor_icon(CursorIcon::Text),
            Tool::Select => {
                let p = pt(pos);
                let icon = if self.handle_at(f.doc, p).is_some() {
                    CursorIcon::ResizeNwSe
                } else if f.doc.hit_test(p, PICK_TOLERANCE).is_some() {
                    CursorIcon::Move
                } else {
                    CursorIcon::Default
                };
                ctx.set_cursor_icon(icon);
            }
            _ => ctx.set_cursor_icon(CursorIcon::Crosshair),
        }
    }
}

fn paint_text(painter: &egui::Painter, o: &Object, alpha: f32) {
    if let Shape::Text { pos, text, size, font, .. } = &o.shape {
        let color = c32(o.style.stroke.with_alpha(o.style.opacity * alpha));
        let galley = painter.layout_no_wrap(text.clone(), theme::text_font(*font, *size), color);
        painter.galley(p2(*pos), galley, color);
    }
}

fn paint_shot_selection(painter: &egui::Painter, ctx: &egui::Context, screen: Rect, sel: Rect) {
    let dim = Color32::from_black_alpha(110);
    // Four bands around the selection, leaving the selection itself untouched.
    let bands = [
        Rect::from_min_max(screen.min, pos2(screen.max.x, sel.min.y)),
        Rect::from_min_max(pos2(screen.min.x, sel.max.y), screen.max),
        Rect::from_min_max(pos2(screen.min.x, sel.min.y), pos2(sel.min.x, sel.max.y)),
        Rect::from_min_max(pos2(sel.max.x, sel.min.y), pos2(screen.max.x, sel.max.y)),
    ];
    for band in bands {
        painter.rect_filled(band, CornerRadius::ZERO, dim);
    }
    painter.rect_stroke(sel, CornerRadius::ZERO, Stroke::new(1.0, Color32::WHITE), StrokeKind::Outside);
    let scale = ctx.pixels_per_point();
    let label = format!("{} × {}", (sel.width() * scale).round(), (sel.height() * scale).round());
    let at = pos2(sel.min.x, (sel.min.y - 10.0).max(screen.min.y + 10.0));
    painter.text(at, Align2::LEFT_CENTER, label, FontId::new(12.0, theme::semibold()), Color32::WHITE);
}

/// Paint the laser trail: a bright core with a soft glow, tapering with age.
fn draw_laser(
    pm: &mut tiny_skia::PixmapMut,
    ts: tiny_skia::Transform,
    clip: &Bounds,
    trail: &[(Pt, Instant)],
    now: Instant,
) {
    if trail.is_empty() {
        return;
    }
    let spine_with = |radius: f32| -> freehand::Spine {
        trail
            .iter()
            .map(|(p, born)| {
                let life = 1.0 - now.duration_since(*born).as_secs_f32() / LASER_LIFE;
                (*p, radius * life.clamp(0.0, 1.0).powf(0.6))
            })
            .collect()
    };
    for (radius, alpha) in [(9.0, 0.22), (3.5, 1.0)] {
        if let Some(path) = render::ink_path(&spine_with(radius), Some(clip)) {
            let mut paint = tiny_skia::Paint::default();
            let c = LASER_COLOR.with_alpha(alpha);
            paint.set_color_rgba8(c.0, c.1, c.2, c.3);
            paint.anti_alias = true;
            pm.fill_path(&path, &paint, tiny_skia::FillRule::Winding, ts, None);
        }
    }
}

/// Push a layer's changed pixels to its GPU texture.
fn upload(ctx: &egui::Context, layer: &mut Option<Layer>, tex: &mut Option<TextureHandle>, name: &str) {
    let Some(layer) = layer else { return };
    let options = TextureOptions::NEAREST;
    match tex {
        None => {
            let size = [layer.width() as usize, layer.height() as usize];
            let image = ColorImage::from_rgba_premultiplied(size, layer.pixels());
            *tex = Some(ctx.load_texture(name, image, options));
            layer.take_dirty();
        }
        Some(tex) => {
            if let Some((r, bytes)) = layer.take_dirty() {
                let size = [r.width() as usize, r.height() as usize];
                let image = ColorImage::from_rgba_premultiplied(size, &bytes);
                tex.set_partial([r.x0 as usize, r.y0 as usize], image, options);
            }
        }
    }
}
