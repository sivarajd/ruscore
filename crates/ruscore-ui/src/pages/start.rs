use crate::{Backend, Theme, Toolbar};
use std::path::{Path, PathBuf};

/// Action requested from the Start center.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartAction {
    None,
    NewScore,
    OpenScore,
    OpenRecent(PathBuf),
}

const MAX_RECENT_SCORES: usize = 8;

/// Path where RuScore stores the recent scores list.
pub fn recent_scores_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .or_else(|| std::env::var_os("HOME"))
    {
        PathBuf::from(dir).join("RuScore").join("recent_scores.txt")
    } else {
        std::env::temp_dir().join("ruscore_recent_scores.txt")
    }
}

/// Load persisted recent score paths (filtering out non-existent files).
pub fn load_recent_scores() -> Vec<PathBuf> {
    let Ok(raw) = std::fs::read_to_string(recent_scores_path()) else {
        return Vec::new();
    };
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .take(MAX_RECENT_SCORES)
        .collect()
}

/// Record `path` at the top of the persisted recent scores list.
pub fn record_recent_score(path: &Path) {
    let canonical = path.to_path_buf();
    let mut items: Vec<PathBuf> = load_recent_scores()
        .into_iter()
        .filter(|p| p != &canonical)
        .collect();
    items.insert(0, canonical);
    items.truncate(MAX_RECENT_SCORES);

    let dest = recent_scores_path();
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let text = items
        .iter()
        .filter_map(|p| p.to_str())
        .collect::<Vec<_>>()
        .join("\n");
    let _ = std::fs::write(dest, text);
}

/// Start center page: New Score, Open Score, Recent Scores, and MuseScore shortcut reference.
pub struct StartPage {
    last_error: Option<String>,
    recent_scores: Vec<PathBuf>,
}

impl StartPage {
    pub fn new() -> Self {
        Self {
            last_error: None,
            recent_scores: load_recent_scores(),
        }
    }

    pub fn refresh_recent(&mut self) {
        self.recent_scores = load_recent_scores();
    }

    pub fn ui_action(&mut self, ui: &mut egui::Ui, backend: &Backend) -> StartAction {
        let mut action = StartAction::None;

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
                            action = StartAction::NewScore;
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
                            self.last_error = None;
                            action = StartAction::OpenScore;
                        }

                        if let Some((msg, true)) = backend.status_message() {
                            ui.add_space(10.0);
                            ui.colored_label(Theme::ERROR_TEXT, msg);
                        } else if let Some(err) = &self.last_error {
                            ui.add_space(10.0);
                            ui.colored_label(Theme::ERROR_TEXT, err);
                        }
                    });
                });

            if !self.recent_scores.is_empty() {
                ui.add_space(16.0);
                egui::Frame::new()
                    .fill(Theme::PANEL_BG)
                    .stroke(egui::Stroke::new(1.0, Theme::BORDER))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(420.0);
                        ui.label(egui::RichText::new("Recent Scores").strong());
                        ui.add_space(4.0);
                        for path in &self.recent_scores {
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("score");
                            if ui
                                .button(name)
                                .on_hover_text(path.display().to_string())
                                .clicked()
                            {
                                action = StartAction::OpenRecent(path.clone());
                            }
                        }
                    });
            }

            ui.add_space(28.0);

            egui::Frame::new()
                .fill(Theme::PANEL_BG)
                .stroke(egui::Stroke::new(1.0, Theme::BORDER))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(420.0);
                    ui.label(egui::RichText::new("Keyboard Shortcuts (F1)").strong());
                    ui.add_space(6.0);
                    Self::shortcuts_grid(ui, "start_shortcuts_grid");
                });
        });

        action
    }

    /// Reusable keyboard shortcut reference table (shared between StartPage and F1 dialog).
    pub fn shortcuts_grid(ui: &mut egui::Ui, id: &str) {
        egui::Grid::new(id)
            .num_columns(2)
            .spacing([24.0, 4.0])
            .show(ui, |ui| {
                for (key, desc) in [
                    ("N / I", "Note Input / Insert-Overwrite mode"),
                    ("A–G", "Enter pitch (in Note Input mode)"),
                    ("Shift+A–G", "Stack chord pitch onto selected note"),
                    ("Alt+1–8", "Stack diatonic interval (3rd, 5th, ...)"),
                    ("J", "Cycle enharmonic spelling (F# <-> Gb)"),
                    ("1–7", "Duration: 64th (1) to Whole (7)"),
                    (". / 0", "Augmentation dot / Insert rest"),
                    ("- / = / +", "Flat / Natural / Sharp"),
                    ("T / Del", "Toggle tie / Delete current note"),
                    ("S / Ctrl+3", "Toggle slur / Toggle triplet (3:2)"),
                    ("Enter / Ctrl+Enter", "System break / Page break on bar"),
                    ("Backspace", "Delete previous note (like text editor)"),
                    ("Ctrl+Del", "Force remove slot (ripple)"),
                    ("Ctrl+Alt+1–4", "Switch active Voice 1–4"),
                    ("F6", "Selection Filter (layers & voices)"),
                    ("Ctrl+Click", "Toggle individual notes (list)"),
                    ("Shift+Click/Drag", "Range / rectangular selection"),
                    ("Shift+Left/Right", "Extend range selection"),
                    ("Shift+Up/Down", "Expand notehead to whole chord"),
                    ("Ctrl+A", "Select all notes"),
                    ("Up / Down", "Pitch up / down one semitone"),
                    ("Ctrl+Up/Down", "Pitch (or octave) up / down one octave"),
                    ("Ctrl+B", "Append measure"),
                    ("Space / Home", "Play-Stop / Rewind"),
                    ("F9 / F8", "Toggle Palettes / Properties"),
                    ("F1", "Show keyboard shortcuts"),
                ] {
                    ui.label(egui::RichText::new(key).monospace().strong());
                    ui.label(egui::RichText::new(desc).color(Theme::MUTED_TEXT));
                    ui.end_row();
                }
            });
    }

    /// Legacy wrapper returning `true` if a new score or file was opened directly.
    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &mut Backend) -> bool {
        match self.ui_action(ui, backend) {
            StartAction::NewScore => {
                backend.new_score();
                true
            }
            StartAction::OpenScore => Toolbar::open_file_dialog(backend),
            StartAction::OpenRecent(path) => backend.load_score(&path).is_ok(),
            StartAction::None => false,
        }
    }
}

impl Default for StartPage {
    fn default() -> Self {
        Self::new()
    }
}
