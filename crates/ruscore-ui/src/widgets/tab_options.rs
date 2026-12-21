//! Controls for tablature: layout, tuning, and capo.

use ruscore_core::tab::{TabLayout, TabOptions, Tuning, MAX_CAPO};

const LAYOUTS: [(TabLayout, &str, &str); 3] = [
    (TabLayout::Notation, "Notation", "Standard staff only"),
    (TabLayout::Tab, "Tab", "Tablature only"),
    (TabLayout::Both, "Both", "Standard staff with linked tablature below"),
];

/// Choose how a new instrument is written. `id` keeps repeated controls apart.
pub fn tab_options(ui: &mut egui::Ui, id: egui::Id, options: &mut TabOptions, tunings: &'static [Tuning]) {
    ui.horizontal_wrapped(|ui| {
        for (layout, label, hint) in LAYOUTS {
            ui.selectable_value(&mut options.layout, layout, label)
                .on_hover_text(hint);
        }
    });
    if options.layout != TabLayout::Notation {
        ui.horizontal(|ui| {
            let mut strings = options.tuning.strings.to_vec();
            tuning_and_capo(ui, id, &mut strings, &mut options.capo, tunings);
            if let Some(tuning) = tunings.iter().find(|t| t.strings == strings) {
                options.tuning = tuning;
            }
        });
    }
}

/// Tuning list and capo box. Returns whether either was changed.
pub fn tuning_and_capo(
    ui: &mut egui::Ui,
    id: egui::Id,
    strings: &mut Vec<i16>,
    capo: &mut u8,
    tunings: &'static [Tuning],
) -> bool {
    let current = tunings.iter().find(|t| t.strings == strings.as_slice());
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .selected_text(current.map_or("Custom", |t| t.name))
        .width(150.0)
        .show_ui(ui, |ui| {
            for tuning in tunings {
                let active = tuning.strings == strings.as_slice();
                if ui.selectable_label(active, tuning.name).clicked() && !active {
                    *strings = tuning.strings.to_vec();
                    changed = true;
                }
            }
        })
        .response
        .on_hover_text("Tuning");
    changed |= ui
        .add(egui::DragValue::new(capo).range(0..=MAX_CAPO).prefix("Capo "))
        .on_hover_text("Fret the capo is on; frets are counted from it")
        .changed();
    changed
}
