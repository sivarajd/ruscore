//! Drum chords in MuseScore files. The engine only handles single drum notes: it writes the first
//! piece of a chord for every one of its notes, and reads the keys of a chord as pitches.

use crate::mscx_marks::chords;
use ruscore_core::percussion::note_from_drum_keys;
use ruscore_core::{Note, NoteHead, Part, Score};

/// MuseScore's number for the name of each key of an octave, from C.
const NAMES: [u8; 12] = [14, 21, 16, 23, 18, 13, 20, 15, 22, 17, 24, 19];

fn is_drum_chord(note: &Note) -> bool {
    note.is_unpitched && note.pitches.len() > 1
}

/// Whether `score` has drum chords.
pub fn needed(score: &Score) -> bool {
    chords(score).any(is_drum_chord)
}

/// Give each note of a drum chord in the MuseScore text written from `score` its own piece.
pub fn write(text: &mut String, score: &Score) {
    const CHORD: &str = "<Chord>";
    if !needed(score) || text.matches(CHORD).count() != chords(score).count() {
        return;
    }
    let owners = score.parts.iter().flat_map(|part| {
        let measures = part.staves.iter().flat_map(|staff| &staff.measures);
        measures.flat_map(|m| m.voices.iter().flatten()).filter(|n| !n.is_rest).map(move |_| part)
    });
    let mut pieces = text.split(CHORD);
    let mut out = String::with_capacity(text.len());
    out += pieces.next().unwrap_or_default();
    for ((note, part), piece) in chords(score).zip(owners).zip(pieces) {
        out += CHORD;
        let end = piece.find("</Chord>").unwrap_or(piece.len());
        match is_drum_chord(note).then(|| own_pieces(&piece[..end], part, note)).flatten() {
            Some(body) => {
                out += &body;
                out += &piece[end..];
            }
            None => out += piece,
        }
    }
    *text = out;
}

fn own_pieces(chord: &str, part: &Part, note: &Note) -> Option<String> {
    const NOTE: &str = "<Note>";
    const NAME_END: &str = "</tpc>";
    let mut notes = chord.split(NOTE);
    let mut out = notes.next()?.to_string();
    let mut written = 0;
    for (i, text) in notes.enumerate() {
        let key = part.percussion_key(note, i)?;
        let head = part.percussion_instruments.iter().find(|p| p.midi_unpitched == Some(key));
        let head = head.and_then(|p| p.notehead.as_ref()).and_then(head_name);
        let mut rest = &text[text.find(NAME_END)? + NAME_END.len()..];
        if note.note_head != NoteHead::Normal && rest.starts_with("<head>") {
            rest = &rest[rest.find("</head>")? + "</head>".len()..];
        }
        out += &format!("{NOTE}<pitch>{key}</pitch><tpc>{}</tpc>", NAMES[usize::from(key % 12)]);
        if let Some(head) = head {
            out += &format!("<head>{head}</head>");
        }
        out += rest;
        written += 1;
    }
    (written == note.pitches.len()).then_some(out)
}

/// MuseScore's name for the noteheads of drum kits other than the normal one.
fn head_name(head: &NoteHead) -> Option<&'static str> {
    match head {
        NoteHead::X => Some("x"),
        NoteHead::Diamond => Some("diamond"),
        _ => None,
    }
}

/// Put the drum chords of a score read from a MuseScore file on the drum staff.
pub fn restore(score: &mut Score) {
    for part in score.parts.iter_mut().filter(|p| !p.percussion_instruments.is_empty()) {
        let mut staves = std::mem::take(&mut part.staves);
        let measures = staves.iter_mut().flat_map(|s| &mut s.measures);
        for note in measures.flat_map(|m| m.voices.iter_mut().flatten()) {
            note_from_drum_keys(part, note, false);
        }
        part.staves = staves;
    }
}

#[cfg(test)]
mod tests {
    use crate::{export_bytes, import_bytes};
    use ruscore_core::instruments::{add_instrument_command, preset};
    use ruscore_core::percussion::note_from_drum_keys;
    use ruscore_core::{AppScore, Duration, Note, Pitch, Score};

    fn keys(score: &Score) -> Vec<Vec<Option<u8>>> {
        let part = &score.parts[1];
        let notes = part.staves[0].measures[0].voices[0].iter().filter(|n| !n.is_rest);
        notes.map(|n| (0..n.pitches.len()).map(|i| part.percussion_key(n, i)).collect()).collect()
    }

    #[test]
    fn drum_chords_keep_their_sounds_in_musescore_files() {
        let mut app = AppScore::new_with_score(Score::new("Drums", 100, 4, 4, 0, 1));
        app.apply(add_instrument_command(app.score(), preset("drum-kit").unwrap())).unwrap();
        let mut score = app.score().clone();
        let part = &score.parts[1];
        let chords = [[38, 42], [46, 38], [49, 38], [42, 42]].map(|chord| {
            let mut note = Note::new(Pitch::from_midi(chord[0], false), Duration::Quarter);
            note.pitches.push(Pitch::from_midi(chord[1], false));
            note_from_drum_keys(part, &mut note, true);
            note
        });
        score.parts[1].staves[0].measures[0].voices[0] = chords.to_vec();
        let before = keys(&score);
        assert_eq!(before[..2], [vec![Some(38), Some(42)], vec![Some(46), Some(38)]]);
        for ext in ["mscx", "mscz"] {
            let bytes = export_bytes(&score, ext).unwrap();
            let loaded = import_bytes(&bytes, ext).unwrap();
            assert_eq!(keys(&loaded), before, "{ext}");
        }
        let text = String::from_utf8(export_bytes(&score, "mscx").unwrap()).unwrap();
        assert!(text.contains("<pitch>38</pitch><tpc>16</tpc></Note><Note><pitch>42</pitch><tpc>20</tpc><head>x</head>"));
    }

    #[test]
    fn drum_chords_that_cannot_be_drawn_keep_their_keys() {
        let kit = preset("drum-kit").unwrap();
        let mut app = AppScore::new_with_score(Score::new("Drums", 100, 4, 4, 0, 1));
        app.apply(add_instrument_command(app.score(), kit)).unwrap();
        let part = &app.score().parts[1];
        // Two hi-hat sounds in one place, and a key the kit does not have.
        for keys in [[42, 46], [38, 81]] {
            let mut note = Note::new(Pitch::from_midi(keys[0], false), Duration::Quarter);
            note.pitches.push(Pitch::from_midi(keys[1], false));
            let before = note.pitches.clone();
            assert!(!note_from_drum_keys(part, &mut note, false));
            assert_eq!(note.pitches, before);
        }
    }
}
