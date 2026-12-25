//! Notes played on a MIDI keyboard.
//!
//! In note input a key enters a note of the chosen length, and keys pressed while others are
//! still down make it a chord. Otherwise the keys just sound.

use super::editor::EditorPage;
use crate::Backend;
use ruscore_audio::keyboard::KeyEvent;
use ruscore_core::percussion::{drum_shortcut, is_kit_part, kit_note, kit_piece_for_letter};
use ruscore_core::{spell_in_key, written_key_fifths, Duration, Note, NoteAddr};

/// The note the keyboard entered last, for more keys to join it.
pub(super) struct PlayedNote {
    addr: NoteAddr,
    note: Note,
    /// How many steps to undo to take it out again.
    steps: usize,
    /// The score with it; after any other change nothing joins it any more.
    revision: u64,
}

impl EditorPage {
    /// Enter or sound what was played. With `listen` off, only remember which keys are down.
    pub fn play_keys(&mut self, events: &[KeyEvent], listen: bool, backend: &mut Backend) {
        let mut sounding = false;
        for event in events {
            match *event {
                KeyEvent::Pressed(key) => {
                    self.held_keys.retain(|k| *k != key);
                    if listen && self.note_input_active() {
                        self.enter_key(key, backend);
                    }
                    self.held_keys.push(key);
                    sounding = true;
                }
                KeyEvent::Released(key) => self.held_keys.retain(|k| *k != key),
                KeyEvent::AllReleased => self.held_keys.clear(),
            }
            if self.held_keys.is_empty() {
                self.played = None;
            }
        }
        if sounding && listen && !self.note_input_active() {
            let addr = self.target_addr_for_insert();
            let mut keys = self.held_keys.iter().filter_map(|key| note_for_key(backend, &addr, *key));
            if let Some(mut note) = keys.next() {
                keys.for_each(|n| note.pitches.extend(n.pitches));
                backend.audition(&addr, &note);
            }
        }
    }

    fn enter_key(&mut self, key: u8, backend: &mut Backend) {
        let joined = self.played.take().filter(|p| !self.held_keys.is_empty() && p.revision == backend.score_revision());
        let addr = joined.as_ref().map_or_else(|| self.target_addr_for_insert(), |p| p.addr.clone());
        let Some(mut note) = note_for_key(backend, &addr, key) else {
            self.played = joined;
            backend.set_status("This drum kit has no piece on that key", true);
            return;
        };
        match joined {
            Some(played) => {
                let pitch = note.pitches.remove(0);
                note = played.note;
                if !note.pitches.contains(&pitch) {
                    note.pitches.push(pitch);
                }
                // Entered anew as a whole, a chord that is tied over a barline gets every note
                // on both sides, and goes away in one step.
                (0..played.steps).for_each(|_| {
                    backend.undo();
                });
            }
            None => {
                let (_, _, _, duration, dot_count, _) = self.palette.params();
                note.duration = duration;
                note.dot_count = dot_count;
            }
        }
        let steps = self.enter_note(backend, addr.clone(), note.clone());
        if steps > 0 {
            self.played = Some(PlayedNote { addr, note, steps, revision: backend.score_revision() });
        }
    }
}

