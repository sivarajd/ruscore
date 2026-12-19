use crate::{Backend, Theme, Toolbar};

/// Start center page: New Score, Open Score, and MuseScore shortcut quick-reference.
pub struct StartPage {
    last_error: Option<String>,
}

impl StartPage {
    pub fn new() -> Self {
        Self { last_error: None }
    }

    /// Returns `true` when transitioning to the editor (new score or file loaded).
    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &mut Backend) -> bool {
        let mut open_editor = false;

        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            ui.heading(egui::RichText::new("RuScore").size(38.0).strong());
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("MuseScore-compatible sheet music editor in Rust")
                    .color(Theme::MUTED_TEXT),
            );
            ui.add_space(28.0);

            egui::Frame::new()
                .fill(Theme::TOOLBAR_BG)
                .stroke(egui::Stroke::new(1.0, Theme::BORDER))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(24))
                .show(ui, |ui| {
                    ui.set_width(320.0);
                    ui.vertical_centered(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("New Score (Ctrl+N)").size(18.0),
                                )
                                .fill(Theme::ACCENT)
                                .min_size(egui::vec2(220.0, 42.0)),
                            )
                            .clicked()
                        {
                            self.last_error = None;
                            backend.new_score();
                            open_editor = true;
                        }

                        ui.add_space(12.0);

                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Open Score (Ctrl+O)").size(18.0),
                                )
                                .min_size(egui::vec2(220.0, 42.0)),
                            )
                            .clicked()
                        {
                            if Toolbar::open_file_dialog(backend) {
                                self.last_error = None;
                                open_editor = true;
                            } else if let Some((msg, true)) = backend.status_message() {
                                self.last_error = Some(msg.to_string());
                            }
                        }

                        if let Some(err) = &self.last_error {
                            ui.add_space(10.0);
                            ui.colored_label(Theme::ERROR_TEXT, err);
                        }
                    });
                });

            ui.add_space(28.0);

            egui::Frame::new()
                .fill(Theme::PANEL_BG)
                .stroke(egui::Stroke::new(1.0, Theme::BORDER))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(420.0);
                    ui.label(egui::RichText::new("MuseScore-Compatible Shortcuts").strong());
                    ui.add_space(6.0);
                    egui::Grid::new("start_shortcuts_grid")
                        .num_columns(2)
                        .spacing([24.0, 4.0])
                        .show(ui, |ui| {
                            for (key, desc) in [
                                ("N", "Toggle Note Input mode"),
                                ("A–G", "Enter pitch (in Note Input mode)"),
                                ("1–7", "Duration: 64th (1) to Whole (7)"),
                                (". / 0", "Augmentation dot / Rest mode"),
                                ("- / = / +", "Flat / Natural / Sharp"),
                                ("T / Del", "Toggle tie / Delete selected note"),
                                ("Ctrl+Up/Down", "Shift octave up / down"),
                                ("Ctrl+B", "Append measure"),
                                ("Space / Home", "Play-Stop / Rewind"),
                                ("F9 / F8", "Toggle Palettes / Properties"),
                            ] {
                                ui.label(egui::RichText::new(key).monospace().strong());
                                ui.label(egui::RichText::new(desc).color(Theme::MUTED_TEXT));
                                ui.end_row();
                            }
                        });
                });
        });

        open_editor
    }
}

impl Default for StartPage {
    fn default() -> Self {
        Self::new()
    }
}
