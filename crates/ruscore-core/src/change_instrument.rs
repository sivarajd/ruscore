//! Giving a part another instrument. The notes keep their sound: on an instrument that
//! transposes differently they are written at other pitches, in another key.

use crate::brackets::drop_staff;
use crate::instruments::{free_channel, InstrumentPreset};
use crate::mixer::{part_mix, set_part_mix};
use crate::percussion::{is_kit_part, is_percussion_staff, standard_drum_kit, DRUM_CHANNEL};
use crate::signatures::{empty_staff_like, put_clef};
use crate::tab::{is_tab_staff, linked_partner, normalize_tablature, tab_config, to_notation};
use crate::tab::{tunings_for, tunings_for_part};
use crate::written::written_key_fifths;
use crate::AppScore;
use acorde_core::model::commands::apply_command;
use acorde_core::*;

/// Why `part` cannot become `preset`, if it cannot.
pub fn change_refused(part: &Part, preset: &InstrumentPreset) -> Option<&'static str> {
    let mut notes = part.staves.iter().flat_map(|s| &s.measures).flat_map(|m| m.voices.iter().flatten());
    let drums = is_drums(part);
    (drums != preset.drum_kit && notes.any(|n| !n.is_rest)).then_some(if drums {
        "Drum notes cannot be played by another instrument"
    } else {
        "These notes cannot be played by a drum kit"
    })
}

impl AppScore {
    /// Turn a part into `preset` in one undo step: its name, sound, clefs, key and staves.
    ///
    /// Staves the new instrument lacks are added, and those it has no use for go when they are
    /// empty.
    pub fn change_instrument(&mut self, part: usize, preset: &InstrumentPreset) -> Result<ChangeHint, Error> {
        let old = self.score().parts.get(part).ok_or(Error::PartNotFound(part))?;
        if let Some(reason) = change_refused(old, preset) {
            return Err(Error::InvalidCommand(reason.into()));
        }
        self.edit_score("Change Instrument", |score| {
            let drums = is_drums(&score.parts[part]);
            if drums != preset.drum_kit {
                switch_drums(score, part, preset);
            }
            if !preset.drum_kit {
                change_tablature(score, part, preset)?;
                transpose_part(score, part, preset.transpose)?;
                change_staves(score, part, preset)?;
            }
            set_identity(&mut score.parts[part], preset);
            normalize_tablature(score);
            Ok(())
        })
    }
}

fn is_drums(part: &Part) -> bool {
    is_kit_part(part) || part.staves.first().is_some_and(|s| is_percussion_staff(part, s))
}

/// Name and sound. What a file said about the old instrument's sound goes.
fn set_identity(part: &mut Part, preset: &InstrumentPreset) {
    part.name = preset.name.to_string();
    part.short_name = preset.short_name.to_string();
    part.midi_program = preset.program;
    part.midi_program_changes.clear();
    part.named_channels.clear();
    part.instrument = None;
    if !preset.drum_kit {
        part.percussion_instruments.clear();
    }
    for staff in &mut part.staves {
        if let Some(first) = staff.measures.first_mut() {
            first.instrument_change = None;
        }
        for measure in &mut staff.measures {
            measure.channel_switches.clear();
            if !preset.drum_kit {
                measure.voices.iter_mut().flatten().for_each(|n| n.instrument_id = None);
            }
        }
    }
}

/// Make drums of a part without notes, or the other way round.
fn switch_drums(score: &mut Score, index: usize, preset: &InstrumentPreset) {
    let channel = if preset.drum_kit { DRUM_CHANNEL } else { free_channel(score) };
    let kit = if preset.drum_kit { standard_drum_kit(score) } else { Vec::new() };
    let bars = score.measure_count();
    let keys: Vec<Option<KeySignature>> = (0..bars).map(|m| concert_key_at(score, index, m)).collect();
    let part = &mut score.parts[index];
    let mix = part_mix(part);
    set_part_mix(part, Default::default());
    part.midi_channel = channel;
    set_part_mix(part, mix);
    part.percussion_instruments = kit;
    part.staves.truncate(1);
    part.staff_groups.clear();
    for staff in &mut part.staves {
        to_notation(staff);
        staff.transpose_semitones = 0;
        let clef = preset.clefs.first().and_then(|c| Clef::from_name(c)).unwrap_or(Clef::Treble);
        staff.presentation = Staff::new(clef.clone()).presentation;
        staff.clef = clef;
        for (m, measure) in staff.measures.iter_mut().enumerate() {
            measure.clef = None;
            measure.mid_clefs.clear();
            measure.key_sig = keys.get(m).cloned().flatten().filter(|_| !preset.drum_kit);
        }
    }
}

