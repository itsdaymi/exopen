//! The toolbar, popovers, settings window and toasts.

use crate::app::{App, Board, ColorTarget, Panel, edit};
use crate::canvas::Tool;
use crate::hotkeys::{self, Action, Recorded};
use crate::model::{Color, Edges, FillStyle, FontFamily, Shape, Sloppiness, StrokeStyle};
use crate::settings::FadeTime;
use crate::theme::{self, c32, with_alpha};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Event, FontId, Id, Layout, Order, Painter, Pos2, Rect, Response,
    RichText, Sense, Shape as EShape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use egui_phosphor::regular as icon;

const BUTTON: f32 = 36.0;
const GAP: f32 = 2.0;
const PAD: f32 = 6.0;
const SEPARATOR: f32 = 9.0;
const GRIP: f32 = 14.0;
/// Inner width of the popovers: eight swatches of 26 px with 2 px gaps.
const PANEL_WIDTH: f32 = 222.0;

enum Item {
    Tool(Tool, Action, &'static str),
    Act(Action, &'static str),
    Style,
    Board,
    More,
    Sep,
}

const ITEMS: &[Item] = &[
    Item::Tool(Tool::Cursor, Action::Cursor, icon::CURSOR),
    Item::Tool(Tool::Select, Action::Select, icon::BOUNDING_BOX),
    Item::Sep,
    Item::Tool(Tool::Pen, Action::Pen, icon::PEN),
    Item::Tool(Tool::Highlighter, Action::Highlighter, icon::HIGHLIGHTER),
    Item::Tool(Tool::Eraser, Action::Eraser, icon::ERASER),
    Item::Tool(Tool::Laser, Action::Laser, icon::FLASHLIGHT),
    Item::Sep,
    Item::Tool(Tool::Rect, Action::Rectangle, icon::RECTANGLE),
    Item::Tool(Tool::Diamond, Action::Diamond, icon::DIAMOND),
    Item::Tool(Tool::Ellipse, Action::Ellipse, icon::CIRCLE),
    Item::Tool(Tool::Arrow, Action::Arrow, icon::ARROW_UP_RIGHT),
    Item::Tool(Tool::Line, Action::Line, icon::LINE_SEGMENT),
    Item::Tool(Tool::Text, Action::Text, icon::TEXT_T),
    Item::Sep,
    Item::Style,
    Item::Sep,
    Item::Act(Action::Undo, icon::ARROW_U_UP_LEFT),
    Item::Act(Action::Redo, icon::ARROW_U_UP_RIGHT),
    Item::Act(Action::Clear, icon::TRASH),
    Item::Sep,
    Item::Act(Action::Screenshot, icon::CAMERA),
    Item::Board,
    Item::More,
];

fn hint(app: &App, action: Action) -> String {
    match app.settings.hotkeys.get(&action).copied().flatten() {
        Some(hk) => format!("{}  ·  {hk}", action.label()),
        None => action.label().to_owned(),
    }
}

pub fn toolbar(app: &mut App, ctx: &egui::Context, screen: Rect) {
    let buttons = ITEMS.iter().filter(|i| !matches!(i, Item::Sep)).count() as f32;
    let seps = ITEMS.len() as f32 - buttons;
    // Shrink the toolbar on short displays so every tool stays reachable.
    let natural = 2.0 * PAD + GRIP + buttons * (BUTTON + GAP) + seps * (SEPARATOR + GAP);
    let k = ((screen.height() - 16.0) / natural).clamp(0.45, 1.0);
    let button = (BUTTON * k).floor();
    let size = vec2(button + 2.0 * PAD, natural * k);

    let default = pos2(14.0, (screen.height() - size.y) * 0.5);
    let stored = app.settings.toolbar_pos.map_or(default, |p| pos2(p[0], p[1]));
    let limit = (screen.size() - size - Vec2::splat(4.0)).max(Vec2::splat(4.0));
    let local = pos2(stored.x.clamp(4.0, limit.x), stored.y.clamp(4.0, limit.y));
    let pos = screen.min + local.to_vec2();

    let style = app.settings.style;
    let accent = theme::accent_for(style.stroke);
    let (can_undo, can_redo, has_content) =
        app.doc().map_or((false, false, false), |d| (d.can_undo(), d.can_redo(), !d.is_empty()));
    let can_clear = has_content || app.canvas.has_transient();

    let mut clicked: Option<Action> = None;
    let mut open: Option<(Panel, f32)> = None;
    let mut cycle_board = false;
    let mut drag = Vec2::ZERO;
    let mut drag_stopped = false;

    let area = egui::Area::new(Id::new("exopen-toolbar"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .constrain(false)
        .show(ctx, |ui| {
            theme::panel_frame(16, PAD as i8).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, GAP * k);
                ui.set_width(button);

                let (grip_rect, grip) = ui.allocate_exact_size(vec2(button, GRIP * k), Sense::drag());
                let grip_color = if grip.hovered() || grip.dragged() { theme::TEXT_DIM } else { theme::TEXT_FAINT };
                for dx in [-6.0, 0.0, 6.0] {
                    ui.painter().circle_filled(grip_rect.center() + vec2(dx, 0.0), 1.5, grip_color);
                }
                if grip.hovered() || grip.dragged() {
                    ctx.set_cursor_icon(if grip.dragged() {
                        egui::CursorIcon::Grabbing
                    } else {
                        egui::CursorIcon::Grab
                    });
                }
                drag = grip.drag_delta();
                drag_stopped = grip.drag_stopped();

                // Reserve a slot under the buttons for the gliding highlight.
                let highlight = ui.painter().add(EShape::Noop);
                let top = ui.cursor().top();
                let mut active: Option<Rect> = None;

                for item in ITEMS {
                    match item {
                        Item::Sep => {
                            let (r, _) = ui.allocate_exact_size(vec2(button, SEPARATOR * k), Sense::hover());
                            ui.painter().hline(
                                r.shrink2(vec2(7.0, 0.0)).x_range(),
                                r.center().y,
                                Stroke::new(1.0, theme::BORDER),
                            );
                        }
                        Item::Tool(tool, action, glyph) => {
                            let is_active = app.tool == *tool;
                            let color = if is_active { accent } else { theme::TEXT_DIM };
                            let r =
                                theme::icon_button(ui, glyph, button, color, true).on_hover_text(hint(app, *action));
                            if is_active {
                                active = Some(r.rect);
                            }
                            if r.clicked() {
                                clicked = Some(*action);
                            }
                        }
                        Item::Act(action, glyph) => {
                            let enabled = match action {
                                Action::Undo => can_undo,
                                Action::Redo => can_redo,
                                Action::Clear => can_clear,
                                _ => true,
                            };
                            let is_active = *action == Action::Screenshot && app.tool == Tool::Screenshot;
                            let color = if is_active { accent } else { theme::TEXT_DIM };
                            let r =
                                theme::icon_button(ui, glyph, button, color, enabled).on_hover_text(hint(app, *action));
                            if r.clicked() {
                                clicked = Some(*action);
                            }
                        }
                        Item::Style => {
                            let r = style_button(ui, button, style.stroke, style.fill, app.panel == Panel::Style)
                                .on_hover_text("Colour and style");
                            if r.clicked() {
                                open = Some((Panel::Style, r.rect.top()));
                            }
                        }
                        Item::Board => {
                            let color = if app.board == Board::None { theme::TEXT_DIM } else { accent };
                            let r = theme::icon_button(ui, icon::PRESENTATION, button, color, true);
                            if app.board != Board::None {
                                let dot = r.rect.right_top() + vec2(-8.0, 8.0);
                                let fill =
                                    if app.board == Board::White { theme::WHITEBOARD } else { theme::BLACKBOARD };
                                ui.painter().circle_filled(dot, 4.0, fill);
                                ui.painter().circle_stroke(dot, 4.0, Stroke::new(1.0, theme::TEXT_DIM));
                            }
                            let label = match app.board {
                                Board::None => "Board: off  ·  click for whiteboard",
                                Board::White => "Whiteboard  ·  click for blackboard",
                                Board::Black => "Blackboard  ·  click to turn off",
                            };
                            if r.on_hover_text(label).clicked() {
                                cycle_board = true;
                            }
                        }
                        Item::More => {
                            let color = if app.panel == Panel::More { accent } else { theme::TEXT_DIM };
                            let r = theme::icon_button(ui, icon::DOTS_THREE, button, color, true).on_hover_text("More");
                            if r.clicked() {
                                open = Some((Panel::More, r.rect.top() - 150.0));
                            }
                        }
                    }
                }

                if let Some(r) = active {
                    // Animate relative to the toolbar so dragging it does not smear the highlight.
                    let y = ctx.animate_value_with_time(Id::new("exopen-active-tool"), r.top() - top, 0.14);
                    let at = Rect::from_min_size(pos2(r.left(), top + y), r.size());
                    let radius = CornerRadius::same((button * 0.28) as u8);
                    ui.painter().set(highlight, EShape::rect_filled(at.shrink(1.0), radius, with_alpha(accent, 0.16)));
                    let bar =
                        Rect::from_center_size(pos2(at.left() - PAD + 1.5, at.center().y), vec2(3.0, button * 0.4));
                    ui.painter().rect_filled(bar, CornerRadius::same(2), accent);
                }
            });
        });

    app.toolbar_rect = area.response.rect;
    app.ui_rects.push(area.response.rect);

    if drag != Vec2::ZERO {
        let moved = local + drag;
        app.settings.toolbar_pos = Some([moved.x, moved.y]);
    }
    if drag_stopped {
        app.touch_settings();
    }
    if let Some(action) = clicked {
        app.perform(action, ctx);
    }
    if let Some((panel, y)) = open {
        app.open_panel(panel, y);
    }
    if cycle_board {
        let next = match app.board {
            Board::None => Board::White,
            Board::White => Board::Black,
            Board::Black => Board::None,
        };
        app.set_board(next, ctx);
    }
}

/// The colour button: a ring in the stroke colour around the background colour.
fn style_button(ui: &mut Ui, size: f32, stroke: Color, fill: Option<Color>, open: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if ui.is_rect_visible(rect) {
        let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered() || open, 0.1);
        let p = ui.painter();
        let c = rect.center();
        let r = size * 0.27 + hover * 1.0;
        if let Some(fill) = fill {
            p.circle_filled(c, r, c32(fill));
        }
        p.circle_stroke(c, r, Stroke::new(3.0, c32(stroke)));
        // A faint rim keeps dark colours visible on the dark toolbar.
        p.circle_stroke(c, r + 2.0, Stroke::new(1.0, with_alpha(theme::TEXT, 0.14 + 0.2 * hover)));
    }
    resp
}

