//! The mixer panel (F10): one strip per instrument, then the metronome and the master level.

use super::controls::{fader, selected, Fader, FaderChange};
use crate::theme::{CONTROL_H, TEXT_HINT};
use crate::{Backend, Theme};
use ruscore_core::mixer::{decibels, part_mix, StripMix, DEFAULT_PAN, DEFAULT_VOLUME};
use ruscore_core::percussion::DRUM_CHANNEL;
use ruscore_core::program_name;

const STRIP_W: f32 = 124.0;
const FADER_H: f32 = 96.0;
const PAN_H: f32 = 20.0;
const ROW_GAP: f32 = 6.0;

/// The sixteen groups of eight that General MIDI sorts its sounds into.
const FAMILIES: [&str; 16] = [
    "Piano",
    "Chromatic percussion",
    "Organ",
    "Guitar",
    "Bass",
    "Strings",
    "Ensemble",
    "Brass",
    "Reed",
    "Pipe",
    "Synth lead",
    "Synth pad",
    "Synth effects",
    "World",
    "Percussive",
    "Sound effects",
];

pub fn volume_text(volume: u8) -> String {
    match decibels(volume) {
        db if db.is_finite() => format!("{db:.1} dB").replace('-', "\u{2212}"),
        _ => "Silent".to_string(),
    }
}

pub fn pan_text(pan: u8) -> String {
    let side = i32::from(pan) - i32::from(DEFAULT_PAN);
    match side {
        0 => "Center".to_string(),
        1.. => format!("{}% right", side * 100 / 63),
        _ => format!("{}% left", -side * 100 / 64),
    }
}

fn volume_fader(ui: &mut egui::Ui, value: u8, name: &str, height: f32) -> FaderChange {
    let look = Fader {
        vertical: true,
        length: height,
        default: DEFAULT_VOLUME,
        fill_from: 0,
        name: &format!("{name} volume"),
        text: volume_text,
    };
    fader(ui, value, &look)
}

fn hint(ui: &mut egui::Ui, text: String) {
    let color = Theme::muted_text(ui.visuals());
    ui.label(egui::RichText::new(text).size(TEXT_HINT).color(color));
}

fn strip(ui: &mut egui::Ui, name: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(STRIP_W, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(STRIP_W);
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            let text = egui::RichText::new(crate::fonts::ui_text(name)).strong();
            ui.add(egui::Label::new(text).truncate());
            add(ui);
        },
    );
}

/// The General MIDI sound of an instrument, chosen by family.
fn sound_menu(ui: &mut egui::Ui, backend: &mut Backend, part: usize, program: u8) {
    let name = program_name(program);
    let size = egui::vec2(STRIP_W, CONTROL_H);
    let button = egui::Button::new(name).truncate().right_text("    ").min_size(size);
    let (response, _) = egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
        for (family, title) in FAMILIES.iter().enumerate() {
            let first = family as u8 * 8;
            let own = (first..first + 8).contains(&program);
            let title = egui::RichText::new(*title);
            let title = if own { title.strong() } else { title };
            ui.menu_button(title, |ui| {
                for choice in first..first + 8 {
                    let button = selected(egui::Button::new(program_name(choice)), choice == program);
                    if ui.add(button).clicked() {
                        backend.set_part_sound(part, choice);
                        ui.close();
                    }
                }
            });
        }
    });
    // The drop-down arrow, in the room left for it.
    let at = response.rect.right_center() - egui::vec2(14.0, 0.0);
    let corners = [(-4.0, -2.5), (4.0, -2.5), (0.0, 3.0)].map(|(x, y)| at + egui::vec2(x, y));
    let color = ui.visuals().text_color();
    let arrow = egui::Shape::convex_polygon(corners.to_vec(), color, egui::Stroke::NONE);
    ui.painter().add(arrow);
    response.on_hover_text(format!("Sound: {name}\nA new sound is heard the next time you play"));
}