/// The concert key that starts at bar `m`, read from an instrument other than `skip`.
fn concert_key_at(score: &Score, skip: usize, m: usize) -> Option<KeySignature> {
    let others = score.parts.iter().enumerate().filter(|(p, _)| *p != skip).map(|(_, part)| part);
    let staves = others.flat_map(|part| part.staves.iter().filter(|s| !is_percussion_staff(part, s)));
    let keys = staves.filter_map(|s| {
        let mut key = s.measures.get(m)?.key_sig.clone()?;
        key.fifths = transpose_fifths(key.fifths, &key.mode, s.transpose_semitones);
        Some((s.transpose_semitones % 12 != 0, key))
    });
    // An instrument that sounds as written spells the key as it was chosen.
    keys.min_by_key(|(transposes, _)| *transposes).map(|(_, key)| key)
}

/// Keep tablature on fretted instruments, retuned if need be, and end it on others.
fn change_tablature(score: &mut Score, index: usize, preset: &InstrumentPreset) -> Result<(), Error> {
    let part = &score.parts[index];
    let tunings = tunings_for(preset.id);
    let retune = tunings != tunings_for_part(part);
    for s in (0..part.staves.len()).rev() {
        let part = &mut score.parts[index];
        if !is_tab_staff(&part.staves[s]) {
            continue;
        }
        match tunings.first() {
            Some(tuning) if retune => {
                part.staves[s].tablature = Some(tab_config(tuning.strings, 0));
                for measure in &mut part.staves[s].measures {
                    measure.tablature_change = None;
                }
            }
            Some(_) => {}
            // The notation above already shows these notes.
            None if linked_partner(part, s).is_some() => remove_staff(score, index, s)?,
            None => to_notation(&mut part.staves[s]),
        }
    }
    Ok(())
}

fn change_staves(score: &mut Score, index: usize, preset: &InstrumentPreset) -> Result<(), Error> {
    let clefs: Vec<Clef> = preset.clefs.iter().filter_map(|c| Clef::from_name(c)).collect();
    let notation = |part: &Part| -> Vec<usize> {
        (0..part.staves.len()).filter(|s| !is_tab_staff(&part.staves[*s])).collect()
    };
    for s in notation(&score.parts[index]).into_iter().skip(1).rev() {
        let part = &score.parts[index];
        if notation(part).len() > clefs.len() && is_unused(part, s) {
            remove_staff(score, index, s)?;
        }
    }
    let time = score.settings.time_signature.clone();
    let part = &mut score.parts[index];
    let mut staves = notation(part);
    if staves.is_empty() {
        // Tablature alone takes the place of the notation.
        staves.push(0);
    }
    for (n, clef) in clefs.iter().enumerate() {
        if let Some(&s) = staves.get(n) {
            let tab = linked_partner(part, s);
            for s in std::iter::once(s).chain(tab) {
                if part.staves[s].clef != *clef {
                    put_clef(&mut part.staves[s], 0, clef.clone());
                }
            }
        } else if let Some(above) = part.staves.last() {
            let staff = empty_staff_like(above, clef.clone(), &time);
            part.staves.push(staff);
        }
    }
    let tabs = part.staves.iter().any(is_tab_staff);
    if clefs.len() > 1 && !tabs && part.staff_groups.is_empty() {
        part.staff_groups.push(StaffGroup {
            first_staff: 0,
            last_staff: 1,
            symbol: PartGroupSymbol::Brace,
            barlines_connect: true,
        });
    }
    Ok(())
}

/// Whether nothing would be missed if staff `s` went.
fn is_unused(part: &Part, s: usize) -> bool {
    let notes = |staff: &Staff| -> Vec<Note> {
        staff.measures.iter().flat_map(|m| m.voices.iter().flatten().cloned()).collect()
    };
    let bare = |n: &Note| {
        n.is_rest && n.chord_symbol.is_none() && n.lyric.is_none() && n.dynamic.is_none() && n.technique_text.is_none()
    };
    let visited = |n: &Note| n.cross_staff.as_ref().is_some_and(|c| c.target_staff == s);
    notes(&part.staves[s]).iter().all(bare)
        && part.staves[s].measures.iter().all(|m| {
            m.texts.is_empty()
                && m.expression_text.is_none()
                && m.figured_bass.is_empty()
                && m.figured_bass_groups.is_empty()
                && m.timed_dynamics.is_empty()
        })
        && !part.staves.iter().flat_map(notes).any(|n| visited(&n))
}