pub fn panels(app: &mut App, ctx: &egui::Context, screen: Rect) {
    match app.panel {
        Panel::None => {}
        Panel::Style => popover(app, ctx, screen, "style", style_panel),
        Panel::More => popover(app, ctx, screen, "more", more_panel),
        Panel::Settings => settings_window(app, ctx, screen),
    }
}

fn popover(app: &mut App, ctx: &egui::Context, screen: Rect, name: &str, add: fn(&mut App, &mut Ui)) {
    let tb = app.toolbar_rect;
    // Open towards the middle of the screen.
    let on_left = !tb.is_positive() || tb.center().x < screen.center().x;
    let y = app.panel_anchor_y.clamp(screen.top() + 8.0, screen.bottom() - 80.0);
    let (pos, pivot) = if on_left {
        (pos2(tb.right().max(screen.left()) + 10.0, y), Align2::LEFT_TOP)
    } else {
        (pos2(tb.left() - 10.0, y), Align2::RIGHT_TOP)
    };
    let area = egui::Area::new(Id::new(("exopen-panel", name)))
        .order(Order::Foreground)
        .pivot(pivot)
        .fixed_pos(pos)
        .constrain_to(screen.shrink(8.0))
        .show(ctx, |ui| {
            theme::panel_frame(14, 12).show(ui, |ui| {
                ui.set_width(PANEL_WIDTH);
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                add(app, ui);
            });
        });
    app.ui_rects.push(area.response.rect);
}

