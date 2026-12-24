// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! Colours, text sizes and the few custom widgets the window uses.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Response, RichText, Role, Sense,
    Stroke, TextStyle, Ui, Vec2, WidgetInfo, vec2,
};

pub const DEEP: Color32 = Color32::from_rgb(0x0E, 0x1A, 0x20);
pub const WATER: Color32 = Color32::from_rgb(0x13, 0x23, 0x2B);
pub const CARD: Color32 = Color32::from_rgb(0x1A, 0x2E, 0x38);
pub const RAISED: Color32 = Color32::from_rgb(0x27, 0x40, 0x4C);
pub const LINE: Color32 = Color32::from_rgb(0x2B, 0x45, 0x51);
pub const TEXT: Color32 = Color32::from_rgb(0xE9, 0xF1, 0xF2);
pub const MUTED: Color32 = Color32::from_rgb(0x9B, 0xB3, 0xBC);
/// The orange of the Fishcord icon.
pub const CORAL: Color32 = Color32::from_rgb(0xF2, 0x6B, 0x3A);
pub const INK: Color32 = Color32::from_rgb(0x1E, 0x0C, 0x05);
pub const GOOD: Color32 = Color32::from_rgb(0x5F, 0xD0, 0xA5);
pub const BAD: Color32 = Color32::from_rgb(0xFF, 0x8A, 0x7A);

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, 12.5),
            (TextStyle::Body, 14.5),
            (TextStyle::Button, 14.5),
            (TextStyle::Heading, 22.0),
        ]
        .into_iter()
        .map(|(t, size)| (t, FontId::new(size, FontFamily::Proportional)))
        .chain([(
            TextStyle::Monospace,
            FontId::new(13.0, FontFamily::Monospace),
        )])
        .collect();
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.interaction.selectable_labels = false;

        let v = &mut s.visuals;
        v.panel_fill = WATER;
        v.window_fill = CARD;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.extreme_bg_color = DEEP;
        v.faint_bg_color = CARD;
        v.selection.bg_fill = CORAL.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.hyperlink_color = CORAL;
        let radius = CornerRadius::same(6);
        let w = &mut v.widgets;
        for (state, fill, line, text) in [
            (&mut w.noninteractive, CARD, LINE, TEXT),
            (&mut w.inactive, RAISED, LINE, TEXT),
            (&mut w.hovered, LINE, MUTED, TEXT),
            (&mut w.active, LINE, CORAL, TEXT),
            (&mut w.open, LINE, LINE, TEXT),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, line);
            state.fg_stroke = Stroke::new(1.5, text);
            state.corner_radius = radius;
            state.expansion = 0.0;
        }
    });
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).color(MUTED)
}

pub fn small(text: impl Into<String>) -> RichText {
    muted(text).small()
}

/// The one filled button per view.
pub fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).color(INK).strong())
        .fill(CORAL)
        .stroke(Stroke::NONE)
}

pub fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(16, 13))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

pub fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.5, color);
}

/// A switch. `label` is what screen readers announce.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(Role::Switch, true, *on, label));
    let t = ui.ctx().animate_bool_responsive(response.id, *on);
    let track = if *on { CORAL } else { RAISED };
    let p = ui.painter();
    p.rect_filled(rect, 12.0, track);
    if response.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            14.0,
            Stroke::new(1.5, TEXT),
            egui::StrokeKind::Outside,
        );
    } else if response.hovered() {
        p.rect_stroke(
            rect,
            12.0,
            Stroke::new(1.0, MUTED),
            egui::StrokeKind::Inside,
        );
    }
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, t);
    p.circle_filled(egui::pos2(x, rect.center().y), 8.5, TEXT);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A full-width sidebar entry.
pub fn nav(ui: &mut Ui, selected: bool, label: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, label));
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 6.0, CARD);
    } else if response.hovered() || response.has_focus() {
        p.rect_filled(rect, 6.0, WATER);
    }
    p.text(
        rect.left_center() + vec2(12.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(15.0),
        if selected { TEXT } else { MUTED },
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
