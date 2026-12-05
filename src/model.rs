//! The document model: objects on the canvas, their styles, hit testing,
//! transforms and undo history. Pure data, no UI or rendering dependencies.

use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub type Id = u64;

/// A point (or vector) in logical overlay coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

impl Pt {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn dist(self, o: Pt) -> f32 {
        (self.x - o.x).hypot(self.y - o.y)
    }

    pub fn lerp(self, o: Pt, t: f32) -> Pt {
        Pt::new(self.x + (o.x - self.x) * t, self.y + (o.y - self.y) * t)
    }
}

impl std::ops::Add for Pt {
    type Output = Pt;
    fn add(self, o: Pt) -> Pt {
        Pt::new(self.x + o.x, self.y + o.y)
    }
}

impl std::ops::Sub for Pt {
    type Output = Pt;
    fn sub(self, o: Pt) -> Pt {
        Pt::new(self.x - o.x, self.y - o.y)
    }
}

impl std::ops::Mul<f32> for Pt {
    type Output = Pt;
    fn mul(self, s: f32) -> Pt {
        Pt::new(self.x * s, self.y * s)
    }
}

/// An axis-aligned rectangle. Always normalised (min <= max).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Pt,
    pub max: Pt,
}

impl Bounds {
    pub fn from_points(a: Pt, b: Pt) -> Self {
        Self { min: Pt::new(a.x.min(b.x), a.y.min(b.y)), max: Pt::new(a.x.max(b.x), a.y.max(b.y)) }
    }

    pub fn of(points: impl IntoIterator<Item = Pt>) -> Option<Self> {
        let mut it = points.into_iter();
        let first = it.next()?;
        let mut b = Bounds { min: first, max: first };
        for p in it {
            b.min.x = b.min.x.min(p.x);
            b.min.y = b.min.y.min(p.y);
            b.max.x = b.max.x.max(p.x);
            b.max.y = b.max.y.max(p.y);
        }
        Some(b)
    }

    pub fn width(&self) -> f32 {
        self.max.x - self.min.x
    }

    pub fn height(&self) -> f32 {
        self.max.y - self.min.y
    }

    pub fn center(&self) -> Pt {
        Pt::new((self.min.x + self.max.x) * 0.5, (self.min.y + self.max.y) * 0.5)
    }

    pub fn expand(&self, by: f32) -> Self {
        Self { min: Pt::new(self.min.x - by, self.min.y - by), max: Pt::new(self.max.x + by, self.max.y + by) }
    }

    pub fn union(&self, o: &Bounds) -> Self {
        Self {
            min: Pt::new(self.min.x.min(o.min.x), self.min.y.min(o.min.y)),
            max: Pt::new(self.max.x.max(o.max.x), self.max.y.max(o.max.y)),
        }
    }

    pub fn intersects(&self, o: &Bounds) -> bool {
        self.min.x <= o.max.x && self.max.x >= o.min.x && self.min.y <= o.max.y && self.max.y >= o.min.y
    }

    pub fn contains(&self, p: Pt) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }

    pub fn contains_bounds(&self, o: &Bounds) -> bool {
        o.min.x >= self.min.x && o.max.x <= self.max.x && o.min.y >= self.min.y && o.max.y <= self.max.y
    }
}

/// Straight (non-premultiplied) sRGB colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Color(pub u8, pub u8, pub u8, pub u8);

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self(r, g, b, 255)
    }

    pub const fn hex(v: u32) -> Self {
        Self((v >> 16) as u8, (v >> 8) as u8, v as u8, 255)
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self(self.0, self.1, self.2, (self.3 as f32 * a.clamp(0.0, 1.0)).round() as u8)
    }

    /// Perceived brightness in 0..1, used to pick readable contrast colours.
    pub fn luma(self) -> f32 {
        (0.299 * self.0 as f32 + 0.587 * self.1 as f32 + 0.114 * self.2 as f32) / 255.0
    }
}

/// How hand-drawn a shape looks. Mirrors Excalidraw's three sloppiness levels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sloppiness {
    /// Clean, precise geometry.
    Architect,
    /// Slightly wobbly, sketched lines.
    #[default]
    Artist,
    /// Very loose, exaggerated strokes.
    Cartoonist,
}