/// Which style controls make sense for the current tool or selection.
#[derive(Default)]
struct Relevant {
    color: bool,
    background: bool,
    width: bool,
    stroke_style: bool,
    sloppiness: bool,
    edges: bool,
    opacity: bool,
    text: bool,
}

fn relevant(app: &App) -> Relevant {
    let everything = Relevant {
        color: true,
        background: true,
        width: true,
        stroke_style: true,
        sloppiness: true,
        edges: true,
        opacity: true,
        text: true,
    };
    let boxes = Relevant { text: false, ..everything };
    let lines = Relevant { background: false, edges: false, text: false, ..everything };
    let ink = Relevant { color: true, width: true, opacity: true, ..Relevant::default() };
    let text = Relevant { color: true, opacity: true, text: true, ..Relevant::default() };
    let selected = app.selected_objects();
    if !selected.is_empty() {
        // Show the union of what the selected objects support.
        let mut r = Relevant::default();
        for o in selected {
            let part = match &o.shape {
                Shape::Stroke { highlighter: true, .. } => Relevant { color: true, ..Relevant::default() },
                Shape::Stroke { .. } => Relevant { color: true, width: true, opacity: true, ..Relevant::default() },
                Shape::Rect { .. } | Shape::Diamond { .. } => Relevant { text: false, ..everything },
                Shape::Ellipse { .. } => Relevant { edges: false, text: false, ..everything },
                Shape::Line { .. } | Shape::Arrow { .. } => {
                    Relevant { background: false, edges: false, text: false, ..everything }
                }
                Shape::Text { .. } => Relevant { color: true, opacity: true, text: true, ..Relevant::default() },
            };
            r.color |= part.color;
            r.background |= part.background;
            r.width |= part.width;
            r.stroke_style |= part.stroke_style;
            r.sloppiness |= part.sloppiness;
            r.edges |= part.edges;
            r.opacity |= part.opacity;
            r.text |= part.text;
        }
        return r;
    }
    match app.tool {
        Tool::Pen => ink,
        Tool::Highlighter => Relevant { opacity: false, ..ink },
        Tool::Eraser => Relevant { width: true, ..Relevant::default() },
        Tool::Rect | Tool::Diamond => boxes,
        Tool::Ellipse => Relevant { edges: false, ..boxes },
        Tool::Arrow | Tool::Line => lines,
        Tool::Text => text,
        Tool::Cursor | Tool::Select | Tool::Laser | Tool::Screenshot => everything,
    }
}

