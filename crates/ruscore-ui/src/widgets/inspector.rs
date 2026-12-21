use crate::{Backend, Theme};
use super::tab_options::{tab_options, tuning_and_capo};
use ruscore_core::instruments::INSTRUMENTS;
use ruscore_core::tab::{
    can_add_tab_staff, is_fretted_part, is_tab_staff, linked_partner, tunings_for,
    tunings_for_part, TabOptions,
};
use ruscore_core::{
    format_chord_symbol, parse_chord_symbol, Articulation, Barline, Clef, Duration, Dynamic,
    NoteAddr, OttavaKind,
};

/// Right MuseScore-style Properties / Inspector panel (F8).
///
/// Holds persistent UI state for structure controls (no per-frame reset bugs).
#[derive(Default)]
pub struct Inspector {
    selected: Option<NoteAddr>,
    selected_count: usize,
    new_part_name: String,
    new_instrument_idx: usize,
    /// Tablature choice for the instrument with this id.
    new_tab: Option<(&'static str, TabOptions)>,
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
    lyric_input: String,
    lyric_addr: Option<NoteAddr>,
    rehearsal_input: String,
    rehearsal_meas: Option<usize>,
    meta_title: String,
    meta_subtitle: String,
    meta_composer: String,
    meta_lyricist: String,
    meta_copyright: String,
    meta_revision: u64,
    meta_dirty: bool,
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

    /// Tuning and capo of the selected part, or a way to add tablature to it.
    fn tablature_section(&self, ui: &mut egui::Ui, backend: &mut Backend) {
        let (p, s) = self.selected.as_ref().map_or((0, 0), |a| (a.part, a.staff));
        let Some(part) = backend.score().parts.get(p) else {
            return;
        };
        let tunings = tunings_for_part(part);
        let is_tab = |s: &usize| part.staves.get(*s).is_some_and(is_tab_staff);
        let tab_staff = Some(s)
            .filter(is_tab)
            .or_else(|| linked_partner(part, s).filter(is_tab))
            .or_else(|| (0..part.staves.len()).find(is_tab));
        let config = tab_staff.and_then(|s| part.staves[s].tablature.clone());
        let can_add = is_fretted_part(part) && can_add_tab_staff(part);
        if config.is_none() && !can_add {
            return;
        }
        let name = crate::fonts::ui_text(&part.name);
        egui::CollapsingHeader::new("Tablature")
            .default_open(true)
            .show(ui, |ui| {
                ui.label(egui::RichText::new(name).small().color(Theme::muted_text(ui.visuals())));
                if let (Some(staff), Some(config)) = (tab_staff, config) {
                    let mut strings = config.tuning_midi;
                    let mut capo = config.capo;
                    ui.horizontal_wrapped(|ui| {
                        let id = egui::Id::unique("inspector_tuning");
                        if tuning_and_capo(ui, id, &mut strings, &mut capo, tunings) {
                            backend.set_tuning(p, staff, &strings, capo);
                        }
                    });
                } else if ui
                    .button("Add tablature staff")
                    .on_hover_text("Shows the same notes as frets, and stays in step with them")
                    .clicked()
                {
                    backend.add_tab_staff(p, tunings[0].strings);
                }
            });
        ui.add_space(6.0);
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
                                .color(Theme::muted_text(ui.visuals())),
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
                                .color(Theme::muted_text(ui.visuals())),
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
                                if note.chord_symbol.is_some()
                                    && ui
                                        .button("×")
                                        .on_hover_text("Clear chord symbol")
                                        .clicked()
                                {
                                    self.chord_input.clear();
                                    backend.set_chord_symbol(&addr, None);
                                }
                            });

