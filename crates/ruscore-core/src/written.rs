//! Concert pitch versus written notation.
//!
//! `score.settings.key_signature` holds the concert key. A transposing staff (B♭ clarinet,
//! F horn, ...) shows a different, written key, and a percussion staff shows none. Those
//! keys are worked out here whenever the score is drawn, exported, or edited, so changing
//! the concert key or undoing it always updates every staff.

use crate::percussion::{is_kit_part, is_percussion_staff, mark_kit_note};
use crate::tab;
use acorde_core::*;
use std::borrow::Cow;

/// Key at the start of a staff that has no explicit key of its own.
fn derived_key(score: &Score, part: &Part, staff: &Staff) -> KeySignature {
    let mut key = score.settings.key_signature.clone();
    key.fifths = if is_percussion_staff(part, staff) {
        0
    } else {
        transpose_fifths(
            key.fifths,
            &key.mode,
            staff.transpose_semitones.saturating_neg(),
        )
    };
    key
}

/// Written key (in fifths) in force on a staff at `measure`.
pub fn written_key_fifths(score: &Score, part: usize, staff: usize, measure: usize) -> i8 {
    let concert = score.settings.key_signature.fifths;
    let Some(p) = score.parts.get(part) else {
        return concert;
    };
    let Some(s) = p.staves.get(staff) else {
        return concert;
    };
    s.measures
        .iter()
        .take(measure.saturating_add(1))
        .rev()
        .find_map(|m| m.key_sig.as_ref())
        .map_or_else(|| derived_key(score, p, s).fifths, |k| k.fifths)
}

/// How a key signature of `fifths` alters the notes of a letter.
pub(crate) fn key_alter(fifths: i8, step: &Step) -> i8 {
    const SHARPS: [Step; 7] = [Step::F, Step::C, Step::G, Step::D, Step::A, Step::E, Step::B];
    let Some(place) = SHARPS.iter().position(|s| s == step).map(|i| i as i8) else {
        return 0;
    };
    // Flats come in the opposite order.
    if place < fifths {
        1
    } else if 6 - place < -fifths {
        -1
    } else {
        0
    }
}

/// The note of a piano key as it is usually written in a key of `fifths`.
///
/// Notes outside the scale are spelled as in C major, moved to the key: C#, E flat, F#, G#, B flat.
pub fn spell_in_key(midi: u8, fifths: i8) -> Pitch {
    const STEPS: [Step; 7] = [Step::F, Step::C, Step::G, Step::D, Step::A, Step::E, Step::B];
    let from_c = |place: i32| (place * 7).rem_euclid(12);
    // Places on the line of fifths, C being 0.
    let lowest = i32::from(fifths) - 3;
    let place = (lowest..lowest + 12).find(|p| from_c(*p) == i32::from(midi % 12)).unwrap_or(0);
    let step = STEPS[(place + 1).rem_euclid(7) as usize].clone();
    let alter = (place + 1).div_euclid(7) as i8;
    let natural = i32::from(midi) - i32::from(alter);
    Pitch { step, octave: (natural.div_euclid(12) - 1) as i8, alter, microtone_cents: 0 }
}

/// The alteration a note without an accidental has when it is entered at `addr`: that of the
/// last note on the same line or space earlier in the bar, or else the key signature's.
pub fn entry_alter(score: &Score, addr: &NoteAddr, step: &Step, octave: i8) -> i8 {
    let by_key = key_alter(written_key_fifths(score, addr.part, addr.staff, addr.measure), step);
    let bar = score
        .parts
        .get(addr.part)
        .and_then(|p| p.staves.get(addr.staff))
        .and_then(|s| s.measures.get(addr.measure));
    let Some(bar) = bar else {
        return by_key;
    };
    let beats = |notes: &[Note]| notes.iter().map(Note::beats).sum::<f64>();
    let own = bar.voices.get(addr.voice).map_or(&[][..], |v| &v[..addr.note.min(v.len())]);
    let start = beats(own);
    let mut last = (f64::NEG_INFINITY, by_key);
    for voice in &bar.voices {
        let mut at = 0.0;
        for note in voice {
            if at >= start - 1e-6 {
                break;
            }
            let same = note.pitches.iter().find(|p| p.step == *step && p.octave == octave);
            if let Some(pitch) = same.filter(|_| !note.is_rest && at >= last.0) {
                last = (at, pitch.alter);
            }
            at += note.beats();
        }
    }
    last.1
}