/// Lay out `n` equally wide chips across the panel and return the chip size.
fn chip_size(n: usize) -> Vec2 {
    vec2((PANEL_WIDTH - 6.0 * (n as f32 - 1.0)) / n as f32, 30.0)
}

fn style_panel(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let style = app.shown_style();
    let accent = theme::accent_for(style.stroke);
    let rel = relevant(app);

    if rel.color {
        if rel.background {
            ui.horizontal(|ui| {
                let w = (PANEL_WIDTH - 6.0) / 2.0;
                for (target, label) in [(ColorTarget::Stroke, "Stroke"), (ColorTarget::Background, "Background")] {
                    if theme::text_chip(ui, label, w, app.color_target == target, accent).clicked() {
                        app.close_picker();
                        app.color_target = target;
                    }
                }
            });
        } else {
            app.color_target = ColorTarget::Stroke;
            theme::section(ui, "Colour");
        }
        color_grid(app, ui);
    }

    if rel.background && style.fill.is_some() {
        theme::section(ui, "Fill");
        ui.horizontal(|ui| {
            let options =
                [(FillStyle::Hachure, "Hachure"), (FillStyle::CrossHatch, "Cross-hatch"), (FillStyle::Solid, "Solid")];
            for (value, tip) in options {
                let r = theme::chip(ui, chip_size(3), style.fill_style == value, accent, |p, rect, color| {
                    draw_fill_glyph(p, rect, color, value);
                });
                if r.on_hover_text(tip).clicked() {
                    app.edit_style(edit::FILL_STYLE, |s| s.fill_style = value);
                }
            }
        });
    }

    if rel.width {
        let (label, unit) = if app.tool == Tool::Eraser { ("Eraser size", "px") } else { ("Stroke width", "px") };
        let selecting = app.tool == Tool::Select;
        let (slot, range, presets) = app.width_setting();
        let mut value = if selecting { style.width } else { *slot };
        ui.horizontal(|ui| {
            theme::section(ui, label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{value:.0} {unit}")).size(11.0).color(theme::TEXT_DIM));
            });
        });
        let mut new_width = None;
        ui.horizontal(|ui| {
            for (i, preset) in presets.into_iter().enumerate() {
                let selected = (value - preset).abs() < 0.5;
                let r = theme::chip(ui, chip_size(3), selected, accent, |p, rect, color| {
                    let weight = 1.5 + i as f32 * 2.0;
                    p.line_segment(
                        [rect.left_center() + vec2(18.0, 0.0), rect.right_center() - vec2(18.0, 0.0)],
                        Stroke::new(weight, color),
                    );
                });
                if r.on_hover_text(["Thin", "Bold", "Extra bold"][i]).clicked() {
                    new_width = Some(preset);
                }
            }
        });
        if theme::slider(ui, &mut value, range, accent).changed() {
            new_width = Some(value.round());
        }
        if let Some(w) = new_width {
            app.set_width(w);
        }
    }

    if rel.stroke_style {
        theme::section(ui, "Stroke style");
        ui.horizontal(|ui| {
            let options =
                [(StrokeStyle::Solid, "Solid"), (StrokeStyle::Dashed, "Dashed"), (StrokeStyle::Dotted, "Dotted")];
            for (value, tip) in options {
                let r = theme::chip(ui, chip_size(3), style.stroke_style == value, accent, |p, rect, color| {
                    draw_stroke_glyph(p, rect, color, value);
                });
                if r.on_hover_text(tip).clicked() {
                    app.edit_style(edit::STROKE_STYLE, |s| s.stroke_style = value);
                }
            }
        });
    }

    if rel.sloppiness {
        theme::section(ui, "Sloppiness");
        ui.horizontal(|ui| {
            let options = [
                (Sloppiness::Architect, "Architect  ·  precise"),
                (Sloppiness::Artist, "Artist  ·  hand-drawn"),
                (Sloppiness::Cartoonist, "Cartoonist  ·  extra sloppy"),
            ];
            for (value, tip) in options {
                let r = theme::chip(ui, chip_size(3), style.sloppiness == value, accent, |p, rect, color| {
                    draw_sloppiness_glyph(p, rect, color, value);
                });
                if r.on_hover_text(tip).clicked() {
                    app.edit_style(edit::SLOPPINESS, |s| s.sloppiness = value);
                }
            }
        });
    }

    if rel.edges {
        theme::section(ui, "Edges");
        ui.horizontal(|ui| {
            for (value, tip) in [(Edges::Sharp, "Sharp"), (Edges::Round, "Round")] {
                let r = theme::chip(ui, chip_size(2), style.edges == value, accent, |p, rect, color| {
                    draw_edges_glyph(p, rect, color, value);
                });
                if r.on_hover_text(tip).clicked() {
                    app.edit_style(edit::EDGES, |s| s.edges = value);
                }
            }
        });
    }

    if rel.text {
        let (font, size) = app
            .selected_objects()
            .iter()
            .find_map(|o| match &o.shape {
                Shape::Text { font, size, .. } => Some((*font, *size)),
                _ => None,
            })
            .unwrap_or((app.settings.font, app.settings.font_size));
        theme::section(ui, "Font");
        ui.horizontal(|ui| {
            let options =
                [(FontFamily::Hand, "Hand-drawn"), (FontFamily::Normal, "Normal"), (FontFamily::Code, "Code")];
            for (value, label) in options {
                let r = theme::chip(ui, chip_size(3), font == value, accent, |p, rect, color| {
                    p.text(rect.center(), Align2::CENTER_CENTER, "Aa", theme::text_font(value, 15.0), color);
                });
                if r.on_hover_text(label).clicked() {
                    app.edit_text(&ctx, edit::FONT, |_, f| *f = value);
                }
            }
        });
        theme::section(ui, "Font size");
        ui.horizontal(|ui| {
            for (value, label) in [(20.0, "S"), (32.0, "M"), (48.0, "L"), (72.0, "XL")] {
                let selected = (size - value).abs() < 0.5;
                if theme::text_chip(ui, label, chip_size(4).x, selected, accent).clicked() {
                    app.edit_text(&ctx, edit::FONT_SIZE, |s, _| *s = value);
                }
            }
        });
    }

    if rel.opacity {
        let mut opacity = style.opacity * 100.0;
        ui.horizontal(|ui| {
            theme::section(ui, "Opacity");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{opacity:.0}%")).size(11.0).color(theme::TEXT_DIM));
            });
        });
        if theme::slider(ui, &mut opacity, 10.0..=100.0, accent).changed() {
            let value = (opacity / 100.0 * 20.0).round() / 20.0;
            app.edit_style(edit::OPACITY, |s| s.opacity = value);
        }
    }
}

