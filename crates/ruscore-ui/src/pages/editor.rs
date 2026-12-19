use crate::widgets::inspector::Inspector;
use crate::widgets::palette::Palette;
use crate::widgets::score_view::ScoreView;
use crate::widgets::toolbar::Toolbar;
use crate::Backend;
use ruscore_core::{AddNoteCmd, Command, Duration, Note, NoteAddr, Pitch, Step};

/// Main MuseScore-compatible score editor workspace.
///
/// Layout:
/// - Top: Note Input toolbar (N, durations 1–7, dot, rest, accidentals, tie, delete)
/// - Left (F9): Palettes panel (clefs, time/key sigs, tempo, dynamics, articulations)
/// - Center: ScoreView canvas (white sheet on dark studio desk with selection highlight)
/// - Right (F8): Properties / Inspector panel (selected note + persistent score structure controls)
pub struct EditorPage {
    palette: Palette,
    inspector: Inspector,
    score_view: ScoreView,
    /// Next insertion position used during sequential note input.
    entry_cursor: NoteAddr,
    pub show_palettes: bool,
    pub show_inspector: bool,
}

impl EditorPage {
    pub fn new() -> Self {
        Self {
            palette: Palette::new(),
            inspector: Inspector::new(),
            score_view: ScoreView::new(),
            entry_cursor: default_addr(),
            show_palettes: true,
            show_inspector: true,
        }
    }

    pub fn score_view(&self) -> &ScoreView {
        &self.score_view
    }

    pub fn score_view_mut(&mut self) -> &mut ScoreView {
        &mut self.score_view
    }

    pub fn note_input_active(&self) -> bool {
        self.palette.note_input_active
    }

    pub fn reset_selection(&mut self) {
        self.score_view.clear_selection();
        self.inspector.set_selected(None);
        self.entry_cursor = default_addr();
    }

