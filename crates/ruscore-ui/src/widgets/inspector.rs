use crate::{Backend, Theme};
use ruscore_core::{
    format_chord_symbol, parse_chord_symbol, Articulation, Barline, Clef, Duration, Dynamic,
    NoteAddr,
};

/// Right MuseScore-style Properties / Inspector panel (F8).
///
/// Holds persistent UI state for structure controls (no per-frame reset bugs).
#[derive(Default)]
pub struct Inspector {
    selected: Option<NoteAddr>,
    selected_count: usize,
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
    chord_input: String,
    chord_addr: Option<NoteAddr>,
    rehearsal_input: String,
    rehearsal_meas: Option<usize>,
    meta_title: String,
    meta_subtitle: String,
    meta_composer: String,
    meta_lyricist: String,
    meta_copyright: String,
    meta_revision: u64,
    copied_measure: Option<String>,
}

impl Inspector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_selected(&mut self, addr: Option<NoteAddr>) {
        self.selected_count = usize::from(addr.is_some());
        self.selected = addr;
    }

    pub fn set_selection_count(&mut self, count: usize, primary: Option<NoteAddr>) {
        self.selected_count = count;
        self.selected = primary;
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
                    if self.selected_count > 1 {
                        ui.strong(format!("{} notes selected", self.selected_count));
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(
                                    "Use Up/Down, Ctrl+Up/Down, Palettes, Tie, or Delete to edit all selected notes.",
                                )
                                .small()
                                .color(Theme::MUTED_TEXT),
                            )
                            .wrap(),
                        );
                        ui.add_space(4.0);
                        if ui.button("Delete Selected").clicked() {
                            deleted_selected = true;
                        }
                    } else if let Some(addr) = self.selected.clone() {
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
                                    .selectable_label(note.tuplet.is_some(), "3:2")
                                    .on_hover_text("Toggle triplet (Ctrl+3)")
                                    .clicked()
                                {
                                    backend.toggle_triplet(std::slice::from_ref(&addr));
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

                            // Chord symbol input
                            if self.chord_addr.as_ref() != Some(&addr) {
                                self.chord_addr = Some(addr.clone());
                                self.chord_input = note
                                    .chord_symbol
                                    .as_ref()
                                    .map(format_chord_symbol)
                                    .unwrap_or_default();
                            }
                            ui.horizontal(|ui| {
                                ui.label("Chord:");
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.chord_input)
                                        .desired_width(90.0)
                                        .hint_text("e.g. Cmaj7"),
                                );
                                let enter =
                                    resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                if enter || ui.button("Set").clicked() {
                                    let parsed = parse_chord_symbol(&self.chord_input);
                                    backend.set_chord_symbol(&addr, parsed);
                                }
                                if note.chord_symbol.is_some() && ui.button("×").clicked() {
                                    self.chord_input.clear();
                                    backend.set_chord_symbol(&addr, None);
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

            ui.add_space(6.0);

            // Measure-level ops (Barlines, Breaks, Rehearsal Mark, Copy/Paste)
            let active_meas = self.selected.as_ref().map_or(0, |a| a.measure);
            let active_part = self.selected.as_ref().map_or(0, |a| a.part);
            let active_staff = self.selected.as_ref().map_or(0, |a| a.staff);
            egui::CollapsingHeader::new(format!("Measure {}", active_meas + 1))
                .default_open(false)
                .show(ui, |ui| {
                    let meas_info = backend
                        .score()
                        .parts
                        .get(active_part)
                        .and_then(|p| p.staves.get(active_staff))
                        .and_then(|s| s.measures.get(active_meas))
                        .map(|m| {
                            (
                                m.barline_left.clone(),
                                m.barline_right.clone(),
                                m.system_break,
                                m.page_break,
                                m.rehearsal.clone(),
                            )
                        });
                    if let Some((bl_left, bl_right, sys_brk, page_brk, reh)) = meas_info {
                        ui.horizontal(|ui| {
                            ui.label("Right Barline:");
                            egui::ComboBox::from_id_salt("insp_barline_right")
                                .selected_text(barline_label(&bl_right))
                                .show_ui(ui, |ui| {
                                    for b in [
                                        Barline::Normal,
                                        Barline::Double,
                                        Barline::Final,
                                        Barline::RepeatEnd,
                                        Barline::RepeatBoth,
                                        Barline::Dashed,
                                        Barline::Dotted,
                                        Barline::Invisible,
                                    ] {
                                        if ui
                                            .selectable_label(bl_right == b, barline_label(&b))
                                            .clicked()
                                        {
                                            backend.set_barline(active_meas, "right", b);
                                        }
                                    }
                                });
                        });
                        ui.horizontal(|ui| {
                            ui.label("Left Barline:");
                            egui::ComboBox::from_id_salt("insp_barline_left")
                                .selected_text(barline_label(&bl_left))
                                .show_ui(ui, |ui| {
                                    for b in [
                                        Barline::Normal,
                                        Barline::RepeatStart,
                                        Barline::Double,
                                    ] {
                                        if ui
                                            .selectable_label(bl_left == b, barline_label(&b))
                                            .clicked()
                                        {
                                            backend.set_barline(active_meas, "left", b);
                                        }
                                    }
                                });
                        });

                        ui.horizontal(|ui| {
                            let mut sb = sys_brk;
                            if ui.checkbox(&mut sb, "System Break").changed() {
                                backend.set_system_break(active_meas, sb);
                            }
                            let mut pb = page_brk;
                            if ui.checkbox(&mut pb, "Page Break").changed() {
                                backend.set_page_break(active_meas, pb);
                            }
                        });

                        if self.rehearsal_meas != Some(active_meas) {
                            self.rehearsal_meas = Some(active_meas);
                            self.rehearsal_input = reh.clone().unwrap_or_default();
                        }
                        ui.horizontal(|ui| {
                            ui.label("Rehearsal:");
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.rehearsal_input)
                                    .desired_width(60.0)
                                    .hint_text("A, B..."),
                            );
                            let enter =
                                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if enter || ui.button("Set").clicked() {
                                backend.set_rehearsal_mark(
                                    active_meas,
                                    Some(self.rehearsal_input.clone()),
                                );
                            }
                            if reh.is_some() && ui.button("×").clicked() {
                                self.rehearsal_input.clear();
                                backend.set_rehearsal_mark(active_meas, None);
                            }
                        });

                        ui.horizontal(|ui| {
                            if ui.button("Copy Measure").clicked() {
                                if let Some(json) =
                                    backend.copy_measure_json(active_part, active_staff, active_meas)
                                {
                                    self.copied_measure = Some(json);
                                    backend.set_status(
                                        format!("Copied measure {}", active_meas + 1),
                                        false,
                                    );
                                }
                            }
                            ui.add_enabled_ui(self.copied_measure.is_some(), |ui| {
                                if ui.button("Paste Measure").clicked() {
                                    if let Some(json) = self.copied_measure.as_deref() {
                                        backend.paste_measure_json(
                                            active_part,
                                            active_staff,
                                            active_meas,
                                            json,
                                        );
                                    }
                                }
                            });
                        });
                    }
                });

            ui.add_space(6.0);

            // Score Metadata (Title, Subtitle, Composer, Lyricist, Copyright)
            let rev = backend.score_revision();
            if self.meta_revision != rev || (rev == 0 && self.meta_title.is_empty()) {
                let m = &backend.score().metadata;
                self.meta_title = m.title.clone();
                self.meta_subtitle = m.print_subtitle.clone();
                self.meta_composer = m.composer.clone();
                self.meta_lyricist = m.lyricist.clone();
                self.meta_copyright = m.copyright.clone();
                self.meta_revision = rev;
            }
            egui::CollapsingHeader::new("Score Metadata")
                .default_open(false)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Title:");
                        ui.text_edit_singleline(&mut self.meta_title);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Subtitle:");
                        ui.text_edit_singleline(&mut self.meta_subtitle);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Composer:");
                        ui.text_edit_singleline(&mut self.meta_composer);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Lyricist:");
                        ui.text_edit_singleline(&mut self.meta_lyricist);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Copyright:");
                        ui.text_edit_singleline(&mut self.meta_copyright);
                    });
                    if ui.button("Apply Metadata").clicked() {
                        backend.set_metadata(
                            Some(self.meta_title.clone()),
                            Some(self.meta_subtitle.clone()),
                            Some(self.meta_composer.clone()),
                            Some(self.meta_lyricist.clone()),
                            Some(self.meta_copyright.clone()),
                        );
                    }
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

fn barline_label(b: &Barline) -> &'static str {
    match b {
        Barline::Normal => "Normal",
        Barline::Double => "Double",
        Barline::Final => "Final",
        Barline::RepeatStart => "Repeat Start |:",
        Barline::RepeatEnd => "Repeat End :|",
        Barline::RepeatBoth => "Repeat Both :|:",
        Barline::Dashed => "Dashed",
        Barline::Dotted => "Dotted",
        Barline::Invisible => "Invisible",
        _ => "Normal",
    }
}