/// The swatch grid for the active colour target, plus custom colours.
fn color_grid(app: &mut App, ui: &mut Ui) {
    let style = app.shown_style();
    let background = app.color_target == ColorTarget::Background;
    let current: Option<Color> = if background { style.fill } else { Some(style.stroke) };
    let mut pick: Option<Option<Color>> = None;

    ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
    let palette: Vec<Option<Color>> = if background {
        // "No background" takes the first slot; drop the last quick colour to keep the grid full.
        std::iter::once(None).chain(theme::PALETTE[..23].iter().copied().map(Some)).collect()
    } else {
        theme::PALETTE.iter().copied().map(Some).collect()
    };
    for row in palette.chunks(8) {
        ui.horizontal(|ui| {
            for &color in row {
                let r = theme::swatch(ui, color, 26.0, current == color);
                if r.clicked() {
                    pick = Some(color);
                }
            }
        });
    }
    ui.horizontal(|ui| {
        for color in app.settings.custom_colors.clone().into_iter().take(7) {
            if theme::swatch(ui, Some(color), 26.0, current == Some(color)).clicked() {
                pick = Some(Some(color));
            }
        }
        let (rect, r) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
        let color = if app.picker_open || r.hovered() { theme::TEXT } else { theme::TEXT_DIM };
        ui.painter().circle_stroke(rect.center(), 10.0, Stroke::new(1.0, theme::BORDER));
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon::PLUS, FontId::proportional(13.0), color);
        if r.on_hover_text("Custom colour").clicked() {
            if app.picker_open {
                app.close_picker();
            } else {
                app.picker_open = true;
            }
        }
    });
    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);

    if app.picker_open {
        let mut c = c32(current.unwrap_or(style.stroke));
        ui.spacing_mut().slider_width = PANEL_WIDTH - 20.0;
        if egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::Opaque) {
            pick = Some(Some(theme::from_c32(c)));
        }
    }

    if let Some(color) = pick {
        if background {
            app.edit_style(edit::FILL, |s| s.fill = color);
        } else if let Some(color) = color {
            app.edit_style(edit::STROKE, |s| s.stroke = color);
        }
    }
}

fn draw_fill_glyph(p: &Painter, rect: Rect, color: Color32, style: FillStyle) {
    let r = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
    let clipped = p.with_clip_rect(r);
    let line = Stroke::new(1.2, color);
    match style {
        FillStyle::Solid => {
            p.rect_filled(r, CornerRadius::same(3), color);
        }
        FillStyle::Hachure | FillStyle::CrossHatch => {
            for i in -3..6 {
                let x = r.left() + i as f32 * 5.0;
                clipped.line_segment([pos2(x, r.bottom()), pos2(x + 16.0, r.top())], line);
                if style == FillStyle::CrossHatch {
                    clipped.line_segment([pos2(x, r.top()), pos2(x + 16.0, r.bottom())], line);
                }
            }
            p.rect_stroke(r, CornerRadius::same(3), line, StrokeKind::Inside);
        }
    }
}

