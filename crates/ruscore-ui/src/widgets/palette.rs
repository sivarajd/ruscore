use crate::fonts::smufl;
use crate::icons::{icon_button, icon_text_button, inline_icon, paint_icon, smufl_button, Icon};
use crate::{Backend, Theme};
use ruscore_core::{Articulation, Clef, Duration, Dynamic, NoteAddr, Step};

/// Actions triggered from the MuseScore-style Note Input toolbar.
#[derive(Default)]
pub struct NoteInputToolbarActions {
    pub add_note: bool,
    pub toggle_tie: bool,
    pub delete_selected: bool,
    pub duration_changed: Option<(Duration, u8)>,
}

/// MuseScore-style Note Input state + Note Input toolbar + left Palettes panel.
pub struct Palette {
    pub note_input_active: bool,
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

    /// Top Note Input toolbar with vector-painted notation glyphs.
    pub fn note_input_bar(
        &mut self,
        ui: &mut egui::Ui,
        has_selection: bool,
    ) -> NoteInputToolbarActions {
        let mut actions = NoteInputToolbarActions::default();

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;

            if icon_button(
                ui,
                Icon::NoteInput,
                32.0,
                self.note_input_active,
                true,
                "Toggle Note Input mode (N)",
            )
            .clicked()
            {
                self.note_input_active = !self.note_input_active;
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
                if icon_button(ui, icon, 32.0, selected, true, tip).clicked() {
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
                32.0,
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
                if icon_button(ui, icon, 30.0, self.accidental == alt, true, tip).clicked() {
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

            if icon_text_button(
                ui,
                Icon::Delete,
                "Del",
                false,
                has_selection,
                "Delete selected note (Delete / Backspace)",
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
        });

        actions
    }

    /// Left MuseScore-style Palettes panel (F9).
    pub fn palettes_panel(
        &mut self,
        ui: &mut egui::Ui,
        backend: &mut Backend,
        selected: Option<&NoteAddr>,
    ) {
        ui.heading("Palettes");
        ui.add(
            egui::Label::new(
                egui::RichText::new("Click to apply to score or selection")
                    .small()
                    .color(Theme::MUTED_TEXT),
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

                    ui.horizontal_wrapped(|ui| {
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
                                egui::vec2(34.0, 34.0),
                                20.0,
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
                        ui.label(egui::RichText::new("BPM").small().color(Theme::MUTED_TEXT));
                    });
                    ui.horizontal_wrapped(|ui| {
                        for (name, val) in [
                            ("Largo", 60),
                            ("Andante", 84),
                            ("Moderato", 108),
                            ("Allegro", 132),
                            ("Presto", 168),
                        ] {
                            if ui.button(name).clicked() {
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
                        let enabled = selected.is_some();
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
                                if let Some(addr) = selected {
                                    backend.set_dynamic(addr, Some(dyn_val));
                                }
                            }
                        }
                        if ui
                            .add_enabled(enabled, egui::Button::new("Clear"))
                            .on_hover_text("Remove dynamic from selected note")
                            .clicked()
                        {
                            if let Some(addr) = selected {
                                backend.set_dynamic(addr, None);
                            }
                        }
                    });
                });

            // Articulations
            egui::CollapsingHeader::new("Articulations")
                .default_open(true)
                .show(ui, |ui| {
                    let enabled = selected.is_some();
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
                                if let Some(addr) = selected {
                                    backend.toggle_articulation(addr, art);
                                }
                            }
                        }
                    });
                });
        });
    }

    /// Legacy compact UI wrapper.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        self.note_input_bar(ui, false).add_note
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
    let w = if acc.is_some() { 34.0 } else { 26.0 };
    let h = 24.0;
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
        let total_w = galley.size().x + 11.0;
        let x0 = rect.center().x - total_w * 0.5;
        ui.painter().galley(
            egui::pos2(x0, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(x0 + total_w - 5.0, rect.center().y - 1.0),
            egui::vec2(11.0, 13.0),
        );
        paint_icon(ui.painter(), icon_rect, icon, fg);
    } else {
        let pos = egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(pos, galley, fg);
    }

    response.on_hover_text(tooltip)
}
