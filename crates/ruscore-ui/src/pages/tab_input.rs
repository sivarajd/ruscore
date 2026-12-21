//! Typing frets on tablature staves.
//!
//! Digits put a fret on the current string and leave the cursor in place, so more strings can be
//! added to the chord; Left and Right move on. Durations, which digits set on other staves, are
//! on Shift+digit here.

use super::editor::EditorPage;
use crate::Backend;
use egui::Key;
use ruscore_core::tab::{fret_on, is_tab_staff, positions, string_name, Fretboard, MAX_FRET};
use ruscore_core::{Duration, Note, NoteAddr, Staff};

/// Digits typed within this many seconds join into one fret number.
const DIGIT_PAUSE: f64 = 1.0;

/// String cursor, and the digit that a second one may complete.
#[derive(Default)]
pub(super) struct TabCursor {
    /// Current string counted from the lowest; 0 until a tab staff is first used.
    string: u8,
    pending: Option<PendingDigit>,
}

struct PendingDigit {
    addr: NoteAddr,
    string: u8,
    digit: u8,
    time: f64,
    /// Score revision left by the first digit; any later edit or undo ends the pair.
    revision: u64,
}

/// A key press with its modifiers.
#[derive(Clone, Copy)]
pub(super) struct KeyPress {
    pub key: Key,
    pub physical: Option<Key>,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub time: f64,
}

fn digit(key: Key) -> Option<u8> {
    const DIGITS: [Key; 10] = [
        Key::Num0,
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
    ];
    DIGITS.iter().position(|d| *d == key).map(|i| i as u8)
}

impl KeyPress {
    /// The digit key pressed, also when Shift turns it into a symbol.
    fn digit(&self) -> Option<u8> {
        self.physical.and_then(digit).or_else(|| digit(self.key))
    }
}

fn staff_at<'a>(backend: &'a Backend, addr: &NoteAddr) -> Option<&'a Staff> {
    backend.score().parts.get(addr.part)?.staves.get(addr.staff)
}

impl EditorPage {
    /// The slot being edited, when it is on a tab staff.
    pub(super) fn tab_slot(&self, backend: &Backend) -> Option<NoteAddr> {
        let addr = if self.palette.note_input_active {
            self.target_addr_for_insert()
        } else if self.score_view.selected_items.len() == 1 {
            self.score_view.selected.clone()?
        } else {
            return None;
        };
        staff_at(backend, &addr)
            .is_some_and(is_tab_staff)
            .then_some(addr)
    }

    /// Slot and string to draw the string cursor on.
    pub(super) fn tab_cursor_on_page(&self, backend: &Backend) -> Option<(NoteAddr, u8)> {
        let addr = self.tab_slot(backend)?;
        let string = self.current_string(backend, &addr)?;
        Some((addr, string))
    }

    fn current_string(&self, backend: &Backend, addr: &NoteAddr) -> Option<u8> {
        let strings = Fretboard::at(staff_at(backend, addr)?, addr.measure)?.strings();
        // Start on the highest string, the top line.
        Some(match self.tab_cursor.string {
            0 => strings,
            string => string.min(strings),
        })
    }

    pub(super) fn set_string(&mut self, string: u8) {
        self.tab_cursor.string = string;
        self.tab_cursor.pending = None;
    }

    /// Put the string cursor on the note just selected, preferring the pitch that was clicked.
    pub(super) fn follow_selected_string(
        &mut self,
        backend: &Backend,
        addr: &NoteAddr,
        pitch_index: Option<usize>,
    ) {
        let on_tab = staff_at(backend, addr).is_some_and(is_tab_staff);
        let Some(note) = backend.app().note_at(addr).filter(|_| on_tab) else {
            return;
        };
        let frets = positions(note);
        let clicked = pitch_index.and_then(|i| frets.get(i));
        let current = frets.iter().find(|p| p.string == self.tab_cursor.string);
        if let Some(position) = clicked.or(current).or(frets.last()) {
            self.set_string(position.string);
        }
    }