fn remove_staff(score: &mut Score, part_index: usize, staff_index: usize) -> Result<(), Error> {
    apply_command(&Command::DeleteStaff(DeleteStaffCmd { part_index, staff_index }), score)?;
    let part = &mut score.parts[part_index];
    drop_staff(part, staff_index);
    let notes = part.staves.iter_mut().flat_map(|s| &mut s.measures).flat_map(|m| m.voices.iter_mut().flatten());
    for cross in notes.filter_map(|n| n.cross_staff.as_mut()) {
        if cross.target_staff > staff_index {
            cross.target_staff -= 1;
        }
    }
    Ok(())
}

/// Write the part for an instrument that sounds `transpose` semitones from what is written.
fn transpose_part(score: &mut Score, index: usize, transpose: i8) -> Result<(), Error> {
    for s in 0..score.parts[index].staves.len() {
        let staff = &score.parts[index].staves[s];
        let was = staff.transpose_semitones;
        if was == transpose {
            continue;
        }
        let bars = staff.measures.len();
        let mut new_keys = Vec::new();
        for (m, measure) in staff.measures.iter().enumerate() {
            new_keys.push(measure.key_sig.clone().map(|mut key| {
                let mut concert = transpose_fifths(key.fifths, &key.mode, was);
                let other = concert_key_at(score, index, m).map(|k| k.fifths);
                // The same key, F sharp or G flat, should be spelled alike everywhere.
                if let Some(other) = other.filter(|o| (o - concert) % 12 == 0) {
                    concert = other;
                }
                key.fifths = transpose_fifths(concert, &key.mode, transpose.saturating_neg());
                key
            }));
        }
        let key_at = |score: &Score, m| written_key_fifths(score, index, s, m);
        let old: Vec<i8> = (0..bars).map(|m| key_at(score, m)).collect();
        let staff = &mut score.parts[index].staves[s];
        staff.transpose_semitones = transpose;
        for (measure, key) in staff.measures.iter_mut().zip(new_keys) {
            measure.key_sig = key;
        }
        let shift: Vec<i8> = (0..bars).map(|m| key_at(score, m) - old[m]).collect();
        let semitones = i16::from(was) - i16::from(transpose);
        let staff = &mut score.parts[index].staves[s];
        for (measure, fifths) in staff.measures.iter_mut().zip(shift) {
            for note in measure.voices.iter_mut().flatten() {
                if let Some(chord) = &mut note.chord_symbol {
                    chord.root = moved_name(&chord.root, fifths);
                    chord.bass = chord.bass.as_deref().map(|b| moved_name(b, fifths));
                }
                if note.is_unpitched {
                    continue;
                }
                for pitch in &mut note.pitches {
                    *pitch = moved_pitch(pitch, semitones, fifths).ok_or_else(|| {
                        Error::InvalidCommand("some notes are too high or too low for it".into())
                    })?;
                }
            }
        }
    }
    Ok(())
}

/// Letters in the order sharps are added: each is a fifth above the one before.
const FIFTHS: [Step; 7] = [Step::F, Step::C, Step::G, Step::D, Step::A, Step::E, Step::B];

/// A letter and its accidental, moved like a key signature that gains `by` sharps. That keeps
/// every note at the same degree of the scale.
fn moved_step(step: &Step, alter: i8, by: i8) -> (Step, i8) {
    let place = FIFTHS.iter().position(|s| s == step).unwrap_or(0) as i8 + by;
    (FIFTHS[place.rem_euclid(7) as usize].clone(), alter + place.div_euclid(7))
}

fn moved_pitch(pitch: &Pitch, semitones: i16, fifths: i8) -> Option<Pitch> {
    let midi = pitch.to_midi() + semitones;
    let sounding = u8::try_from(midi).ok().filter(|m| *m <= 127)?;
    let (step, alter) = moved_step(&pitch.step, pitch.alter, fifths);
    let mut out = if (-2..=2).contains(&alter) {
        let octave = (midi - i16::from(alter) - i16::from(step.to_semitone())) / 12 - 1;
        Pitch::with_alter(step, octave as i8, alter)
    } else {
        Pitch::from_midi(sounding, alter < 0)
    };
    out.microtone_cents = pitch.microtone_cents;
    Some(out)
}

