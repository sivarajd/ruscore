use crate::Backend;

/// Start page (Phase 3, item 13): welcome screen with new score, open file, and recent scores.
pub struct StartPage {
    /// Whether "New Score" was clicked this frame.
    new_score_clicked: bool,
    /// Whether a score was loaded from file this frame.
    score_loaded: bool,
}

impl StartPage {
    pub fn new() -> Self {
        Self {
            new_score_clicked: false,
            score_loaded: false,
        }
    }

    /// Show the start page in the given UI.
    /// Returns `true` if the score state changed (new score or file loaded).
    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &mut Backend) -> bool {
        self.new_score_clicked = false;
        self.score_loaded = false;

        ui.with_layout(egui::Layout::centered_and_justified(egui::Direction::TopDown), |ui| {
            ui.heading(egui::RichText::new("RuScore").size(36.0));
            ui.add_space(24.0);
            ui.label("MuseScore-inspired sheet music editor in Rust");
            ui.add_space(32.0);

            ui.group(|ui| {
                ui.set_width(320.0);
                ui.vertical_centered(|ui| {
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("New Score").size(20.0))
                                .min_size([180.0, 44.0].into()),
                        )
                        .clicked()
                    {
                        backend.new_score();
                        self.new_score_clicked = true;
                    }

                    ui.add_space(12.0);

                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("Open Score").size(20.0))
                                .min_size([180.0, 44.0].into()),
                        )
                        .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("MuseScore MSCZ", &["mscz"])
                            .add_filter("MuseScore MSCX", &["mscx"])
                            .add_filter("MusicXML", &["xml", "musicxml"])
                            .pick_file()
                        {
                            match backend.load_score(&path) {
                                Ok(()) => self.score_loaded = true,
                                Err(e) => {
                                    ui.colored_label(
                                        egui::Color32::RED,
                                        format!("Failed to load: {e}"),
                                    );
                                }
                            }
                        }
                    }
                });
            });

            ui.add_space(40.0);
            ui.separator();
            ui.add_space(16.0);

            ui.label(egui::RichText::new("Recent Scores").small());
            ui.add_space(8.0);
            ui.label("No recent scores.");
        });

        self.new_score_clicked || self.score_loaded
    }
}

impl Default for StartPage {
    fn default() -> Self {
        Self::new()
    }
}