/// The score as it should be drawn, exported, and played: derived keys filled in, and every
/// note of a drum part tied to a kit piece.
pub fn written_score(score: &Score) -> Cow<'_, Score> {
    let mut out = Cow::Borrowed(score);
    for (p, part) in score.parts.iter().enumerate() {
        let kit = is_kit_part(part);
        for (s, staff) in part.staves.iter().enumerate() {
            let key = derived_key(score, part, staff);
            let needs_key = key != score.settings.key_signature
                && staff.measures.first().is_some_and(|m| m.key_sig.is_none());
            if needs_key {
                out.to_mut().parts[p].staves[s].measures[0].key_sig = Some(key);
            }
            if !kit {
                continue;
            }
            for (m, measure) in staff.measures.iter().enumerate() {
                for (v, voice) in measure.voices.iter().enumerate() {
                    for (n, note) in voice.iter().enumerate() {
                        let mut marked = note.clone();
                        if mark_kit_note(part, &mut marked) {
                            out.to_mut().parts[p].staves[s].measures[m].voices[v][n] = marked;
                        }
                    }
                }
            }
        }
    }
    out
}

/// [`written_score`] plus the opening tempo mark, for the page view and PDF.
///
/// Tablature strings are renumbered for the renderer and notation is bracketed to its tab staff.
pub fn engraved_score(score: &Score) -> Cow<'_, Score> {
    let mut out = written_score(score);
    let has_tempo = score.parts.iter().flat_map(|p| &p.staves).any(|s| {
        s.measures.first().is_some_and(|m| {
            // Words alone stay alone, as in the file they came from.
            m.metronome_mark.is_some()
                || m.tempo_text.is_some()
                || m.texts.iter().any(|t| t.metronome.is_some())
        })
    });
    if !has_tempo && score.settings.tempo_bpm > 0 {
        let first = out
            .to_mut()
            .parts
            .first_mut()
            .and_then(|p| p.staves.first_mut())
            .and_then(|s| s.measures.first_mut());
        if let Some(measure) = first {
            measure.metronome_mark = Some(MetronomeMark::new(
                Duration::Quarter,
                score.settings.tempo_bpm,
            ));
        }
    }
    let twice = |m: &Measure| m.metronome_mark.is_some() && m.texts.iter().any(|t| t.metronome.is_some());
    if score.parts.iter().flat_map(|p| &p.staves).any(|s| s.measures.iter().any(twice)) {
        let staves = out.to_mut().parts.iter_mut().flat_map(|p| &mut p.staves);
        staves.flat_map(|s| &mut s.measures).for_each(crate::tempo::separate_marks);
    }
    // A new section starts a new line, which the layout does not do by itself.
    let sections = |m: &Measure| m.section_break && !m.system_break && !m.page_break;
    if score.parts.iter().flat_map(|p| &p.staves).any(|s| s.measures.iter().any(sections)) {
        let staves = out.to_mut().parts.iter_mut().flat_map(|p| &mut p.staves);
        for measure in staves.flat_map(|s| &mut s.measures).filter(|m| sections(m)) {
            measure.system_break = true;
        }
    }
    // Views only keep what belongs to the file. With one, the renderer spaces piano staves worse.
    if !score.views.is_empty() {
        let page = out.to_mut();
        page.views.clear();
        crate::lyrics::keep_font(page, score);
    }
    if crate::mid_changes::has_words(score) {
        crate::mid_changes::write_words(out.to_mut());
    }
    if tab::has_tab(score) {
        let page = out.to_mut();
        for part in &mut page.parts {
            for notation in tab::linked_pairs(part) {
                // A bracket, also where a file joined the two staves with a piano brace.
                part.staff_groups
                    .retain(|g| g.last_staff < notation || g.first_staff > notation + 1);
                part.staff_groups.push(StaffGroup {
                    first_staff: notation,
                    last_staff: notation + 1,
                    symbol: PartGroupSymbol::Bracket,
                    barlines_connect: true,
                });
            }
            for s in 0..part.staves.len() {
                if tab::is_tab_staff(&part.staves[s]) {
                    let display = tab::rhythm_display(part, s);
                    part.staves[s].presentation.tablature_rhythm_display = display;
                }
            }
        }
        tab::flip_strings_for_display(page);
    }
    out
}

