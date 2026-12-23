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

/// Focus `button` when nothing else is, so that Enter presses it. Not while Tab is pressed: on
/// its way from the last control back to the first the focus is nowhere for a moment.
pub fn focus_by_default(ui: &egui::Ui, button: &egui::Response) {
    if ui.memory(|m| m.focused().is_none()) && !ui.input(|i| i.key_pressed(egui::Key::Tab)) {
        button.request_focus();
    }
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

/// How a [`fader`] looks and what it is called.
pub struct Fader<'a> {
    pub vertical: bool,
    pub length: f32,
    /// Where a double-click puts it; marked beside the track.
    pub default: u8,
    /// The end of the coloured part that stays put.
    pub fill_from: u8,
    pub name: &'a str,
    pub text: fn(u8) -> String,
}

/// What the user did to a [`fader`] in this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaderChange {
    None,
    /// Being dragged: use the value, but do not store it yet.
    Moving(u8),
    /// Let go, reset, or moved by key.
    Set(u8),
}

impl FaderChange {
    /// The new value, and whether it is final.
    pub fn value(self) -> Option<(u8, bool)> {
        match self {
            Self::None => None,
            Self::Moving(value) => Some((value, false)),
            Self::Set(value) => Some((value, true)),
        }
    }
}

/// A slider from 0 to 127 that moves with the pointer from wherever it is grabbed, so a click
/// never makes it jump, and returns to its default on a double-click.
pub fn fader(ui: &mut egui::Ui, value: u8, look: &Fader<'_>) -> FaderChange {
    const THUMB: egui::Vec2 = egui::vec2(12.0, 20.0);
    const MAX: f32 = 127.0;
    let size = egui::vec2(look.length, THUMB.y);
    let turn = |v: egui::Vec2| if look.vertical { egui::vec2(v.y, v.x) } else { v };
    let (rect, response) = ui.allocate_exact_size(turn(size), egui::Sense::click_and_drag());
    let travel = look.length - THUMB.x;
    let grabbed = response.id.with("grabbed");

    let mut change = FaderChange::None;
    if response.double_clicked() {
        change = FaderChange::Set(look.default);
    } else if response.dragged() || response.drag_stopped() {
        let from = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(grabbed, || value));
        let moved = response.total_drag_delta().unwrap_or_default();
        let moved = if look.vertical { -moved.y } else { moved.x };
        let to = (f32::from(from) + moved / travel * MAX).round().clamp(0.0, MAX) as u8;
        if response.drag_stopped() {
            ui.data_mut(|d| d.remove::<u8>(grabbed));
            change = FaderChange::Set(value);
        } else {
            change = FaderChange::Moving(to);
        }
    } else if response.has_focus() {
        let arrows = egui::EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, arrows));
        let pressed = |key| ui.input(|i| i.num_presses(key)) as i32;
        let steps = pressed(egui::Key::ArrowUp) + pressed(egui::Key::ArrowRight)
            - pressed(egui::Key::ArrowDown)
            - pressed(egui::Key::ArrowLeft);
        let to = (i32::from(value) + steps).clamp(0, 127) as u8;
        if to != value {
            change = FaderChange::Set(to);
        }
    }
    let shown = change.value().map_or(value, |(value, _)| value);

    if ui.is_rect_visible(rect) {
        let at = |value: u8, across: f32| {
            let along = THUMB.x / 2.0 + f32::from(value) / MAX * travel;
            if look.vertical {
                egui::pos2(rect.center().x + across, rect.max.y - along)
            } else {
                egui::pos2(rect.min.x + along, rect.center().y + across)
            }
        };
        let line = |a, b| egui::Rect::from_two_pos(a, b).expand(1.5);
        let painter = ui.painter();
        let border = Theme::border(ui.visuals());
        for side in [-1.0, 1.0] {
            let tick = [at(look.default, side * 6.0), at(look.default, side * 9.0)];
            painter.line_segment(tick, Stroke::new(1.0, Theme::muted_text(ui.visuals())));
        }
        painter.rect_filled(line(at(0, 0.0), at(127, 0.0)), 1.5, border);
        painter.rect_filled(line(at(look.fill_from, 0.0), at(shown, 0.0)), 1.5, Theme::ACCENT);
        let thumb = egui::Rect::from_center_size(at(shown, 0.0), turn(THUMB));
        let active = response.hovered() || response.dragged();
        let edge = if active { Theme::ACCENT } else { Theme::muted_text(ui.visuals()) };
        let fill = ui.visuals().text_edit_bg_color();
        painter.rect(thumb, 3.0, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        if response.has_focus() {
            let ring = Stroke::new(2.0, Theme::ACCENT);
            painter.rect_stroke(thumb.expand(2.0), 5.0, ring, egui::StrokeKind::Outside);
        }
    }
    let label = format!("{}: {}", look.name, (look.text)(shown));
    response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(shown), &label));
    response.on_hover_text(format!("{label}\nDrag to change, double-click to reset"));
    change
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

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, Event, Key, Modifiers, PointerButton, Pos2};

    /// Run a vertical fader through one list of events per frame and collect what it reports.
    fn play(start: u8, frames: Vec<Vec<Event>>) -> Vec<FaderChange> {
        let ctx = egui::Context::default();
        let mut value = start;
        let mut out = Vec::new();
        for (i, events) in frames.into_iter().enumerate() {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(300.0, 300.0))),
                time: Some(i as f64 * 0.05),
                events,
                ..Default::default()
            };
            let mut change = FaderChange::None;
            let mut output = ctx.run_ui(input, |ui| {
                let look = Fader {
                    vertical: true,
                    length: 139.0, // 127 of travel, one per step
                    default: 100,
                    fill_from: 0,
                    name: "Test",
                    text: |v| v.to_string(),
                };
                change = fader(ui, value, &look);
            });
            output.textures_delta.clear();
            if let Some((new, _)) = change.value() {
                value = new;
            }
            out.push(change);
        }
        out.retain(|c| *c != FaderChange::None);
        out
    }

    fn button(y: f32, pressed: bool) -> Vec<Event> {
        let (pos, modifiers) = (pos2(18.0, y), Modifiers::NONE);
        vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers }]
    }

    fn to(y: f32) -> Vec<Event> {
        vec![Event::PointerMoved(pos2(18.0, y))]
    }

    #[test]
    fn a_fader_follows_the_drag_and_reports_its_end_once() {
        let frames =
            vec![vec![], to(60.0), button(60.0, true), to(80.0), to(100.0), button(100.0, false), vec![]];
        let changes = play(100, frames);
        assert_eq!(changes.last(), Some(&FaderChange::Set(60)), "{changes:?}");
        let sets = changes.iter().filter(|c| matches!(c, FaderChange::Set(_)));
        assert_eq!(sets.count(), 1, "{changes:?}");
    }

    #[test]
    fn a_click_leaves_a_fader_alone_and_a_double_click_resets_it() {
        let click = || [button(120.0, true), button(120.0, false)];
        let mut frames = vec![vec![], to(120.0)];
        frames.extend(click());
        assert_eq!(play(20, frames.clone()), []);
        frames.extend(click());
        assert_eq!(play(20, frames), [FaderChange::Set(100)]);
    }

    #[test]
    fn a_focused_fader_moves_by_key() {
        let key = |key| {
            let press = |pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            vec![press(true), press(false)]
        };
        let frames = vec![vec![], key(Key::Tab), vec![], key(Key::ArrowUp), key(Key::ArrowDown)];
        assert_eq!(play(20, frames), [FaderChange::Set(21), FaderChange::Set(20)]);
    }
}
