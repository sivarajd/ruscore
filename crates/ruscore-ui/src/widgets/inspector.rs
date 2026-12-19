use crate::{Backend, Theme};
use ruscore_core::{Articulation, Clef, Duration, Dynamic, NoteAddr};

/// Right MuseScore-style Properties / Inspector panel (F8).
///
/// Holds persistent UI state for structure controls (no per-frame reset bugs).
#[derive(Default)]
pub struct Inspector {
    selected: Option<NoteAddr>,
    new_part_name: String,
    del_part_idx: usize,
    staff_part_idx: usize,
    ds_part_idx: usize,
    ds_staff_idx: usize,
    add_meas_after: usize,
    del_meas_idx: usize,
    clef_part_idx: usize,
    clef_staff_idx: usize,
    clef_idx: usize,
    transpose_part_idx: usize,
    transpose_staff_idx: usize,
    transpose_semitones: i8,
}

impl Inspector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_selected(&mut self, addr: Option<NoteAddr>) {
        self.selected = addr;
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &mut Backend) -> bool {
        let mut deleted_selected = false;

        ui.heading("Properties");
        ui.add_space(4.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            // Selected Element Properties
            egui::CollapsingHeader::new("Selection")
                .default_open(true)
                .show(ui, |ui| {
                    if let Some(addr) = self.selected.clone() {
                        if let Some(note) = backend.app().note_at(&addr).cloned() {
                            ui.label(
                                egui::RichText::new(format!(
                                    "P{} · S{} · M{} · V{} · #{}",
                                    addr.part + 1,
                                    addr.staff + 1,
                                    addr.measure + 1,
                                    addr.voice + 1,
                                    addr.note + 1
                                ))
                                .small()
                                .color(Theme::MUTED_TEXT),
                            );

                            let desc = if note.is_rest {
                                "Rest".to_string()
                            } else {
                                note.pitches
                                    .iter()
                                    .map(|p| {
                                        let acc = match p.alter {
                                            -2 => "bb",
                                            -1 => "b",
                                            1 => "#",
                                            2 => "x",
                                            _ => "",
                                        };
                                        format!("{}{}{}", p.step.to_char(), acc, p.octave)
                                    })
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            };
                            ui.strong(desc);

                            // Duration selector
                            ui.horizontal(|ui| {
                                ui.label("Duration:");
                                let mut dur = note.duration.clone();
                                let mut dots = note.dot_count;
                                egui::ComboBox::from_id_salt("insp_dur")
                                    .selected_text(duration_label(&dur))
                                    .show_ui(ui, |ui| {
                                        for d in [
                                            Duration::Whole,
                                            Duration::Half,
                                            Duration::Quarter,
                                            Duration::Eighth,
                                            Duration::Sixteenth,
                                            Duration::ThirtySecond,
                                            Duration::SixtyFourth,
                                        ] {
                                            ui.selectable_value(
                                                &mut dur,
                                                d.clone(),
                                                duration_label(&d),
                                            );
                                        }
                                    });
                                let mut dotted = dots > 0;
                                if ui.checkbox(&mut dotted, ".").changed() {
                                    dots = if dotted { 1 } else { 0 };
                                }
                                if dur != note.duration || dots != note.dot_count {
                                    backend.set_note_duration(&addr, dur, dots);
                                }
                            });

                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(note.tie_start, "Tie")
                                    .clicked()
                                {
                                    backend.toggle_tie(&addr);
                                }
                                if ui
                                    .selectable_label(
                                        note.articulations.contains(&Articulation::Staccato),
                                        "Staccato",
                                    )
                                    .clicked()
                                {
                                    backend.toggle_articulation(&addr, Articulation::Staccato);
                                }
                                if ui
                                    .selectable_label(
                                        note.articulations.contains(&Articulation::Accent),
                                        "Accent",
                                    )
                                    .clicked()
                                {
                                    backend.toggle_articulation(&addr, Articulation::Accent);
                                }
                            });

                            ui.horizontal(|ui| {
                                ui.label("Dynamic:");
                                let cur_dyn = note.dynamic;
                                let label = cur_dyn
                                    .as_ref()
                                    .map_or("None", dynamic_label);
                                egui::ComboBox::from_id_salt("insp_dyn")
                                    .selected_text(label)
                                    .show_ui(ui, |ui| {
                                        if ui
                                            .selectable_label(cur_dyn.is_none(), "None")
                                            .clicked()
                                        {
                                            backend.set_dynamic(&addr, None);
                                        }
                                        for d in [
                                            Dynamic::Pp,
                                            Dynamic::P,
                                            Dynamic::Mp,
                                            Dynamic::Mf,
                                            Dynamic::F,
                                            Dynamic::Ff,
                                        ] {
                                            if ui
                                                .selectable_label(
                                                    cur_dyn.as_ref() == Some(&d),
                                                    dynamic_label(&d),
                                                )
                                                .clicked()
                                            {
                                                backend.set_dynamic(&addr, Some(d));
                                            }
                                        }
                                    });
                            });

                            ui.add_space(4.0);
                            if ui.button("Delete Note").clicked()
                                && backend.delete_note(
                                    addr.part,
                                    addr.staff,
                                    addr.measure,
                                    addr.voice,
                                    addr.note,
                                )
                            {
                                deleted_selected = true;
                            }
                        } else {
                            ui.label(
                                egui::RichText::new("Selection no longer exists.")
                                    .color(Theme::MUTED_TEXT),
                            );
                        }
                    } else {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new("Click a note on the score to inspect or edit it.")
                                    .small()
                                    .color(Theme::MUTED_TEXT),
                            )
                            .wrap(),
                        );
                    }
                });

            ui.add_space(6.0);

            // Score settings
            let (ts_num, ts_den, key_fifths, tempo_bpm, part_count, measure_count) = {
                let s = backend.score();
                (
                    s.settings.time_signature.numerator,
                    s.settings.time_signature.denominator,
                    s.settings.key_signature.fifths,
                    s.settings.tempo_bpm,
                    s.parts.len(),
                    s.measure_count(),
                )
            };

            egui::CollapsingHeader::new("Score Settings")
                .default_open(true)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Time:");
                        let mut num = ts_num;
                        let mut den = ts_den;
                        if ui
                            .add(egui::DragValue::new(&mut num).range(1..=32))
                            .changed()
                        {
                            backend.set_time_signature(num, den);
                        }
                        ui.label("/");
                        if ui
                            .add(egui::DragValue::new(&mut den).range(1..=32))
                            .changed()
                        {
                            backend.set_time_signature(num, den);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Key (fifths):");
                        let mut fifths = key_fifths;
                        if ui
                            .add(egui::DragValue::new(&mut fifths).range(-7..=7))
                            .changed()
                        {
                            backend.set_key_signature(fifths);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Tempo (BPM):");
                        let mut bpm = tempo_bpm;
                        if ui
                            .add(egui::DragValue::new(&mut bpm).range(20..=300))
                            .changed()
                        {
                            backend.set_tempo(bpm);
                        }
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "{part_count} part(s) · {measure_count} measure(s)"
                        ))
                        .small()
                        .color(Theme::MUTED_TEXT),
                    );
                });

            ui.add_space(6.0);

            // Structure controls (all state persisted in Inspector struct!)
            egui::CollapsingHeader::new("Instruments & Measures")
                .default_open(false)
                .show(ui, |ui| {
                    let max_part = part_count.saturating_sub(1);
                    let max_meas = measure_count.saturating_sub(1);
                    self.del_part_idx = self.del_part_idx.min(max_part);
                    self.staff_part_idx = self.staff_part_idx.min(max_part);
                    self.ds_part_idx = self.ds_part_idx.min(max_part);
                    self.add_meas_after = self.add_meas_after.min(max_meas);
                    self.del_meas_idx = self.del_meas_idx.min(max_meas);
                    self.clef_part_idx = self.clef_part_idx.min(max_part);
                    self.transpose_part_idx = self.transpose_part_idx.min(max_part);

                    ui.label("Add Part:");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.new_part_name)
                                .hint_text("Instrument name")
                                .desired_width(130.0),
                        );
                        if ui.button("Add").clicked() {
                            let name = self.new_part_name.trim();
                            if !name.is_empty() {
                                let short: String = name.chars().take(4).collect();
                                if backend.add_part(name, &short, vec!["Treble".to_string()]) {
                                    self.new_part_name.clear();
                                }
                            }
                        }
                    });

                    ui.horizontal(|ui| {
                        ui.label("Delete Part:");
                        ui.add(
                            egui::DragValue::new(&mut self.del_part_idx)
                                .range(0..=max_part),
                        );
                        if ui
                            .add_enabled(part_count > 1, egui::Button::new("Del"))
                            .clicked()
                        {
                            backend.delete_part(self.del_part_idx);
                        }
                    });

                    ui.separator();

                    ui.horizontal(|ui| {
                        ui.label("Add Staff to Part:");
                        ui.add(
                            egui::DragValue::new(&mut self.staff_part_idx)
                                .range(0..=max_part),
                        );
                        if ui.button("Add").clicked() {
                            backend.add_staff(self.staff_part_idx, Clef::Treble);
                        }
                    });

                    ui.horizontal(|ui| {
                        ui.label("Del Staff:");
                        ui.add(
                            egui::DragValue::new(&mut self.ds_part_idx)
                                .range(0..=max_part)
                                .prefix("P"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut self.ds_staff_idx)
                                .range(0..=16)
                                .prefix("S"),
                        );
                        if ui.button("Del").clicked() {
                            backend.delete_staff(self.ds_part_idx, self.ds_staff_idx);
                        }
                    });

                    ui.separator();

                    ui.horizontal(|ui| {
                        ui.label("Add Bar After:");
                        ui.add(
                            egui::DragValue::new(&mut self.add_meas_after)
                                .range(0..=max_meas),
                        );
                        if ui.button("Add").clicked() {
                            backend.add_measure(self.add_meas_after);
                        }
                    });

                    ui.horizontal(|ui| {
                        ui.label("Delete Bar:");
                        ui.add(
                            egui::DragValue::new(&mut self.del_meas_idx)
                                .range(0..=max_meas),
                        );
                        if ui
                            .add_enabled(measure_count > 1, egui::Button::new("Del"))
                            .clicked()
                        {
                            backend.delete_measure_by_index(self.del_meas_idx);
                        }
                    });

                    ui.separator();

                    let clef_names = ["Treble", "Bass", "Alto", "Tenor", "Percussion"];
                    ui.label("Set Staff Clef:");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut self.clef_part_idx)
                                .range(0..=max_part)
                                .prefix("P"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut self.clef_staff_idx)
                                .range(0..=16)
                                .prefix("S"),
                        );
                        egui::ComboBox::from_id_salt("insp_clef_select")
                            .width(86.0)
                            .selected_text(clef_names[self.clef_idx.min(clef_names.len() - 1)])
                            .show_ui(ui, |ui| {
                                for (i, name) in clef_names.iter().enumerate() {
                                    ui.selectable_value(&mut self.clef_idx, i, *name);
                                }
                            });
                        if ui.button("Set").clicked() {
                            let clef = match self.clef_idx {
                                1 => Clef::Bass,
                                2 => Clef::Alto,
                                3 => Clef::Tenor,
                                4 => Clef::Percussion,
                                _ => Clef::Treble,
                            };
                            backend.set_clef(self.clef_part_idx, self.clef_staff_idx, clef);
                        }
                    });

                    ui.label("Transpose (semitones):");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut self.transpose_part_idx)
                                .range(0..=max_part)
                                .prefix("P"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut self.transpose_staff_idx)
                                .range(0..=16)
                                .prefix("S"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut self.transpose_semitones)
                                .range(-24..=24),
                        );
                        if ui.button("Set").clicked() {
                            backend.set_transpose(
                                self.transpose_part_idx,
                                self.transpose_staff_idx,
                                self.transpose_semitones,
                            );
                        }
                    });
                });
        });

        deleted_selected
    }
}

fn duration_label(dur: &Duration) -> &'static str {
    match dur {
        Duration::Whole => "Whole",
        Duration::Half => "Half",
        Duration::Quarter => "Quarter",
        Duration::Eighth => "Eighth",
        Duration::Sixteenth => "16th",
        Duration::ThirtySecond => "32nd",
        Duration::SixtyFourth => "64th",
        _ => "Quarter",
    }
}

fn dynamic_label(dyn_val: &Dynamic) -> &'static str {
    match dyn_val {
        Dynamic::Ppp => "ppp",
        Dynamic::Pp => "pp",
        Dynamic::P => "p",
        Dynamic::Mp => "mp",
        Dynamic::Mf => "mf",
        Dynamic::F => "f",
        Dynamic::Ff => "ff",
        Dynamic::Fff => "fff",
        Dynamic::Fp => "fp",
        Dynamic::Sfz => "sfz",
        _ => "?",
    }
}