    /// Render the MuseScore-style editor workspace.
    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &mut Backend) {
        // Top Note Input toolbar strip.
        egui::Panel::top("note_input_panel").show(ui, |ui| {
            let has_selection = self.score_view.selected.is_some();
            let actions = self.palette.note_input_bar(ui, has_selection);

            if actions.add_note {
                self.add_note_from_palette(backend, self.target_addr_for_insert());
            }
            if actions.toggle_tie {
                if let Some(addr) = self.score_view.selected.clone() {
                    backend.toggle_tie(&addr);
                }
            }
            if actions.delete_selected {
                self.delete_selected(backend);
            }
            if let Some((dur, dots)) = actions.duration_changed {
                if let Some(addr) = self.score_view.selected.clone() {
                    backend.set_note_duration(&addr, dur, dots);
                }
            }
        });

        // Left Palettes sidebar (F9).
        if self.show_palettes {
            egui::Panel::left("palettes_panel")
                .default_size(220.0)
                .size_range(170.0..=320.0)
                .show(ui, |ui| {
                    let selected = self.score_view.selected.clone();
                    self.palette
                        .palettes_panel(ui, backend, selected.as_ref());
                });
        }

        // Right Properties / Inspector sidebar (F8).
        if self.show_inspector {
            egui::Panel::right("inspector_panel")
                .default_size(265.0)
                .size_range(210.0..=380.0)
                .show(ui, |ui| {
                    if let Some(addr) = self.score_view.selected.clone() {
                        self.inspector.set_selected(Some(addr.clone()));
                        if self.inspector.ui(ui, backend) {
                            self.sync_after_delete(backend, addr);
                        }
                    } else {
                        self.inspector.set_selected(None);
                        self.inspector.ui(ui, backend);
                    }
                });
        }

        // Center Score canvas.
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                self.score_view.ui(ui, backend);
            });

        // Process clicks on the score sheet.
        if let Some(click) = self.score_view.take_click() {
            let target = click
                .hit
                .clone()
                .or(click.nearest)
                .unwrap_or_else(default_addr);
            self.entry_cursor = target.clone();
            if self.palette.note_input_active {
                self.place_note_at_click(click.svg_pos, target, backend);
            }
        }
    }

    pub fn set_visible(&mut self, _visible: bool) {}

    fn target_addr_for_insert(&self) -> NoteAddr {
        self.entry_cursor.clone()
    }

    /// Place a note at the clicked SVG Y position using palette duration/accidental/rest.
    fn place_note_at_click(
        &mut self,
        click_pos: egui::Pos2,
        addr: NoteAddr,
        backend: &mut Backend,
    ) {
        let center_y = self.score_view.svg_size().y / 2.0;
        let step_size = 14.0;
        let steps_from_center = ((center_y - click_pos.y) / step_size).round() as i32;

        let step_names = [
            Step::C,
            Step::D,
            Step::E,
            Step::F,
            Step::G,
            Step::A,
            Step::B,
        ];
        let octave_offset = steps_from_center.div_euclid(7);
        let step_idx = steps_from_center.rem_euclid(7) as usize;
        let step = step_names[step_idx].clone();
        let octave = (4i32 + octave_offset).clamp(0, 8) as i8;

        let (_step, _octave, alter, duration, dot_count, is_rest) = self.palette.params();
        let pitch = Pitch {
            step,
            octave,
            alter,
            microtone_cents: 0,
        };

        self.insert_note_and_advance(backend, addr, Some(pitch), duration, dot_count, is_rest);
    }

    fn add_note_from_palette(&mut self, backend: &mut Backend, addr: NoteAddr) {
        let (step, octave, alter, duration, dot_count, is_rest) = self.palette.params();
        let pitch = Pitch {
            step,
            octave,
            alter,
            microtone_cents: 0,
        };

        self.insert_note_and_advance(backend, addr, Some(pitch), duration, dot_count, is_rest);
    }

    /// Insert a note at `addr`, highlight the inserted note, and advance `entry_cursor`
    /// forward (automatically rolling into the next measure when the bar fills up).
    fn insert_note_and_advance(
        &mut self,
        backend: &mut Backend,
        addr: NoteAddr,
        pitch: Option<Pitch>,
        duration: Duration,
        dot_count: u8,
        is_rest: bool,
    ) {
        let current_voice_len = voice_len_at(backend, &addr).unwrap_or(0);
        let insert_pos = addr.note.min(current_voice_len);

        let mut cmd_data = AddNoteCmd::default();
        cmd_data.part_index = addr.part;
        cmd_data.staff_index = addr.staff;
        cmd_data.measure_index = addr.measure;
        cmd_data.voice = addr.voice;
        cmd_data.position = insert_pos;
        cmd_data.pitch = if is_rest { None } else { pitch };
        cmd_data.duration = duration;
        cmd_data.dot_count = dot_count;
        cmd_data.is_rest = is_rest;

        if !backend.apply_command(Command::AddNote(cmd_data)) {
            return;
        }

        // Select the note that was just entered (matches MuseScore).
        let inserted = NoteAddr {
            note: insert_pos,
            ..addr.clone()
        };
        self.score_view.selected = Some(inserted.clone());

        // Check whether the measure is now full up through the newly inserted note.
        let score = backend.score();
        let (measure_full, measure_count) = {
            let mc = score.measure_count();
            let full = score
                .parts
                .get(addr.part)
                .and_then(|p| p.staves.get(addr.staff))
                .and_then(|s| {
                    let capacity = s.measure_beats(addr.measure, &score.settings.time_signature);
                    let voice = s.measures.get(addr.measure)?.voices.get(addr.voice)?;
                    let beats_through: f64 = voice
                        .iter()
                        .take(insert_pos + 1)
                        .map(Note::beats)
                        .sum();
                    Some(beats_through >= capacity - 1e-6)
                })
                .unwrap_or(false);
            (full, mc)
        };

        if measure_full {
            let next_measure = addr.measure + 1;
            if next_measure >= measure_count {
                backend.append_measure();
            }
            self.entry_cursor = NoteAddr {
                part: addr.part,
                staff: addr.staff,
                measure: next_measure,
                voice: addr.voice,
                note: 0,
            };
        } else {
            self.entry_cursor = NoteAddr {
                part: addr.part,
                staff: addr.staff,
                measure: addr.measure,
                voice: addr.voice,
                note: insert_pos + 1,
            };
        }
    }

    fn delete_selected(&mut self, backend: &mut Backend) {
        let Some(addr) = self.score_view.selected.clone() else {
            return;
        };
        if !backend.delete_note(addr.part, addr.staff, addr.measure, addr.voice, addr.note) {
            return;
        }
        self.sync_after_delete(backend, addr);
    }

    /// Keep selection/cursor at the deleted slot (clamped to remaining voice length)
    /// so pressing Left immediately moves to the previous note and re-entry fills the spot.
    fn sync_after_delete(&mut self, backend: &Backend, addr: NoteAddr) {
        let new_len = voice_len_at(backend, &addr).unwrap_or(0);
        if new_len > 0 {
            let clamped = NoteAddr {
                note: addr.note.min(new_len - 1),
                ..addr
            };
            self.score_view.selected = Some(clamped.clone());
            self.entry_cursor = clamped;
        } else {
            self.score_view.selected = None;
            self.entry_cursor = NoteAddr { note: 0, ..addr };
        }
    }

    /// Move selection & entry cursor left/right, seamlessly crossing measure boundaries.
    fn move_selection(&mut self, backend: &Backend, delta: isize) {
        let mut addr = self
            .score_view
            .selected
            .clone()
            .unwrap_or_else(|| self.entry_cursor.clone());

        let Some(staff) = backend
            .score()
            .parts
            .get(addr.part)
            .and_then(|p| p.staves.get(addr.staff))
        else {
            return;
        };

        if staff.measures.is_empty() {
            return;
        }
        addr.measure = addr.measure.min(staff.measures.len() - 1);

        if delta < 0 {
            if addr.note > 0 {
                addr.note -= 1;
            } else if addr.measure > 0 {
                addr.measure -= 1;
                let prev_len = staff
                    .measures
                    .get(addr.measure)
                    .and_then(|m| m.voices.get(addr.voice))
                    .map_or(0, Vec::len);
                addr.note = prev_len.saturating_sub(1);
            }
        } else if delta > 0 {
            let cur_len = staff
                .measures
                .get(addr.measure)
                .and_then(|m| m.voices.get(addr.voice))
                .map_or(0, Vec::len);
            if addr.note + 1 < cur_len {
                addr.note += 1;
            } else if addr.measure + 1 < staff.measures.len() {
                addr.measure += 1;
                addr.note = 0;
            }
        }

        self.score_view.selected = Some(addr.clone());
        self.entry_cursor = addr;
    }

    /// MuseScore-compatible keyboard shortcuts.
    /// Skips non-command shortcuts whenever a text field has focus.
    pub fn handle_keyboard_input(&mut self, ctx: &egui::Context, backend: &mut Backend) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }

        let events = ctx.input(|i| i.events.clone());
        for event in events {
            let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            else {
                continue;
            };

            if modifiers.command || modifiers.ctrl {
                match key {
                    egui::Key::S => {
                        Toolbar::save_file_dialog(backend);
                    }
                    egui::Key::C => self.copy_selected(backend),
                    egui::Key::V => self.paste_selected(backend),
                    egui::Key::X => self.cut_selected(backend),
                    egui::Key::Z if modifiers.shift => {
                        backend.redo();
                    }
                    egui::Key::Z => {
                        backend.undo();
                    }
                    egui::Key::Y => {
                        backend.redo();
                    }
                    egui::Key::B => {
                        backend.append_measure();
                    }
                    egui::Key::Plus | egui::Key::Equals => self.score_view.adjust_zoom(0.15),
                    egui::Key::Minus => self.score_view.adjust_zoom(-0.15),
                    egui::Key::Num0 => self.score_view.reset_zoom(),
                    egui::Key::ArrowUp => self.palette.shift_octave(1),
                    egui::Key::ArrowDown => self.palette.shift_octave(-1),
                    _ => {}
                }
                continue;
            }

            match key {
                egui::Key::F9 => self.show_palettes = !self.show_palettes,
                egui::Key::F8 => self.show_inspector = !self.show_inspector,
                egui::Key::Space => {
                    if backend.is_playing() {
                        backend.stop_audio();
                    } else {
                        let _ = backend.play_score();
                    }
                }
                egui::Key::Home => backend.stop_audio(),
                egui::Key::N => self.palette.note_input_active = !self.palette.note_input_active,
                egui::Key::Escape => {
                    if self.palette.note_input_active {
                        self.palette.note_input_active = false;
                    } else {
                        self.score_view.selected = None;
                    }
                }
                // Standard MuseScore duration keys: 1=64th, 2=32nd, 3=16th, 4=8th, 5=Quarter, 6=Half, 7=Whole
                egui::Key::Num1 => self.apply_duration_key(backend, Duration::SixtyFourth),
                egui::Key::Num2 => self.apply_duration_key(backend, Duration::ThirtySecond),
                egui::Key::Num3 => self.apply_duration_key(backend, Duration::Sixteenth),
                egui::Key::Num4 => self.apply_duration_key(backend, Duration::Eighth),
                egui::Key::Num5 => self.apply_duration_key(backend, Duration::Quarter),
                egui::Key::Num6 => self.apply_duration_key(backend, Duration::Half),
                egui::Key::Num7 => self.apply_duration_key(backend, Duration::Whole),
                egui::Key::Period => {
                    self.palette.toggle_dot();
                    if !self.palette.note_input_active {
                        if let Some(addr) = self.score_view.selected.clone() {
                            let (_, _, _, dur, dots, _) = self.palette.params();
                            backend.set_note_duration(&addr, dur, dots);
                        }
                    }
                }
                egui::Key::Num0 => {
                    self.palette.toggle_rest();
                    if self.palette.note_input_active {
                        self.add_note_from_palette(backend, self.target_addr_for_insert());
                    }
                }
                egui::Key::Minus => self.palette.set_accidental(-1),
                egui::Key::Equals if modifiers.shift => self.palette.set_accidental(1),
                egui::Key::Plus => self.palette.set_accidental(1),
                egui::Key::Equals => self.palette.set_accidental(0),
                egui::Key::T => {
                    if let Some(addr) = self.score_view.selected.clone() {
                        backend.toggle_tie(&addr);
                    }
                }
                egui::Key::Delete | egui::Key::Backspace => self.delete_selected(backend),
                egui::Key::ArrowLeft => self.move_selection(backend, -1),
                egui::Key::ArrowRight => self.move_selection(backend, 1),
                // Pitch entry (only in Note Input mode, matching MuseScore)
                egui::Key::A | egui::Key::B | egui::Key::C | egui::Key::D | egui::Key::E
                | egui::Key::F | egui::Key::G
                    if self.palette.note_input_active =>
                {
                    let step = match key {
                        egui::Key::A => Step::A,
                        egui::Key::B => Step::B,
                        egui::Key::C => Step::C,
                        egui::Key::D => Step::D,
                        egui::Key::E => Step::E,
                        egui::Key::F => Step::F,
                        _ => Step::G,
                    };
                    self.palette.set_step(step);
                    self.add_note_from_palette(backend, self.target_addr_for_insert());
                }
                _ => {}
            }
        }
    }

    fn apply_duration_key(&mut self, backend: &mut Backend, dur: Duration) {
        self.palette.set_duration(dur.clone());
        if !self.palette.note_input_active {
            if let Some(addr) = self.score_view.selected.clone() {
                let (_, _, _, _, dots, _) = self.palette.params();
                backend.set_note_duration(&addr, dur, dots);
            }
        }
    }

    fn format_clipboard_note(addr: &NoteAddr, note: &Note) -> String {
        let dur_name = match note.duration {
            Duration::Whole => "whole",
            Duration::Half => "half",
            Duration::Quarter => "quarter",
            Duration::Eighth => "eighth",
            Duration::Sixteenth => "sixteenth",
            Duration::ThirtySecond => "32nd",
            Duration::SixtyFourth => "64th",
            _ => "quarter",
        };
        let (step_char, octave, alter) = match note.pitches.first() {
            Some(p) => (p.step.to_char(), p.octave, p.alter),
            None => ('C', 4, 0),
        };
        format!(
            "RUSCORE_NOTE,{},{},{},{},{},{},{},{},{},{}",
            addr.part,
            addr.staff,
            addr.measure,
            addr.voice,
            addr.note,
            step_char,
            octave,
            alter,
            dur_name,
            note.dot_count,
        ) + &format!(",{}", note.is_rest as u8)
    }

    fn copy_selected(&mut self, backend: &mut Backend) {
        let Some(addr) = self.score_view.selected.clone() else {
            return;
        };
        let Some(note) = backend.app().note_at(&addr) else {
            return;
        };
        let clip = Self::format_clipboard_note(&addr, note);
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            let _ = clipboard.set_text(clip);
            backend.set_status("Copied note", false);
        }
    }

    fn cut_selected(&mut self, backend: &mut Backend) {
        let Some(addr) = self.score_view.selected.clone() else {
            return;
        };
        let Some(note) = backend.app().note_at(&addr) else {
            self.score_view.selected = None;
            return;
        };
        let clip = Self::format_clipboard_note(&addr, note);
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            let _ = clipboard.set_text(clip);
        }
        if backend.delete_note(addr.part, addr.staff, addr.measure, addr.voice, addr.note) {
            self.score_view.selected = None;
            backend.set_status("Cut note", false);
        }
    }

    fn paste_selected(&mut self, backend: &mut Backend) {
        let Ok(mut clipboard) = arboard::Clipboard::new() else {
            return;
        };
        let Ok(text) = clipboard.get_text() else {
            return;
        };
        let parts: Vec<&str> = text.split(',').collect();
        if parts.len() < 12 || parts[0] != "RUSCORE_NOTE" {
            return;
        }

        let target = self.target_addr_for_insert();
        let step = match parts[6] {
            "C" => Step::C,
            "D" => Step::D,
            "E" => Step::E,
            "F" => Step::F,
            "G" => Step::G,
            "A" => Step::A,
            "B" => Step::B,
            _ => Step::C,
        };
        let octave: i8 = parts[7].parse().unwrap_or(4);
        let alter: i8 = parts[8].parse().unwrap_or(0);
        let duration = match parts[9] {
            "whole" => Duration::Whole,
            "half" => Duration::Half,
            "quarter" => Duration::Quarter,
            "eighth" => Duration::Eighth,
            "sixteenth" => Duration::Sixteenth,
            "32nd" => Duration::ThirtySecond,
            "64th" => Duration::SixtyFourth,
            _ => Duration::Quarter,
        };
        let dot_count: u8 = parts[10].parse().unwrap_or(0);
        let is_rest = parts[11].trim() == "1";

        let mut cmd_data = AddNoteCmd::default();
        cmd_data.part_index = target.part;
        cmd_data.staff_index = target.staff;
        cmd_data.measure_index = target.measure;
        cmd_data.voice = target.voice;
        cmd_data.position = target.note;
        cmd_data.pitch = if is_rest {
            None
        } else {
            Some(Pitch {
                step,
                octave,
                alter,
                microtone_cents: 0,
            })
        };
        cmd_data.duration = duration;
        cmd_data.dot_count = dot_count;
        cmd_data.is_rest = is_rest;

        if backend.apply_command(Command::AddNote(cmd_data)) {
            backend.set_status("Pasted note", false);
        }
    }
}

