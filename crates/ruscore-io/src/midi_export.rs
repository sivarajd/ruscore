//! What the engine leaves out of the MIDI files it writes: the loudness and muting of single
//! notes, and instruments that change during the piece.

use midly::num::{u28, u7};
use midly::{MidiMessage, Smf, TrackEvent, TrackEventKind};
use ruscore_core::details::{note_factor, NoteDetails};
use ruscore_core::mid_changes::with_lasting_instruments;
use ruscore_core::percussion::DRUM_CHANNEL;
use ruscore_core::{to_playback_events, Score};
use std::collections::{HashMap, VecDeque};

fn needed(score: &Score) -> bool {
    let mut measures = score.parts.iter().flat_map(|p| &p.staves).flat_map(|s| &s.measures);
    let detailed = |d: NoteDetails| !d.loudness.is_empty() || !d.silent.is_empty();
    measures.any(|m| {
        m.instrument_change.is_some() || m.voices.iter().flatten().any(|n| detailed(NoteDetails::of(n)))
    })
}

/// How a note is to be played: a factor for its loudness, none for silence, and the program.
type Wanted = (Option<f32>, u8);

/// Complete the file that the engine wrote for `score`.
///
/// The engine's notes and those of playback are the same, so the first C of a track is the first
/// C of its part, and so on. Where their numbers differ, as with ornaments, a pitch stays as it is.
pub fn complete(bytes: Vec<u8>, score: &Score) -> Vec<u8> {
    if !needed(score) {
        return bytes;
    }
    let Ok(mut file) = Smf::parse(&bytes) else { return bytes };
    if file.tracks.len() != score.parts.len() + 1 {
        return bytes;
    }
    let score = with_lasting_instruments(score);
    let mut events = to_playback_events(&score, &Default::default());
    events.sort_by(|a, b| a.time_secs.total_cmp(&b.time_secs));
    let mut wanted: HashMap<(usize, u8), VecDeque<Wanted>> = HashMap::new();
    for e in &events {
        wanted.entry((e.part_index, e.pitch_midi)).or_default().push_back((note_factor(&score, e), e.program));
    }
    for (part, track) in file.tracks.iter_mut().skip(1).enumerate() {
        let is_on = |m: &MidiMessage| matches!(m, MidiMessage::NoteOn { vel, .. } if *vel > 0);
        let mut counts: HashMap<u8, usize> = HashMap::new();
        for event in track.iter() {
            if let TrackEventKind::Midi { message: message @ MidiMessage::NoteOn { key, .. }, .. } = event.kind {
                *counts.entry(key.as_int()).or_default() += usize::from(is_on(&message));
            }
        }
        wanted.retain(|(p, key), list| *p != part || counts.get(key) == Some(&list.len()));
        let own_programs = !score.parts[part].midi_program_changes.is_empty();
        let mut programs: HashMap<u8, u8> = HashMap::new();
        let mut out: Vec<TrackEvent> = Vec::with_capacity(track.len());
        for mut event in track.drain(..) {
            if let TrackEventKind::Midi { channel, message } = &mut event.kind {
                let channel = *channel;
                match message {
                    MidiMessage::ProgramChange { program } => {
                        programs.insert(channel.as_int(), program.as_int());
                    }
                    MidiMessage::NoteOn { key, vel } if *vel > 0 => {
                        let next = wanted.get_mut(&(part, key.as_int())).and_then(VecDeque::pop_front);
                        if let Some((factor, program)) = next {
                            // A velocity of 0 is no note at all.
                            let played = factor.map(|f| (f32::from(vel.as_int()) * f).round().clamp(1.0, 127.0));
                            *vel = u7::new(played.unwrap_or(0.0) as u8);
                            let changes = programs.get(&channel.as_int()) != Some(&program);
                            if changes && !own_programs && channel.as_int() != DRUM_CHANNEL && program < 128 {
                                let message = MidiMessage::ProgramChange { program: u7::new(program) };
                                let delta = std::mem::replace(&mut event.delta, u28::new(0));
                                out.push(TrackEvent { delta, kind: TrackEventKind::Midi { channel, message } });
                                programs.insert(channel.as_int(), program);
                            }
                        }
                    }
                    _ => {}
                }
            }
            out.push(event);
        }
        *track = out;
    }
    let mut written = Vec::new();
    match file.write_std(&mut written) {
        Ok(()) => written,
        Err(_) => bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::instruments::preset;
    use ruscore_core::{AppScore, Duration, Note, Pitch, Step};

    #[test]
    fn loudness_and_instruments_are_written() {
        let mut score = Score::new("Test", 120, 4, 4, 0, 2);
        score.parts[0].midi_program = 73;
        for measure in &mut score.parts[0].staves[0].measures {
            measure.voices[0] = vec![Note::new(Pitch::new(Step::A, 4), Duration::Quarter); 4];
        }
        let plain = crate::export_bytes(&score, "mid").unwrap();
        assert_eq!(complete(plain.clone(), &score), plain);
        let notes = &mut score.parts[0].staves[0].measures[0].voices[0];
        NoteDetails { loudness: vec![32], ..Default::default() }.put(&mut notes[1]);
        NoteDetails { silent: vec![0], ..Default::default() }.put(&mut notes[2]);
        let mut app = AppScore::new_with_score(score);
        app.change_instrument_from(0, 1, preset("oboe")).unwrap();
        let bytes = crate::export_bytes(app.score(), "mid").unwrap();
        let file = Smf::parse(&bytes).unwrap();
        let mut heard = Vec::new();
        for event in &file.tracks[1] {
            match event.kind {
                TrackEventKind::Midi { message: MidiMessage::NoteOn { vel, .. }, .. } => heard.push(vel.as_int()),
                TrackEventKind::Midi { message: MidiMessage::ProgramChange { program }, .. } => {
                    heard.push(100 + program.as_int())
                }
                _ => {}
            }
        }
        let full = heard[1];
        // Muted notes and notes that end both have no velocity.
        heard.retain(|v| *v > 0);
        assert_eq!(heard, [173, full, full / 2, full, 168, full, full, full, full]);
    }
}
