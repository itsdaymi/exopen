//! Application state and the per-frame loop that ties the canvas, the UI and
//! the operating system together.

use crate::canvas::{Canvas, CanvasEvent, Frame, Tool};
use crate::hotkeys::{self, Action, HotkeyManager};
use crate::model::{Bounds, Document, Object, Pt, Shape, Style};
use crate::script::{Request, Script};
use crate::settings::Settings;
use crate::tray::{Tray, TrayRequest};
use crate::watch::Watch;
use crate::{platform, theme, ui};
use eframe::egui::{self, Color32, CornerRadius, Event, Key, LayerId, Rect, Stroke, ViewportCommand, pos2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// Command-line options.
#[derive(Debug, Default)]
pub struct Options {
    /// 1-based display to start on; defaults to the primary display.
    pub display: Option<usize>,
    /// Settings file to use instead of the per-user default.
    pub config: Option<PathBuf>,
    /// Scripted input for automated checks.
    pub script: Option<Vec<crate::script::Step>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Board {
    None,
    White,
    Black,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    None,
    Style,
    More,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorTarget {
    Stroke,
    Background,
}

pub struct Toast {
    pub text: String,
    pub born: Instant,
}

/// A screenshot waiting for the UI to get out of the picture.
struct PendingShot {
    /// Logical area on this display; `None` for the whole display.
    region: Option<Bounds>,
    since: Instant,
    frames: u32,
    /// Hide the toolbar and panels for the capture.
    hide_ui: bool,
    /// Save to exactly this file and skip the clipboard (scripted captures).
    path: Option<PathBuf>,
}

/// Keys that group successive style edits into one undo step.
pub mod edit {
    pub const STROKE: u64 = 1;
    pub const FILL: u64 = 2;
    pub const FILL_STYLE: u64 = 3;
    pub const WIDTH: u64 = 4;
    pub const STROKE_STYLE: u64 = 5;
    pub const SLOPPINESS: u64 = 6;
    pub const EDGES: u64 = 7;
    pub const OPACITY: u64 = 8;
    pub const FONT: u64 = 9;
    pub const FONT_SIZE: u64 = 10;
    pub const NUDGE: u64 = 11;
}

pub struct App {
    pub settings: Settings,
    config_path: Option<PathBuf>,
    settings_changed: Option<Instant>,

    pub tool: Tool,
    /// Tool to go back to after a screenshot.
    return_tool: Tool,
    pub board: Board,
    /// Toolbar hidden; everything is driven by hotkeys.
    pub ghost: bool,

    /// One document per display, keyed by display name.
    docs: HashMap<String, Document>,
    display: String,
    display_index: usize,
    pub display_count: usize,
    /// Position and size of the current display, in physical pixels.
    display_area: Option<(i32, i32, u32, u32)>,
    /// When the list of displays was last compared with what is connected.
    displays_checked: Option<Instant>,
    start_display: Option<usize>,
    wanted_display: Option<usize>,
    /// "Next display" was asked for; resolved against the displays connected right then.
    next_display: bool,
    placed: bool,

    pub canvas: Canvas,
    pub panel: Panel,
    /// Where the open popover should line up vertically.
    pub panel_anchor_y: f32,
    pub color_target: ColorTarget,
    pub picker_open: bool,
    pub toolbar_rect: Rect,
    /// Interactive UI regions this frame, in logical pixels.
    pub ui_rects: Vec<Rect>,
    /// When the cursor left the UI while a popover was open in click-through mode.
    left_ui_at: Option<Instant>,

    pub hotkeys: HotkeyManager,
    /// Action whose hotkey is being recorded in Settings.
    pub recording: Option<Action>,
    /// Whether a Windows key was held the last time recording looked.
    pub recording_win: bool,
    /// The logo shown in the settings window, loaded on first use.
    pub logo: Option<egui::TextureHandle>,
    /// Set when a panel already handled this frame's key presses.
    pub keys_consumed: bool,
    watch: Watch,
    tray: Option<Tray>,
    pub toasts: Vec<Toast>,
    hittest: Option<bool>,

    shot: Option<PendingShot>,
    shot_tx: Sender<Result<String, String>>,
    shot_rx: Receiver<Result<String, String>>,

    script: Option<Script>,
    /// Scripts keep the overlay click-through unless they ask otherwise.
    script_hittest: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, options: Options) -> Self {
        theme::install(&cc.egui_ctx);
        let config_path = options.config.or_else(Settings::default_path);
        let settings = config_path.as_deref().map(Settings::load).unwrap_or_default();
        let scripted = options.script.is_some();

        let wake = {
            let ctx = cc.egui_ctx.clone();
            move || ctx.request_repaint()
        };
        let mut hotkeys = HotkeyManager::new(wake.clone());
        // Automated runs must not grab system-wide shortcuts or add tray icons.
        if !scripted {
            hotkeys.apply(&settings.hotkeys);
        }
        let tray = if scripted { None } else { Tray::new(wake.clone()) };
        let (shot_tx, shot_rx) = channel();

        let mut app = Self {
            settings,
            config_path,
            settings_changed: None,
            tool: Tool::Cursor,
            return_tool: Tool::Cursor,
            board: Board::None,
            ghost: false,
            docs: HashMap::new(),
            display: String::new(),
            display_index: 0,
            display_count: 1,
            display_area: None,
            displays_checked: None,
            start_display: options.display,
            wanted_display: None,
            next_display: false,
            placed: false,
            canvas: Canvas::new(),
            panel: Panel::None,
            panel_anchor_y: 0.0,
            color_target: ColorTarget::Stroke,
            picker_open: false,
            toolbar_rect: Rect::NOTHING,
            ui_rects: Vec::new(),
            left_ui_at: None,
            hotkeys,
            recording: None,
            recording_win: false,
            logo: None,
            keys_consumed: false,
            watch: Watch::spawn(wake),
            tray,
            toasts: Vec::new(),
            hittest: None,
            shot: None,
            shot_tx,
            shot_rx,
            script: options.script.map(Script::new),
            script_hittest: false,
        };
        // Place the overlay before its first frame, so it never flashes up
        // at the wrong size or on the wrong display.
        if let Some(window) = cc.winit_window() {
            app.place(window, &cc.egui_ctx);
            if let Some(hwnd) = hwnd(window) {
                platform::keep_on_top(hwnd);
            }
        }
        if !app.hotkeys.failed.is_empty() {
            let n = app.hotkeys.failed.len();
            app.toast(format!(
                "{n} hotkey{} already in use by another app · see Settings",
                if n == 1 { " is" } else { "s are" }
            ));
        }
        app
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.script.is_some() {
            // Scripted runs have nobody watching the screen; report on stderr too.
            eprintln!("{text}");
        }
        self.toasts.push(Toast { text, born: Instant::now() });
    }

    /// Mark settings as changed; they are written out shortly after.
    pub fn touch_settings(&mut self) {
        self.settings_changed.get_or_insert_with(Instant::now);
    }

    fn save_settings(&mut self) {
        self.settings_changed = None;
        if let Some(path) = &self.config_path
            && let Err(e) = self.settings.save(path)
        {
            self.toast(format!("Could not save settings: {e}"));
        }
    }

    pub fn doc(&self) -> Option<&Document> {
        self.docs.get(&self.display)
    }

    /// The style shown in the style panel: the selection's, or the default for new objects.
    pub fn shown_style(&self) -> Style {
        if self.tool == Tool::Select
            && let Some(id) = self.canvas.selection().first()
            && let Some(obj) = self.doc().and_then(|d| d.get(*id))
        {
            return obj.style;
        }
        self.settings.style
    }

    /// Objects currently selected with the select tool.
    pub fn selected_objects(&self) -> Vec<&Object> {
        if self.tool != Tool::Select {
            return Vec::new();
        }
        let sel = self.canvas.selection();
        self.doc()
            .map(|d| d.objects().iter().filter(|o| sel.contains(&o.id)).map(|o| o.as_ref()).collect())
            .unwrap_or_default()
    }

    /// Change a style property for new objects and for the current selection.
    pub fn edit_style(&mut self, key: u64, f: impl Fn(&mut Style)) {
        f(&mut self.settings.style);
        if self.tool == Tool::Select {
            let doc = self.docs.entry(self.display.clone()).or_default();
            self.canvas.restyle_selection(doc, key, |o| f(&mut o.style));
        }
        self.touch_settings();
    }

    /// Change selected text objects, re-measuring them afterwards.
    pub fn edit_text(&mut self, ctx: &egui::Context, key: u64, f: impl Fn(&mut f32, &mut crate::model::FontFamily)) {
        f(&mut self.settings.font_size, &mut self.settings.font);
        if self.tool == Tool::Select {
            let painter = ctx.layer_painter(LayerId::background());
            let doc = self.docs.entry(self.display.clone()).or_default();
            self.canvas.restyle_selection(doc, key, |o| {
                if let Shape::Text { text, size, font, extent, .. } = &mut o.shape {
                    f(size, font);
                    let galley = painter.layout_no_wrap(text.clone(), theme::text_font(*font, *size), Color32::WHITE);
                    *extent = Pt::new(galley.size().x, galley.size().y);
                }
            });
        }
        self.touch_settings();
    }

    /// The width setting the current tool uses, with its allowed range.
    pub fn width_setting(&mut self) -> (&mut f32, std::ops::RangeInclusive<f32>, [f32; 3]) {
        match self.tool {
            Tool::Pen => (&mut self.settings.pen_width, 1.0..=24.0, [2.0, 4.0, 8.0]),
            Tool::Highlighter => (&mut self.settings.highlighter_width, 6.0..=60.0, [14.0, 22.0, 36.0]),
            Tool::Eraser => (&mut self.settings.eraser_size, 6.0..=80.0, [12.0, 18.0, 36.0]),
            _ => (&mut self.settings.style.width, 1.0..=24.0, [2.0, 4.0, 8.0]),
        }
    }

    pub fn set_width(&mut self, value: f32) {
        let (slot, range, _) = self.width_setting();
        *slot = value.clamp(*range.start(), *range.end());
        if self.tool == Tool::Select {
            let width = self.settings.style.width;
            let doc = self.docs.entry(self.display.clone()).or_default();
            self.canvas.restyle_selection(doc, edit::WIDTH, |o| {
                // Highlighter strokes keep their own, much larger scale.
                if !matches!(o.shape, Shape::Stroke { highlighter: true, .. }) {
                    o.style.width = width;
                }
            });
        }
        self.touch_settings();
    }

    fn set_tool(&mut self, tool: Tool, ctx: &egui::Context) {
        let painter = ctx.layer_painter(LayerId::background());
        let doc = self.docs.entry(self.display.clone()).or_default();
        self.canvas.interrupt(doc, &self.settings, &painter);
        if tool == Tool::Screenshot && self.tool != Tool::Screenshot {
            self.return_tool = self.tool;
        }
        if tool != Tool::Select {
            self.canvas.clear_selection();
        }
        self.tool = tool;
        if tool == Tool::Cursor {
            // Cursor mode means working with the desktop; a board would only be in the way.
            self.board = Board::None;
        } else {
            self.take_focus(ctx);
        }
    }

    /// Take keyboard focus so single-key shortcuts, Escape and typing work
    /// right away. `sync_window` hands it back when it is no longer needed.
    fn take_focus(&self, ctx: &egui::Context) {
        if self.script.is_none() {
            platform::note_foreground();
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    /// Show or hide a board. A board covers the desktop, so there is nothing
    /// to click through to: start drawing instead of staying in cursor mode.
    pub fn set_board(&mut self, board: Board, ctx: &egui::Context) {
        self.board = board;
        if board != Board::None && self.tool == Tool::Cursor {
            self.set_tool(Tool::Pen, ctx);
        }
    }

    /// Selecting the board that is already up puts it away.
    fn toggle_board(&mut self, board: Board, ctx: &egui::Context) {
        self.set_board(if self.board == board { Board::None } else { board }, ctx);
    }

    /// Selecting the active tool again returns to the cursor.
    fn toggle_tool(&mut self, tool: Tool, ctx: &egui::Context) {
        let next = if self.tool == tool { Tool::Cursor } else { tool };
        self.set_tool(next, ctx);
    }

    pub fn open_panel(&mut self, panel: Panel, anchor_y: f32) {
        self.close_picker();
        self.panel = if self.panel == panel { Panel::None } else { panel };
        self.panel_anchor_y = anchor_y;
        self.left_ui_at = None;
        if self.recording.take().is_some() {
            self.hotkeys.apply(&self.settings.hotkeys);
        }
    }

    pub fn close_panel(&mut self) {
        if self.panel != Panel::None {
            self.open_panel(self.panel, self.panel_anchor_y);
        }
    }

    /// Close the custom colour picker, remembering the colour it produced.
    pub fn close_picker(&mut self) {
        if !self.picker_open {
            return;
        }
        self.picker_open = false;
        let style = self.shown_style();
        let color = match self.color_target {
            ColorTarget::Stroke => Some(style.stroke),
            ColorTarget::Background => style.fill,
        };
        if let Some(c) = color
            && !theme::PALETTE.contains(&c)
        {
            self.settings.remember_color(c);
            self.touch_settings();
        }
    }

    /// Run an action from the toolbar, a hotkey, the tray or a script.
    pub fn perform(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Cursor => self.set_tool(Tool::Cursor, ctx),
            Action::Select => self.toggle_tool(Tool::Select, ctx),
            Action::Pen => self.toggle_tool(Tool::Pen, ctx),
            Action::Highlighter => self.toggle_tool(Tool::Highlighter, ctx),
            Action::Eraser => self.toggle_tool(Tool::Eraser, ctx),
            Action::Laser => self.toggle_tool(Tool::Laser, ctx),
            Action::Rectangle => self.toggle_tool(Tool::Rect, ctx),
            Action::Diamond => self.toggle_tool(Tool::Diamond, ctx),
            Action::Ellipse => self.toggle_tool(Tool::Ellipse, ctx),
            Action::Arrow => self.toggle_tool(Tool::Arrow, ctx),
            Action::Line => self.toggle_tool(Tool::Line, ctx),
            Action::Text => self.toggle_tool(Tool::Text, ctx),
            Action::Undo | Action::Redo => {
                let painter = ctx.layer_painter(LayerId::background());
                let doc = self.docs.entry(self.display.clone()).or_default();
                self.canvas.interrupt(doc, &self.settings, &painter);
                let changed = if action == Action::Undo { doc.undo() } else { doc.redo() };
                if changed {
                    self.canvas.invalidate(doc);
                }
            }
            Action::Clear => {
                let painter = ctx.layer_painter(LayerId::background());
                let doc = self.docs.entry(self.display.clone()).or_default();
                self.canvas.interrupt(doc, &self.settings, &painter);
                doc.clear();
                self.canvas.clear_transient();
                self.canvas.invalidate(doc);
            }
            Action::Screenshot => {
                if self.tool == Tool::Screenshot {
                    self.set_tool(self.return_tool, ctx);
                } else {
                    self.close_panel();
                    self.set_tool(Tool::Screenshot, ctx);
                }
            }
            Action::Whiteboard => self.toggle_board(Board::White, ctx),
            Action::Blackboard => self.toggle_board(Board::Black, ctx),
            Action::FadingInk => {
                self.settings.fading_ink = !self.settings.fading_ink;
                self.touch_settings();
                let state = if self.settings.fading_ink { "on" } else { "off" };
                self.toast(format!("Fading ink {state}"));
            }
            Action::CursorHighlight => {
                self.settings.cursor_highlight = !self.settings.cursor_highlight;
                self.touch_settings();
            }
            Action::GhostMode => {
                self.ghost = !self.ghost;
                if self.ghost {
                    self.close_panel();
                    let hint = match self.settings.hotkeys.get(&Action::GhostMode).copied().flatten() {
                        Some(hk) => format!("Toolbar hidden · {hk} or the tray icon brings it back"),
                        None => "Toolbar hidden · use the tray icon to bring it back".to_owned(),
                    };
                    self.toast(hint);
                }
            }
            // Which display is "next" is settled in `place`, from the displays connected at that moment.
            Action::NextDisplay => self.next_display = true,
            Action::Settings => {
                self.ghost = false;
                if self.panel != Panel::Settings {
                    self.open_panel(Panel::Settings, 0.0);
                    self.take_focus(ctx);
                }
            }
            Action::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
        ctx.request_repaint();
    }

    /// Notice displays that were connected, removed or changed since the
    /// overlay was placed, and follow the display it is on.
    fn refresh_displays(&mut self, window: &winit::window::Window, ctx: &egui::Context) {
        const EVERY: Duration = Duration::from_secs(1);
        const REFIT_EVERY: Duration = Duration::from_millis(250);
        if !self.placed {
            return;
        }
        // Windows resizes a window by itself when its display's scaling
        // changes; the display stays the same but the overlay no longer covers it.
        let misfit = self.display_area.is_some_and(|area| !fits(window, area));
        let since = self.displays_checked.map(|at| at.elapsed());
        let due =
            self.next_display || since.is_none_or(|elapsed| elapsed >= EVERY || (misfit && elapsed >= REFIT_EVERY));
        if !due {
            if misfit {
                ctx.request_repaint_after(REFIT_EVERY);
            }
            return;
        }
        self.displays_checked = Some(Instant::now());
        let monitors: Vec<_> = window.available_monitors().collect();
        if monitors.is_empty() {
            return;
        }
        self.display_count = monitors.len();
        let current = monitors.iter().enumerate().find(|(i, m)| display_key(m, *i) == self.display);
        match current {
            Some((index, monitor)) => {
                self.display_index = index;
                if self.wanted_display.is_some() {
                    // About to move anyway.
                } else if Some(area_of(monitor)) != self.display_area {
                    // Same display, new resolution or position: fit the overlay to it again.
                    self.wanted_display = Some(index);
                } else if misfit {
                    // Only the window is off: put it back without disturbing the drawing.
                    fit(window, area_of(monitor));
                    ctx.request_repaint_after(REFIT_EVERY);
                }
            }
            // The display is gone; `place` falls back to the primary one.
            None if self.wanted_display.is_none() => {
                self.start_display = None;
                self.placed = false;
            }
            None => {}
        }
        if std::mem::take(&mut self.next_display) {
            if monitors.len() > 1 {
                self.wanted_display = Some((self.display_index + 1) % monitors.len());
            } else {
                self.toast("Only one display is connected");
            }
        }
    }

    /// Put the overlay on a display: at startup and when asked to move.
    fn place(&mut self, window: &winit::window::Window, ctx: &egui::Context) {
        self.refresh_displays(window, ctx);
        if self.placed && self.wanted_display.is_none() {
            return;
        }
        let monitors: Vec<_> = window.available_monitors().collect();
        if monitors.is_empty() {
            return;
        }
        let primary = window.primary_monitor().and_then(|p| monitors.iter().position(|m| m.position() == p.position()));
        let index = self
            .wanted_display
            .take()
            .or(self.start_display.map(|d| d.saturating_sub(1)))
            .or(primary)
            .unwrap_or(0)
            .min(monitors.len() - 1);
        let monitor = &monitors[index];
        fit(window, area_of(monitor));
        self.placed = true;
        ctx.request_repaint();
        self.display_index = index;
        self.display_count = monitors.len();
        self.display_area = Some(area_of(monitor));
        self.displays_checked = Some(Instant::now());
        // Settle whatever is in progress on the display being left (a held
        // eraser, a half-typed text) while its drawing is still at hand.
        if let Some(doc) = self.docs.get_mut(&self.display) {
            let painter = ctx.layer_painter(LayerId::background());
            self.canvas.interrupt(doc, &self.settings, &painter);
        }
        self.display = display_key(monitor, index);
        self.canvas.reset();
        self.hittest = None;
    }

    fn adjust_size(&mut self, direction: f32) {
        let (slot, range, _) = self.width_setting();
        let step = if *range.end() > 30.0 { 2.0 } else { 1.0 };
        let value = (*slot + direction * step).clamp(*range.start(), *range.end());
        self.set_width(value);
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if self.keys_consumed || self.recording.is_some() {
            return;
        }
        let presses: Vec<(Key, egui::Modifiers, bool)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    Event::Key { key, pressed: true, modifiers, repeat, .. } => Some((*key, *modifiers, *repeat)),
                    _ => None,
                })
                .collect()
        });
        if presses.is_empty() {
            return;
        }
        let typing = ctx.text_edit_focused() || self.canvas.is_editing_text();
        for (key, mods, repeat) in presses {
            if key == Key::Escape {
                self.escape(ctx);
                continue;
            }
            // In cursor mode the keyboard belongs to the apps underneath. The
            // overlay can still hold the focus for a moment (after a click on
            // the toolbar, say); a letter typed then must not start a tool.
            if typing || self.tool == Tool::Cursor {
                continue;
            }
            let doc = self.docs.entry(self.display.clone()).or_default();
            match key {
                Key::Z if mods.command && mods.shift => self.perform(Action::Redo, ctx),
                Key::Z if mods.command => self.perform(Action::Undo, ctx),
                Key::Y if mods.command => self.perform(Action::Redo, ctx),
                Key::A if mods.command => {
                    self.set_tool(Tool::Select, ctx);
                    let doc = self.docs.entry(self.display.clone()).or_default();
                    self.canvas.select_all(doc);
                }
                Key::D if mods.command && self.tool == Tool::Select => self.canvas.duplicate_selection(doc),
                Key::Delete | Key::Backspace if self.tool == Tool::Select => self.canvas.delete_selection(doc),
                Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown if self.tool == Tool::Select => {
                    let step = if mods.shift { 10.0 } else { 1.0 };
                    let delta = match key {
                        Key::ArrowLeft => Pt::new(-step, 0.0),
                        Key::ArrowRight => Pt::new(step, 0.0),
                        Key::ArrowUp => Pt::new(0.0, -step),
                        _ => Pt::new(0.0, step),
                    };
                    self.canvas.restyle_selection(doc, edit::NUDGE, |o| o.translate(delta));
                }
                _ if mods.is_none() && !repeat => {
                    if let Some(action) = hotkeys::local_action(&self.settings.hotkeys, key) {
                        self.perform(action, ctx);
                    }
                }
                _ => {}
            }
        }
    }

    /// Escape backs out one level at a time, ending in cursor mode.
    fn escape(&mut self, ctx: &egui::Context) {
        let painter = ctx.layer_painter(LayerId::background());
        let doc = self.docs.entry(self.display.clone()).or_default();
        if self.canvas.escape(doc, &self.settings, &painter) {
            return;
        }
        if self.picker_open {
            self.close_picker();
        } else if self.panel != Panel::None {
            self.close_panel();
        } else if self.tool == Tool::Screenshot {
            self.set_tool(self.return_tool, ctx);
        } else if self.tool != Tool::Cursor {
            self.set_tool(Tool::Cursor, ctx);
        }
    }

    /// Draw the cursor highlight: a coloured halo that follows the pointer
    /// even while the overlay is click-through.
    fn paint_halo(&self, ctx: &egui::Context, painter: &egui::Painter, origin: (i32, i32), screen: Rect) {
        let (x, y, down) = self.watch.cursor();
        let scale = ctx.pixels_per_point();
        let pos = pos2((x - origin.0) as f32 / scale, (y - origin.1) as f32 / scale) + screen.min.to_vec2();
        if !screen.contains(pos) {
            return;
        }
        let press = ctx.animate_bool_with_time(egui::Id::new("exopen-halo-press"), down, 0.09);
        let radius = self.settings.highlight_size * (1.0 - 0.22 * press);
        let color = theme::c32(self.settings.highlight_color);
        painter.circle_filled(pos, radius, theme::with_alpha(color, 0.26 + 0.2 * press));
        painter.circle_stroke(pos, radius, Stroke::new(2.0, theme::with_alpha(color, 0.85)));
    }

    /// Keep the window's click-through state and the cursor watcher in sync
    /// with what the UI needs.
    fn sync_window(&mut self, ctx: &egui::Context, window: Option<&winit::window::Window>, origin: (i32, i32)) {
        let wants_capture = self.tool != Tool::Cursor
            || self.board != Board::None
            || self.panel == Panel::Settings
            || self.canvas.is_editing_text();
        let scale = ctx.pixels_per_point();
        let rects = self
            .ui_rects
            .iter()
            .map(|r| {
                [
                    origin.0 + (r.min.x * scale).floor() as i32,
                    origin.1 + (r.min.y * scale).floor() as i32,
                    origin.0 + (r.max.x * scale).ceil() as i32,
                    origin.1 + (r.max.y * scale).ceil() as i32,
                ]
            })
            .collect();
        self.watch.configure(!wants_capture, self.settings.cursor_highlight, rects);
        let over_ui = self.watch.over_ui();

        // A popover left open in click-through mode closes once the cursor has moved away.
        if !wants_capture && self.panel != Panel::None && !over_ui && self.script.is_none() {
            let since = *self.left_ui_at.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_millis(900) {
                self.close_panel();
            } else {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        } else {
            self.left_ui_at = None;
        }

        let mut hit = wants_capture || over_ui || ctx.egui_is_using_pointer();
        if self.script.is_some() && !self.script_hittest {
            hit = false;
        }
        // Once the overlay has nothing left to do with the keyboard, the app
        // underneath gets it back: a game or a video must not go deaf because
        // a tool was used, or the toolbar clicked, a moment ago. This is about
        // the keyboard only; the pointer may well still rest on the toolbar.
        if !wants_capture
            // Only typing keeps the keyboard here; a toolbar button that
            // happens to hold egui's focus (after Tab, say) does not.
            && !ctx.text_edit_focused()
            && !ctx.egui_is_using_pointer()
            && self.script.is_none()
            && ctx.input(|i| i.focused)
            && let Some(hwnd) = window.and_then(hwnd)
        {
            platform::give_focus_back(hwnd);
        }
        if self.hittest != Some(hit)
            && let Some(window) = window
            && window.set_cursor_hittest(hit).is_ok()
        {
            self.hittest = Some(hit);
            if !hit && let Some(hwnd) = hwnd(window) {
                platform::show_layered(hwnd);
            }
        }
    }

    /// Take a pending screenshot once the UI has had time to leave the screen.
    fn process_shot(&mut self, ctx: &egui::Context, origin: (i32, i32), screen: Rect) {
        let Some(shot) = &mut self.shot else { return };
        shot.frames += 1;
        // The compositor needs a few frames to present the overlay without the UI.
        if shot.frames < 4 || shot.since.elapsed() < Duration::from_millis(160) {
            ctx.request_repaint();
            return;
        }
        let Some(shot) = self.shot.take() else { return };
        let scale = ctx.pixels_per_point();
        let (x, y, w, h) = match (shot.region, self.display_area) {
            // The overlay is a pixel short of the display; "the whole display" is not.
            (None, Some(display)) => display,
            (region, _) => {
                let area =
                    region.map_or(screen, |b| Rect::from_min_max(pos2(b.min.x, b.min.y), pos2(b.max.x, b.max.y)));
                let area = area.intersect(screen);
                (
                    origin.0 + ((area.min.x - screen.min.x) * scale).round() as i32,
                    origin.1 + ((area.min.y - screen.min.y) * scale).round() as i32,
                    (area.width() * scale).round() as u32,
                    (area.height() * scale).round() as u32,
                )
            }
        };
        let captured = platform::capture_screen(x, y, w, h);

        if shot.hide_ui && self.tool == Tool::Screenshot {
            self.set_tool(self.return_tool, ctx);
        }
        let pixels = match captured {
            Ok(p) => p,
            Err(e) => {
                self.toast(format!("Screenshot failed: {e}"));
                return;
            }
        };
        if let Some(path) = shot.path {
            // Scripted capture: write synchronously so the script can rely on the file.
            if let Err(e) = crate::screenshot::save_png(&path, &pixels, w, h) {
                self.toast(format!("Screenshot failed: {e}"));
            }
            return;
        }
        let job = crate::screenshot::Job {
            pixels,
            width: w,
            height: h,
            to_clipboard: self.settings.screenshot_to_clipboard,
            folder: self.settings.screenshot_to_file.then(|| self.settings.screenshot_folder()),
        };
        let (tx, ctx) = (self.shot_tx.clone(), ctx.clone());
        // Encoding a full display takes a moment; keep the UI responsive.
        std::thread::spawn(move || {
            let _ = tx.send(job.run());
            ctx.request_repaint();
        });
    }

    fn begin_shot(&mut self, region: Option<Bounds>) {
        if !self.settings.screenshot_to_clipboard && !self.settings.screenshot_to_file {
            self.toast("Screenshots are switched off in Settings (no clipboard, no folder)");
            return;
        }
        self.shot = Some(PendingShot { region, since: Instant::now(), frames: 0, hide_ui: true, path: None });
    }

    fn run_script(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let Some(script) = &mut self.script else { return };
        if self.shot.is_some() {
            // Let the capture finish before the next step changes the picture.
            let mut noop = egui::RawInput::default();
            std::mem::swap(&mut noop.events, &mut raw.events);
            return;
        }
        match script.advance(raw) {
            Some(Request::Action(a)) => self.perform(a, ctx),
            Some(Request::HitTest(on)) => self.script_hittest = on,
            Some(Request::Shot(path, area)) => {
                let region = area.map(|[x, y, w, h]| Bounds::from_points(Pt::new(x, y), Pt::new(x + w, y + h)));
                self.shot =
                    Some(PendingShot { region, since: Instant::now(), frames: 0, hide_ui: false, path: Some(path) });
            }
            Some(Request::Quit) => ctx.send_viewport_cmd(ViewportCommand::Close),
            None => {}
        }
    }
}

/// The name a display's drawing is filed under.
fn display_key(monitor: &winit::monitor::MonitorHandle, index: usize) -> String {
    monitor.name().unwrap_or_else(|| format!("display-{index}"))
}

/// A display's position and size in physical pixels.
fn area_of(monitor: &winit::monitor::MonitorHandle) -> (i32, i32, u32, u32) {
    let (at, size) = (monitor.position(), monitor.size());
    (at.x, at.y, size.width, size.height)
}

/// The size the overlay takes on a display of the given size: one pixel short
/// of all of it. A window that covers a display exactly is treated as a
/// fullscreen app, which can silence notifications and break transparency on
/// some graphics drivers.
fn overlay_size(width: u32, height: u32) -> winit::dpi::PhysicalSize<u32> {
    winit::dpi::PhysicalSize::new(width, height.saturating_sub(1))
}

/// Make the overlay cover the display at `area`.
fn fit(window: &winit::window::Window, (x, y, width, height): (i32, i32, u32, u32)) {
    if let Some(hwnd) = hwnd(window) {
        platform::square_borderless(hwnd);
    }
    window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
    let _ = window.request_inner_size(overlay_size(width, height));
}

/// Whether the overlay still covers the display at `area` the way `fit` left it.
fn fits(window: &winit::window::Window, (x, y, width, height): (i32, i32, u32, u32)) -> bool {
    if window.is_minimized() == Some(true) {
        // Nothing to fit while it is put away.
        return true;
    }
    let in_place = window.outer_position().is_ok_and(|at| (at.x, at.y) == (x, y));
    in_place && window.inner_size() == overlay_size(width, height)
}

/// The native handle of the overlay window.
fn hwnd(window: &winit::window::Window) -> Option<isize> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.run_script(ctx, raw);
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(window) = frame.winit_window() {
            let window = window.clone();
            self.place(&window, ctx);
        }
        for action in self.hotkeys.drain() {
            self.perform(action, ctx);
        }
        let requests = self.tray.as_ref().map(Tray::drain).unwrap_or_default();
        for request in requests {
            match request {
                TrayRequest::ShowToolbar => self.ghost = false,
                TrayRequest::Action(a) => self.perform(a, ctx),
            }
        }
        while let Ok(result) = self.shot_rx.try_recv() {
            match result {
                Ok(message) | Err(message) => self.toast(message),
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.script.as_ref().is_some_and(|s| !s.finished()) {
            // Keep frames coming while a script still has steps to run. This has
            // to be asked for during the frame; the input hook runs too early.
            ctx.request_repaint();
        }
        let screen = ctx.content_rect();
        let window = frame.winit_window().cloned();
        let origin = window.as_ref().and_then(|w| w.inner_position().ok()).map_or((0, 0), |p| (p.x, p.y));
        let hide_ui = self.shot.as_ref().is_some_and(|s| s.hide_ui);
        self.keys_consumed = false;

        match self.board {
            Board::None => {}
            Board::White => {
                ui.painter().rect_filled(screen, CornerRadius::ZERO, theme::WHITEBOARD);
            }
            Board::Black => {
                ui.painter().rect_filled(screen, CornerRadius::ZERO, theme::BLACKBOARD);
            }
        }

        let doc = self.docs.entry(self.display.clone()).or_default();
        let events =
            self.canvas.show(ui, Frame { doc, tool: self.tool, settings: &self.settings, interactive: !hide_ui });
        for event in events {
            match event {
                CanvasEvent::Shot(region) => self.begin_shot(region),
                CanvasEvent::AdjustSize(direction) => self.adjust_size(direction),
            }
        }
        if ctx.input(|i| i.pointer.any_released())
            && let Some(doc) = self.docs.get_mut(&self.display)
        {
            doc.end_coalesce();
        }
        // Drawing on the canvas dismisses popovers, like clicking outside a menu.
        if self.canvas.was_pressed() && matches!(self.panel, Panel::Style | Panel::More) {
            self.close_panel();
        }

        if self.settings.cursor_highlight && !hide_ui {
            self.paint_halo(&ctx, ui.painter(), origin, screen);
        }

        self.ui_rects.clear();
        if !hide_ui {
            if !self.ghost {
                ui::toolbar(self, &ctx, screen);
            }
            ui::panels(self, &ctx, screen);
            // Notices are part of the UI too: keep them out of screenshots.
            ui::toasts(self, &ctx, screen);
        }

        self.handle_keys(&ctx);
        self.sync_window(&ctx, window.as_deref(), origin);
        self.process_shot(&ctx, origin, screen);

        if let Some(since) = self.settings_changed {
            if since.elapsed() > Duration::from_millis(800) {
                self.save_settings();
            } else {
                ctx.request_repaint_after(Duration::from_millis(400));
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.close_picker();
        if self.settings_changed.is_some() {
            self.save_settings();
        }
    }
}