/// Title to print: the editable title, or an imported first-page title when that is blank.
pub fn page_title(meta: &ScoreMetadata) -> &str {
    if meta.title.trim().is_empty() {
        meta.display_title().trim()
    } else {
        meta.title.trim()
    }
}

/// Undo what file formats spell out per staff, after loading.
///
/// Files store the written key on every staff and repeat the tempo in the first bar. Left in
/// place, those copies would hide later changes to the concert key or tempo. A staff whose key
/// disagrees with the rest (or is spelled differently) keeps its own.
pub fn normalize_loaded_score(score: &mut Score) {
    crate::signatures::normalize_opening(score);
    normalize_keys(score);
    normalize_tempo(score);
    tab::normalize_tablature(score);
}

fn normalize_keys(score: &mut Score) {
    let opening = score.settings.key_signature.clone();
    let mut concert: Option<(KeySignature, bool)> = None;
    let mut agree = true;
    for part in &score.parts {
        for staff in &part.staves {
            if is_percussion_staff(part, staff) {
                continue;
            }
            let Some(first) = staff.measures.first() else {
                continue;
            };
            // Tab staves show no key, so files often leave it out there.
            if tab::is_tab_staff(staff) && first.key_sig.is_none() {
                continue;
            }
            let mut key = first.key_sig.clone().unwrap_or_else(|| opening.clone());
            key.fifths = transpose_fifths(key.fifths, &key.mode, staff.transpose_semitones);
            let concert_pitch = staff.transpose_semitones % 12 == 0;
            match &concert {
                None => concert = Some((key, concert_pitch)),
                Some((known, known_concert)) => {
                    let same = (known.fifths - key.fifths).rem_euclid(12) == 0
                        && known.mode == key.mode;
                    agree &= same;
                    // Prefer the spelling printed on a staff that sounds as written.
                    if same && concert_pitch && !known_concert {
                        concert = Some((key, true));
                    }
                }
            }
        }
    }
    let Some((concert, _)) = concert else {
        return;
    };
    if agree {
        score.settings.key_signature = concert;
    }
    let reference = score.clone();
    for (part, ref_part) in score.parts.iter_mut().zip(&reference.parts) {
        for (staff, ref_staff) in part.staves.iter_mut().zip(&ref_part.staves) {
            let percussion = is_percussion_staff(ref_part, ref_staff);
            let Some(first) = staff.measures.first_mut() else {
                continue;
            };
            let written = first.key_sig.clone().unwrap_or_else(|| opening.clone());
            let derived = derived_key(&reference, ref_part, ref_staff);
            let unmarked_tab = tab::is_tab_staff(ref_staff) && first.key_sig.is_none();
            first.key_sig = if percussion || unmarked_tab || written == derived {
                None
            } else {
                Some(written)
            };
        }
    }
}

