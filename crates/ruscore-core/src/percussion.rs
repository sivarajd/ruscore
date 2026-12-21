//! Drum-kit mapping: which staff line, notehead, and General MIDI sound each kit piece uses.

use acorde_core::*;

/// General MIDI percussion channel (zero-based).
pub const DRUM_CHANNEL: u8 = 9;

/// Middle line of the five-line staff (B4) in absolute diatonic steps.
const MIDDLE_LINE_STEPS: i32 = 4 * 7 + 6;

/// `(MIDI key, name, staff position, notehead, preferred voice)`.
///
/// Positions are diatonic steps from the middle line. Voice 1 is played with the hands
/// (stems up) and voice 2 with the feet (stems down).
const STANDARD_KIT: [(u8, &str, i8, NoteHead, u8); 13] = [
    (36, "Bass Drum", -3, NoteHead::Normal, 2),
    (44, "Pedal Hi-Hat", -5, NoteHead::X, 2),
    (38, "Snare Drum", 1, NoteHead::Normal, 1),
    (37, "Side Stick", 1, NoteHead::X, 1),
    (42, "Closed Hi-Hat", 5, NoteHead::X, 1),
    (46, "Open Hi-Hat", 5, NoteHead::Diamond, 1),
    (51, "Ride Cymbal", 4, NoteHead::X, 1),
    (53, "Ride Bell", 4, NoteHead::Diamond, 1),
    (49, "Crash Cymbal", 6, NoteHead::X, 1),
    (50, "High Tom", 3, NoteHead::Normal, 1),
    (47, "Mid Tom", 2, NoteHead::Normal, 1),
    (45, "Low Tom", 0, NoteHead::Normal, 1),
    (41, "Floor Tom", -1, NoteHead::Normal, 1),
];

/// Standard drum kit for a new part of `score`. Instrument ids are unique within the score,
/// as MusicXML requires.
pub fn standard_drum_kit(score: &Score) -> Vec<PercussionInstrument> {
    let taken = |prefix: &str| {
        score
            .parts
            .iter()
            .flat_map(|p| &p.percussion_instruments)
            .any(|i| i.id.starts_with(prefix))
    };
    let prefix = (1..)
        .map(|n| format!("Kit{n}-"))
        .find(|p| !taken(p))
        .unwrap_or_default();
    STANDARD_KIT
        .iter()
        .map(|(key, name, position, head, voice)| {
            let mut piece = PercussionInstrument::default();
            piece.id = format!("{prefix}{key}");
            piece.name = Some((*name).to_string());
            piece.midi_unpitched = Some(*key);
            piece.staff_position = Some(*position);
            piece.notehead = Some(head.clone());
            piece.preferred_voice = Some(*voice);
            piece
        })
        .collect()
}

/// Note-entry letter (A-G) for a kit piece, identified by its General MIDI key.
pub fn drum_shortcut(midi_key: u8) -> Option<char> {
    Some(match midi_key {
        35 | 36 => 'B',
        38 | 40 => 'A',
        42 => 'G',
        46 => 'E',
        49 | 57 => 'C',
        51 | 59 => 'D',
        41 | 43 => 'F',
        _ => return None,
    })
}

/// Whether `part` is a drum part with a usable kit mapping.
pub fn is_kit_part(part: &Part) -> bool {
    part.percussion_instruments
        .iter()
        .any(|i| i.staff_position.is_some())
}

/// Whether the staff carries drums (or other unpitched percussion) and so has no key signature.
pub fn is_percussion_staff(part: &Part, staff: &Staff) -> bool {
    part.midi_channel == DRUM_CHANNEL || staff.clef == Clef::Percussion
}

/// Display pitch for a staff position (diatonic steps from the middle line).
pub fn position_pitch(position: i8) -> Pitch {
    const STEPS: [Step; 7] = [
        Step::C,
        Step::D,
        Step::E,
        Step::F,
        Step::G,
        Step::A,
        Step::B,
    ];
    let steps = MIDDLE_LINE_STEPS + i32::from(position);
    Pitch {
        step: STEPS[steps.rem_euclid(7) as usize].clone(),
        octave: steps.div_euclid(7) as i8,
        alter: 0,
        microtone_cents: 0,
    }
}

/// Kit piece drawn closest to `pitch`.
pub fn nearest_kit_piece<'a>(part: &'a Part, pitch: &Pitch) -> Option<&'a PercussionInstrument> {
    let target = i32::from(PercussionInstrument::display_position(pitch));
    part.percussion_instruments
        .iter()
        .filter_map(|piece| Some((piece, i32::from(piece.staff_position?))))
        .min_by_key(|(_, position)| (position - target).abs())
        .map(|(piece, _)| piece)
}

