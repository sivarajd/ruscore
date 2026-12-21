use crate::fonts::smufl;
use crate::icons::{icon_button, icon_text_button, inline_icon, smufl_button, Icon};
use crate::{Backend, Theme};
use ruscore_core::{Articulation, Clef, Duration, Dynamic, HairpinKind, NoteAddr, Step};

/// Actions triggered from the MuseScore-style Note Input toolbar.
#[derive(Default)]
pub struct NoteInputToolbarActions {
    pub add_note: bool,
    pub toggle_tie: bool,
    pub beam_join: bool,
    pub beam_break: bool,
    pub beam_auto: bool,
    pub delete_selected: bool,
    pub duration_changed: Option<(Duration, u8)>,
    pub toggle_insert_mode: bool,
    pub set_voice: Option<usize>,
    pub clear_voice_selection: bool,
    pub clear_voice_all: bool,
    pub hide_empty_rests: bool,
    pub toggle_filter: bool,
    pub toggle_piano: bool,
    pub toggle_slur: bool,
    pub toggle_triplet: bool,
}

/// MuseScore-style Note Input state + Note Input toolbar + left Palettes panel.
pub struct Palette {
    pub note_input_active: bool,
    pub insert_mode: bool,
    pub active_voice: usize,
    step: Step,
    octave: i8,
    accidental: i8, // -1 flat, 0 natural, 1 sharp
    duration: Duration,
    dot_count: u8,
    is_rest: bool,
    target_part: usize,
    target_staff: usize,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            note_input_active: false,
            insert_mode: false,
            active_voice: 0,
            step: Step::C,
            octave: 4,
            accidental: 0,
            duration: Duration::Quarter,
            dot_count: 0,
            is_rest: false,
            target_part: 0,
            target_staff: 0,
        }
    }
}

impl Palette {
    pub fn new() -> Self {
        Self::default()
    }