    /// Handle a key while the cursor is on a tab staff. Returns whether it was used.
    pub(super) fn handle_tab_key(&mut self, backend: &mut Backend, press: KeyPress) -> bool {
        let Some(addr) = self.tab_slot(backend) else {
            self.tab_cursor.pending = None;
            return false;
        };
        let Some(string) = self.current_string(backend, &addr) else {
            return false;
        };
        if press.alt {
            return false;
        }
        match press.key {
            Key::ArrowUp | Key::ArrowDown => {
                let up = press.key == Key::ArrowUp;
                if press.ctrl {
                    self.move_note_to_string(backend, &addr, string, up);
                } else if press.shift {
                    self.step_fret(backend, &addr, string, up);
                } else {
                    self.step_string(backend, &addr, string, up);
                }
                return true;
            }
            _ if press.ctrl => return false,
            Key::Delete | Key::Backspace => {
                let sounding = backend
                    .app()
                    .note_at(&addr)
                    .is_some_and(|n| fret_on(n, string).is_some());
                if !sounding {
                    return false;
                }
                self.tab_cursor.pending = None;
                if backend.remove_string(&addr, string) {
                    self.show_tab_slot(addr);
                }
                return true;
            }
            Key::ArrowRight if !press.shift && self.palette.note_input_active => {
                // Moving past the last bar adds one, as typing notes does on other staves.
                let at_end = staff_at(backend, &addr).is_some_and(|staff| {
                    let slots = staff
                        .measures
                        .get(addr.measure)
                        .and_then(|m| m.voices.get(addr.voice))
                        .map_or(0, Vec::len);
                    addr.measure + 1 == staff.measures.len() && addr.note + 1 >= slots
                });
                if at_end {
                    backend.append_measure();
                }
                return false;
            }
            _ => {}
        }
        let Some(digit) = press.digit() else {
            return false;
        };
        if press.shift {
            self.type_duration(backend, addr, digit);
            return true;
        }
        self.type_fret_digit(backend, addr, string, digit, press.time);
        true
    }

    fn show_tab_slot(&mut self, addr: NoteAddr) {
        self.score_view.set_single_selection(Some(addr.clone()));
        self.set_entry_cursor(addr);
    }

    fn type_duration(&mut self, backend: &mut Backend, addr: NoteAddr, digit: u8) {
        let duration = match digit {
            0 => {
                let (_, _, _, duration, dots, _) = self.palette.params();
                self.insert_note_and_advance(backend, addr, None, duration, dots, true);
                return;
            }
            1 => Duration::SixtyFourth,
            2 => Duration::ThirtySecond,
            3 => Duration::Sixteenth,
            4 => Duration::Eighth,
            5 => Duration::Quarter,
            6 => Duration::Half,
            7 => Duration::Whole,
            _ => return,
        };
        self.apply_duration_key(backend, duration);
    }

    fn type_fret_digit(
        &mut self,
        backend: &mut Backend,
        addr: NoteAddr,
        string: u8,
        digit: u8,
        time: f64,
    ) {
        let joined = self
            .tab_cursor
            .pending
            .take()
            .filter(|p| p.addr == addr && p.string == string && time - p.time < DIGIT_PAUSE)
            .filter(|p| p.revision == backend.score_revision())
            .map(|p| p.digit * 10 + digit)
            .filter(|fret| *fret <= MAX_FRET);
        if joined.is_some() {
            // Replace the first digit, so both undo as one step.
            backend.undo();
        }
        let fret = joined.unwrap_or(digit);
        if !self.enter_fret(backend, &addr, string, fret) {
            return;
        }
        backend.set_status(format!("{}, fret {fret}", string_label(backend, &addr, string)), false);
        if joined.is_none() && (1..=MAX_FRET / 10).contains(&digit) {
            self.tab_cursor.pending = Some(PendingDigit {
                addr: addr.clone(),
                string,
                digit,
                time,
                revision: backend.score_revision(),
            });
        }
        self.tab_cursor.string = string;
        self.show_tab_slot(addr);
    }

    /// Put a fret on a string: into the note at `addr`, or as a new note where there is a rest.
    fn enter_fret(&self, backend: &mut Backend, addr: &NoteAddr, string: u8, fret: u8) -> bool {
        let is_note = backend.app().note_at(addr).is_some_and(|n| !n.is_rest);
        let ok = if is_note || !self.palette.note_input_active {
            backend.set_fret(addr, string, fret)
        } else {
            let (_, _, _, duration, dots, _) = self.palette.params();
            let mut note = Note::rest(duration);
            note.dot_count = dots;
            backend.enter_fret(addr, note, string, fret)
        };
        if ok {
            backend.preview_addr(addr);
        }
        ok
    }