fn instrument_strip(ui: &mut egui::Ui, backend: &mut Backend, index: usize) {
    let part = &backend.score().parts[index];
    let (name, id) = (part.name.clone(), part.id.clone());
    let (kit, program) = (part.midi_channel == DRUM_CHANNEL, part.midi_program);
    let stored = part_mix(part);
    let mix = backend.shown_mix(index);
    strip(ui, &name, |ui| {
        if kit {
            let button = egui::Button::new("Drum kit").min_size(egui::vec2(STRIP_W, CONTROL_H));
            ui.add_enabled(false, button)
                .on_disabled_hover_text("Drum kits have one sound");
        } else {
            sound_menu(ui, backend, index, program);
        }
        let look = Fader {
            vertical: false,
            length: STRIP_W,
            default: DEFAULT_PAN,
            fill_from: DEFAULT_PAN,
            name: &format!("{name} pan"),
            text: pan_text,
        };
        let pan = fader(ui, mix.pan, &look);
        ui.horizontal(|ui| {
            let volume = volume_fader(ui, mix.volume, &name, FADER_H);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let square = egui::vec2(CONTROL_H, CONTROL_H);
                    let muted = backend.is_muted(&id);
                    let button = selected(egui::Button::new("M"), muted).min_size(square);
                    if ui.add(button).on_hover_text("Mute").clicked() {
                        backend.toggle_mute(&id);
                    }
                    let solo = backend.is_solo(&id);
                    let button = selected(egui::Button::new("S"), solo).min_size(square);
                    let tip = "Solo: hear only the instruments with this on";
                    if ui.add(button).on_hover_text(tip).clicked() {
                        backend.toggle_solo(&id);
                    }
                });
                hint(ui, volume_text(mix.volume));
                hint(ui, pan_text(mix.pan));
            });
            match (volume, pan) {
                (FaderChange::Moving(volume), _) => {
                    backend.preview_mix(index, StripMix { volume, ..stored });
                }
                (_, FaderChange::Moving(pan)) => {
                    backend.preview_mix(index, StripMix { pan, ..stored });
                }
                (FaderChange::Set(volume), _) => {
                    backend.set_part_mix(index, StripMix { volume, ..stored });
                }
                (_, FaderChange::Set(pan)) => {
                    backend.set_part_mix(index, StripMix { pan, ..stored });
                }
                _ => {}
            }
        });
    });
}

/// A strip with nothing but a volume. Its fader takes the room of the sound and pan rows.
fn level_strip(ui: &mut egui::Ui, name: &str, about: &str, value: u8) -> FaderChange {
    let mut change = FaderChange::None;
    strip(ui, name, |ui| {
        ui.horizontal(|ui| {
            let height = FADER_H + CONTROL_H + PAN_H + 2.0 * ROW_GAP;
            change = volume_fader(ui, value, name, height);
            ui.vertical(|ui| {
                hint(ui, volume_text(value));
                hint(ui, about.to_string());
            });
        });
    });
    change
}

pub fn mixer_panel(ui: &mut egui::Ui, backend: &mut Backend) {
    ui.add_space(6.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        // A bar that shows without being hovered, so it is plain that there are more strips.
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        let fixed = 2.0 * (STRIP_W + 12.0) + 28.0;
        egui::ScrollArea::horizontal()
            .id_salt("mixer_strips")
            .max_width((ui.available_width() - fixed).max(STRIP_W))
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    for index in 0..backend.score().parts.len() {
                        ui.push_id(index, |ui| instrument_strip(ui, backend, index));
                    }
                });
                ui.add_space(4.0);
            });
        ui.separator();
        let settings = backend.settings();
        let (metronome, master) = (settings.metronome_volume, settings.master_volume);
        let change = level_strip(ui, "Metronome", "For every score", metronome);
        if let Some((value, done)) = change.value() {
            backend.set_metronome_volume(value, done);
        }
        let change = level_strip(ui, "Master", "For every score", master);
        if let Some((value, done)) = change.value() {
            backend.set_master_volume(value, done);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_read_like_a_mixer() {
        assert_eq!(volume_text(100), "0.0 dB");
        assert_eq!(volume_text(50), "\u{2212}12.0 dB");
        assert_eq!(volume_text(0), "Silent");
        assert_eq!(pan_text(64), "Center");
        assert_eq!((pan_text(0), pan_text(127)), ("100% left".into(), "100% right".into()));
    }
}