    /// Top Note Input toolbar with vector-painted / Leland SMuFL glyphs,
    /// Insert/Overwrite toggle (`I`), Voice selector (`V1–V4`), and Filter toggle (`F6`).
    pub fn note_input_bar(
        &mut self,
        ui: &mut egui::Ui,
        has_selection: bool,
        filter_active: bool,
    ) -> NoteInputToolbarActions {
        let mut actions = NoteInputToolbarActions::default();

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;

            if icon_button(
                ui,
                Icon::NoteInput,
                28.0,
                self.note_input_active,
                true,
                "Toggle Note Input mode (N)",
            )
            .clicked()
            {
                self.note_input_active = !self.note_input_active;
            }

            let ins_label = if self.insert_mode { "INS" } else { "OVR" };
            let ins_tip = if self.insert_mode {
                "Insert Mode (I): pushes downstream notes across bars with auto-ties"
            } else {
                "Overwrite Mode (I): replaces beats in place without losing later notes"
            };
            let ins_btn = egui::Button::new(
                egui::RichText::new(ins_label)
                    .small()
                    .strong()
                    .color(if self.insert_mode {
                        egui::Color32::WHITE
                    } else {
                        Theme::muted_text(ui.visuals())
                    }),
            )
            .fill(if self.insert_mode {
                Theme::INSERT
            } else {
                egui::Color32::TRANSPARENT
            })
            .min_size(egui::vec2(38.0, 28.0));
            if ui.add(ins_btn).on_hover_text(ins_tip).clicked() {
                actions.toggle_insert_mode = true;
            }

            ui.separator();

            // MuseScore standard duration keys: 1=64th .. 7=Whole
            let durations = [
                (Duration::SixtyFourth, Icon::Note64th, "64th note (1)"),
                (Duration::ThirtySecond, Icon::Note32nd, "32nd note (2)"),
                (Duration::Sixteenth, Icon::Note16th, "16th note (3)"),
                (Duration::Eighth, Icon::NoteEighth, "Eighth note (4)"),
                (Duration::Quarter, Icon::NoteQuarter, "Quarter note (5)"),
                (Duration::Half, Icon::NoteHalf, "Half note (6)"),
                (Duration::Whole, Icon::NoteWhole, "Whole note (7)"),
            ];

            for (dur, icon, tip) in durations {
                let selected = self.duration == dur;
                if icon_button(ui, icon, 28.0, selected, true, tip).clicked() {
                    self.duration = dur.clone();
                    if has_selection && !self.note_input_active {
                        actions.duration_changed = Some((dur, self.dot_count));
                    }
                }
            }

            if icon_button(
                ui,
                Icon::Dot,
                28.0,
                self.dot_count > 0,
                true,
                "Augmentation dot (.)",
            )
            .clicked()
            {
                self.dot_count = if self.dot_count == 0 { 1 } else { 0 };
                if has_selection && !self.note_input_active {
                    actions.duration_changed = Some((self.duration.clone(), self.dot_count));
                }
            }

            ui.separator();

            if icon_button(
                ui,
                Icon::Rest,
                28.0,
                self.is_rest,
                true,
                "Rest mode (0)",
            )
            .clicked()
            {
                self.is_rest = !self.is_rest;
            }

            for (alt, icon, tip) in [
                (-1i8, Icon::Flat, "Flat (-)"),
                (0i8, Icon::Natural, "Natural (=)"),
                (1i8, Icon::Sharp, "Sharp (+)"),
            ] {
                if icon_button(ui, icon, 28.0, self.accidental == alt, true, tip).clicked() {
                    self.accidental = alt;
                }
            }

            if icon_text_button(
                ui,
                Icon::Tie,
                "Tie",
                false,
                has_selection,
                "Toggle tie on selected note (T)",
            )
            .clicked()
                && has_selection
            {
                actions.toggle_tie = true;
            }

            ui.add_enabled_ui(has_selection, |ui| {
                if ui
                    .add(egui::Button::new("Slur").min_size(egui::vec2(38.0, 26.0)))
                    .on_hover_text("Toggle slur on selected range or next note (S)")
                    .clicked()
                {
                    actions.toggle_slur = true;
                }
                if ui
                    .add(egui::Button::new("3:2").min_size(egui::vec2(34.0, 26.0)))
                    .on_hover_text("Toggle triplet on selected note(s) (Ctrl+3)")
                    .clicked()
                {
                    actions.toggle_triplet = true;
                }
            });

            ui.add_enabled_ui(has_selection, |ui| {
                ui.menu_button("Beam", |ui| {
                    if ui
                        .button("Join Selected")
                        .on_hover_text("Connect selected 8th/16th notes under one beam (e.g. CDE)")
                        .clicked()
                    {
                        actions.beam_join = true;
                        ui.close();
                    }
                    if ui
                        .button("Start New Beam Here")
                        .on_hover_text("Break previous beam and begin a new group at selected note")
                        .clicked()
                    {
                        actions.beam_break = true;
                        ui.close();
                    }
                    if ui
                        .button("Reset to Auto")
                        .on_hover_text("Restore automatic beat-based beaming")
                        .clicked()
                    {
                        actions.beam_auto = true;
                        ui.close();
                    }
                });
            });

            if icon_text_button(
                ui,
                Icon::Delete,
                "Del",
                false,
                has_selection,
                "Delete current note (Del) • Previous note (Backspace). In OVR: rest; in INS: remove & shift left",
            )
            .clicked()
                && has_selection
            {
                actions.delete_selected = true;
            }

            ui.separator();

            egui::ComboBox::from_id_salt("note_input_step")
                .width(42.0)
                .selected_text(format!("{}", self.step.to_char()))
                .show_ui(ui, |ui| {
                    for s in [
                        Step::C,
                        Step::D,
                        Step::E,
                        Step::F,
                        Step::G,
                        Step::A,
                        Step::B,
                    ] {
                        ui.selectable_value(&mut self.step, s.clone(), format!("{}", s.to_char()));
                    }
                });

            ui.add(
                egui::DragValue::new(&mut self.octave)
                    .range(0..=8)
                    .prefix("Oct "),
            )
            .on_hover_text("Octave (Ctrl+Up / Ctrl+Down)");

            if ui
                .button("+ Note")
                .on_hover_text("Insert note with current settings (or press A-G in Note Input mode)")
                .clicked()
            {
                actions.add_note = true;
            }

            ui.separator();

            // Voice selector (V1–V4)
            for v in 0..4 {
                let selected = self.active_voice == v;
                let tip = format!("Voice {} (Ctrl+Alt+{})", v + 1, v + 1);
                let btn = egui::Button::new(format!("V{}", v + 1))
                    .selected(selected)
                    .min_size(egui::vec2(28.0, 26.0));
                if ui.add(btn).on_hover_text(tip).clicked() {
                    actions.set_voice = Some(v);
                }
            }
            let v_num = self.active_voice + 1;
            ui.menu_button(format!("V{v_num} Actions"), |ui| {
                if ui
                    .button(format!("Clear V{v_num} in selected bar(s)"))
                    .clicked()
                {
                    actions.clear_voice_selection = true;
                    ui.close();
                }
                if ui
                    .button(format!("Clear V{v_num} in entire staff"))
                    .clicked()
                {
                    actions.clear_voice_all = true;
                    ui.close();
                }
                ui.separator();
                if ui
                    .button(format!("Hide unused rests in V{v_num}"))
                    .clicked()
                {
                    actions.hide_empty_rests = true;
                    ui.close();
                }
            });

            ui.separator();

            let filter_label = if filter_active { "Filter*" } else { "Filter" };
            let filter_btn = egui::Button::new(filter_label).selected(filter_active);
            if ui
                .add(filter_btn)
                .on_hover_text("Toggle Selection Filter panel (F6)")
                .clicked()
            {
                actions.toggle_filter = true;
            }
            if ui
                .add(egui::Button::new("Piano").min_size(egui::vec2(42.0, 26.0)))
                .on_hover_text("Toggle on-screen virtual piano (P)")
                .clicked()
            {
                actions.toggle_piano = true;
            }
        });

        actions
    }

    /// Left MuseScore-style Palettes panel (F9).
    pub fn palettes_panel(
        &mut self,
        ui: &mut egui::Ui,
        backend: &mut Backend,
        selected: &[NoteAddr],
    ) {
        ui.heading("Palettes");
        ui.add(
            egui::Label::new(
                egui::RichText::new("Click to apply to score or selection")
                    .small()
                    .color(Theme::muted_text(ui.visuals())),
            )
            .wrap(),
        );
        ui.add_space(4.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            // Clefs
            egui::CollapsingHeader::new("Clefs")
                .default_open(true)
                .show(ui, |ui| {
                    let part_count = backend.score().parts.len().max(1);
                    self.target_part = self.target_part.min(part_count - 1);
                    let staff_count = backend
                        .score()
                        .parts
                        .get(self.target_part)
                        .map_or(1, |p| p.staves.len().max(1));
                    self.target_staff = self.target_staff.min(staff_count - 1);

                    if part_count > 1 || staff_count > 1 {
                        ui.horizontal(|ui| {
                            ui.label("Target:");
                            ui.add(
                                egui::DragValue::new(&mut self.target_part)
                                    .range(0..=part_count - 1)
                                    .prefix("P"),
                            );
                            ui.add(
                                egui::DragValue::new(&mut self.target_staff)
                                    .range(0..=staff_count - 1)
                                    .prefix("S"),
                            );
                        });
                    }

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (clef, glyph, tip) in [
                            (Clef::Treble, smufl::G_CLEF, "Treble clef"),
                            (Clef::Bass, smufl::F_CLEF, "Bass clef"),
                            (Clef::Alto, smufl::C_CLEF, "Alto clef"),
                            (Clef::Tenor, smufl::C_CLEF, "Tenor clef"),
                            (Clef::Percussion, smufl::PERCUSSION_CLEF, "Percussion clef"),
                        ] {
                            let label_tip = tip;
                            if smufl_button(
                                ui,
                                glyph,
                                egui::vec2(30.0, 30.0),
                                18.0,
                                false,
                                true,
                                label_tip,
                            )
                            .clicked()
                            {
                                backend.set_clef(self.target_part, self.target_staff, clef);
                            }
                        }
                    });
                });

            // Time signatures
            egui::CollapsingHeader::new("Time Signatures")
                .default_open(true)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (n, d) in [(4, 4), (3, 4), (2, 4), (6, 8), (2, 2), (5, 4), (7, 8)] {
                            if ui.button(format!("{n}/{d}")).clicked() {
                                backend.set_time_signature(n, d);
                            }
                        }
                    });
                });

            // Key signatures (painted flat/sharp icons avoid missing-glyph tofu)
            egui::CollapsingHeader::new("Key Signatures")
                .default_open(true)
                .show(ui, |ui| {
                    let current_fifths = backend.score().settings.key_signature.fifths;
                    ui.horizontal_wrapped(|ui| {
                        for (fifths, letter, acc) in [
                            (-4, "A", Some(Icon::Flat)),
                            (-3, "E", Some(Icon::Flat)),
                            (-2, "B", Some(Icon::Flat)),
                            (-1, "F", None),
                            (0, "C", None),
                            (1, "G", None),
                            (2, "D", None),
                            (3, "A", None),
                            (4, "E", None),
                        ] {
                            let tip = match fifths {
                                0 => "C major (0 sharps/flats)".to_string(),
                                n if n > 0 => format!("{letter} major ({n} sharp(s))"),
                                n => format!("{letter}b major ({} flat(s))", -n),
                            };
                            if key_button(ui, letter, acc, current_fifths == fifths, &tip).clicked() {
                                backend.set_key_signature(fifths);
                            }
                        }
                    });
                });

            // Tempo (painted quarter-note icon avoids missing-glyph tofu)
            egui::CollapsingHeader::new("Tempo")
                .default_open(true)
                .show(ui, |ui| {
                    let mut bpm = backend.score().settings.tempo_bpm;
                    ui.horizontal(|ui| {
                        inline_icon(ui, Icon::NoteQuarter, 16.0, ui.visuals().text_color());
                        ui.label("=");
                        if ui
                            .add(egui::DragValue::new(&mut bpm).range(20..=300).speed(1))
                            .changed()
                        {
                            backend.set_tempo(bpm);
                        }
                        ui.label(egui::RichText::new("BPM").small().color(Theme::muted_text(ui.visuals())));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                        for (name, val) in [
                            ("Largo", 60),
                            ("Andante", 84),
                            ("Moderato", 108),
                            ("Allegro", 132),
                            ("Presto", 168),
                        ] {
                            if ui
                                .button(egui::RichText::new(name).small())
                                .on_hover_text(format!("Set tempo to {val} BPM"))
                                .clicked()
                            {
                                backend.set_tempo(val);
                            }
                        }
                    });
                });

            // Dynamics
            egui::CollapsingHeader::new("Dynamics")
                .default_open(true)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let enabled = !selected.is_empty();
                        for (dyn_val, glyph, tip) in [
                            (Dynamic::Pp, smufl::DYN_PP, "Pianissimo (pp)"),
                            (Dynamic::P, smufl::DYN_P, "Piano (p)"),
                            (Dynamic::Mp, smufl::DYN_MP, "Mezzo-piano (mp)"),
                            (Dynamic::Mf, smufl::DYN_MF, "Mezzo-forte (mf)"),
                            (Dynamic::F, smufl::DYN_F, "Forte (f)"),
                            (Dynamic::Ff, smufl::DYN_FF, "Fortissimo (ff)"),
                        ] {
                            if smufl_button(
                                ui,
                                glyph,
                                egui::vec2(32.0, 26.0),
                                18.0,
                                false,
                                enabled,
                                tip,
                            )
                            .clicked()
                            {
                                backend.set_notes_dynamic(selected, Some(dyn_val));
                            }
                        }
                        if ui
                            .add_enabled(enabled, egui::Button::new("Clear"))
                            .on_hover_text("Remove dynamic from selected note(s)")
                            .clicked()
                        {
                            backend.set_notes_dynamic(selected, None);
                        }
                    });
                    ui.horizontal(|ui| {
                        let enabled = !selected.is_empty();
                        for (kind, label, tip) in [
                            (
                                HairpinKind::Crescendo,
                                "Cresc. <",
                                "Add crescendo hairpin across selection",
                            ),
                            (
                                HairpinKind::Decrescendo,
                                "Dim. >",
                                "Add decrescendo hairpin across selection",
                            ),
                        ] {
                            if ui
                                .add_enabled(enabled, egui::Button::new(label))
                                .on_hover_text(tip)
                                .clicked()
                            {
                                let first = &selected[0];
                                let last_in_meas = selected
                                    .iter()
                                    .filter(|a| {
                                        a.part == first.part
                                            && a.staff == first.staff
                                            && a.measure == first.measure
                                            && a.voice == first.voice
                                    })
                                    .map(|a| a.note)
                                    .max()
                                    .unwrap_or(first.note);
                                let max_note = backend
                                    .score()
                                    .parts
                                    .get(first.part)
                                    .and_then(|p| p.staves.get(first.staff))
                                    .and_then(|s| s.measures.get(first.measure))
                                    .and_then(|m| m.voices.get(first.voice))
                                    .map(|v| v.len().saturating_sub(1))
                                    .unwrap_or(last_in_meas);
                                let end_note = if last_in_meas == first.note && first.note < max_note
                                {
                                    first.note + 1
                                } else {
                                    last_in_meas
                                };
                                backend.add_hairpin(
                                    first.part,
                                    first.staff,
                                    first.measure,
                                    first.voice,
                                    first.note,
                                    end_note,
                                    kind,
                                );
                            }
                        }
                    });
                });

            // Articulations
            egui::CollapsingHeader::new("Articulations")
                .default_open(true)
                .show(ui, |ui| {
                    let enabled = !selected.is_empty();
                    ui.horizontal_wrapped(|ui| {
                        for (art, glyph, tip) in [
                            (Articulation::Staccato, smufl::STACCATO, "Staccato"),
                            (Articulation::Accent, smufl::ACCENT, "Accent"),
                            (Articulation::Tenuto, smufl::TENUTO, "Tenuto"),
                            (Articulation::Marcato, smufl::MARCATO, "Marcato"),
                            (Articulation::Fermata, smufl::FERMATA, "Fermata"),
                        ] {
                            if smufl_button(
                                ui,
                                glyph,
                                egui::vec2(30.0, 28.0),
                                20.0,
                                false,
                                enabled,
                                tip,
                            )
                            .clicked()
                            {
                                backend.toggle_notes_articulation(selected, art);
                            }
                        }
                    });
                });

            let target_measure = selected.first().map_or(0, |a| a.measure);

            // Barlines
            egui::CollapsingHeader::new("Barlines")
                .default_open(false)
                .show(ui, |ui| {
                    use ruscore_core::Barline;
                    ui.horizontal_wrapped(|ui| {
                        for (label, side, barline, tip) in [
                            ("Normal", "right", Barline::Normal, "Normal single barline"),
                            ("Double", "right", Barline::Double, "Double barline"),
                            ("Final", "right", Barline::Final, "Final barline"),
                            ("|: Start", "left", Barline::RepeatStart, "Start repeat barline"),
                            (":| End", "right", Barline::RepeatEnd, "End repeat barline"),
                            (":|: Both", "right", Barline::RepeatBoth, "Double repeat barline"),
                        ] {
                            if ui
                                .button(label)
                                .on_hover_text(format!("{tip} (bar {})", target_measure + 1))
                                .clicked()
                            {
                                backend.set_barline(target_measure, side, barline);
                            }
                        }
                    });
                });

            // Layout & Breaks
            egui::CollapsingHeader::new("Layout & Breaks")
                .default_open(false)
                .show(ui, |ui| {
                    let (sys_break, page_break) = backend
                        .score()
                        .parts
                        .first()
                        .and_then(|p| p.staves.first())
                        .and_then(|s| s.measures.get(target_measure))
                        .map_or((false, false), |m| (m.system_break, m.page_break));
                    ui.horizontal(|ui| {
                        ui.label("Bars / Line:");
                        let mut bpl = backend.bars_per_line();
                        if ui
                            .add(egui::DragValue::new(&mut bpl).range(1..=16))
                            .on_hover_text("Number of measures per system row")
                            .changed()
                        {
                            backend.set_bars_per_line(bpl);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .selectable_label(sys_break, "System Break")
                            .on_hover_text(format!(
                                "Toggle system break after bar {} (Enter)",
                                target_measure + 1
                            ))
                            .clicked()
                        {
                            backend.set_system_break(target_measure, !sys_break);
                        }
                        if ui
                            .selectable_label(page_break, "Page Break")
                            .on_hover_text(format!(
                                "Toggle page break after bar {} (Ctrl+Enter)",
                                target_measure + 1
                            ))
                            .clicked()
                        {
                            backend.set_page_break(target_measure, !page_break);
                        }
                    });
                });
        });
    }

    /// Legacy compact UI wrapper.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        self.note_input_bar(ui, false, false).add_note
    }

    pub fn params(&self) -> (Step, i8, i8, Duration, u8, bool) {
        (
            self.step.clone(),
            self.octave,
            self.accidental,
            self.duration.clone(),
            self.dot_count,
            self.is_rest,
        )
    }

    pub fn set_step(&mut self, step: Step) {
        self.step = step;
    }

    pub fn set_duration(&mut self, duration: Duration) {
        self.duration = duration;
    }

    pub fn set_accidental(&mut self, alter: i8) {
        self.accidental = alter.clamp(-2, 2);
    }

    pub fn toggle_dot(&mut self) {
        self.dot_count = if self.dot_count == 0 { 1 } else { 0 };
    }

    pub fn toggle_rest(&mut self) {
        self.is_rest = !self.is_rest;
    }

    pub fn shift_octave(&mut self, delta: i8) {
        self.octave = (self.octave + delta).clamp(0, 8);
    }
}

