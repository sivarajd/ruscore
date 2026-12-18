use crate::Backend;
use crate::widgets::inspector::Inspector;
use crate::widgets::palette::Palette;
use crate::widgets::score_view::ScoreView;

/// Editor page (Phase 3, item 14): main score editor layout with palette, score view, and inspector.
pub struct EditorPage {
    palette: Palette,
    inspector: Inspector,
    score_view: ScoreView,
    /// Last click position that was processed for note placement (to avoid duplicate placement).
    last_placement_click: Option<egui::Pos2>,
}

impl EditorPage {
    pub fn new() -> Self {
            Self {
                palette: Palette::new(),
                inspector: Inspector::new(),
                score_view: ScoreView::new(),
                last_placement_click: None,
            }
    }

    /// Returns a reference to the score view.
    pub fn score_view(&self) -> &ScoreView {
        &self.score_view
    }
    /// Returns `true` if the score was modified.
    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &mut Backend) -> bool {
        let mut score_changed = false;

        // Read score settings for property controls (primitive Copy types).
        let (ts_num, ts_den, key_fifths, tempo_bpm) = {
            let score = backend.app().score();
            (
                score.settings.time_signature.numerator,
                score.settings.time_signature.denominator,
                score.settings.key_signature.fifths,
                score.settings.tempo_bpm,
            )
        };

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                // Phase 6 item 23: score properties (time signature, key signature, tempo).
                ui.collapsing("Score Properties", |ui| {
                    // Time signature
                    ui.horizontal(|ui| {
                        ui.label("Time Sig:");
                        let mut num = ts_num;
                        let mut den = ts_den;
                        if ui.add(egui::DragValue::new(&mut num).range(1..=32)).changed() {
                            backend.set_time_signature(num, den);
                            score_changed = true;
                        }
                        ui.label("/");
                        if ui.add(egui::DragValue::new(&mut den).range(1..=32)).changed() {
                            backend.set_time_signature(num, den);
                            score_changed = true;
                        }
                    });

                    // Key signature
                    ui.horizontal(|ui| {
                        ui.label("Key (fifths):");
                        let mut fifths = key_fifths;
                        if ui
                            .add(egui::DragValue::new(&mut fifths).range(-7..=7).speed(1))
                            .changed()
                        {
                            backend.set_key_signature(fifths);
                            score_changed = true;
                        }
                    });

                    // Tempo
                    ui.horizontal(|ui| {
                        ui.label("Tempo (BPM):");
                        let mut bpm = tempo_bpm;
                        if ui
                            .add(egui::DragValue::new(&mut bpm).range(1..=300).speed(1))
                            .changed()
                        {
                            backend.set_tempo(bpm);
                            score_changed = true;
                        }
                    });
                });

                // Phase 6 item 24: add/delete part, staff, measure.
                ui.collapsing("Structure", |ui| {
                    // Add Part
                    ui.horizontal(|ui| {
                        ui.label("Add Part:");
                        let mut part_name = String::new();
                        ui.add(egui::TextEdit::singleline(&mut part_name).hint_text("name"));
                        if ui.button("Add").clicked() && !part_name.is_empty() {
                            backend.add_part(&part_name, &part_name, vec!["Treble".to_string()]);
                            score_changed = true;
                        }
                    });

                    // Delete Part
                    ui.horizontal(|ui| {
                        ui.label("Delete Part:");
                        let mut del_part = 0usize;
                        ui.add(egui::DragValue::new(&mut del_part).range(0..=1000).speed(1));
                        if ui.button("Del").clicked() {
                            backend.delete_part(del_part);
                            score_changed = true;
                        }
                    });

                    // Add Staff
                    ui.horizontal(|ui| {
                        ui.label("Add Staff:");
                        let mut staff_part = 0usize;
                        ui.add(egui::DragValue::new(&mut staff_part).range(0..=1000).speed(1));
                        if ui.button("Add").clicked() {
                            backend.add_staff(staff_part, ruscore_core::Clef::Treble);
                            score_changed = true;
                        }
                    });

                    // Delete Staff
                    ui.horizontal(|ui| {
                        ui.label("Delete Staff:");
                        let mut ds_part = 0usize;
                        let mut ds_staff = 0usize;
                        ui.add(egui::DragValue::new(&mut ds_part).range(0..=1000).speed(1));
                        ui.add(egui::DragValue::new(&mut ds_staff).range(0..=1000).speed(1));
                        if ui.button("Del").clicked() {
                            backend.delete_staff(ds_part, ds_staff);
                            score_changed = true;
                        }
                    });

                    // Add Measure
                    ui.horizontal(|ui| {
                        ui.label("Add Measure After:");
                        let mut add_meas = 0usize;
                        ui.add(egui::DragValue::new(&mut add_meas).range(0..=1000).speed(1));
                        if ui.button("Add").clicked() {
                            backend.add_measure(add_meas);
                            score_changed = true;
                        }
                    });

                    // Delete Measure
                    ui.horizontal(|ui| {
                        ui.label("Delete Measure:");
                        let mut del_meas = 0usize;
                        ui.add(egui::DragValue::new(&mut del_meas).range(0..=1000).speed(1));
                        if ui.button("Del").clicked() {
                            backend.delete_measure_by_index(del_meas);
                            score_changed = true;
                        }
                    });

                    // Phase 6 item 25: clef and transposition.
                    ui.separator();

                    // Set Clef
                    ui.horizontal(|ui| {
                        ui.label("Set Clef:");
                        let mut c_part = 0usize;
                        let mut c_staff = 0usize;
                        ui.add(egui::DragValue::new(&mut c_part).range(0..=1000).speed(1));
                        ui.add(egui::DragValue::new(&mut c_staff).range(0..=1000).speed(1));
                        let mut clef_index = 0;
                        let clef_names = ["Treble", "Bass", "Alto", "Tenor", "Percussion"];
                        egui::ComboBox::new("clef_select", "Clef")
                            .selected_text(clef_names[clef_index])
                            .show_ui(ui, |ui| {
                                for (i, name) in clef_names.iter().enumerate() {
                                    if ui.selectable_label(i == clef_index, *name).clicked() {
                                        clef_index = i;
                                    }
                                }
                            });
                        let clef = match clef_index {
                            0 => ruscore_core::Clef::Treble,
                            1 => ruscore_core::Clef::Bass,
                            2 => ruscore_core::Clef::Alto,
                            3 => ruscore_core::Clef::Tenor,
                            _ => ruscore_core::Clef::Percussion,
                        };
                        if ui.button("Set").clicked() {
                            backend.set_clef(c_part, c_staff, clef);
                            score_changed = true;
                        }
                    });

                    // Set Transpose
                    ui.horizontal(|ui| {
                        ui.label("Transpose (semitones):");
                        let mut t_part = 0usize;
                        let mut t_staff = 0usize;
                        let mut t_semi = 0i8;
                        ui.add(egui::DragValue::new(&mut t_part).range(0..=1000).speed(1));
                        ui.add(egui::DragValue::new(&mut t_staff).range(0..=1000).speed(1));
                        ui.add(egui::DragValue::new(&mut t_semi).range(-24..=24).speed(1));
                        if ui.button("Set").clicked() {
                            backend.set_transpose(t_part, t_staff, t_semi);
                            score_changed = true;
                        }
                    });
                });

                ui.add_space(8.0);

                ui.label("Palette:");
                let add_clicked = self.palette.ui(ui);
                if add_clicked {
                    self.add_note_command(backend, None);
                    score_changed = true;
                }
                self.score_view.ui(ui, backend);

                // Phase 5 item 19: click on staff to place note.
                if let Some(click_pos) = self.score_view.click_svg_pos() {
                    if click_pos != self.last_placement_click.unwrap_or_default() {
                        self.last_placement_click = Some(click_pos);
                        self.place_note_at_click(click_pos, backend);
                        score_changed = true;
                    }
                }
            });
            ui.vertical(|ui| {
                self.inspector.set_selected(self.score_view.selected.clone());
                self.inspector.ui(ui);
            });
        });

        score_changed
    }

    /// Set whether the editor page is visible (used for resetting click state when hidden).
    pub fn set_visible(&mut self, _visible: bool) {}

    /// Add a note at the given SVG position (pitch estimated from Y, duration from palette).
    fn place_note_at_click(&mut self, click_pos: egui::Pos2, backend: &mut Backend) {
        let center_y = self.score_view.svg_size().y / 2.0;
        let step_size = 14.0;
        let steps_from_center = ((center_y - click_pos.y) / step_size).round() as i32;

        let step_names = [
            ruscore_core::Step::C,
            ruscore_core::Step::D,
            ruscore_core::Step::E,
            ruscore_core::Step::F,
            ruscore_core::Step::G,
            ruscore_core::Step::A,
            ruscore_core::Step::B,
        ];

        let octave_offset = if steps_from_center >= 0 {
            steps_from_center / 7
        } else {
            (steps_from_center - 6) / 7
        };
        let step_idx = ((steps_from_center % 7) + 7) % 7;
        let step = step_names[step_idx as usize].clone();
        let octave = (4i32 + octave_offset).clamp(-2, 9) as i8;

        let (_palette_step, _palette_octave, alter, duration, _, is_rest) = self.palette.params();
        let pitch = ruscore_core::Pitch {
            step,
            octave,
            alter,
            microtone_cents: 0,
        };

        let addr = self
            .score_view
            .click_addr()
            .unwrap_or(ruscore_core::NoteAddr {
                part: 0,
                staff: 0,
                measure: 0,
                voice: 0,
                note: 0,
            });

        let mut cmd_data = ruscore_core::AddNoteCmd::default();
        cmd_data.part_index = addr.part;
        cmd_data.staff_index = addr.staff;
        cmd_data.measure_index = addr.measure;
        cmd_data.voice = addr.voice;
        cmd_data.position = addr.note;
        cmd_data.pitch = Some(pitch);
        cmd_data.duration = duration;
        cmd_data.dot_count = 0;
        cmd_data.is_rest = is_rest;

        let cmd = ruscore_core::Command::AddNote(cmd_data);
        let _ = backend.app_mut().apply(cmd);
        self.score_view.mark_dirty();
    }

    /// Add a note using palette parameters (from "Add Note" button).
    fn add_note_command(&mut self, backend: &mut Backend, click_addr: Option<ruscore_core::NoteAddr>) {
        let (step, octave, alter, duration, _, is_rest) = self.palette.params();
        let pitch = ruscore_core::Pitch {
            step,
            octave,
            alter,
            microtone_cents: 0,
        };

        let addr = click_addr.unwrap_or(ruscore_core::NoteAddr {
            part: 0,
            staff: 0,
            measure: 0,
            voice: 0,
            note: 0,
        });

        let mut cmd_data = ruscore_core::AddNoteCmd::default();
        cmd_data.part_index = addr.part;
        cmd_data.staff_index = addr.staff;
        cmd_data.measure_index = addr.measure;
        cmd_data.voice = addr.voice;
        cmd_data.position = addr.note;
        cmd_data.pitch = Some(pitch);
        cmd_data.duration = duration;
        cmd_data.dot_count = 0;
        cmd_data.is_rest = is_rest;

        let cmd = ruscore_core::Command::AddNote(cmd_data);
        let _ = backend.app_mut().apply(cmd);
        self.score_view.mark_dirty();
    }

    /// Phase 5 item 20: keyboard note entry.
    pub fn handle_keyboard_input(&mut self, ctx: &egui::Context, backend: &mut Backend) {
        ctx.input(|i| {
            for event in &i.events {
                if let egui::Event::Key { key, pressed, modifiers, .. } = event {
                    if !*pressed {
                        continue;
                    }
                    if modifiers.ctrl {
                        if key == &egui::Key::C {
                            self.copy_selected(ctx, backend);
                        } else if key == &egui::Key::V {
                            self.paste_selected(ctx, backend);
                        } else if key == &egui::Key::Z {
                            backend.undo();
                        } else if key == &egui::Key::Y {
                            backend.redo();
                        } else if key == &egui::Key::X {
                            self.cut_selected(ctx, backend);
                        }
                        continue;
                    }
                    match key {
                        egui::Key::Space => {
                            if backend.is_playing() {
                                backend.stop_audio();
                            } else {
                                let _ = backend.play_score();
                            }
                        }
                        egui::Key::N => {
                            // Start note input - focus palette
                            self.palette.set_step(ruscore_core::Step::C);
                            self.palette.set_duration(ruscore_core::Duration::Quarter);
                        }
                        egui::Key::C => {
                            self.palette.set_step(ruscore_core::Step::C);
                            self.add_note_command(backend, self.score_view.click_addr());
                        }
                        egui::Key::D => {
                            self.palette.set_step(ruscore_core::Step::D);
                            self.add_note_command(backend, self.score_view.click_addr());
                        }
                        egui::Key::E => {
                            self.palette.set_step(ruscore_core::Step::E);
                            self.add_note_command(backend, self.score_view.click_addr());
                        }
                        egui::Key::F => {
                            self.palette.set_step(ruscore_core::Step::F);
                            self.add_note_command(backend, self.score_view.click_addr());
                        }
                        egui::Key::G => {
                            self.palette.set_step(ruscore_core::Step::G);
                            self.add_note_command(backend, self.score_view.click_addr());
                        }
                        egui::Key::A => {
                            self.palette.set_step(ruscore_core::Step::A);
                            self.add_note_command(backend, self.score_view.click_addr());
                        }
                        egui::Key::B => {
                            self.palette.set_step(ruscore_core::Step::B);
                            self.add_note_command(backend, self.score_view.click_addr());
                        }
                        egui::Key::Num1 => {
                            self.palette.set_duration(ruscore_core::Duration::Whole);
                        }
                        egui::Key::Num2 => {
                            self.palette.set_duration(ruscore_core::Duration::Half);
                        }
                        egui::Key::Num4 => {
                            self.palette.set_duration(ruscore_core::Duration::Quarter);
                        }
                        egui::Key::Num8 => {
                            self.palette.set_duration(ruscore_core::Duration::Eighth);
                        }
                        egui::Key::Delete => {
                            if let Some(addr) = self.score_view.selected.clone() {
                                backend.delete_note(
                                    addr.part, addr.staff, addr.measure, addr.voice, addr.note,
                                );
                                self.score_view.selected = None;
                                self.score_view.mark_dirty();
                            }
                        }
                        _ => {}
                    }
                }
            }
        });
    }

    /// Phase 5 item 21: copy selected note to clipboard.
    fn copy_selected(&mut self, ctx: &egui::Context, backend: &Backend) {
        let addr = match self.score_view.selected.clone() {
            Some(a) => a,
            None => return,
        };
        let score = backend.app().score();
        let note = score
            .parts
            .get(addr.part)
            .and_then(|p| p.staves.get(addr.staff))
            .and_then(|s| s.measures.get(addr.measure))
            .and_then(|m| m.voices.get(addr.voice))
            .and_then(|v| v.get(addr.note));
        let note = match note {
            Some(n) => n,
            None => return,
        };
        let dur_name = match note.duration {
            ruscore_core::Duration::Whole => "whole",
            ruscore_core::Duration::Half => "half",
            ruscore_core::Duration::Quarter => "quarter",
            ruscore_core::Duration::Eighth => "eighth",
            ruscore_core::Duration::Sixteenth => "sixteenth",
            _ => "quarter",
        };
        let step_name = match note.pitches.first() {
            Some(p) => p.step.to_char(),
            None => 'C',
        };
        let clip = format!(
            "{},{},{},{},{},{},{},{},{}",
            addr.part,
            addr.staff,
            addr.measure,
            addr.voice,
            note.id,
            step_name,
            note.pitches.first().map_or(4, |p| p.octave),
            dur_name,
            note.is_rest as u8,
        );
        ctx.copy_text(clip);
    }

    /// Phase 5 item 21: paste note from clipboard.
    fn paste_selected(&mut self, _ctx: &egui::Context, backend: &mut Backend) {
        let mut clipboard = match arboard::Clipboard::new() {
            Ok(c) => c,
            Err(_) => return,
        };
        let text = match clipboard.get_text() {
            Ok(t) => t,
            Err(_) => return,
        };
        let parts: Vec<&str> = text.split(',').collect();
        if parts.len() < 9 {
            return;
        }
        let part_index: usize = parts[0].parse().unwrap_or(0);
        let staff_index: usize = parts[1].parse().unwrap_or(0);
        let measure_index: usize = parts[2].parse().unwrap_or(0);
        let voice: usize = parts[3].parse().unwrap_or(0);
        let step = match parts[5] {
            "C" => ruscore_core::Step::C,
            "D" => ruscore_core::Step::D,
            "E" => ruscore_core::Step::E,
            "F" => ruscore_core::Step::F,
            "G" => ruscore_core::Step::G,
            "A" => ruscore_core::Step::A,
            "B" => ruscore_core::Step::B,
            _ => ruscore_core::Step::C,
        };
        let octave: i8 = parts[6].parse().unwrap_or(4);
        let duration = match parts[7] {
            "whole" => ruscore_core::Duration::Whole,
            "half" => ruscore_core::Duration::Half,
            "quarter" => ruscore_core::Duration::Quarter,
            "eighth" => ruscore_core::Duration::Eighth,
            "sixteenth" => ruscore_core::Duration::Sixteenth,
            _ => ruscore_core::Duration::Quarter,
        };
        let is_rest: bool = parts[8].parse().unwrap_or(false);

        let pitch = ruscore_core::Pitch {
            step,
            octave,
            alter: 0,
            microtone_cents: 0,
        };

        let mut cmd_data = ruscore_core::AddNoteCmd::default();
        cmd_data.part_index = part_index;
        cmd_data.staff_index = staff_index;
        cmd_data.measure_index = measure_index;
        cmd_data.voice = voice;
        cmd_data.position = 0;
        cmd_data.pitch = Some(pitch);
        cmd_data.duration = duration;
        cmd_data.dot_count = 0;
        cmd_data.is_rest = is_rest;

        let cmd = ruscore_core::Command::AddNote(cmd_data);
        let _ = backend.app_mut().apply(cmd);
        self.score_view.mark_dirty();
    }

    /// Phase 5 item 22: cut selected note (Ctrl+X).
    fn cut_selected(&mut self, _ctx: &egui::Context, backend: &mut Backend) {
        let addr = match self.score_view.selected.clone() {
            Some(a) => a,
            None => return,
        };
        let mut clipboard = match arboard::Clipboard::new() {
            Ok(c) => c,
            Err(_) => return,
        };
        let score = backend.app().score();
        let note = score
            .parts
            .get(addr.part)
            .and_then(|p| p.staves.get(addr.staff))
            .and_then(|s| s.measures.get(addr.measure))
            .and_then(|m| m.voices.get(addr.voice))
            .and_then(|v| v.get(addr.note));
        let note = note.unwrap();
        let dur_name = match note.duration {
            ruscore_core::Duration::Whole => "whole",
            ruscore_core::Duration::Half => "half",
            ruscore_core::Duration::Quarter => "quarter",
            ruscore_core::Duration::Eighth => "eighth",
            ruscore_core::Duration::Sixteenth => "sixteenth",
            _ => "quarter",
        };
        let step_name = match note.pitches.first() {
            Some(p) => p.step.to_char(),
            None => 'C',
        };
        let clip = format!(
            "{},{},{},{},{},{},{},{},{}",
            addr.part,
            addr.staff,
            addr.measure,
            addr.voice,
            note.id,
            step_name,
            note.pitches.first().map_or(4, |p| p.octave),
            dur_name,
            note.is_rest as u8,
        );
        let _ = clipboard.set_text(clip);
        backend.delete_note(addr.part, addr.staff, addr.measure, addr.voice, addr.note);
        self.score_view.selected = None;
        self.score_view.mark_dirty();
    }

}

impl Default for EditorPage {
    fn default() -> Self {
        Self::new()
    }
}