                            // Lyric input (verse 1)
                            if self.lyric_addr.as_ref() != Some(&addr) {
                                self.lyric_addr = Some(addr.clone());
                                self.lyric_input = note
                                    .lyric
                                    .as_ref()
                                    .map(|l| l.text.clone())
                                    .unwrap_or_default();
                            }
                            ui.horizontal(|ui| {
                                ui.label("Lyric:");
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.lyric_input)
                                        .desired_width(90.0)
                                        .hint_text("syllable"),
                                );
                                let enter =
                                    resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                if enter || ui.button("Set").clicked() {
                                    let val = if self.lyric_input.trim().is_empty() {
                                        None
                                    } else {
                                        Some(self.lyric_input.clone())
                                    };
                                    backend.set_lyric(&addr, val);
                                }
                                if note.lyric.is_some()
                                    && ui
                                        .button("×")
                                        .on_hover_text("Clear lyric")
                                        .clicked()
                                {
                                    self.lyric_input.clear();
                                    backend.set_lyric(&addr, None);
                                }
                            });

                            // Grace note & Ottava
                            ui.horizontal(|ui| {
                                ui.label("Grace:");
                                let cur_grace = if !note.is_grace {
                                    "Off"
                                } else if note.grace_slash {
                                    "Acciacc."
                                } else {
                                    "Appogg."
                                };
                                egui::ComboBox::from_id_salt("insp_grace")
                                    .width(76.0)
                                    .selected_text(cur_grace)
                                    .show_ui(ui, |ui| {
                                        if ui
                                            .selectable_label(!note.is_grace, "Off")
                                            .clicked()
                                        {
                                            backend.set_grace(&addr, false, false);
                                        }
                                        if ui
                                            .selectable_label(
                                                note.is_grace && note.grace_slash,
                                                "Acciacc.",
                                            )
                                            .clicked()
                                        {
                                            backend.set_grace(&addr, true, true);
                                        }
                                        if ui
                                            .selectable_label(
                                                note.is_grace && !note.grace_slash,
                                                "Appogg.",
                                            )
                                            .clicked()
                                        {
                                            backend.set_grace(&addr, true, false);
                                        }
                                    });

                                ui.label("8va:");
                                let cur_ott = note.ottava_start;
                                let ott_label = match cur_ott {
                                    None => "None",
                                    Some(OttavaKind::Va8) => "8va",
                                    Some(OttavaKind::Vb8) => "8vb",
                                    Some(OttavaKind::Ma15) => "15ma",
                                    Some(OttavaKind::Mb15) => "15mb",
                                    _ => "8va",
                                };
                                egui::ComboBox::from_id_salt("insp_ottava")
                                    .width(62.0)
                                    .selected_text(ott_label)
                                    .show_ui(ui, |ui| {
                                        if ui.selectable_label(cur_ott.is_none(), "None").clicked() {
                                            backend.set_ottava(&addr, None, None);
                                        }
                                        for (kind, lbl) in [
                                            (OttavaKind::Va8, "8va"),
                                            (OttavaKind::Vb8, "8vb"),
                                            (OttavaKind::Ma15, "15ma"),
                                            (OttavaKind::Mb15, "15mb"),
                                        ] {
                                            if ui
                                                .selectable_label(cur_ott == Some(kind), lbl)
                                                .clicked()
                                            {
                                                backend.set_ottava(&addr, None, Some(kind));
                                            }
                                        }
                                    });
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
                            if ui
                                .button("Delete Note")
                                .on_hover_text("Delete selected note (Del)")
                                .clicked()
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
                                    .color(Theme::muted_text(ui.visuals())),
                            );
                        }
                    } else {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new("Click a note on the score to inspect or edit it.")
                                    .small()
                                    .color(Theme::muted_text(ui.visuals())),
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
                    ui.horizontal(|ui| {
                        ui.label("Bars / Line:");
                        let mut bpl = backend.bars_per_line();
                        if ui
                            .add(egui::DragValue::new(&mut bpl).range(1..=16))
                            .on_hover_text("Number of measures per system row (also used for PDF export)")
                            .changed()
                        {
                            backend.set_bars_per_line(bpl);
                        }
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "{part_count} part(s) · {measure_count} measure(s)"
                        ))
                        .small()
                        .color(Theme::muted_text(ui.visuals())),
                    );
                });

            ui.add_space(6.0);

            self.tablature_section(ui, backend);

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

                    ui.label("Add Instrument:");
                    let chosen = &INSTRUMENTS[self.new_instrument_idx.min(INSTRUMENTS.len() - 1)];
                    egui::ComboBox::from_id_salt("add_instrument")
                        .selected_text(crate::fonts::ui_text(chosen.name))
                        .width(ui.available_width() - 16.0)
                        .show_ui(ui, |ui| {
                            let mut family = "";
                            for (i, item) in INSTRUMENTS.iter().enumerate() {
                                if item.family != family {
                                    family = item.family;
                                    ui.label(
                                        egui::RichText::new(family)
                                            .small()
                                            .color(Theme::muted_text(ui.visuals())),
                                    );
                                }
                                ui.selectable_value(
                                    &mut self.new_instrument_idx,
                                    i,
                                    crate::fonts::ui_text(item.name),
                                );
                            }
                        });
                    if self.new_tab.is_none_or(|(id, _)| id != chosen.id) {
                        self.new_tab = TabOptions::for_preset(chosen.id).map(|t| (chosen.id, t));
                    }
                    if let Some((_, tab)) = &mut self.new_tab {
                        let id = egui::Id::unique("add_instrument_tuning");
                        tab_options(ui, id, tab, tunings_for(chosen.id));
                    }
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.new_part_name)
                                .hint_text("Name (optional)")
                                .desired_width(130.0),
                        );
                        if ui.button("Add").clicked()
                            && backend.add_instrument_with_tab(
                                chosen,
                                &self.new_part_name,
                                self.new_tab.map(|(_, tab)| tab),
                            )
                        {
                            self.new_part_name.clear();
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
                                m.volta.as_ref().map(|v| v.number),
                                m.navigation.clone(),
                            )
                        });
                    if let Some((bl_left, bl_right, sys_brk, page_brk, reh, volta_num, nav_mark)) =
                        meas_info
                    {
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
                            if reh.is_some()
                                && ui
                                    .button("×")
                                    .on_hover_text("Clear rehearsal mark")
                                    .clicked()
                            {
                                self.rehearsal_input.clear();
                                backend.set_rehearsal_mark(active_meas, None);
                            }
                        });

                        ui.horizontal(|ui| {
                            ui.label("Ending:");
                            let volta_lbl = match volta_num {
                                Some(n) => format!("{n}."),
                                None => "None".to_string(),
                            };
                            egui::ComboBox::from_id_salt("insp_volta")
                                .width(62.0)
                                .selected_text(volta_lbl)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(volta_num.is_none(), "None")
                                        .clicked()
                                    {
                                        backend.set_volta(active_meas, None);
                                    }
                                    for n in [1u8, 2u8] {
                                        if ui
                                            .selectable_label(volta_num == Some(n), format!("{n}."))
                                            .clicked()
                                        {
                                            backend.set_volta(active_meas, Some(n));
                                        }
                                    }
                                });

                            ui.label("Nav:");
                            let nav_lbl = nav_mark.as_deref().unwrap_or("None");
                            egui::ComboBox::from_id_salt("insp_nav")
                                .width(76.0)
                                .selected_text(nav_lbl)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(nav_mark.is_none(), "None")
                                        .clicked()
                                    {
                                        backend.set_navigation_mark(active_meas, None);
                                    }
                                    for (val, lbl) in [
                                        ("Segno", "Segno"),
                                        ("Coda", "Coda"),
                                        ("Fine", "Fine"),
                                        ("DalSegno", "D.S."),
                                        ("DaCapo", "D.C."),
                                    ] {
                                        if ui
                                            .selectable_label(
                                                nav_mark.as_deref() == Some(val),
                                                lbl,
                                            )
                                            .clicked()
                                        {
                                            backend.set_navigation_mark(
                                                active_meas,
                                                Some(val.to_string()),
                                            );
                                        }
                                    }
                                });
                        });

                        ui.horizontal(|ui| {
                            if ui
                                .button("Copy Measure")
                                .on_hover_text("Copy all voices in this measure")
                                .clicked()
                            {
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
                                if ui
                                    .button("Paste Measure")
                                    .on_hover_text("Replace this measure with the copied measure")
                                    .clicked()
                                {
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

                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                            if ui
                                .add(
                                    egui::Button::new("+ Bar After")
                                        .wrap_mode(egui::TextWrapMode::Extend),
                                )
                                .on_hover_text(format!(
                                    "Insert a new empty measure after bar {}",
                                    active_meas + 1
                                ))
                                .clicked()
                            {
                                backend.add_measure(active_meas);
                            }
                            if ui
                                .add(
                                    egui::Button::new("Clear Bar")
                                        .wrap_mode(egui::TextWrapMode::Extend),
                                )
                                .on_hover_text(format!(
                                    "Reset bar {} contents to whole rest",
                                    active_meas + 1
                                ))
                                .clicked()
                            {
                                backend.clear_voice_in_measures(
                                    active_part,
                                    active_staff,
                                    0,
                                    &[active_meas],
                                );
                            }
                            let can_delete = measure_count > 1;
                            ui.add_enabled_ui(can_delete, |ui| {
                                if ui
                                    .add(
                                        egui::Button::new("Delete Bar")
                                            .wrap_mode(egui::TextWrapMode::Extend),
                                    )
                                    .on_hover_text(format!(
                                        "Remove bar {} from all parts/staves (undoable with Ctrl+Z)",
                                        active_meas + 1
                                    ))
                                    .clicked()
                                {
                                    backend.delete_measure_by_index(active_meas);
                                }
                            });
                        });
                    }
                });

            ui.add_space(6.0);

            // Score Metadata (Title, Subtitle, Composer, Lyricist, Copyright)
            let rev = backend.score_revision();
            if !self.meta_dirty
                && (self.meta_revision != rev || (rev == 0 && self.meta_title.is_empty()))
            {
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
                    let mut submit = false;
                    ui.horizontal(|ui| {
                        ui.label("Title:");
                        let r = ui.text_edit_singleline(&mut self.meta_title);
                        if r.changed() {
                            self.meta_dirty = true;
                        }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Subtitle:");
                        let r = ui.text_edit_singleline(&mut self.meta_subtitle);
                        if r.changed() {
                            self.meta_dirty = true;
                        }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Composer:");
                        let r = ui.text_edit_singleline(&mut self.meta_composer);
                        if r.changed() {
                            self.meta_dirty = true;
                        }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Lyricist:");
                        let r = ui.text_edit_singleline(&mut self.meta_lyricist);
                        if r.changed() {
                            self.meta_dirty = true;
                        }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Copyright:");
                        let r = ui.text_edit_singleline(&mut self.meta_copyright);
                        if r.changed() {
                            self.meta_dirty = true;
                        }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }
                    });
                    let apply_label = if self.meta_dirty {
                        "Apply Metadata *"
                    } else {
                        "Apply Metadata"
                    };
                    if (ui.button(apply_label).clicked() || submit)
                        && backend.set_metadata(
                            Some(self.meta_title.clone()),
                            Some(self.meta_subtitle.clone()),
                            Some(self.meta_composer.clone()),
                            Some(self.meta_lyricist.clone()),
                            Some(self.meta_copyright.clone()),
                        )
                    {
                        self.meta_dirty = false;
                        self.meta_revision = backend.score_revision();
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