fn draw_stroke_glyph(p: &Painter, rect: Rect, color: Color32, style: StrokeStyle) {
    let (a, b) = (rect.left_center() + vec2(16.0, 0.0), rect.right_center() - vec2(16.0, 0.0));
    match style {
        StrokeStyle::Solid => {
            p.line_segment([a, b], Stroke::new(2.0, color));
        }
        StrokeStyle::Dashed => {
            let mut x = a.x;
            while x < b.x {
                p.line_segment([pos2(x, a.y), pos2((x + 6.0).min(b.x), a.y)], Stroke::new(2.0, color));
                x += 10.0;
            }
        }
        StrokeStyle::Dotted => {
            let mut x = a.x + 1.0;
            while x < b.x {
                p.circle_filled(pos2(x, a.y), 1.3, color);
                x += 5.5;
            }
        }
    }
}

/// A short stroke drawn as cleanly, or as wobbly, as the sloppiness level.
fn draw_sloppiness_glyph(p: &Painter, rect: Rect, color: Color32, level: Sloppiness) {
    let (left, right) = (rect.left() + 16.0, rect.right() - 16.0);
    let (amp, waves) = match level {
        Sloppiness::Architect => (0.0, 0.0),
        Sloppiness::Artist => (2.2, 1.5),
        Sloppiness::Cartoonist => (4.5, 3.0),
    };
    let points: Vec<Pos2> = (0..=28)
        .map(|i| {
            let t = i as f32 / 28.0;
            let x = egui::lerp(left..=right, t);
            // A gentle rise with a sine wobble on top.
            let y = rect.center().y + 4.0 - t * 8.0 + (t * waves * std::f32::consts::TAU).sin() * amp;
            pos2(x, y)
        })
        .collect();
    p.line(points, Stroke::new(1.8, color));
}

fn draw_edges_glyph(p: &Painter, rect: Rect, color: Color32, edges: Edges) {
    let c = rect.center();
    let (a, corner, b) = (c + vec2(-9.0, 7.0), c + vec2(-9.0, -7.0), c + vec2(9.0, -7.0));
    let stroke = Stroke::new(1.8, color);
    match edges {
        Edges::Sharp => {
            p.line(vec![a, corner, b], stroke);
        }
        Edges::Round => {
            let r = 8.0;
            let mut pts = vec![a];
            for i in 0..=8 {
                let ang = std::f32::consts::PI + i as f32 / 8.0 * std::f32::consts::FRAC_PI_2;
                pts.push(pos2(corner.x + r + r * ang.cos(), corner.y + r + r * ang.sin()));
            }
            pts.push(b);
            p.line(pts, stroke);
        }
    }
}

/// One row of the "more" menu. Returns the row response.
fn menu_row(ui: &mut Ui, glyph: &str, label: &str, trailing: impl FnOnce(&mut Ui)) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(PANEL_WIDTH, 32.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered(), 0.1);
    if hover > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(7), with_alpha(theme::HOVER, hover));
    }
    let p = ui.painter();
    p.text(
        rect.left_center() + vec2(9.0, 0.0),
        Align2::LEFT_CENTER,
        glyph,
        FontId::proportional(16.0),
        theme::TEXT_DIM,
    );
    p.text(rect.left_center() + vec2(34.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(13.0), theme::TEXT);
    let mut child = ui.new_child(
        egui::UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 0.0))).layout(Layout::right_to_left(Align::Center)),
    );
    trailing(&mut child);
    resp
}

fn key_hint(ui: &mut Ui, app: &App, action: Action) {
    if let Some(hk) = app.settings.hotkeys.get(&action).copied().flatten() {
        ui.label(RichText::new(hk.to_string()).size(11.0).color(theme::TEXT_FAINT));
    }
}

fn more_panel(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let accent = theme::accent_for(app.settings.style.stroke);
    ui.spacing_mut().item_spacing = vec2(0.0, 2.0);

    let mut fading = app.settings.fading_ink;
    let row = menu_row(ui, icon::HOURGLASS, "Fading ink", |ui| {
        theme::toggle(ui, &mut fading, accent);
    });
    if row.clicked() || fading != app.settings.fading_ink {
        app.perform(Action::FadingInk, &ctx);
    }
    if app.settings.fading_ink {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
            for time in [FadeTime::Short, FadeTime::Medium, FadeTime::Long] {
                let label = format!("{} · {:.0}s", time.label(), time.seconds());
                if theme::text_chip(ui, &label, chip_size(3).x, app.settings.fade_time == time, accent).clicked() {
                    app.settings.fade_time = time;
                    app.touch_settings();
                }
            }
        });
        ui.add_space(4.0);
    }

    let mut halo = app.settings.cursor_highlight;
    let row = menu_row(ui, icon::CURSOR_CLICK, "Cursor highlight", |ui| {
        theme::toggle(ui, &mut halo, accent);
    });
    if row.clicked() || halo != app.settings.cursor_highlight {
        app.perform(Action::CursorHighlight, &ctx);
    }

    separator(ui);
    if menu_row(ui, icon::GHOST, "Ghost mode", |ui| key_hint(ui, app, Action::GhostMode)).clicked() {
        app.perform(Action::GhostMode, &ctx);
    }
    if app.display_count > 1
        && menu_row(ui, icon::MONITOR, "Next display", |ui| key_hint(ui, app, Action::NextDisplay)).clicked()
    {
        app.perform(Action::NextDisplay, &ctx);
    }
    separator(ui);
    if menu_row(ui, icon::GEAR_SIX, "Settings", |_| {}).clicked() {
        app.perform(Action::Settings, &ctx);
    }
    if menu_row(ui, icon::POWER, "Quit", |ui| key_hint(ui, app, Action::Quit)).clicked() {
        app.perform(Action::Quit, &ctx);
    }
}

