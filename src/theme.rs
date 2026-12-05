//! Look and feel: colours, fonts and the small custom widgets the UI is built from.

use crate::model::{Color, FontFamily as TextFamily};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect, Response, Sense,
    Shadow, Stroke, StrokeKind, Ui, Vec2, vec2,
};
use std::sync::Arc;

pub const PANEL: Color32 = Color32::from_rgb(16, 17, 21);
pub const PANEL_RAISED: Color32 = Color32::from_rgb(28, 30, 37);
pub const HOVER: Color32 = Color32::from_rgb(36, 38, 47);
pub const BORDER: Color32 = Color32::from_rgb(44, 47, 58);
pub const TEXT: Color32 = Color32::from_rgb(233, 235, 240);
pub const TEXT_DIM: Color32 = Color32::from_rgb(134, 140, 153);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(88, 93, 105);
/// Used for selection outlines and other UI chrome drawn over the desktop.
pub const SELECTION: Color32 = Color32::from_rgb(118, 135, 255);
pub const DANGER: Color32 = Color32::from_rgb(255, 107, 107);

pub const WHITEBOARD: Color32 = Color32::from_rgb(255, 255, 255);
pub const BLACKBOARD: Color32 = Color32::from_rgb(18, 18, 20);

/// The 24 quick colours.
pub const PALETTE: [Color; 24] = [
    Color::hex(0xffffff),
    Color::hex(0xced4da),
    Color::hex(0x868e96),
    Color::hex(0x1e1e1e),
    Color::hex(0xff4d4d),
    Color::hex(0xff7a45),
    Color::hex(0xffa62b),
    Color::hex(0xffd43b),
    Color::hex(0xf7f052),
    Color::hex(0xc0eb75),
    Color::hex(0x69db7c),
    Color::hex(0x2fb344),
    Color::hex(0x20c997),
    Color::hex(0x3bc9db),
    Color::hex(0x4dabf7),
    Color::hex(0x228be6),
    Color::hex(0x4263eb),
    Color::hex(0x7950f2),
    Color::hex(0xae3ec9),
    Color::hex(0xe64980),
    Color::hex(0xff8fab),
    Color::hex(0xffc9c9),
    Color::hex(0xa0694a),
    Color::hex(0x5c3d2e),
];

pub fn c32(c: Color) -> Color32 {
    Color32::from_rgba_unmultiplied(c.0, c.1, c.2, c.3)
}

pub fn from_c32(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color(r, g, b, a)
}

pub fn with_alpha(c: Color32, alpha: f32) -> Color32 {
    c.gamma_multiply(alpha.clamp(0.0, 1.0))
}

/// A colour that stays readable as an accent on the dark panels.
pub fn accent_for(ink: Color) -> Color32 {
    if ink.luma() < 0.28 {
        // Near-black ink would vanish against the panel; fall back to a neutral.
        Color32::from_rgb(200, 205, 216)
    } else {
        c32(Color(ink.0, ink.1, ink.2, 255))
    }
}

const HAND_FONT: &[u8] = include_bytes!("../assets/fonts/PatrickHand-Regular.ttf");

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

fn hand() -> FontFamily {
    FontFamily::Name("hand".into())
}

/// The font used to draw a text object.
pub fn text_font(family: TextFamily, size: f32) -> FontId {
    match family {
        TextFamily::Hand => FontId::new(size, hand()),
        TextFamily::Normal => FontId::new(size, FontFamily::Proportional),
        TextFamily::Code => FontId::new(size, FontFamily::Monospace),
    }
}

/// Install fonts and the dark visual style.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    fonts.font_data.insert("hand".into(), Arc::new(FontData::from_static(HAND_FONT)));

    // Prefer the system UI font; egui's bundled font remains the fallback.
    let system = |file: &str| {
        let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from)?;
        std::fs::read(dir.join("Fonts").join(file)).ok()
    };
    let proportional = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut ui_stack = proportional.clone();
    if let Some(bytes) = system("segoeui.ttf") {
        fonts.font_data.insert("ui".into(), Arc::new(FontData::from_owned(bytes)));
        ui_stack.insert(0, "ui".into());
    }
    let mut semibold_stack = ui_stack.clone();
    if let Some(bytes) = system("seguisb.ttf") {
        fonts.font_data.insert("ui-semibold".into(), Arc::new(FontData::from_owned(bytes)));
        semibold_stack.insert(0, "ui-semibold".into());
    }
    let mut hand_stack = ui_stack.clone();
    hand_stack.insert(0, "hand".into());

    fonts.families.insert(FontFamily::Proportional, ui_stack);
    fonts.families.insert(semibold(), semibold_stack);
    fonts.families.insert(hand(), hand_stack);
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = Color32::TRANSPARENT;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(8);
        v.popup_shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) };
        v.window_shadow = v.popup_shadow;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = with_alpha(SELECTION, 0.45);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.extreme_bg_color = Color32::from_rgb(10, 11, 14);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(7);
            w.bg_stroke = Stroke::NONE;
        }
        v.widgets.inactive.bg_fill = PANEL_RAISED;
        v.widgets.inactive.weak_bg_fill = PANEL_RAISED;
        v.widgets.hovered.bg_fill = HOVER;
        v.widgets.hovered.weak_bg_fill = HOVER;
        v.widgets.active.bg_fill = HOVER;
        v.widgets.active.weak_bg_fill = HOVER;
        style.spacing.item_spacing = vec2(6.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 5.0);
        style.interaction.tooltip_delay = 0.35;
        style.interaction.selectable_labels = false;
        style.text_styles.insert(egui::TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
        style.text_styles.insert(egui::TextStyle::Button, FontId::new(13.0, FontFamily::Proportional));
        style.text_styles.insert(egui::TextStyle::Small, FontId::new(11.0, FontFamily::Proportional));
    });
}

