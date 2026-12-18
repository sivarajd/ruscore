use crate::{Backend, LilyPondFormat};

/// Toolbar widget (Phase 4, item 16): top toolbar with file ops, undo/redo, view.
///
/// Buttons:
/// - Open (load MSCX/MSCZ/MusicXML via native file dialog)
/// - Save (save score as MSCZ via native file dialog)
/// - New Score
/// - Undo / Redo (enabled based on engine state)
/// - Back to Start
///
/// Returns `true` if the score was modified (new score or file loaded).
pub struct Toolbar<'a> {
    backend: &'a mut Backend,
}

impl<'a> Toolbar<'a> {
    pub fn new(backend: &'a mut Backend) -> Self {
        Self { backend }
    }

    /// Show the toolbar in the given UI.
    /// Returns `true` if the score was modified (new score or file loaded).
    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut score_changed = false;

        // Open
        if ui.button("Open").on_hover_text("Open a score (Ctrl+O)").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("MuseScore MSCZ", &["mscz"])
                .add_filter("MuseScore MSCX", &["mscx"])
                .add_filter("MusicXML", &["xml", "musicxml"])
                .pick_file()
            {
                if let Err(e) = self.backend.load_score(&path) {
                    eprintln!("Failed to load score: {e}");
                } else {
                    score_changed = true;
                }
            }
        }

        // Save
        if ui.button("Save").on_hover_text("Save score (Ctrl+S)").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("MuseScore MSCZ", &["mscz"])
                .add_filter("MuseScore MSCX", &["mscx"])
                .save_file()
            {
                if let Err(e) = self.backend.save_score(&path) {
                    eprintln!("Failed to save score: {e}");
                }
            }
        }

        ui.separator();

        // Export LilyPond
        if ui.button("Export LilyPond").on_hover_text("Export as LilyPond .ly").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("LilyPond source", &["ly"])
                .save_file()
            {
                if let Err(e) = self.backend.export_lilypond(&path) {
                    eprintln!("Failed to export LilyPond: {e}");
                }
            }
        }

        ui.separator();

        // Compile LilyPond
        if ui.button("Compile LilyPond").on_hover_text("Compile with GNU LilyPond").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("PDF", &["pdf"])
                .add_filter("PostScript", &["ps"])
                .add_filter("SVG", &["svg"])
                .add_filter("MIDI", &["midi"])
                .save_file()
            {
                let format = if path.extension().and_then(|e| e.to_str()) == Some("midi") {
                    LilyPondFormat::Midi
                } else if path.extension().and_then(|e| e.to_str()) == Some("ps") {
                    LilyPondFormat::Ps
                } else if path.extension().and_then(|e| e.to_str()) == Some("svg") {
                    LilyPondFormat::Svg
                } else {
                    LilyPondFormat::Pdf
                };
                match self.backend.compile_lilypond(&path, format) {
                    Ok(out_path) => {
                        eprintln!("LilyPond output: {out_path:?}");
                    }
                    Err(e) => {
                        eprintln!("Failed to compile LilyPond: {e}");
                    }
                }
            }
        }

        ui.separator();

        // New Score
        if ui.button("New Score").on_hover_text("Create a new score").clicked() {
            self.backend.new_score();
            score_changed = true;
        }

        // Undo
        let undo_enabled = self.backend.app().can_undo();
        if ui.button("Undo").on_hover_text("Undo (Ctrl+Z)").clicked() && undo_enabled {
            self.backend.undo();
        }

        // Redo
        let redo_enabled = self.backend.app().can_redo();
        if ui.button("Redo").on_hover_text("Redo (Ctrl+Y)").clicked() && redo_enabled {
            self.backend.redo();
        }

        ui.separator();

        // Back to Start
        let _ = ui.button("Back to Start");

        score_changed
    }
}