fn normalize_tempo(score: &mut Score) {
    let bpm = score.settings.tempo_bpm;
    for staff in score.parts.iter_mut().flat_map(|p| &mut p.staves) {
        let Some(first) = staff.measures.first_mut() else {
            continue;
        };
        let plain = |mark: &MetronomeMark| {
            let mut expected = MetronomeMark::new(Duration::Quarter, bpm);
            expected.parentheses = mark.parentheses;
            let unlabelled = mark
                .written
                .as_ref()
                .is_none_or(|w| w.before.trim().is_empty() && w.after.trim().is_empty());
            expected.written = mark.written.clone();
            unlabelled && *mark == expected
        };
        if first.metronome_mark.as_ref().is_some_and(plain) && first.tempo_text.is_none() {
            first.metronome_mark = None;
        }
        if first.metronome_mark.is_none() && first.tempo == Some(bpm) {
            first.tempo = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruments::{add_instrument_command, preset};
    use crate::AppScore;

    fn app_with(ids: &[&str], fifths: i8) -> AppScore {
        let mut app = AppScore::new_with_score(Score::new("T", 96, 4, 4, fifths, 2));
        for id in ids {
            let cmd = add_instrument_command(app.score(), preset(id).unwrap());
            app.apply(cmd).unwrap();
        }
        app
    }

    #[test]
    fn piano_keys_are_spelled_to_suit_the_key() {
        let spell = |fifths: i8, keys: &[u8]| {
            let names = keys.iter().map(|key| {
                let p = spell_in_key(*key, fifths);
                assert_eq!(p.to_midi(), i16::from(*key), "{p:?}");
                format!("{}{}{}", p.step.to_char(), ["bb", "b", "", "#", "##"][(p.alter + 2) as usize], p.octave)
            });
            names.collect::<Vec<_>>().join(" ")
        };
        assert_eq!(spell(0, &[60, 61, 63, 66, 68, 70]), "C4 C#4 Eb4 F#4 G#4 Bb4");
        assert_eq!(spell(4, &[63, 65, 70]), "D#4 E#4 A#4");
        assert_eq!(spell(-3, &[63, 66, 68, 70]), "Eb4 Gb4 Ab4 Bb4");
        // C flat and B sharp belong to the octave of their letter.
        assert_eq!(spell(-7, &[59, 60]), "Cb4 C4");
        assert_eq!(spell(7, &[60]), "B#3");
        for fifths in -7..=7 {
            spell(fifths, &(0..=127).collect::<Vec<_>>());
        }
    }

    #[test]
    fn letters_follow_the_key_signature() {
        let altered = |fifths: i8| -> String {
            let steps = [Step::C, Step::D, Step::E, Step::F, Step::G, Step::A, Step::B];
            let sign = if fifths < 0 { -1 } else { 1 };
            let on = steps.iter().filter(|s| key_alter(fifths, s) == sign);
            on.map(Step::to_char).collect()
        };
        assert_eq!(altered(0), "");
        assert_eq!(altered(1), "F");
        assert_eq!(altered(3), "CFG");
        assert_eq!(altered(7), "CDEFGAB");
        assert_eq!(altered(-1), "B");
        assert_eq!(altered(-3), "EAB");
        assert_eq!(altered(-7), "CDEFGAB");
    }

    #[test]
    fn transposing_staves_get_their_written_key() {
        let mut app = app_with(&["clarinet-bb", "alto-sax", "horn-f", "contrabass", "drum-kit"], 0);
        let fifths = |app: &AppScore| -> Vec<i8> {
            (0..6)
                .map(|p| written_key_fifths(app.score(), p, 0, 1))
                .collect()
        };
        assert_eq!(fifths(&app), [0, 2, 3, 1, 0, 0]);

        app.apply(Command::SetKeySignature(SetKeySignatureCmd { fifths: -3 }))
            .unwrap();
        assert_eq!(fifths(&app), [-3, -1, 0, -2, -3, 0]);
        app.undo().unwrap();
        assert_eq!(fifths(&app), [0, 2, 3, 1, 0, 0]);
    }

    #[test]
    fn written_score_fills_keys_and_normalizing_removes_them() {
        let app = app_with(&["clarinet-bb", "drum-kit"], 2);
        let mut saved = written_score(app.score()).into_owned();
        let first_key = |s: &Score, p: usize| {
            s.parts[p].staves[0].measures[0].key_sig.clone().map(|k| k.fifths)
        };
        assert_eq!(first_key(&saved, 0), None);
        assert_eq!(first_key(&saved, 1), Some(4));
        assert_eq!(first_key(&saved, 2), Some(0));

        normalize_loaded_score(&mut saved);
        assert_eq!(saved.settings.key_signature.fifths, 2);
        assert!((0..3).all(|p| first_key(&saved, p).is_none()));
    }

    #[test]
    fn staves_in_unrelated_keys_keep_them() {
        let mut score = app_with(&["flute"], 0).score().clone();
        let key = KeySignature {
            fifths: 3,
            ..Default::default()
        };
        score.parts[1].staves[0].measures[0].key_sig = Some(key);
        normalize_loaded_score(&mut score);
        assert_eq!(written_key_fifths(&score, 0, 0, 0), 0);
        assert_eq!(written_key_fifths(&score, 1, 0, 0), 3);
    }

    #[test]
    fn engraved_score_shows_the_current_tempo() {
        let app = app_with(&[], 0);
        let engraved = engraved_score(app.score());
        let mark = engraved.parts[0].staves[0].measures[0].metronome_mark.clone();
        assert_eq!(mark.unwrap().per_minute, 96);
        assert!(app.score().parts[0].staves[0].measures[0].metronome_mark.is_none());
    }
}