impl Default for EditorPage {
    fn default() -> Self {
        Self::new()
    }
}

fn default_addr() -> NoteAddr {
    NoteAddr {
        part: 0,
        staff: 0,
        measure: 0,
        voice: 0,
        note: 0,
    }
}

fn voice_len_at(backend: &Backend, addr: &NoteAddr) -> Option<usize> {
    backend
        .score()
        .parts
        .get(addr.part)?
        .staves
        .get(addr.staff)?
        .measures
        .get(addr.measure)?
        .voices
        .get(addr.voice)
        .map(Vec::len)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enter_pitch(editor: &mut EditorPage, backend: &mut Backend, step: Step) {
        editor.palette.set_step(step);
        let addr = editor.target_addr_for_insert();
        editor.add_note_from_palette(backend, addr);
    }

    fn pitched_steps_in_measure(backend: &Backend, measure: usize) -> Vec<char> {
        backend.score().parts[0].staves[0].measures[measure].voices[0]
            .iter()
            .filter(|n| !n.is_rest)
            .filter_map(|n| n.pitches.first().map(|p| p.step.to_char()))
            .collect()
    }

    #[test]
    fn sequential_note_entry_preserves_order_and_advances_bar() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);

        enter_pitch(&mut editor, &mut backend, Step::C);
        enter_pitch(&mut editor, &mut backend, Step::D);
        enter_pitch(&mut editor, &mut backend, Step::E);
        enter_pitch(&mut editor, &mut backend, Step::F);

        assert_eq!(pitched_steps_in_measure(&backend, 0), vec!['C', 'D', 'E', 'F']);
        // Bar 1 is now full (4 quarter notes in 4/4); cursor should be at bar 2, slot 0.
        assert_eq!(editor.entry_cursor.measure, 1);
        assert_eq!(editor.entry_cursor.note, 0);

        // Next note lands automatically in measure 2.
        enter_pitch(&mut editor, &mut backend, Step::G);
        assert_eq!(pitched_steps_in_measure(&backend, 1), vec!['G']);
        assert_eq!(editor.entry_cursor.measure, 1);
        assert_eq!(editor.entry_cursor.note, 1);
    }

    #[test]
    fn filling_last_measure_appends_new_measure() {
        let mut backend = Backend::new();
        backend.new_score();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Whole);

        let initial_count = backend.score().measure_count();
        editor.entry_cursor = NoteAddr {
            part: 0,
            staff: 0,
            measure: initial_count - 1,
            voice: 0,
            note: 0,
        };

        enter_pitch(&mut editor, &mut backend, Step::C);
        assert_eq!(backend.score().measure_count(), initial_count + 1);
        assert_eq!(editor.entry_cursor.measure, initial_count);
        assert_eq!(editor.entry_cursor.note, 0);
    }

    #[test]
    fn delete_then_left_arrow_selects_previous_note_across_bars() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);

        enter_pitch(&mut editor, &mut backend, Step::C);
        enter_pitch(&mut editor, &mut backend, Step::D);
        enter_pitch(&mut editor, &mut backend, Step::E);
        enter_pitch(&mut editor, &mut backend, Step::F);
        enter_pitch(&mut editor, &mut backend, Step::G);

        // Currently selected: G at (measure 1, note 0).
        assert_eq!(editor.score_view.selected.as_ref().unwrap().measure, 1);
        assert_eq!(editor.score_view.selected.as_ref().unwrap().note, 0);

        // Delete G, then press Left -> crosses back to F at (measure 0, note 3).
        editor.delete_selected(&mut backend);
        editor.move_selection(&backend, -1);
        let sel = editor.score_view.selected.as_ref().unwrap();
        assert_eq!(sel.measure, 0);
        assert_eq!(sel.note, 3);

        // Delete F, then press Left -> moves to E at (measure 0, note 2).
        editor.delete_selected(&mut backend);
        editor.move_selection(&backend, -1);
        let sel = editor.score_view.selected.as_ref().unwrap();
        assert_eq!(sel.measure, 0);
        assert_eq!(sel.note, 2);
    }
}