/// A chord root such as "Bb"; anything else is left alone.
fn moved_name(name: &str, fifths: i8) -> String {
    let mut chars = name.chars();
    let Some(step) = chars.next().and_then(Step::from_char) else {
        return name.to_string();
    };
    let mut alter = 0;
    for c in chars {
        alter += match c {
            '#' | '♯' => 1,
            'b' | '♭' => -1,
            _ => return name.to_string(),
        };
    }
    let (step, alter) = moved_step(&step, alter, fifths);
    let sign = if alter < 0 { "b" } else { "#" };
    format!("{}{}", step.to_char(), sign.repeat(usize::from(alter.unsigned_abs())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruments::{preset, INSTRUMENTS};
    use crate::setup::{InstrumentChoice, ScoreSetup};
    use crate::tab::{linked_pairs, positions, TabLayout, TabOptions};
    use crate::mixer::StripMix;
    use crate::NoteAddr;

    fn at(staff: usize, measure: usize, note: usize) -> NoteAddr {
        NoteAddr { part: 0, staff, measure, voice: 0, note }
    }

    fn app(ids: &[&str], fifths: i8) -> AppScore {
        let instruments = ids.iter().map(|id| InstrumentChoice::new(preset(id).unwrap())).collect();
        let score = ScoreSetup { instruments, bars: 4, ..Default::default() }.build().unwrap();
        let mut app = AppScore::new_with_score(score);
        app.set_key_from(0, fifths).unwrap();
        app
    }

    fn write(app: &mut AppScore, staff: usize, pitches: &[(Step, i8, i8)]) {
        for (i, (step, octave, alter)) in pitches.iter().enumerate() {
            let pitch = Pitch::with_alter(step.clone(), *octave, *alter);
            app.overwrite_note_at(&at(staff, i / 4, i % 4), Note::new(pitch, Duration::Quarter)).unwrap();
        }
    }

    fn written(app: &AppScore, staff: usize) -> Vec<String> {
        let bars = &app.score().parts[0].staves[staff].measures;
        let pitches = bars.iter().flat_map(|m| m.voices[0].iter().flat_map(|n| &n.pitches));
        let sign = |alter: i8| if alter < 0 { "b" } else { "#" }.repeat(usize::from(alter.unsigned_abs()));
        pitches.map(|p| format!("{}{}{}", p.step.to_char(), sign(p.alter), p.octave)).collect()
    }

    fn sounding(app: &AppScore) -> Vec<i16> {
        let staves = app.score().parts[0].staves.iter();
        let of = |s: &Staff| -> Vec<i16> {
            let notes = s.measures.iter().flat_map(|m| m.voices.iter().flatten());
            notes.flat_map(|n| &n.pitches).map(|p| p.to_midi() + i16::from(s.transpose_semitones)).collect()
        };
        staves.flat_map(of).collect()
    }

    fn change(app: &mut AppScore, id: &str) {
        app.change_instrument(0, preset(id).unwrap()).unwrap();
        assert!(validate(app.score()).errors.is_empty(), "{id}");
    }

    #[test]
    fn notes_keep_their_sound_and_their_place_in_the_key() {
        let mut app = app(&["flute", "violin"], -1);
        write(&mut app, 0, &[(Step::F, 4, 0), (Step::B, 4, -1), (Step::B, 4, 0), (Step::C, 5, 1)]);
        app.set_chord_symbol(&at(0, 0, 0), crate::parse_chord_symbol("Bb/F")).unwrap();
        let (before, sound) = (written(&app, 0), sounding(&app));

        change(&mut app, "clarinet-bb");
        assert_eq!(written(&app, 0), ["G4", "C5", "C#5", "D#5"]);
        assert_eq!(sounding(&app), sound);
        assert_eq!(written_key_fifths(app.score(), 0, 0, 0), 1);
        let chord = app.note_at(&at(0, 0, 0)).unwrap().chord_symbol.clone().unwrap();
        assert_eq!((chord.root.as_str(), chord.bass.as_deref()), ("C", Some("G")));
        let part = &app.score().parts[0];
        assert_eq!((part.name.as_str(), part.short_name.as_str(), part.midi_program), ("Clarinet in B♭", "Cl.", 71));

        change(&mut app, "alto-sax");
        assert_eq!(written(&app, 0), ["D5", "G5", "G#5", "A#5"]);
        change(&mut app, "flute");
        assert_eq!(written(&app, 0), before);
        for _ in 0..3 {
            app.undo().unwrap();
        }
        assert_eq!(app.score().parts[0].name, "Flute");
        assert_eq!(written(&app, 0), before);
    }

    #[test]
    fn key_changes_follow_and_are_spelled_like_the_other_staves() {
        let mut app = app(&["flute", "violin"], 0);
        app.set_key_from(2, -6).unwrap();
        change(&mut app, "clarinet-bb");
        assert_eq!(written_key_fifths(app.score(), 0, 0, 0), 2);
        assert_eq!(written_key_fifths(app.score(), 0, 0, 2), -4);
        change(&mut app, "oboe");
        assert_eq!(written_key_fifths(app.score(), 0, 0, 1), 0);
        assert_eq!(written_key_fifths(app.score(), 0, 0, 3), -6);
    }

    #[test]
    fn staves_come_and_go_but_never_with_notes() {
        let mut app = app(&["flute"], 0);
        write(&mut app, 0, &[(Step::C, 5, 0)]);
        change(&mut app, "organ");
        let clefs = |app: &AppScore| -> Vec<Clef> {
            app.score().parts[0].staves.iter().map(|s| s.clef.clone()).collect()
        };
        assert_eq!(clefs(&app), [Clef::Treble, Clef::Bass, Clef::Bass]);
        assert_eq!(app.score().parts[0].staff_groups.len(), 1);
        change(&mut app, "cello");
        assert_eq!(clefs(&app), [Clef::Bass]);
        assert!(app.score().parts[0].staff_groups.is_empty());

        change(&mut app, "piano");
        write(&mut app, 1, &[(Step::C, 3, 0)]);
        let sound = sounding(&app);
        change(&mut app, "clarinet-bb");
        assert_eq!(clefs(&app), [Clef::Treble, Clef::Bass]);
        assert_eq!(sounding(&app), sound);
    }

    #[test]
    fn tablature_stays_only_on_fretted_instruments() {
        for layout in [TabLayout::Both, TabLayout::Tab] {
            let guitar = preset("acoustic-guitar").unwrap();
            let tab = TabOptions { layout, ..TabOptions::for_preset(guitar.id).unwrap() };
            let choice = InstrumentChoice { tab: Some(tab), ..InstrumentChoice::new(guitar) };
            let score = ScoreSetup { instruments: vec![choice], bars: 2, ..Default::default() }.build().unwrap();
            let mut app = AppScore::new_with_score(score);
            write(&mut app, 0, &[(Step::E, 3, 0), (Step::G, 3, 0)]);
            let sound = sounding(&app);
            let staves = app.score().parts[0].staves.len();

            change(&mut app, "bass-guitar");
            let part = &app.score().parts[0];
            assert_eq!(part.staves.len(), staves);
            assert_eq!(linked_pairs(part).len(), staves - 1);
            let last = part.staves.last().unwrap();
            assert_eq!(last.tablature.as_ref().unwrap().lines, 4);
            assert_eq!(positions(&last.measures[0].voices[0][0]).len(), 1);
            assert_eq!(sounding(&app), sound);

            change(&mut app, "violin");
            let part = &app.score().parts[0];
            assert_eq!(part.staves.len(), 1);
            assert!(!part.staves.iter().any(is_tab_staff));
            assert_eq!(sounding(&app), sound[..2]);
        }
    }

    #[test]
    fn drums_change_only_while_empty() {
        let mut app = app(&["flute", "clarinet-bb"], 0);
        app.set_key_from(2, 3).unwrap();
        let quiet = StripMix { volume: 30, pan: 10 };
        app.set_part_mix(0, quiet).unwrap();
        change(&mut app, "drum-kit");
        let part = &app.score().parts[0];
        assert!(is_kit_part(part));
        assert_eq!((part.midi_channel, part_mix(part)), (DRUM_CHANNEL, quiet));
        assert_eq!(written_key_fifths(app.score(), 0, 0, 3), 0);

        change(&mut app, "trumpet-bb");
        let part = &app.score().parts[0];
        assert!(!is_kit_part(part) && part.midi_channel != DRUM_CHANNEL);
        assert_eq!(part_mix(part), quiet);
        assert_eq!(written_key_fifths(app.score(), 0, 0, 3), 5);

        write(&mut app, 0, &[(Step::C, 5, 0)]);
        assert!(app.change_instrument(0, preset("drum-kit").unwrap()).is_err());
        assert!(!is_kit_part(&app.score().parts[0]));
    }

    #[test]
    fn every_instrument_can_become_every_other() {
        for from in INSTRUMENTS {
            for to in INSTRUMENTS {
                let mut app = app(&[from.id], 2);
                if !from.drum_kit && !to.drum_kit {
                    write(&mut app, 0, &[(Step::C, 4, 1), (Step::G, 4, 0)]);
                }
                let sound = sounding(&app);
                change(&mut app, to.id);
                let part = &app.score().parts[0];
                assert_eq!(sounding(&app), sound, "{} to {}", from.id, to.id);
                assert_eq!(part.staves.len(), to.clefs.len(), "{} to {}", from.id, to.id);
                let clefs = part.staves.iter().map(|s| s.clef.clone());
                assert!(clefs.eq(to.clefs.iter().filter_map(|c| Clef::from_name(c))));
                assert_eq!(is_kit_part(part), to.drum_kit);
            }
        }
    }
}
