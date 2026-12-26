use crate::widgets::controls::primary_button;
use crate::theme::{CONTROL_H, TEXT_HINT, TEXT_SECTION};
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

/// The app icon, drawn above the name.
const LOGO_SVG: &[u8] = include_bytes!("../../../ruscore/assets/icon.svg");
const LOGO_SIZE: f32 = 88.0;

/// Draw the app icon `px` pixels wide.
fn logo_image(px: u32) -> Option<egui::ColorImage> {
    let tree = resvg::usvg::Tree::from_data(LOGO_SVG, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(px, px)?;
    let scale = px as f32 / tree.size().width();
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let size = [px as usize; 2];
    Some(egui::ColorImage::from_rgba_premultiplied(size, pixmap.data()))
}

/// Path where RuScore stores the recent scores list.
pub fn recent_scores_path() -> PathBuf {
    crate::backend::app_data_dir().join("recent_scores.txt")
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
    /// The app icon, redrawn when the display scale changes so it stays sharp.
    logo: Option<egui::TextureHandle>,
}

impl StartPage {
    pub fn new() -> Self {
        Self {
            last_error: None,
            recent_scores: load_recent_scores(),
            logo: None,
        }
    }

    fn show_logo(&mut self, ui: &mut egui::Ui) {
        let px = (LOGO_SIZE * ui.ctx().pixels_per_point()).round() as u32;
        if self.logo.as_ref().is_none_or(|t| t.size()[0] != px as usize) {
            self.logo = logo_image(px)
                .map(|image| ui.ctx().load_texture("logo", image, egui::TextureOptions::LINEAR));
        }
        if let Some(texture) = &self.logo {
            let size = egui::Vec2::splat(LOGO_SIZE);
            ui.add(egui::Image::new((texture.id(), size)).alt_text("RuScore icon"));
            ui.add_space(12.0);
        }
    }

    pub fn refresh_recent(&mut self) {
        self.recent_scores = load_recent_scores();
    }

    pub fn ui_action(&mut self, ui: &mut egui::Ui, backend: &Backend) -> StartAction {
        let mut action = StartAction::None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(24.0);
                let render_left = |this: &mut Self, ui: &mut egui::Ui, action: &mut StartAction| {
                    ui.vertical_centered(|ui| {
                        this.show_logo(ui);
                        ui.heading(egui::RichText::new("RuScore").size(38.0).strong());
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new("MuseScore-compatible sheet music editor in Rust")
                                .color(Theme::muted_text(ui.visuals())),
                        );
                        ui.add_space(24.0);

                        egui::Frame::new()
                            .fill(ui.visuals().faint_bg_color)
                            .stroke(egui::Stroke::new(1.0, Theme::border(ui.visuals())))
                            .corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(egui::Margin::same(24))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width().min(320.0));
                                ui.vertical_centered(|ui| {
                                    if ui
                                        .add(
                                            primary_button("New score")
                                                .min_size(egui::vec2(220.0, CONTROL_H)),
                                        )
                                        .on_hover_text("Ctrl+N")
                                        .clicked()
                                    {
                                        this.last_error = None;
                                        *action = StartAction::NewScore;
                                    }

                                    ui.add_space(12.0);

                                    if ui
                                        .add(
                                            egui::Button::new("Open score")
                                                .min_size(egui::vec2(220.0, CONTROL_H)),
                                        )
                                        .on_hover_text("Ctrl+O")
                                        .clicked()
                                    {
                                        this.last_error = None;
                                        *action = StartAction::OpenScore;
                                    }

                                    if let Some((msg, true)) = backend.status_message() {
                                        ui.add_space(10.0);
                                        ui.colored_label(Theme::error_text(ui.visuals()), msg);
                                    } else if let Some(err) = &this.last_error {
                                        ui.add_space(10.0);
                                        ui.colored_label(Theme::error_text(ui.visuals()), err);
                                    }
                                });
                            });

                        if !this.recent_scores.is_empty() {
                            ui.add_space(16.0);
                            egui::Frame::new()
                                .fill(ui.visuals().panel_fill)
                                .stroke(egui::Stroke::new(1.0, Theme::border(ui.visuals())))
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::same(14))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width().min(320.0));
                                    crate::widgets::controls::section_title(ui, "Recent scores");
                                    ui.add_space(6.0);
                                    for path in &this.recent_scores {
                                        let name = path
                                            .file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("score");
                                        if ui
                                            .button(name)
                                            .on_hover_text(path.display().to_string())
                                            .clicked()
                                        {
                                            *action = StartAction::OpenRecent(path.clone());
                                        }
                                    }
                                });
                        }
                    });
                };

                // One narrow column; the full shortcut list is a key away.
                ui.vertical_centered(|ui| {
                    ui.set_max_width(320.0);
                    render_left(self, ui, &mut action);
                    ui.add_space(16.0);
                    let hint = "Press F1 for keyboard shortcuts.";
                    ui.label(egui::RichText::new(hint).color(Theme::muted_text(ui.visuals())));
                });
                ui.add_space(24.0);
            });

        action
    }

    /// Reusable grouped keyboard shortcut reference (shared between StartPage and F1 modal).
    pub fn shortcuts_grid(ui: &mut egui::Ui, _id: &str) {
        // One key column width for every group, so descriptions line up and wrap in the rest.
        const KEY_COL_W: f32 = 124.0;
        let render_group = |ui: &mut egui::Ui, title: &str, items: &[(&str, &str)]| {
            ui.label(
                egui::RichText::new(title)
                    .size(TEXT_SECTION)
                    .strong()
                    .color(Theme::accent_soft_fg(ui.visuals())),
            );
            ui.add_space(4.0);
            for (key, desc) in items {
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(KEY_COL_W, 0.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            egui::Frame::new()
                                .fill(ui.visuals().faint_bg_color)
                                .stroke(egui::Stroke::new(1.0, Theme::border(ui.visuals())))
                                .corner_radius(egui::CornerRadius::same(3))
                                .inner_margin(egui::Margin::symmetric(6, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(*key).size(TEXT_HINT).monospace().strong(),
                                    );
                                });
                        },
                    );
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(*desc)
                                .size(TEXT_HINT)
                                .color(Theme::muted_text(ui.visuals())),
                        )
                        .wrap(),
                    );
                });
                ui.add_space(3.0);
            }
            ui.add_space(10.0);
        };

        let left_groups: &[(&str, &[(&str, &str)])] = &[
            (
                "Note input and pitch",
                &[
                    ("N", "Toggle Note Input mode"),
                    ("I", "Toggle Insert / Overwrite mode"),
                    ("A–G", "Enter the pitch nearest to the last note"),
                    ("MIDI keyboard", "Enter notes; keys held together make a chord"),
                    ("Shift+A–G", "Stack chord pitch onto note"),
                    ("Alt+1–8", "Stack diatonic interval above top"),
                    ("Up / Down", "Pitch ±1 semitone (head or chord)"),
                    ("Ctrl+Up / Down", "Pitch ±1 octave, or the next typed note"),
                    ("J", "Cycle enharmonic (F# <-> Gb)"),
                    ("- / = / +", "Flat / Natural / Sharp, again to clear"),
                ],
            ),
            (
                "Duration and notation",
                &[
                    ("1–7", "64th (1) to Whole (7)"),
                    (".", "Toggle augmentation dot"),
                    ("0", "Insert rest / turn note to rest"),
                    ("T", "Toggle tie"),
                    ("S", "Toggle slur (range or next note)"),
                    ("Ctrl+L", "Inline lyric editor (Space / - / _)"),
                    ("Ctrl+3", "Split into / unwrap triplet (3:2)"),
                ],
            ),
            (
                "Editing and clipboard",
                &[
                    ("Del", "Delete note/head/lyric (full bar -> rest)"),
                    ("Backspace", "Delete previous note"),
                    ("Ctrl+Del / Bksp", "Force ripple-remove slot"),
                    ("Ctrl+C / X / V", "Copy / Cut / Paste (multi-note)"),
                    ("Ctrl+Z", "Undo"),
                    ("Ctrl+Y / Shift+Z", "Redo"),
                ],
            ),
        ];

        let right_groups: &[(&str, &[(&str, &str)])] = &[
            (
                "Selection and navigation",
                &[
                    ("Left / Right", "Previous / next note (+Shift extend)"),
                    ("Ctrl+Left / Right", "Previous / next bar (+Shift extend)"),
                    ("Alt+Up / Down", "Staff above / below"),
                    ("Home / End", "Start / end of line (+Shift extend)"),
                    ("Ctrl+Home / End", "Start / end of score (+Shift extend)"),
                    ("Shift+Up / Down", "Expand notehead to whole chord"),
                    ("Ctrl+Click", "Toggle notes, chord heads or clefs"),
                    ("Shift+Click/Drag", "Range (also over staves) / marquee"),
                    ("Ctrl+A", "Select all notes"),
                    ("Esc", "Exit Note Input / clear selection"),
                ],
            ),
            (
                "Score, voices and view",
                &[
                    ("Ctrl+Alt+1–4", "Switch active Voice 1–4"),
                    ("Ctrl+B", "Add bar"),
                    ("Enter", "Toggle system break (Normal mode)"),
                    ("Ctrl+Enter", "Toggle page break"),
                    ("Ctrl++ / - / 0", "Zoom in / out / fit page width"),
                    ("F6", "Toggle selection filter"),
                    ("P", "Toggle on-screen piano"),
                    ("F10", "Toggle mixer"),
                    ("F9 / F8", "Toggle Palettes / Properties"),
                ],
            ),
            (
                "Tablature staff",
                &[
                    ("0–24", "Fret on the current string"),
                    ("Up / Down", "Choose string"),
                    ("Shift+Up / Down", "Fret +1 / -1"),
                    ("Ctrl+Up / Down", "Same pitch on the next string"),
                    ("Shift+1–7", "Duration, 64th to Whole"),
                    ("Shift+0", "Insert rest"),
                ],
            ),
            (
                "Playback and files",
                &[
                    ("Space", "Play / Stop from selection"),
                    ("Home", "Stop & rewind"),
                    ("Ctrl+N / O / S", "New / Open / Save score"),
                    ("Ctrl+Shift+S", "Save to a new file"),
                    ("F1", "Toggle shortcuts guide"),
                ],
            ),
        ];

        if ui.available_width() >= 560.0 {
            ui.columns(2, |cols| {
                cols[0].vertical(|ui| {
                    for (title, items) in left_groups {
                        render_group(ui, title, items);
                    }
                });
                cols[1].vertical(|ui| {
                    for (title, items) in right_groups {
                        render_group(ui, title, items);
                    }
                });
            });
        } else {
            ui.vertical(|ui| {
                for (title, items) in left_groups.iter().chain(right_groups.iter()) {
                    render_group(ui, title, items);
                }
            });
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_draws_at_the_size_asked_for() {
        let image = logo_image(132).expect("the bundled icon is a valid SVG");
        assert_eq!(image.size, [132, 132]);
        assert_eq!(image[(66, 4)], Theme::ACCENT);
    }
}
