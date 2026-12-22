//! The buttons, choices, fields and dialog frame every screen shares.

use egui::{Color32, CornerRadius, Stroke};

use crate::theme::{CONTROL_H, TEXT_SECTION};
use crate::Theme;

/// Dialog widths: a question, a form, a list.
pub const DIALOG_QUESTION: f32 = 400.0;
pub const DIALOG_FORM: f32 = 560.0;
pub const DIALOG_WIDE: f32 = 720.0;

/// The one main action of a view.
pub fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text).color(Color32::WHITE))
        .fill(Theme::ACCENT)
        .min_size(egui::vec2(72.0, CONTROL_H))
}

/// Give `button` the shared "selected or on" look.
pub fn selected<'a>(button: egui::Button<'a>, on: bool) -> egui::Button<'a> {
    let button = button.selected(on);
    if on {
        button.stroke(Stroke::new(1.0, Theme::ACCENT))
    } else {
        button
    }
}

/// A button that shows whether its choice is on.
pub fn toggle(ui: &mut egui::Ui, on: bool, text: &str) -> egui::Response {
    ui.add(selected(egui::Button::new(text.to_string()), on))
}

/// One-of-several choices drawn as joined segments. Returns whether the choice changed.
pub fn segmented<T: PartialEq + Clone, S: AsRef<str>>(
    ui: &mut egui::Ui,
    value: &mut T,
    choices: &[(T, S)],
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = -1.0;
        for (i, (choice, label)) in choices.iter().enumerate() {
            let on = value == choice;
            let (left, right) = (u8::from(i == 0) * 4, u8::from(i + 1 == choices.len()) * 4);
            let button = selected(egui::Button::new(label.as_ref().to_string()), on)
                .corner_radius(CornerRadius { nw: left, sw: left, ne: right, se: right });
            if ui.add(button).clicked() && !on {
                *value = choice.clone();
                changed = true;
            }
        }
    });
    changed
}

/// A one-line text field as tall as the other controls.
pub fn field(edit: egui::TextEdit<'_>) -> egui::TextEdit<'_> {
    edit.margin(egui::Margin::symmetric(8, 5))
        .align(egui::Align2::LEFT_CENTER)
        .min_size(egui::vec2(0.0, CONTROL_H))
}

pub fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(TEXT_SECTION).strong());
}

/// The frame of every dialog: a title at the top left, the body, then whatever `add` ends
/// with, normally [`footer`].
pub fn dialog<R>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    width: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::ModalResponse<R> {
    let screen = ctx.content_rect().size();
    let id = egui::Id::unique(id);
    let frame = egui::Frame::popup(&ctx.global_style())
        .inner_margin(egui::Margin::same(20))
        .corner_radius(CornerRadius::same(8));
    egui::Modal::new(id)
        // Without this a tall body is cut to egui's default height instead of the window's.
        .area(egui::Modal::default_area(id).default_size(screen))
        .frame(frame)
        .show(ctx, |ui| {
            // A scroll bar that shows without being hovered, so a cut-off body is obvious.
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            ui.set_width((screen.x - 72.0).clamp(240.0, width - 40.0));
            ui.heading(title);
            ui.add_space(12.0);
            add(ui)
        })
}

/// A divider and the action row. `add` lays out from the right: primary first, then the
/// others. A choice that destroys work goes in [`footer_left`].
pub fn footer(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
    });
}

/// Controls at the left end of a [`footer`]; call it after the ones on the right.
pub fn footer_left(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), add);
}

/// Whether a key press is meant for the score rather than the focused control. Typing keeps
/// every key; a focused button, box or slider keeps only the keys that work it.
pub fn key_for_app(ctx: &egui::Context, key: egui::Key, modifiers: egui::Modifiers) -> bool {
    use egui::Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Enter, Space};
    if ctx.text_edit_focused() {
        return false;
    }
    ctx.memory(|m| m.focused()).is_none()
        || modifiers.command
        || modifiers.ctrl
        || !matches!(key, Space | Enter | ArrowUp | ArrowDown | ArrowLeft | ArrowRight)
}
