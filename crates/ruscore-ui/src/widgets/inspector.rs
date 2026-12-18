use egui::{CollapsingHeader, Ui};

/// Inspector widget (Phase 4, item 18): properties panel for the currently selected note.
///
/// Displays read-only properties based on the NoteAddr address and the score state.
/// Does not access private Score methods; shows address info and basic state.
#[derive(Default)]
pub struct Inspector {
    /// Currently selected note address (if any).
    selected: Option<ruscore_core::NoteAddr>,
}

impl Inspector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the selected element address.
    pub fn set_selected(&mut self, addr: Option<ruscore_core::NoteAddr>) {
        self.selected = addr;
    }

    /// Show the inspector in the given UI.
    pub fn ui(&mut self, ui: &mut Ui) {
        ui.heading("Inspector");

        let note = &self.selected;

        match note {
            Some(addr) => {
                ui.label(format!("Address: part={}, staff={}, measure={}, voice={}, note={}", 
                    addr.part, addr.staff, addr.measure, addr.voice, addr.note));

                CollapsingHeader::new("Details").default_open(true).show(ui, |ui| {
                    ui.label("NoteAddr struct fields shown above");
                });
            }
            None => {
                ui.label("No element selected.");
            }
        }
    }
}