    fn step_string(&mut self, backend: &mut Backend, addr: &NoteAddr, string: u8, up: bool) {
        let strings = staff_at(backend, addr)
            .and_then(|staff| Fretboard::at(staff, addr.measure))
            .map_or(string, |board| board.strings());
        let next = if up {
            (string + 1).min(strings)
        } else {
            string.saturating_sub(1).max(1)
        };
        self.set_string(next);
        backend.set_status(string_label(backend, addr, next), false);
    }

    fn step_fret(&mut self, backend: &mut Backend, addr: &NoteAddr, string: u8, up: bool) {
        self.tab_cursor.pending = None;
        let fret = backend.app().note_at(addr).and_then(|n| fret_on(n, string));
        let next = match (fret, up) {
            (Some(fret), true) if fret < MAX_FRET => fret + 1,
            (Some(fret), false) if fret > 0 => fret - 1,
            _ => return,
        };
        if backend.set_fret(addr, string, next) {
            backend.preview_addr(addr);
        }
    }

    fn move_note_to_string(&mut self, backend: &mut Backend, addr: &NoteAddr, string: u8, up: bool) {
        if backend.move_to_string(addr, string, up) {
            let string = if up { string + 1 } else { string - 1 };
            self.set_string(string);
            backend.set_status(string_label(backend, addr, string), false);
        }
    }
}