/// Key signature button that paints a crisp vector accidental after the letter.
fn key_button(
    ui: &mut egui::Ui,
    letter: &str,
    acc: Option<Icon>,
    selected: bool,
    tooltip: &str,
) -> egui::Response {
    let w = if acc.is_some() { 38.0 } else { 28.0 };
    let h = 26.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    let visuals = ui.style().interact_selectable(&response, selected);
    let bg = if selected {
        Theme::ACCENT
    } else {
        visuals.bg_fill
    };
    let fg = if selected {
        egui::Color32::WHITE
    } else {
        visuals.fg_stroke.color
    };
    ui.painter().rect(
        rect,
        visuals.corner_radius,
        bg,
        visuals.bg_stroke,
        egui::StrokeKind::Inside,
    );

    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(letter.to_string(), font_id, fg);
    if let Some(icon) = acc {
        let glyph = match icon {
            Icon::Flat => smufl::FLAT,
            Icon::Sharp => smufl::SHARP,
            _ => smufl::NATURAL,
        };
        let acc_w = 10.0;
        let gap = 2.0;
        let total_w = galley.size().x + gap + acc_w;
        let x0 = rect.center().x - total_w * 0.5;
        ui.painter().galley(
            egui::pos2(x0, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
        let acc_font = egui::FontId::new(
            17.5,
            egui::FontFamily::Name(crate::fonts::MUSIC_FONT_FAMILY.into()),
        );
        ui.painter().text(
            egui::pos2(x0 + total_w - acc_w * 0.5, rect.center().y - 1.0),
            egui::Align2::CENTER_CENTER,
            glyph,
            acc_font,
            fg,
        );
    } else {
        let pos = egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(pos, galley, fg);
    }

    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, selected, tooltip)
    });
    response.on_hover_text(tooltip)
}