/// Kit piece for a note-entry letter.
pub fn kit_piece_for_letter(part: &Part, letter: char) -> Option<&PercussionInstrument> {
    part.percussion_instruments.iter().find(|piece| {
        piece.staff_position.is_some()
            && piece.midi_unpitched.and_then(drum_shortcut) == Some(letter)
    })
}

/// Note that plays and draws `piece`.
pub fn kit_note(piece: &PercussionInstrument, duration: Duration) -> Note {
    let mut note = Note::new(position_pitch(piece.staff_position.unwrap_or(0)), duration);
    mark_as_piece(&mut note, piece);
    note
}

fn mark_as_piece(note: &mut Note, piece: &PercussionInstrument) {
    note.is_unpitched = true;
    note.instrument_id = Some(piece.id.clone());
    note.note_head = piece.notehead.clone().unwrap_or_default();
}

/// Kit piece at the exact staff position of `pitch`.
fn piece_at<'a>(part: &'a Part, pitch: &Pitch) -> Option<&'a PercussionInstrument> {
    let position = PercussionInstrument::display_position(pitch);
    part.percussion_instruments
        .iter()
        .find(|piece| piece.staff_position == Some(position))
}

/// Give a plain note in a kit part (for example one pasted from a pitched staff) the drum
/// identity of its staff position. Returns whether the note changed.
pub fn mark_kit_note(part: &Part, note: &mut Note) -> bool {
    if note.is_rest || note.instrument_id.is_some() {
        return false;
    }
    let Some(piece) = note.pitches.first().and_then(|p| piece_at(part, p)) else {
        return false;
    };
    mark_as_piece(note, piece);
    true
}

/// `note` moved one kit piece up or down the staff, or `None` at the end of the kit.
pub(crate) fn step_kit_note(part: &Part, note: &Note, up: bool) -> Option<Note> {
    let mut order: Vec<&PercussionInstrument> = part
        .percussion_instruments
        .iter()
        .filter(|piece| piece.staff_position.is_some())
        .collect();
    order.sort_by_key(|piece| piece.staff_position);
    let current = note
        .instrument_id
        .as_deref()
        .and_then(|id| order.iter().position(|piece| piece.id == id))
        .or_else(|| {
            let piece = nearest_kit_piece(part, note.pitches.first()?)?;
            order.iter().position(|p| p.id == piece.id)
        })?;
    let next = if up {
        current + 1
    } else {
        current.checked_sub(1)?
    };
    let piece = order.get(next)?;
    let mut moved = note.clone();
    let pitch = position_pitch(piece.staff_position?);
    // The first pitch carries the note's kit piece; other chord members stay put.
    let others: Vec<Pitch> = note.pitches.iter().skip(1).filter(|p| **p != pitch).cloned().collect();
    moved.pitches = std::iter::once(pitch).chain(others).collect();
    mark_as_piece(&mut moved, piece);
    Some(moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kit_part() -> Part {
        let mut part = Part::new("Drum Kit", "D. Kit");
        part.midi_channel = DRUM_CHANNEL;
        part.percussion_instruments = standard_drum_kit(&Score::new("T", 120, 4, 4, 0, 1));
        part
    }

    #[test]
    fn every_kit_note_resolves_to_its_own_sound() {
        let part = kit_part();
        for piece in &part.percussion_instruments {
            let note = kit_note(piece, Duration::Quarter);
            assert_eq!(part.percussion_key(&note, 0), piece.midi_unpitched);
            assert_eq!(
                PercussionInstrument::display_position(&note.pitches[0]),
                piece.staff_position.unwrap()
            );
        }
    }

    #[test]
    fn letters_clicks_and_plain_notes_map_to_pieces() {
        let part = kit_part();
        let key = |letter| kit_piece_for_letter(&part, letter).and_then(|p| p.midi_unpitched);
        assert_eq!(key('B'), Some(36));
        assert_eq!(key('A'), Some(38));
        assert_eq!(key('G'), Some(42));
        let far_above = Pitch {
            step: Step::C,
            octave: 7,
            alter: 0,
            microtone_cents: 0,
        };
        let crash = nearest_kit_piece(&part, &far_above).unwrap();
        assert_eq!(crash.midi_unpitched, Some(49));

        let mut plain = Note::new(position_pitch(-3), Duration::Quarter);
        assert!(mark_kit_note(&part, &mut plain));
        assert_eq!(part.percussion_key(&plain, 0), Some(36));
        assert!(!mark_kit_note(&part, &mut Note::rest(Duration::Quarter)));
    }

    #[test]
    fn kit_ids_stay_unique_across_parts() {
        let mut score = Score::new("T", 120, 4, 4, 0, 1);
        let first = standard_drum_kit(&score);
        score.parts[0].percussion_instruments = first.clone();
        let second = standard_drum_kit(&score);
        assert!(second.iter().all(|b| first.iter().all(|a| a.id != b.id)));
    }
}