fn separator(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, theme::BORDER));
}

fn settings_window(app: &mut App, ctx: &egui::Context, screen: Rect) {
    const WIDTH: f32 = 440.0;
    let accent = theme::accent_for(app.settings.style.stroke);
    let mut close = false;

    // Record a new hotkey before any widget sees the key press.
    if let Some(action) = app.recording {
        app.keys_consumed = true;
        // The Windows key reaches us only as key state. A chord can be over
        // before the frame that handles it, so look at it often while
        // recording and count the previous look as well.
        let win_now = crate::platform::win_key_down();
        let win = win_now || app.recording_win;
        app.recording_win = win_now;
        ctx.request_repaint_after(std::time::Duration::from_millis(30));
        let press = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Key { key, pressed: true, repeat: false, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        if let Some((key, mods)) = press {
            let recorded = hotkeys::record(key, mods, win);
            match recorded {
                Recorded::Keep | Recorded::Ignore => {}
                Recorded::Clear => {
                    app.settings.hotkeys.insert(action, None);
                }
                Recorded::Bind(hk) => {
                    // A combination can only belong to one action.
                    for other in Action::ALL {
                        if other != action && app.settings.hotkeys.get(&other) == Some(&Some(hk)) {
                            app.settings.hotkeys.insert(other, None);
                        }
                    }
                    app.settings.hotkeys.insert(action, Some(hk));
                }
            }
            if recorded != Recorded::Ignore {
                app.recording = None;
                app.hotkeys.apply(&app.settings.hotkeys);
                app.touch_settings();
            }
        }
    }

    let area = egui::Area::new(Id::new("exopen-settings"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            theme::panel_frame(16, 18).show(ui, |ui| {
                ui.set_width(WIDTH);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Settings").font(FontId::new(18.0, theme::semibold())));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::icon_button(ui, icon::X, 28.0, theme::TEXT_DIM, true).clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(4.0);
                // Popovers start out small; ask for the full height up front.
                let height = (screen.height() * 0.72).min(620.0);
                egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
                    // Leave room for the scroll bar beside the switches.
                    ui.set_width(WIDTH - 20.0);
                    settings_body(app, ui, accent);
                });
            });
        });
    app.ui_rects.push(area.response.rect);
    if close {
        app.close_panel();
    }
}