/// The frame used by the toolbar and every floating panel.
pub fn panel_frame(radius: u8, margin: i8) -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(radius))
        .inner_margin(egui::Margin::same(margin))
        .shadow(Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(120) })
}

/// A square icon button for the toolbar. The highlight for the active tool is
/// drawn by the toolbar itself so it can glide between buttons.
pub fn icon_button(ui: &mut Ui, icon: &str, size: f32, color: Color32, enabled: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), sense);
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered() && enabled, 0.1);
        if t > 0.0 {
            let fill = with_alpha(HOVER, t);
            ui.painter().rect_filled(rect.shrink(1.0), CornerRadius::same((size * 0.28) as u8), fill);
        }
        let press = if resp.is_pointer_button_down_on() { 0.92 } else { 1.0 };
        let color = if enabled { color } else { TEXT_FAINT };
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            icon,
            FontId::new(size * 0.52 * press, FontFamily::Proportional),
            color,
        );
    }
    resp
}

/// A small uppercase heading inside a panel.
pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(text.to_uppercase())
            .font(FontId::new(10.0, semibold()))
            .color(TEXT_FAINT)
            .extra_letter_spacing(0.8),
    );
}

/// An option chip with custom-drawn content. `draw` receives the content rect
/// and the colour to draw with.
pub fn chip(
    ui: &mut Ui,
    size: Vec2,
    selected: bool,
    accent: Color32,
    draw: impl FnOnce(&egui::Painter, Rect, Color32),
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered(), 0.1);
        let radius = CornerRadius::same(7);
        let fill = if selected { with_alpha(accent, 0.16) } else { PANEL_RAISED.lerp_to_gamma(HOVER, hover) };
        ui.painter().rect_filled(rect, radius, fill);
        if selected {
            ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, with_alpha(accent, 0.75)), StrokeKind::Inside);
        }
        let color = if selected { accent } else { TEXT_DIM.lerp_to_gamma(TEXT, hover) };
        draw(ui.painter(), rect, color);
    }
    resp
}

/// A chip with a text label.
pub fn text_chip(ui: &mut Ui, label: &str, width: f32, selected: bool, accent: Color32) -> Response {
    let text = label.to_owned();
    chip(ui, vec2(width, 28.0), selected, accent, move |p, rect, color| {
        p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::new(12.0, FontFamily::Proportional), color);
    })
}

/// A round colour swatch. `None` draws the "no colour" swatch.
pub fn swatch(ui: &mut Ui, color: Option<Color>, size: f32, selected: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if ui.is_rect_visible(rect) {
        let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered(), 0.1);
        let c = rect.center();
        let r = size * 0.5 - 3.0 + hover * 1.0;
        let p = ui.painter();
        match color {
            Some(col) => {
                p.circle_filled(c, r, c32(col));
                // Dark swatches need a rim to stand out from the panel.
                if col.luma() < 0.25 {
                    p.circle_stroke(c, r, Stroke::new(1.0, BORDER));
                }
            }
            None => {
                p.circle_stroke(c, r, Stroke::new(1.0, TEXT_FAINT));
                let d = r * std::f32::consts::FRAC_1_SQRT_2;
                p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], Stroke::new(1.2, DANGER));
            }
        }
        if selected {
            p.circle_stroke(c, size * 0.5 - 0.5, Stroke::new(1.5, TEXT));
        }
    }
    resp
}

/// A slim slider. Returns the response; check `changed()`.
pub fn slider(ui: &mut Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, accent: Color32) -> Response {
    let width = ui.available_width();
    let (rect, mut resp) = ui.allocate_exact_size(vec2(width, 20.0), Sense::click_and_drag());
    let (min, max) = (*range.start(), *range.end());
    let track = Rect::from_center_size(rect.center(), vec2(rect.width() - 14.0, 4.0));
    if let Some(pos) = resp.interact_pointer_pos()
        && (resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on())
    {
        let t = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0);
        let new = min + (max - min) * t;
        if (new - *value).abs() > f32::EPSILON {
            *value = new;
            resp.mark_changed();
        }
    }
    if ui.is_rect_visible(rect) {
        let t = ((*value - min) / (max - min)).clamp(0.0, 1.0);
        let x = track.left() + track.width() * t;
        let p = ui.painter();
        p.rect_filled(track, CornerRadius::same(2), PANEL_RAISED);
        p.rect_filled(Rect::from_min_max(track.min, Pos2::new(x, track.max.y)), CornerRadius::same(2), accent);
        let grow = ui.ctx().animate_bool_with_time(resp.id.with("grab"), resp.hovered() || resp.dragged(), 0.1);
        p.circle_filled(Pos2::new(x, track.center().y), 6.0 + grow, TEXT);
    }
    resp
}

/// An on/off switch.
pub fn toggle(ui: &mut Ui, on: &mut bool, accent: Color32) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(30.0, 18.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_with_time(resp.id.with("on"), *on, 0.12);
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(9), HOVER.lerp_to_gamma(accent, t));
        let x = egui::lerp(rect.left() + 9.0..=rect.right() - 9.0, t);
        p.circle_filled(Pos2::new(x, rect.center().y), 6.0, TEXT);
    }
    resp
}