/// "String 2 (B3)", numbered from the highest string as players do.
fn string_label(backend: &Backend, addr: &NoteAddr, string: u8) -> String {
    let config = staff_at(backend, addr)
        .and_then(|staff| ruscore_core::tab::config_at(staff, addr.measure));
    let Some(config) = config else {
        return String::new();
    };
    let number = (config.lines + 1).saturating_sub(string);
    match config.tuning_midi.get(usize::from(string).saturating_sub(1)) {
        Some(open) => format!("String {number} ({})", string_name(*open)),
        None => format!("String {number}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::instruments::preset;
    use ruscore_core::setup::{InstrumentChoice, ScoreSetup};
    use ruscore_core::tab::{linked_pairs, TabLayout};

    fn start(layout: TabLayout, staff: usize) -> (EditorPage, Backend) {
        let mut guitar = InstrumentChoice::new(preset("electric-guitar").unwrap());
        guitar.tab.as_mut().unwrap().layout = layout;
        let setup = ScoreSetup {
            instruments: vec![guitar],
            bars: 2,
            ..Default::default()
        };
        let mut backend = Backend::new();
        assert!(backend.new_score_from(&setup));
        let mut editor = EditorPage::new();
        editor.palette.note_input_active = true;
        editor.set_entry_cursor(slot(staff, 0, 0));
        (editor, backend)
    }

    fn slot(staff: usize, measure: usize, note: usize) -> NoteAddr {
        NoteAddr {
            part: 0,
            staff,
            measure,
            voice: 0,
            note,
        }
    }

    fn press(editor: &mut EditorPage, backend: &mut Backend, time: f64, key: Key, shift: bool) {
        let event = egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: if shift {
                egui::Modifiers::SHIFT
            } else {
                egui::Modifiers::NONE
            },
        };
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            events: vec![event],
            time: Some(time),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| editor.handle_keyboard_input(ui.ctx(), backend));
        output.textures_delta.clear();
    }

    fn frets(backend: &Backend, staff: usize, measure: usize) -> Vec<Vec<(u8, u8)>> {
        backend.score().parts[0].staves[staff].measures[measure].voices[0]
            .iter()
            .map(|n| positions(n).iter().map(|p| (p.string, p.fret)).collect())
            .collect()
    }

    #[test]
    fn digits_enter_frets_chords_and_two_digit_numbers() {
        let (mut editor, mut backend) = start(TabLayout::Both, 1);
        let (e, b) = (&mut editor, &mut backend);
        press(e, b, 0.0, Key::Num3, false);
        press(e, b, 0.1, Key::ArrowDown, false);
        press(e, b, 0.2, Key::Num0, false);
        assert_eq!(frets(b, 1, 0)[0], [(5, 0), (6, 3)]);
        // 1 then 2 is fret 12, typed as one undo step; after a pause it is a new fret.
        press(e, b, 0.3, Key::ArrowRight, false);
        press(e, b, 0.4, Key::Num1, false);
        press(e, b, 0.6, Key::Num2, false);
        assert_eq!(frets(b, 1, 0)[1], [(5, 12)]);
        assert!(b.undo());
        assert_eq!(frets(b, 1, 0)[1], []);
        assert!(b.redo());
        press(e, b, 5.0, Key::Num2, false);
        assert_eq!(frets(b, 1, 0)[1], [(5, 2)]);
        // Undoing the first digit leaves nothing for the second to join.
        assert!(b.undo());
        press(e, b, 5.1, Key::Num3, false);
        assert_eq!(frets(b, 1, 0)[1], [(5, 3)]);
        assert!(b.undo());
        assert_eq!(frets(b, 1, 0)[1], [(5, 12)]);

        let part = &b.score().parts[0];
        assert_eq!(linked_pairs(part), [0]);
        assert_eq!(part.staves[0].measures[0].voices[0][0].pitches.len(), 2);
    }

    #[test]
    fn shift_digits_set_durations_and_rests() {
        let (mut editor, mut backend) = start(TabLayout::Tab, 0);
        let (e, b) = (&mut editor, &mut backend);
        press(e, b, 0.0, Key::Num4, true);
        press(e, b, 0.1, Key::Num5, false);
        press(e, b, 0.2, Key::ArrowRight, false);
        press(e, b, 0.3, Key::Num0, true);
        press(e, b, 0.4, Key::Num7, false);
        let voice = &b.score().parts[0].staves[0].measures[0].voices[0];
        let shape: Vec<_> = voice[..3].iter().map(|n| (n.duration.clone(), n.is_rest)).collect();
        assert_eq!(
            shape,
            [
                (Duration::Eighth, false),
                (Duration::Eighth, true),
                (Duration::Eighth, false)
            ]
        );
    }

    #[test]
    fn arrows_move_strings_and_frets_and_delete_removes_one_string() {
        let (mut editor, mut backend) = start(TabLayout::Tab, 0);
        let (e, b) = (&mut editor, &mut backend);
        press(e, b, 0.0, Key::Num5, false);
        press(e, b, 0.1, Key::ArrowUp, true);
        assert_eq!(frets(b, 0, 0)[0], [(6, 6)]);
        press(e, b, 0.2, Key::ArrowDown, false);
        press(e, b, 0.3, Key::Num7, false);
        press(e, b, 0.4, Key::Delete, false);
        assert_eq!(frets(b, 0, 0)[0], [(6, 6)]);
        // Nothing left on this string, so Delete now removes the note itself.
        press(e, b, 0.5, Key::ArrowUp, false);
        press(e, b, 0.6, Key::Backspace, false);
        assert!(b.app().note_at(&slot(0, 0, 0)).unwrap().is_rest);
    }

    #[test]
    fn moving_past_the_last_bar_adds_one() {
        let (mut editor, mut backend) = start(TabLayout::Both, 1);
        let (e, b) = (&mut editor, &mut backend);
        e.set_entry_cursor(slot(1, 1, 0));
        press(e, b, 0.0, Key::Num7, true);
        press(e, b, 0.1, Key::Num5, false);
        press(e, b, 0.2, Key::ArrowRight, false);
        assert_eq!(b.score().measure_count(), 3);
        press(e, b, 0.3, Key::Num3, false);
        assert_eq!(frets(b, 1, 2)[0], [(6, 3)]);
        assert_eq!(linked_pairs(&b.score().parts[0]), [0]);
    }

    #[test]
    fn linked_staves_sound_once_and_light_up_together() {
        let (mut editor, mut backend) = start(TabLayout::Both, 1);
        press(&mut editor, &mut backend, 0.0, Key::Num3, false);
        let events = ruscore_audio::AudioEngine::compute_events(backend.score(), 1.0, false);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].source, Some(slot(0, 0, 0)));

        // Transposing either staff keeps the pair linked.
        assert!(backend.set_transpose(0, 0, -2));
        let part = &backend.score().parts[0];
        assert!(part.staves.iter().all(|s| s.transpose_semitones == -2));
        assert_eq!(linked_pairs(part), [0]);
    }

    #[test]
    fn digits_still_set_durations_on_notation() {
        let (mut editor, mut backend) = start(TabLayout::Both, 0);
        press(&mut editor, &mut backend, 0.0, Key::Num4, false);
        assert_eq!(editor.palette.params().3, Duration::Eighth);
        assert!(frets(&backend, 1, 0)[0].is_empty());
    }
}