impl Sloppiness {
    pub fn roughness(self) -> f32 {
        match self {
            Sloppiness::Architect => 0.0,
            Sloppiness::Artist => 1.0,
            Sloppiness::Cartoonist => 2.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FillStyle {
    #[default]
    Hachure,
    CrossHatch,
    Solid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StrokeStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edges {
    Sharp,
    #[default]
    Round,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FontFamily {
    #[default]
    Hand,
    Normal,
    Code,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub stroke: Color,
    /// `None` means a transparent background.
    pub fill: Option<Color>,
    pub fill_style: FillStyle,
    pub width: f32,
    pub stroke_style: StrokeStyle,
    pub sloppiness: Sloppiness,
    pub edges: Edges,
    /// 0..=1
    pub opacity: f32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            stroke: Color::hex(0xff4d4d),
            fill: None,
            fill_style: FillStyle::Hachure,
            width: 4.0,
            stroke_style: StrokeStyle::Solid,
            sloppiness: Sloppiness::Artist,
            edges: Edges::Round,
            opacity: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokePoint {
    pub pos: Pt,
    /// Pen pressure in 0..=1. Ignored unless the stroke has real pressure data.
    pub pressure: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// Freehand ink.
    Stroke {
        points: Vec<StrokePoint>,
        highlighter: bool,
        /// True when `pressure` values came from a pen, not a mouse.
        real_pressure: bool,
    },
    Rect {
        a: Pt,
        b: Pt,
    },
    Diamond {
        a: Pt,
        b: Pt,
    },
    Ellipse {
        a: Pt,
        b: Pt,
    },
    Line {
        a: Pt,
        b: Pt,
    },
    Arrow {
        a: Pt,
        b: Pt,
    },
    Text {
        pos: Pt,
        text: String,
        size: f32,
        font: FontFamily,
        /// Laid-out size, measured by the UI when the text is committed.
        extent: Pt,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub id: Id,
    /// Seed for the sketchy renderer, so a shape keeps its wobble across redraws.
    pub seed: u32,
    pub style: Style,
    pub shape: Shape,
}

/// Alpha applied to highlighter ink.
pub const HIGHLIGHTER_ALPHA: f32 = 0.38;

/// Pen ink radius at full pressure, relative to the style's stroke width.
/// Pressure (real or simulated from speed) thins the stroke down from there.
pub const PEN_SIZE_FACTOR: f32 = 1.2;

impl Object {
    pub fn is_text(&self) -> bool {
        matches!(self.shape, Shape::Text { .. })
    }

    /// Furthest that paint can extend from the object's centre line.
    pub fn ink_reach(&self) -> f32 {
        match &self.shape {
            Shape::Stroke { highlighter: false, .. } => self.style.width * PEN_SIZE_FACTOR,
            _ => self.style.width * 0.5,
        }
    }

    /// Tight geometric bounds, ignoring stroke width.
    pub fn geometry_bounds(&self) -> Bounds {
        match &self.shape {
            Shape::Stroke { points, .. } => {
                Bounds::of(points.iter().map(|p| p.pos)).unwrap_or(Bounds::from_points(Pt::default(), Pt::default()))
            }
            Shape::Rect { a, b }
            | Shape::Diamond { a, b }
            | Shape::Ellipse { a, b }
            | Shape::Line { a, b }
            | Shape::Arrow { a, b } => Bounds::from_points(*a, *b),
            Shape::Text { pos, extent, .. } => Bounds::from_points(*pos, *pos + *extent),
        }
    }

    /// Bounds that are guaranteed to contain every pixel the object paints.
    pub fn paint_bounds(&self) -> Bounds {
        let g = self.geometry_bounds();
        let w = self.style.width;
        // Sketchy lines wander by up to a few pixels per unit of roughness, and
        // long ones also bow sideways in proportion to their length.
        let wander = self.style.sloppiness.roughness() * (8.0 + 0.003 * g.width().hypot(g.height()));
        let slop = match &self.shape {
            Shape::Stroke { .. } => self.ink_reach() + 2.0,
            Shape::Text { .. } => 2.0,
            // Arrow heads extend sideways from the shaft.
            Shape::Arrow { .. } => w + wander + arrow_head_len(g, w) + 3.0,
            _ => w + wander + 3.0,
        };
        g.expand(slop)
    }

    /// The outline as a closed polygon, for filled-shape hit testing and fills.
    pub fn polygon(&self) -> Option<Vec<Pt>> {
        match &self.shape {
            Shape::Rect { a, b } => {
                let r = Bounds::from_points(*a, *b);
                let corners = [r.min, Pt::new(r.max.x, r.min.y), r.max, Pt::new(r.min.x, r.max.y)];
                Some(rounded_polygon(&corners, self.corner_radius()))
            }
            Shape::Diamond { a, b } => {
                let r = Bounds::from_points(*a, *b);
                let c = r.center();
                let corners =
                    [Pt::new(c.x, r.min.y), Pt::new(r.max.x, c.y), Pt::new(c.x, r.max.y), Pt::new(r.min.x, c.y)];
                Some(rounded_polygon(&corners, self.corner_radius()))
            }
            Shape::Ellipse { a, b } => {
                let r = Bounds::from_points(*a, *b);
                let c = r.center();
                let (rx, ry) = (r.width() * 0.5, r.height() * 0.5);
                let n = 48;
                Some(
                    (0..n)
                        .map(|i| {
                            let t = i as f32 / n as f32 * std::f32::consts::TAU;
                            Pt::new(c.x + rx * t.cos(), c.y + ry * t.sin())
                        })
                        .collect(),
                )
            }
            _ => None,
        }
    }

    /// Corner radius for rounded rectangles and diamonds; 0 when sharp.
    pub fn corner_radius(&self) -> f32 {
        if self.style.edges == Edges::Sharp {
            return 0.0;
        }
        let g = self.geometry_bounds();
        match self.shape {
            Shape::Rect { .. } => (g.width().min(g.height()) * 0.25).min(32.0),
            Shape::Diamond { .. } => {
                let side = (g.width() * 0.5).hypot(g.height() * 0.5);
                (side * 0.2).min(24.0)
            }
            _ => 0.0,
        }
    }

    /// Does a probe of radius `tol` centred on `p` touch the object?
    pub fn hit(&self, p: Pt, tol: f32) -> bool {
        if !self.paint_bounds().expand(tol).contains(p) {
            return false;
        }
        let reach = tol + self.ink_reach();
        match &self.shape {
            Shape::Stroke { points, .. } => match points.len() {
                0 => false,
                1 => points[0].pos.dist(p) <= reach,
                _ => points.windows(2).any(|w| dist_to_segment(p, w[0].pos, w[1].pos) <= reach),
            },
            Shape::Line { a, b } => dist_to_segment(p, *a, *b) <= reach,
            Shape::Arrow { a, b } => {
                dist_to_segment(p, *a, *b) <= reach
                    || arrow_head(*a, *b, self.style.width).iter().any(|end| dist_to_segment(p, *b, *end) <= reach)
            }
            Shape::Text { .. } => self.geometry_bounds().expand(tol).contains(p),
            Shape::Rect { .. } | Shape::Diamond { .. } | Shape::Ellipse { .. } => {
                let Some(poly) = self.polygon() else { return false };
                if self.style.fill.is_some() && point_in_polygon(p, &poly) {
                    return true;
                }
                let n = poly.len();
                (0..n).any(|i| dist_to_segment(p, poly[i], poly[(i + 1) % n]) <= reach)
            }
        }
    }

    pub fn translate(&mut self, d: Pt) {
        self.map_points(|p| p + d);
    }

    /// Scale the object about `origin`. Text scales its font size uniformly.
    pub fn scale_about(&mut self, origin: Pt, sx: f32, sy: f32) {
        let f = |p: Pt| Pt::new(origin.x + (p.x - origin.x) * sx, origin.y + (p.y - origin.y) * sy);
        if let Shape::Text { pos, size, extent, .. } = &mut self.shape {
            let s = sx.abs().min(sy.abs()).max(0.05);
            // Keep the top-left corner attached to the scaled bounding box.
            let b = Bounds::from_points(f(*pos), f(*pos + *extent));
            *pos = b.min;
            *size = (*size * s).clamp(6.0, 400.0);
            *extent = *extent * s;
            return;
        }
        self.map_points(f);
    }

    fn map_points(&mut self, f: impl Fn(Pt) -> Pt) {
        match &mut self.shape {
            Shape::Stroke { points, .. } => {
                for p in points {
                    p.pos = f(p.pos);
                }
            }
            Shape::Rect { a, b }
            | Shape::Diamond { a, b }
            | Shape::Ellipse { a, b }
            | Shape::Line { a, b }
            | Shape::Arrow { a, b } => {
                *a = f(*a);
                *b = f(*b);
            }
            Shape::Text { pos, .. } => *pos = f(*pos),
        }
    }
}

/// Length of each arrow-head barb for an arrow with the given bounds.
pub fn arrow_head_len(g: Bounds, width: f32) -> f32 {
    let len = g.width().hypot(g.height());
    (14.0 + width * 3.0).min(len * 0.5)
}

/// The far ends of the two strokes that form the head of an arrow from `a`
/// to `b`; both start at `b`. Empty for an arrow too short to have a head.
pub fn arrow_head(a: Pt, b: Pt, width: f32) -> Vec<Pt> {
    let len = arrow_head_len(Bounds::from_points(a, b), width);
    if len <= 1.0 {
        return Vec::new();
    }
    let back = (b.y - a.y).atan2(b.x - a.x) + std::f32::consts::PI;
    [-1.0f32, 1.0]
        .iter()
        .map(|side| {
            let angle = back + side * 20f32.to_radians();
            Pt::new(b.x + len * angle.cos(), b.y + len * angle.sin())
        })
        .collect()
}

/// Replace the corners of a closed polygon with quadratic curves of radius `r`,
/// returning a densely sampled outline. With `r == 0` the corners are returned as is.
pub fn rounded_polygon(corners: &[Pt], r: f32) -> Vec<Pt> {
    if r <= 0.5 {
        return corners.to_vec();
    }
    let n = corners.len();
    let mut out = Vec::with_capacity(n * 8);
    for i in 0..n {
        let prev = corners[(i + n - 1) % n];
        let cur = corners[i];
        let next = corners[(i + 1) % n];
        let (start, end) = corner_cut(prev, cur, next, r);
        const STEPS: usize = 6;
        for s in 0..=STEPS {
            let t = s as f32 / STEPS as f32;
            let a = start.lerp(cur, t);
            let b = cur.lerp(end, t);
            out.push(a.lerp(b, t));
        }
    }
    out
}

/// Where a rounded corner at `cur` starts and ends along its two edges.
pub fn corner_cut(prev: Pt, cur: Pt, next: Pt, r: f32) -> (Pt, Pt) {
    let d_in = cur.dist(prev).max(1e-3);
    let d_out = cur.dist(next).max(1e-3);
    let r_in = r.min(d_in * 0.5);
    let r_out = r.min(d_out * 0.5);
    (cur.lerp(prev, r_in / d_in), cur.lerp(next, r_out / d_out))
}

pub fn dist_to_segment(p: Pt, a: Pt, b: Pt) -> f32 {
    let ab = b - a;
    let len2 = ab.x * ab.x + ab.y * ab.y;
    if len2 <= f32::EPSILON {
        return p.dist(a);
    }
    let t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / len2).clamp(0.0, 1.0);
    p.dist(a + ab * t)
}

pub fn point_in_polygon(p: Pt, poly: &[Pt]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Snap `b` so the segment from `a` lies on a multiple of 15 degrees.
pub fn snap_angle(a: Pt, b: Pt) -> Pt {
    let d = b - a;
    let len = d.x.hypot(d.y);
    if len < 1e-3 {
        return b;
    }
    let step = std::f32::consts::PI / 12.0;
    let ang = (d.y.atan2(d.x) / step).round() * step;
    Pt::new(a.x + len * ang.cos(), a.y + len * ang.sin())
}

/// Constrain `b` so the box from `a` is square.
pub fn snap_square(a: Pt, b: Pt) -> Pt {
    let d = b - a;
    let side = d.x.abs().max(d.y.abs());
    Pt::new(a.x + side * d.x.signum(), a.y + side * d.y.signum())
}

type Snapshot = Vec<Arc<Object>>;

const HISTORY_LIMIT: usize = 200;

/// All objects on one display, in paint order, with snapshot-based undo.
#[derive(Default)]
pub struct Document {
    objects: Snapshot,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The redo history a checkpoint replaced, kept until that checkpoint is
    /// known to stay, so abandoning a change does not cost the user their redo.
    shelved_redo: Vec<Snapshot>,
    next_id: Id,
    /// Identifies the edit that owns the latest checkpoint, so a run of the
    /// same edit (dragging a slider) collapses into one undo step.
    coalesce_key: Option<u64>,
}

impl Document {
    pub fn objects(&self) -> &[Arc<Object>] {
        &self.objects
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    pub fn get(&self, id: Id) -> Option<&Arc<Object>> {
        self.objects.iter().find(|o| o.id == id)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn alloc_id(&mut self) -> Id {
        self.next_id += 1;
        self.next_id
    }

    /// Record the current state so the next mutation can be undone.
    pub fn checkpoint(&mut self) {
        self.undo.push(self.objects.clone());
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.shelved_redo = std::mem::take(&mut self.redo);
        self.coalesce_key = None;
    }

    /// Like [`Self::modify`], but consecutive calls with the same `key` share
    /// one undo step until [`Self::end_coalesce`] or any other change.
    pub fn modify_coalesced(&mut self, key: u64, ids: &[Id], f: impl FnMut(&mut Object)) {
        if !self.objects.iter().any(|o| ids.contains(&o.id)) {
            return;
        }
        if self.coalesce_key != Some(key) {
            self.checkpoint();
            self.coalesce_key = Some(key);
        }
        self.modify_raw(ids, f);
    }

    /// Stop merging further edits into the current undo step.
    pub fn end_coalesce(&mut self) {
        self.coalesce_key = None;
    }

    /// Abandon the change in progress: restore the latest checkpoint without
    /// making the abandoned state redoable.
    pub fn rollback(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.objects = prev;
            self.redo = std::mem::take(&mut self.shelved_redo);
        }
        self.coalesce_key = None;
    }

    /// Drop the latest checkpoint if nothing changed since it was taken.
    pub fn discard_checkpoint_if_unchanged(&mut self) {
        if let Some(last) = self.undo.last() {
            let same =
                last.len() == self.objects.len() && last.iter().zip(&self.objects).all(|(a, b)| Arc::ptr_eq(a, b));
            if same {
                self.undo.pop();
                self.redo = std::mem::take(&mut self.shelved_redo);
            }
        }
        // Either way the change is settled; what was shelved for it is spent.
        self.shelved_redo.clear();
    }

    /// Append an object as one undoable step.
    pub fn add(&mut self, object: Object) -> Id {
        self.checkpoint();
        let id = object.id;
        self.objects.push(Arc::new(object));
        id
    }

    /// Remove objects without touching history; pair with [`Self::checkpoint`].
    pub fn remove_raw(&mut self, ids: &[Id]) -> Vec<Arc<Object>> {
        let mut removed = Vec::new();
        self.objects.retain(|o| {
            if ids.contains(&o.id) {
                removed.push(o.clone());
                false
            } else {
                true
            }
        });
        removed
    }

    /// Remove objects as one undoable step. Returns what was removed.
    pub fn remove(&mut self, ids: &[Id]) -> Vec<Arc<Object>> {
        if !self.objects.iter().any(|o| ids.contains(&o.id)) {
            return Vec::new();
        }
        self.checkpoint();
        self.remove_raw(ids)
    }

    /// Mutate objects in place without touching history; pair with [`Self::checkpoint`].
    pub fn modify_raw(&mut self, ids: &[Id], mut f: impl FnMut(&mut Object)) {
        for o in &mut self.objects {
            if ids.contains(&o.id) {
                f(Arc::make_mut(o));
            }
        }
    }

    /// Mutate objects as one undoable step.
    pub fn modify(&mut self, ids: &[Id], f: impl FnMut(&mut Object)) {
        if !self.objects.iter().any(|o| ids.contains(&o.id)) {
            return;
        }
        self.checkpoint();
        self.modify_raw(ids, f);
    }

    /// Clone objects with an offset, as one undoable step. Returns the new ids.
    pub fn duplicate(&mut self, ids: &[Id], offset: Pt, mut seed: impl FnMut() -> u32) -> Vec<Id> {
        let sources: Vec<Arc<Object>> = self.objects.iter().filter(|o| ids.contains(&o.id)).cloned().collect();
        if sources.is_empty() {
            return Vec::new();
        }
        self.checkpoint();
        let mut new_ids = Vec::new();
        for src in sources {
            let mut copy = (*src).clone();
            copy.id = self.alloc_id();
            copy.seed = seed();
            copy.translate(offset);
            new_ids.push(copy.id);
            self.objects.push(Arc::new(copy));
        }
        new_ids
    }

    /// Remove everything as one undoable step. Returns false if already empty.
    pub fn clear(&mut self) -> bool {
        if self.objects.is_empty() {
            return false;
        }
        self.checkpoint();
        self.objects.clear();
        true
    }

    pub fn undo(&mut self) -> bool {
        self.coalesce_key = None;
        self.shelved_redo.clear();
        match self.undo.pop() {
            Some(prev) => {
                self.redo.push(std::mem::replace(&mut self.objects, prev));
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        self.coalesce_key = None;
        self.shelved_redo.clear();
        match self.redo.pop() {
            Some(next) => {
                self.undo.push(std::mem::replace(&mut self.objects, next));
                true
            }
            None => false,
        }
    }

    /// Topmost object touched by a probe at `p`.
    ///
    /// Text is always painted above ink, so it is also found first.
    pub fn hit_test(&self, p: Pt, tol: f32) -> Option<Id> {
        let topmost = |text: bool| self.objects.iter().rev().find(|o| o.is_text() == text && o.hit(p, tol));
        topmost(true).or_else(|| topmost(false)).map(|o| o.id)
    }

    /// Every object touched while a probe sweeps from `from` to `to`.
    pub fn hit_sweep(&self, from: Pt, to: Pt, tol: f32) -> Vec<Id> {
        let steps = (from.dist(to) / tol.max(1.0)).ceil().max(1.0) as usize;
        let swept = Bounds::from_points(from, to).expand(tol);
        let mut hits = Vec::new();
        for o in &self.objects {
            // Most objects are nowhere near the sweep; skip them without probing.
            let b = o.paint_bounds();
            if b.max.x < swept.min.x || b.min.x > swept.max.x || b.max.y < swept.min.y || b.min.y > swept.max.y {
                continue;
            }
            let touched = (0..=steps).any(|i| o.hit(from.lerp(to, i as f32 / steps as f32), tol));
            if touched {
                hits.push(o.id);
            }
        }
        hits
    }

    /// Objects whose geometry lies entirely inside `area`.
    pub fn inside(&self, area: &Bounds) -> Vec<Id> {
        self.objects.iter().filter(|o| area.contains_bounds(&o.geometry_bounds())).map(|o| o.id).collect()
    }

    /// Combined geometric bounds of the given objects.
    pub fn bounds_of(&self, ids: &[Id]) -> Option<Bounds> {
        self.objects.iter().filter(|o| ids.contains(&o.id)).map(|o| o.geometry_bounds()).reduce(|a, b| a.union(&b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(id: Id, shape: Shape) -> Object {
        Object { id, seed: 1, style: Style::default(), shape }
    }

    fn rect(id: Id, x0: f32, y0: f32, x1: f32, y1: f32) -> Object {
        obj(id, Shape::Rect { a: Pt::new(x0, y0), b: Pt::new(x1, y1) })
    }

    #[test]
    fn undo_redo_round_trip() {
        let mut d = Document::default();
        d.add(rect(1, 0.0, 0.0, 10.0, 10.0));
        d.add(rect(2, 20.0, 0.0, 30.0, 10.0));
        assert_eq!(d.objects().len(), 2);
        assert!(d.undo());
        assert_eq!(d.objects().len(), 1);
        assert!(d.undo());
        assert!(d.is_empty());
        assert!(!d.undo());
        assert!(d.redo());
        assert!(d.redo());
        assert_eq!(d.objects().len(), 2);
        assert!(!d.redo());
    }

    #[test]
    fn new_change_drops_redo_history() {
        let mut d = Document::default();
        d.add(rect(1, 0.0, 0.0, 10.0, 10.0));
        d.undo();
        d.add(rect(2, 0.0, 0.0, 10.0, 10.0));
        assert!(!d.can_redo());
    }

    #[test]
    fn abandoned_change_keeps_redo_history() {
        let mut d = Document::default();
        d.add(rect(1, 0.0, 0.0, 10.0, 10.0));
        d.undo();
        // An eraser press that touches nothing.
        d.checkpoint();
        d.discard_checkpoint_if_unchanged();
        assert!(d.can_redo());
        // A move that is cancelled half way.
        d.redo();
        d.undo();
        d.add(rect(2, 0.0, 0.0, 10.0, 10.0));
        d.undo();
        d.checkpoint();
        d.modify_raw(&[1], |o| o.translate(Pt::new(5.0, 5.0)));
        d.rollback();
        assert!(d.can_redo());
        assert!(d.redo());
        assert_eq!(d.objects().len(), 1);
    }

    #[test]
    fn text_is_hit_before_the_ink_it_is_painted_over() {
        let mut d = Document::default();
        let text = Shape::Text {
            pos: Pt::new(10.0, 10.0),
            text: "hi".into(),
            size: 20.0,
            font: FontFamily::Hand,
            extent: Pt::new(40.0, 20.0),
        };
        d.add(obj(1, text));
        // A newer, filled shape over the same spot.
        let mut cover = rect(2, 0.0, 0.0, 100.0, 100.0);
        cover.style.fill = Some(Color::rgb(1, 2, 3));
        d.add(cover);
        assert_eq!(d.hit_test(Pt::new(20.0, 20.0), 2.0), Some(1));
        assert_eq!(d.hit_test(Pt::new(80.0, 80.0), 2.0), Some(2));
    }

    #[test]
    fn arrow_is_hit_by_its_head() {
        let arrow = obj(1, Shape::Arrow { a: Pt::new(0.0, 0.0), b: Pt::new(200.0, 0.0) });
        let end = arrow_head(Pt::new(0.0, 0.0), Pt::new(200.0, 0.0), arrow.style.width)[0];
        // The tip of a head stroke is well off the shaft.
        assert!(end.y.abs() > 8.0);
        assert!(arrow.hit(end, 2.0));
        assert!(!arrow.hit(Pt::new(100.0, end.y), 2.0));
        assert!(arrow_head(Pt::new(0.0, 0.0), Pt::new(1.0, 0.0), 4.0).is_empty());
    }

    #[test]
    fn clear_is_undoable_and_noop_when_empty() {
        let mut d = Document::default();
        assert!(!d.clear());
        assert!(!d.can_undo());
        d.add(rect(1, 0.0, 0.0, 10.0, 10.0));
        assert!(d.clear());
        assert!(d.is_empty());
        d.undo();
        assert_eq!(d.objects().len(), 1);
    }

    #[test]
    fn remove_missing_id_leaves_history_alone() {
        let mut d = Document::default();
        d.add(rect(1, 0.0, 0.0, 10.0, 10.0));
        let before = d.undo.len();
        assert!(d.remove(&[99]).is_empty());
        assert_eq!(d.undo.len(), before);
    }

    #[test]
    fn unchanged_checkpoint_is_discarded() {
        let mut d = Document::default();
        d.add(rect(1, 0.0, 0.0, 10.0, 10.0));
        let before = d.undo.len();
        d.checkpoint();
        d.discard_checkpoint_if_unchanged();
        assert_eq!(d.undo.len(), before);
        d.checkpoint();
        d.modify_raw(&[1], |o| o.translate(Pt::new(5.0, 0.0)));
        d.discard_checkpoint_if_unchanged();
        assert_eq!(d.undo.len(), before + 1);
    }

    #[test]
    fn coalesced_edits_share_one_undo_step() {
        let mut d = Document::default();
        d.add(rect(1, 0.0, 0.0, 10.0, 10.0));
        let before = d.undo.len();
        for w in [2.0, 3.0, 4.0] {
            d.modify_coalesced(7, &[1], |o| o.style.width = w);
        }
        assert_eq!(d.undo.len(), before + 1, "one slider drag is one step");
        d.end_coalesce();
        d.modify_coalesced(7, &[1], |o| o.style.width = 9.0);
        assert_eq!(d.undo.len(), before + 2, "a new drag starts a new step");
        d.modify_coalesced(8, &[1], |o| o.style.opacity = 0.5);
        assert_eq!(d.undo.len(), before + 3, "a different property is its own step");
        d.undo();
        d.undo();
        d.undo();
        assert_eq!(d.get(1).unwrap().style.width, Style::default().width);
    }

    #[test]
    fn rollback_restores_without_redo() {
        let mut d = Document::default();
        d.add(rect(1, 0.0, 0.0, 10.0, 10.0));
        d.checkpoint();
        d.modify_raw(&[1], |o| o.translate(Pt::new(50.0, 0.0)));
        d.rollback();
        assert_eq!(d.get(1).unwrap().geometry_bounds().min, Pt::new(0.0, 0.0));
        assert!(!d.can_redo());
    }

    #[test]
    fn hollow_rect_hits_only_near_outline() {
        let mut r = rect(1, 0.0, 0.0, 100.0, 100.0);
        r.style.edges = Edges::Sharp;
        assert!(r.hit(Pt::new(0.0, 50.0), 3.0));
        assert!(!r.hit(Pt::new(50.0, 50.0), 3.0));
        r.style.fill = Some(Color::rgb(0, 0, 0));
        assert!(r.hit(Pt::new(50.0, 50.0), 3.0));
    }

    #[test]
    fn line_hit_respects_tolerance() {
        let l = obj(1, Shape::Line { a: Pt::new(0.0, 0.0), b: Pt::new(100.0, 0.0) });
        assert!(l.hit(Pt::new(50.0, 4.0), 3.0));
        assert!(!l.hit(Pt::new(50.0, 20.0), 3.0));
    }

    #[test]
    fn sweep_catches_objects_between_samples() {
        let mut d = Document::default();
        d.add(obj(1, Shape::Line { a: Pt::new(50.0, -50.0), b: Pt::new(50.0, 50.0) }));
        // A fast eraser move that jumps straight across the line.
        assert_eq!(d.hit_sweep(Pt::new(0.0, 0.0), Pt::new(100.0, 0.0), 4.0), vec![1]);
        assert!(d.hit_sweep(Pt::new(0.0, 80.0), Pt::new(100.0, 80.0), 4.0).is_empty());
    }

    #[test]
    fn marquee_selects_only_fully_enclosed() {
        let mut d = Document::default();
        d.add(rect(1, 10.0, 10.0, 20.0, 20.0));
        d.add(rect(2, 10.0, 10.0, 200.0, 20.0));
        let area = Bounds::from_points(Pt::new(0.0, 0.0), Pt::new(100.0, 100.0));
        assert_eq!(d.inside(&area), vec![1]);
    }

    #[test]
    fn scale_about_corner_resizes_geometry() {
        let mut r = rect(1, 10.0, 10.0, 20.0, 30.0);
        r.scale_about(Pt::new(10.0, 10.0), 2.0, 0.5);
        assert_eq!(r.geometry_bounds(), Bounds::from_points(Pt::new(10.0, 10.0), Pt::new(30.0, 20.0)));
    }

    #[test]
    fn text_scales_font_uniformly() {
        let mut t = obj(
            1,
            Shape::Text {
                pos: Pt::new(0.0, 0.0),
                text: "hi".into(),
                size: 20.0,
                font: FontFamily::Hand,
                extent: Pt::new(40.0, 20.0),
            },
        );
        t.scale_about(Pt::new(0.0, 0.0), 2.0, 2.0);
        match t.shape {
            Shape::Text { size, extent, .. } => {
                assert_eq!(size, 40.0);
                assert_eq!(extent, Pt::new(80.0, 40.0));
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn duplicate_offsets_and_reseeds() {
        let mut d = Document::default();
        let id = d.alloc_id();
        d.add(rect(id, 0.0, 0.0, 10.0, 10.0));
        let new = d.duplicate(&[id], Pt::new(5.0, 5.0), || 77);
        assert_eq!(new.len(), 1);
        let copy = d.get(new[0]).unwrap();
        assert_ne!(copy.id, id);
        assert_eq!(copy.seed, 77);
        assert_eq!(copy.geometry_bounds().min, Pt::new(5.0, 5.0));
        d.undo();
        assert_eq!(d.objects().len(), 1);
    }

    #[test]
    fn angle_snap_locks_to_fifteen_degrees() {
        let b = snap_angle(Pt::new(0.0, 0.0), Pt::new(100.0, 4.0));
        assert!(b.y.abs() < 1e-3);
        assert!((b.x - 100.08).abs() < 0.1);
    }

    #[test]
    fn square_snap_keeps_drag_direction() {
        assert_eq!(snap_square(Pt::new(0.0, 0.0), Pt::new(-30.0, 10.0)), Pt::new(-30.0, 30.0));
    }

    #[test]
    fn rounded_polygon_stays_inside_corners() {
        let corners = [Pt::new(0.0, 0.0), Pt::new(100.0, 0.0), Pt::new(100.0, 100.0), Pt::new(0.0, 100.0)];
        let poly = rounded_polygon(&corners, 20.0);
        assert!(poly.len() > 4);
        let b = Bounds::of(poly.iter().copied()).unwrap();
        assert_eq!(b, Bounds::from_points(Pt::new(0.0, 0.0), Pt::new(100.0, 100.0)));
        assert!(!poly.contains(&Pt::new(0.0, 0.0)));
    }
}