fn setting_row(ui: &mut Ui, label: &str, detail: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(label);
            if !detail.is_empty() {
                ui.label(RichText::new(detail).size(11.0).color(theme::TEXT_DIM));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
    ui.add_space(2.0);
}

fn settings_body(app: &mut App, ui: &mut Ui, accent: Color32) {
    let mut changed = false;

    theme::section(ui, "Screenshots");
    setting_row(ui, "Copy to clipboard", "", |ui| {
        changed |= theme::toggle(ui, &mut app.settings.screenshot_to_clipboard, accent).changed();
    });
    setting_row(ui, "Save to folder", "", |ui| {
        changed |= theme::toggle(ui, &mut app.settings.screenshot_to_file, accent).changed();
    });
    let default_dir = crate::settings::Settings { screenshot_dir: None, ..Default::default() }.screenshot_folder();
    let mut dir = app.settings.screenshot_dir.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
    let edit = egui::TextEdit::singleline(&mut dir)
        .hint_text(default_dir.display().to_string())
        .desired_width(f32::INFINITY)
        .margin(egui::Margin::symmetric(8, 6));
    if ui.add_enabled(app.settings.screenshot_to_file, edit).changed() {
        // Kept exactly as typed (a folder name may contain spaces); it is tidied up when used.
        app.settings.screenshot_dir = (!dir.is_empty()).then(|| dir.into());
        changed = true;
    }

    ui.add_space(8.0);
    theme::section(ui, "Pen");
    setting_row(ui, "Pen pressure", "Vary the stroke width with stylus pressure", |ui| {
        changed |= theme::toggle(ui, &mut app.settings.pen_pressure, accent).changed();
    });

    ui.add_space(8.0);
    theme::section(ui, "Cursor highlight");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
        for color in [0xffd43b, 0xff4d4d, 0x69db7c, 0x4dabf7, 0xae3ec9, 0xffffff].map(Color::hex) {
            if theme::swatch(ui, Some(color), 26.0, app.settings.highlight_color == color).clicked() {
                app.settings.highlight_color = color;
                changed = true;
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new("Size").color(theme::TEXT_DIM));
        changed |= theme::slider(ui, &mut app.settings.highlight_size, 12.0..=80.0, accent).changed();
    });

    ui.add_space(8.0);
    theme::section(ui, "Hotkeys");
    ui.label(
        RichText::new(
            "Work everywhere. While you are drawing, the letter alone is enough. Click a hotkey to change it.",
        )
        .size(11.0)
        .color(theme::TEXT_DIM),
    );
    ui.add_space(2.0);
    for action in Action::ALL {
        let binding = app.settings.hotkeys.get(&action).copied().flatten();
        let recording = app.recording == Some(action);
        let failed = app.hotkeys.failed.contains(&action);
        ui.horizontal(|ui| {
            ui.label(action.label());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let clear = theme::icon_button(ui, icon::X, 24.0, theme::TEXT_FAINT, binding.is_some());
                if clear.on_hover_text("Remove hotkey").clicked() {
                    app.settings.hotkeys.insert(action, None);
                    app.recording = None;
                    app.hotkeys.apply(&app.settings.hotkeys);
                    changed = true;
                }
                let text = if recording {
                    "Press keys…".to_owned()
                } else {
                    binding.map_or_else(|| "None".to_owned(), |hk| hk.to_string())
                };
                let color = if recording {
                    accent
                } else if failed {
                    theme::DANGER
                } else if binding.is_some() {
                    theme::TEXT
                } else {
                    theme::TEXT_FAINT
                };
                let r = theme::chip(ui, vec2(150.0, 26.0), recording, accent, |p, rect, _| {
                    p.text(rect.center(), Align2::CENTER_CENTER, &text, FontId::proportional(12.0), color);
                });
                let r = if failed { r.on_hover_text("Another app is already using this combination") } else { r };
                if r.clicked() {
                    if recording {
                        app.recording = None;
                        app.hotkeys.apply(&app.settings.hotkeys);
                    } else {
                        // Release the OS registrations so the new combination reaches us.
                        app.hotkeys.unregister_all();
                        app.recording = Some(action);
                    }
                }
            });
        });
    }

    ui.add_space(14.0);
    ui.horizontal(|ui| {
        const SIDE: f32 = 28.0;
        let logo = app.logo.get_or_insert_with(|| {
            // The drawing made for the size it is shown at on this display.
            let logo = crate::brand::logo((SIDE * ui.ctx().pixels_per_point()).ceil() as u32);
            let size = [logo.size as usize; 2];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &logo.rgba);
            ui.ctx().load_texture("exopen-logo", image, egui::TextureOptions::LINEAR)
        });
        ui.image((logo.id(), vec2(SIDE, SIDE)));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(RichText::new("ExoPen").font(FontId::new(13.0, theme::semibold())));
            ui.label(
                RichText::new(format!("Version {}  ·  open source, MIT licensed", env!("CARGO_PKG_VERSION")))
                    .size(11.0)
                    .color(theme::TEXT_FAINT),
            );
        });
    });
    if changed {
        app.touch_settings();
    }
}

pub fn toasts(app: &mut App, ctx: &egui::Context, screen: Rect) {
    const LIFE: f32 = 3.2;
    app.toasts.retain(|t| t.born.elapsed().as_secs_f32() < LIFE);
    if app.toasts.is_empty() {
        return;
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(33));
    let painter = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::new("exopen-toasts")));
    let mut y = screen.bottom() - 72.0;
    for toast in app.toasts.iter().rev().take(3) {
        let age = toast.born.elapsed().as_secs_f32();
        // Ease in over the first moments, fade out over the last.
        let alpha = (age / 0.18).min(1.0).min((LIFE - age) / 0.4).clamp(0.0, 1.0);
        let galley =
            painter.layout_no_wrap(toast.text.clone(), FontId::proportional(13.0), with_alpha(theme::TEXT, alpha));
        let size = galley.size() + vec2(28.0, 18.0);
        let rect = Rect::from_center_size(pos2(screen.center().x, y + (1.0 - alpha) * 8.0), size);
        painter.rect_filled(rect, CornerRadius::same(10), with_alpha(theme::PANEL, alpha * 0.97));
        painter.rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(1.0, with_alpha(theme::BORDER, alpha)),
            StrokeKind::Inside,
        );
        painter.galley(rect.min + vec2(14.0, 9.0), galley, theme::TEXT);
        y -= size.y + 8.0;
    }
}