/// The written note of `key` at `addr`, as on the on-screen piano, or the drum on that key.
fn note_for_key(backend: &Backend, addr: &NoteAddr, key: u8) -> Option<Note> {
    let score = backend.score();
    if let Some(kit) = score.parts.get(addr.part).filter(|p| is_kit_part(p)) {
        let mut pieces = kit.percussion_instruments.iter().filter(|p| p.staff_position.is_some());
        let piece = pieces.find(|p| p.midi_unpitched == Some(key));
        // Pads differ in which of the two bass or snare drums they send.
        let piece = piece.or_else(|| kit_piece_for_letter(kit, drum_shortcut(key)?))?;
        return Some(kit_note(piece, Duration::Quarter));
    }
    let fifths = written_key_fifths(score, addr.part, addr.staff, addr.measure);
    Some(Note::new(spell_in_key(key, fifths), Duration::Quarter))
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyEvent::{AllReleased, Pressed, Released};

    fn start() -> (EditorPage, Backend) {
        let mut backend = Backend::new();
        backend.new_score();
        let mut editor = EditorPage::new();
        editor.palette.note_input_active = true;
        (editor, backend)
    }

    /// The keys and beats of the notes in a bar, with a star where a tie starts.
    fn bar(backend: &Backend, part: usize, measure: usize) -> String {
        let notes = backend.score().parts[part].staves[0].measures[measure].voices[0].iter();
        let names = notes.filter(|n| !n.is_rest).map(|n| {
            let keys: Vec<_> = n.pitches.iter().map(|p| p.to_midi().to_string()).collect();
            let ties = (0..n.pitches.len()).filter(|i| n.pitch_tie_start(*i)).count();
            format!("{}:{}{}", keys.join("+"), n.beats(), "*".repeat(ties))
        });
        names.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn keys_enter_notes_and_chords() {
        let (mut editor, mut backend) = start();
        let events = [Pressed(60), Released(60), Pressed(64), Pressed(67), Pressed(67), Released(64), Pressed(72)];
        editor.play_keys(&events, true, &mut backend);
        assert_eq!(bar(&backend, 0, 0), "60:1 64+67+72:1");
        editor.play_keys(&[Released(67), Released(72), Pressed(62)], true, &mut backend);
        assert_eq!(bar(&backend, 0, 0), "60:1 64+67+72:1 62:1");
        // A chord is one step.
        assert!(backend.undo() && backend.undo());
        assert_eq!(bar(&backend, 0, 0), "60:1");
        // Nothing joins a note that was undone, though its key is still down.
        editor.set_entry_cursor(NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 1 });
        editor.play_keys(&[Pressed(65)], true, &mut backend);
        assert_eq!(bar(&backend, 0, 0), "60:1 65:1");
        editor.play_keys(&[AllReleased], true, &mut backend);
        assert!(editor.held_keys.is_empty() && editor.played.is_none());
    }

    #[test]
    fn a_chord_over_the_last_barline_is_whole_on_both_sides() {
        let (mut editor, mut backend) = start();
        while backend.score().measure_count() > 1 {
            assert!(backend.delete_measure_by_index(1));
        }
        for key in [60, 62, 64] {
            editor.play_keys(&[Pressed(key), Released(key)], true, &mut backend);
        }
        editor.palette.set_duration(Duration::Half);
        editor.play_keys(&[Pressed(65), Pressed(69)], true, &mut backend);
        assert_eq!(bar(&backend, 0, 0), "60:1 62:1 64:1 65+69:1**");
        assert_eq!(bar(&backend, 0, 1), "65+69:1");
        editor.palette.set_duration(Duration::Quarter);
        editor.play_keys(&[AllReleased, Pressed(72)], true, &mut backend);
        assert_eq!(bar(&backend, 0, 1), "65+69:1 72:1");
    }

    #[test]
    fn a_chord_that_fills_the_last_bar_adds_one_bar() {
        let (mut editor, mut backend) = start();
        while backend.score().measure_count() > 1 {
            assert!(backend.delete_measure_by_index(1));
        }
        editor.palette.set_duration(Duration::Whole);
        editor.play_keys(&[Pressed(60), Pressed(64), Pressed(67)], true, &mut backend);
        assert_eq!((bar(&backend, 0, 0).as_str(), backend.score().measure_count()), ("60+64+67:4", 2));
        editor.play_keys(&[AllReleased, Pressed(62)], true, &mut backend);
        assert_eq!(bar(&backend, 0, 1), "62:4");
    }

    #[test]
    fn keys_change_nothing_outside_note_input() {
        let (mut editor, mut backend) = start();
        let revision = backend.score_revision();
        editor.play_keys(&[Pressed(60)], false, &mut backend);
        editor.palette.note_input_active = false;
        editor.play_keys(&[Pressed(64)], true, &mut backend);
        assert_eq!(backend.score_revision(), revision);
        assert_eq!(editor.held_keys, [60, 64]);
    }

    #[test]
    fn pads_enter_the_drum_they_are_for() {
        let (mut editor, mut backend) = start();
        let kit = ruscore_core::instruments::preset("drum-kit").unwrap();
        assert!(backend.add_instrument(kit, "Kit"));
        editor.set_entry_cursor(NoteAddr { part: 1, staff: 0, measure: 0, voice: 0, note: 0 });
        editor.play_keys(&[Pressed(36), Pressed(42), Released(36), Released(42), Pressed(38), Pressed(3)], true, &mut backend);
        let part = &backend.score().parts[1];
        let sounds = part.staves[0].measures[0].voices[0].iter().filter(|n| !n.is_rest);
        let sounds: Vec<Vec<_>> =
            sounds.map(|n| (0..n.pitches.len()).filter_map(|i| part.percussion_key(n, i)).collect()).collect();
        assert_eq!(sounds, [vec![36, 42], vec![38]]);
        assert!(backend.status_message().is_some_and(|(text, _)| text.contains("no piece")));
    }
}
