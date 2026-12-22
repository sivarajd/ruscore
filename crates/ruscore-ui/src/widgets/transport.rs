use crate::icons::{icon_button, icon_text_button, Icon};
use crate::{Backend, Theme};

/// Bottom MuseScore-style transport & status bar with vector icons.
pub struct Transport {}

impl Default for Transport {
    fn default() -> Self {
        Self::new()
    }
}

impl Transport {
    pub fn new() -> Self {
        Self {}
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        backend: &mut Backend,
        note_input_active: bool,
        insert_mode: bool,
        active_voice: usize,
        play_from: Option<&ruscore_core::NoteAddr>,
    ) -> bool {
        let mut changed = false;
        let playing = backend.is_playing();

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            if icon_button(ui, Icon::Rewind, 28.0, false, true, "Rewind to start (Home)")
                .clicked()
            {
                backend.stop_audio();
                changed = true;
            }

            let (icon, label, tip) = if playing {
                (Icon::Stop, "Stop", "Stop playback (Space)")
            } else {
                (Icon::Play, "Play", "Play score (Space)")
            };
            if icon_text_button(ui, icon, label, playing, true, tip).clicked() {
                if playing {
                    backend.stop_audio();
                } else {
                    let _ = backend.play_score_from(play_from);
                }
                changed = true;
            }

            ui.separator();

            let metro = backend.metronome_enabled();
            let metro_btn = egui::Button::new(
                egui::RichText::new("Metronome")
                    .small()
                    .color(if metro {
                        Theme::accent_soft_fg(ui.visuals())
                    } else {
                        ui.visuals().text_color()
                    }),
            )
            .fill(if metro {
                Theme::accent_soft(ui.visuals())
            } else {
                ui.visuals().widgets.inactive.bg_fill
            })
            .stroke(egui::Stroke::new(
                1.0,
                if metro {
                    Theme::ACCENT
                } else {
                    Theme::border(ui.visuals())
                },
            ))
            .min_size(egui::vec2(72.0, 26.0));
            if ui
                .add(metro_btn)
                .on_hover_text("Toggle metronome click track during playback")
                .clicked()
            {
                backend.set_metronome_enabled(!metro);
            }

            ui.separator();

            let pos_secs = backend.get_position_secs();
            let total_secs = backend.total_duration_secs();
            if total_secs > 0.0 {
                let mut seek_pos = pos_secs.clamp(0.0, total_secs);
                let slider = egui::Slider::new(&mut seek_pos, 0.0..=total_secs)
                    .show_value(false)
                    .trailing_fill(true);
                if ui
                    .add_sized(egui::vec2(120.0, 18.0), slider)
                    .on_hover_text("Seek playback position")
                    .changed()
                {
                    backend.seek_to(seek_pos);
                    changed = true;
                }
                ui.label(format!("{} / {}", format_pos(pos_secs), format_pos(total_secs)));
            } else {
                ui.label(format_pos(pos_secs));
            }

            ui.separator();

            ui.label("Speed:");
            let mut mult = backend.tempo_multiplier();
            if ui
                .add(
                    egui::Slider::new(&mut mult, 0.5..=2.0)
                        .fixed_decimals(2)
                        .suffix("x"),
                )
                .changed()
            {
                backend.set_tempo_multiplier(mult);
            }

            ui.separator();

            // Reserve space on the right so mode badge never clips.
            let mode_badge = if note_input_active {
                ("NOTE INPUT (N)", Theme::ACCENT)
            } else {
                ("NORMAL", Theme::muted_text(ui.visuals()))
            };

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(mode_badge.0)
                        .small()
                        .strong()
                        .color(mode_badge.1),
                );
                ui.separator();
                let (ins_text, ins_color) = if insert_mode {
                    ("INSERT (I)", Theme::insert_text(ui.visuals()))
                } else {
                    ("OVERWRITE", Theme::muted_text(ui.visuals()))
                };
                ui.label(egui::RichText::new(ins_text).small().strong().color(ins_color));
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("V{}", active_voice + 1))
                        .small()
                        .strong()
                        .color(Theme::muted_text(ui.visuals())),
                );
                if let Some(addr) = play_from {
                    ui.separator();
                    ui.label(
                        egui::RichText::new(format!("Bar {}", addr.measure + 1))
                            .small()
                            .strong()
                            .color(if ui.visuals().dark_mode {
                                Theme::ACCENT_HOVER
                            } else {
                                Theme::ACCENT
                            }),
                    );
                }
                ui.separator();
                if let Some((msg, is_error)) = backend.status_message() {
                    let color = if is_error {
                        Theme::ERROR_TEXT
                    } else {
                        Theme::muted_text(ui.visuals())
                    };
                    ui.add(egui::Label::new(egui::RichText::new(msg).small().color(color)).truncate());
                }
            });
        });

        if playing {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }

        changed
    }
}

/// Format seconds as M:SS.cc.
fn format_pos(secs: f64) -> String {
    let clamped = secs.max(0.0);
    let total = clamped as u64;
    let minutes = total / 60;
    let seconds = total % 60;
    let centis = ((clamped.fract() * 100.0) as u64) % 100;
    format!("{minutes}:{seconds:02}.{centis:02}")
}
