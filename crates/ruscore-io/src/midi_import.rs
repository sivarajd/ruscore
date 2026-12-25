//! Reading MIDI files. A file has notes and sounds but says nothing about how to write them, so
//! clefs, staves, drums and often the key are worked out here.
//!
//! The library reads the bars, tempo and controllers. The notes are written by `midi_rhythm`.

use crate::midi_names::{name_parts, text};
use crate::midi_rhythm::{Hit, Timeline, QUARTER};
use midly::num::{u28, u4, u7};
use midly::{Format, MetaMessage, MidiMessage, Smf, Timing, Track, TrackEvent, TrackEventKind};
use ruscore_core::details::{NoteDetails, PLAIN_LOUDNESS};
use ruscore_core::percussion::{drum_kit_for, note_from_drum_keys, played_by_foot, DRUM_CHANNEL};
use ruscore_core::{Clef, PartGroupSymbol, Pitch, Score, Staff, StaffGroup, Step};

const MIDDLE_C: i32 = 60;

/// A note as played, in ticks.
#[derive(Clone, Copy)]
struct Played {
    start: u64,
    end: u64,
    channel: u4,
    key: u8,
    loudness: u8,
}

/// How a track is written.
enum Writing {
    /// One staff that sounds the given number of semitones above what is written.
    Staff(Clef, i8),
    /// Treble and bass staves.
    Grand,
    /// A drum staff that uses these MIDI keys.
    Drums(Vec<u8>),
}

/// A part of the score: how it is written, the name of its track, and its notes. Those of the
/// left hand or the feet are apart.
struct Written {
    writing: Writing,
    name: String,
    notes: [Vec<Played>; 2],
}

pub fn parse(bytes: &[u8]) -> Result<Score, acorde_io::Error> {
    let Some((prepared, written, title, ppq)) = prepare(bytes) else {
        return acorde_io::parse_midi(bytes);
    };
    // The library reads the bars, tempo, names and controllers.
    let mut score = acorde_io::parse_midi(&prepared)?;
    if !title.is_empty() {
        score.metadata.title = title;
    }
    let names: Vec<String> = written.iter().map(|part| part.name.clone()).collect();
    let parts = std::mem::take(&mut score.parts);
    for (mut part, source) in parts.into_iter().zip(written) {
        let mut staff = part.staves.remove(0);
        let timeline = Timeline::new(&staff.measures, &score.settings.time_signature);
        let Some(mut timeline) = timeline else {
            return acorde_io::parse_midi(bytes);
        };
        let [first, second] = in_rhythm(&mut timeline, &source.notes, ppq);
        match source.writing {
            Writing::Staff(clef, transpose) => {
                timeline.write(&first, &mut staff.measures);
                set_clef(&mut staff, clef);
                staff.transpose_semitones = transpose;
                part.staves.push(staff);
            }
            Writing::Grand => {
                let mut lower = staff.clone();
                timeline.write(&first, &mut staff.measures);
                timeline.write(&second, &mut lower.measures);
                set_clef(&mut staff, Clef::Treble);
                set_clef(&mut lower, Clef::Bass);
                part.staves.extend([staff, lower]);
                part.staff_groups.push(StaffGroup {
                    first_staff: 0,
                    last_staff: 1,
                    symbol: PartGroupSymbol::Brace,
                    barlines_connect: true,
                });
            }
            Writing::Drums(keys) => {
                part.percussion_instruments = drum_kit_for(&score, &keys);
                part.midi_channel = DRUM_CHANNEL;
                timeline.write_drums(&first, &second, &mut staff.measures);
                set_clef(&mut staff, Clef::Percussion);
                for measure in &mut staff.measures {
                    measure.key_sig = None;
                    for note in measure.voices.iter_mut().flatten() {
                        // The pieces of a chord change places.
                        let loudness = NoteDetails::of(note).loudness;
                        let played: Vec<(i16, u8)> = note.pitches.iter().map(Pitch::to_midi).zip(loudness).collect();
                        note_from_drum_keys(&part, note, true);
                        let of = |i: usize| {
                            let key = part.percussion_key(note, i).map(i16::from);
                            played.iter().find(|p| Some(p.0) == key).map_or(PLAIN_LOUDNESS, |p| p.1)
                        };
                        if !played.is_empty() {
                            let loudness = (0..note.pitches.len()).map(of).collect();
                            NoteDetails { loudness, ..Default::default() }.put(note);
                        }
                    }
                }
                part.staves.push(staff);
            }
        }
        score.parts.push(part);
    }
    spell_notes(&mut score);
    name_parts(&mut score, &names);
    Ok(score)
}

/// The notes of a part at the times they are written.
fn in_rhythm(timeline: &mut Timeline, notes: &[Vec<Played>; 2], ppq: u64) -> [Vec<Hit>; 2] {
    let units = |ticks: u64| ticks as f64 * f64::from(QUARTER) / ppq as f64;
    let hit = |note: &Played| Hit { start: units(note.start), length: units(note.end - note.start), key: note.key, loudness: note.loudness };
    let mut hits: Vec<(Hit, usize)> =
        notes.iter().enumerate().flat_map(|(i, notes)| notes.iter().map(move |note| (hit(note), i))).collect();
    timeline.fit(&mut hits);
    [0, 1].map(|wanted| hits.iter().filter(|(_, i)| *i == wanted).map(|(hit, _)| *hit).collect())
}

fn set_clef(staff: &mut Staff, clef: Clef) {
    staff.presentation = Staff::new(clef.clone()).presentation;
    staff.clef = clef;
}

type Prepared = (Vec<u8>, Vec<Written>, String, u64);

/// The file with one track for each part and its music on the beat, the parts, the title and
/// the number of ticks in a quarter note.
fn prepare(bytes: &[u8]) -> Option<Prepared> {
    let mut file = Smf::parse(bytes).ok()?;
    let ppq = match file.header.timing {
        Timing::Metrical(ticks) => u64::from(ticks.as_int()).max(1),
        Timing::Timecode(..) => 480,
    };
    if file.tracks.len() == 1 {
        separate_channels(&mut file);
    }
    let late = lateness(&file.tracks, ppq);
    if late > 0 {
        file.tracks.iter_mut().for_each(|track| *track = earlier(track, late, ppq));
    }
    let title = file.tracks.first().map(track_name).unwrap_or_default();
    let mut pitched = Vec::new();
    let mut parts = Vec::new();
    for track in &file.tracks {
        let notes = played(track);
        let Some(first) = notes.first() else {
            continue;
        };
        let name = track_name(track);
        if first.channel.as_int() == DRUM_CHANNEL {
            let mut keys: Vec<u8> = notes.iter().map(|note| note.key).collect();
            keys.sort_unstable();
            keys.dedup();
            let (feet, hands): (Vec<_>, Vec<_>) = notes.into_iter().partition(|note| played_by_foot(note.key));
            let notes = if hands.is_empty() { [feet, hands] } else { [hands, feet] };
            parts.push(Written { writing: Writing::Drums(keys), name, notes });
            continue;
        }
        pitched.extend(&notes);
        let (mut writing, mut notes) = (writing_for(program(track), &notes), [notes, Vec::new()]);
        if matches!(writing, Writing::Grand) {
            let (upper, lower) = hands(&notes[0], ppq);
            if upper.is_empty() || lower.is_empty() {
                writing = Writing::Staff(clef_for(&notes[0]), 0);
            } else {
                notes = [upper, lower];
            }
        }
        parts.push(Written { writing, name, notes });
    }
    if let Some(conductor) = file.tracks.first_mut() {
        guess_key(conductor, &pitched, ppq);
    }
    if file.tracks.len() > 1 {
        file.header.format = Format::Parallel;
    }
    let mut out = Vec::new();
    file.write_std(&mut out).ok()?;
    Some((out, parts, title, ppq))
}

/// How many ticks after the beat all the music is. In some files everything is a sixteenth
/// late, which would turn every plain rhythm into ties and short rests.
fn lateness(tracks: &[Track], ppq: u64) -> u64 {
    let mut starts: Vec<u64> = Vec::new();
    for track in tracks {
        let mut times: Vec<u64> = played(track).iter().map(|note| note.start).collect();
        times.dedup();
        starts.extend(times);
    }
    // Starts near each quarter of the beat.
    let mut near: [Vec<u64>; 4] = Default::default();
    for start in &starts {
        let phase = (start + ppq / 16) % ppq;
        if phase % (ppq / 4).max(1) <= ppq / 8 {
            near[(phase * 4 / ppq) as usize % 4].push(phase);
        }
    }
    let count = |i: usize| near[i].len();
    let sure = starts.len() >= 64
        && count(1) + count(3) >= 3 * (count(0) + count(2))
        && count(1) >= count(3)
        && 3 * count(1) >= starts.len();
    if !sure {
        return 0;
    }
    near[1].sort_unstable();
    near[1][near[1].len() / 2] - ppq / 16
}

/// `track` with its music `ticks` earlier. Changes that are on a beat already stay.
fn earlier<'a>(track: &Track<'a>, ticks: u64, ppq: u64) -> Track<'a> {
    let mut events = timed(track);
    for (tick, kind) in &mut events {
        if matches!(kind, TrackEventKind::Midi { .. }) || !tick.is_multiple_of(ppq) {
            *tick = tick.saturating_sub(ticks);
        }
    }
    events.sort_by_key(|(tick, _)| *tick);
    untimed(events)
}

/// Give each instrument of a file with a single track one of its own.
fn separate_channels(file: &mut Smf) {
    let all = timed(&file.tracks[0]);
    let mut channels: Vec<u4> = played(&file.tracks[0]).iter().map(|note| note.channel).collect();
    channels.sort_unstable();
    channels.dedup();
    if channels.len() < 2 {
        return;
    }
    let of = |wanted: Option<u4>| {
        let events = all.iter().filter(|(_, kind)| match kind {
            TrackEventKind::Midi { channel, .. } => Some(*channel) == wanted,
            _ => wanted.is_none(),
        });
        untimed(events.copied().collect())
    };
    file.tracks = std::iter::once(of(None)).chain(channels.iter().map(|c| of(Some(*c)))).collect();
}

/// Events with their time from the start, without the mark for the end.
fn timed<'a>(track: &Track<'a>) -> Vec<(u64, TrackEventKind<'a>)> {
    let mut tick = 0;
    let events = track.iter().map(|event| {
        tick += u64::from(event.delta.as_int());
        (tick, event.kind)
    });
    events.filter(|(_, kind)| !matches!(kind, TrackEventKind::Meta(MetaMessage::EndOfTrack))).collect()
}

/// A track of events that are in order.
fn untimed(events: Vec<(u64, TrackEventKind)>) -> Track {
    let mut last = 0;
    let mut track: Track = Vec::with_capacity(events.len() + 1);
    for (tick, kind) in events {
        let delta = u28::from_int_lossy(u32::try_from(tick - last).unwrap_or(u32::MAX));
        track.push(TrackEvent { delta, kind });
        last = tick;
    }
    track.push(TrackEvent { delta: 0.into(), kind: TrackEventKind::Meta(MetaMessage::EndOfTrack) });
    track
}

fn track_name(track: &Track) -> String {
    let names = track.iter().filter_map(|event| match event.kind {
        TrackEventKind::Meta(MetaMessage::TrackName(name)) => Some(text(name)),
        _ => None,
    });
    names.into_iter().find(|name| !name.is_empty()).unwrap_or_default()
}

fn program(track: &Track) -> u8 {
    let programs = track.iter().find_map(|event| match event.kind {
        TrackEventKind::Midi { message: MidiMessage::ProgramChange { program }, .. } => Some(program),
        _ => None,
    });
    programs.map_or(0, u7::as_int)
}

/// The notes of a track in order.
fn played(track: &Track) -> Vec<Played> {
    let mut notes: Vec<Played> = Vec::new();
    let mut sounding: Vec<usize> = Vec::new();
    let events = timed(track);
    for (tick, kind) in &events {
        let TrackEventKind::Midi { channel, message } = kind else {
            continue;
        };
        match message {
            MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                sounding.push(notes.len());
                notes.push(Played {
                    start: *tick,
                    end: 0,
                    channel: *channel,
                    key: key.as_int(),
                    loudness: vel.as_int(),
                });
            }
            MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                let ends = |i: &usize| notes[*i].channel == *channel && notes[*i].key == key.as_int();
                if let Some(at) = sounding.iter().position(ends) {
                    let note = &mut notes[sounding.remove(at)];
                    note.end = (*tick).max(note.start + 1);
                }
            }
            _ => {}
        }
    }
    let end = events.last().map_or(0, |(tick, _)| *tick);
    for i in sounding {
        notes[i].end = end.max(notes[i].start + 1);
    }
    notes
}

/// Sounding key that `share` of the notes do not go above.
fn key_at(notes: &[Played], share: f32) -> i32 {
    let mut keys: Vec<u8> = notes.iter().map(|note| note.key).collect();
    keys.sort_unstable();
    let index = (keys.len().saturating_sub(1) as f32 * share).round() as usize;
    keys.get(index).map_or(MIDDLE_C, |key| i32::from(*key))
}

/// The clef with the fewest ledger lines.
fn clef_for(notes: &[Played]) -> Clef {
    match key_at(notes, 0.5) {
        ..57 => Clef::Bass,
        57..84 => Clef::Treble,
        _ => Clef::Treble8va,
    }
}

/// Staves for a General MIDI program. Instruments that are written an octave from where they
/// sound are; the others stay at the pitch the file has.
fn writing_for(program: u8, notes: &[Played]) -> Writing {
    match program {
        24..=31 => Writing::Staff(Clef::Treble8vb, 0),
        32..=39 | 43 => Writing::Staff(Clef::Bass, -12),
        40 => Writing::Staff(Clef::Treble, 0),
        41 => Writing::Staff(Clef::Alto, 0),
        // Keyboards, harp, string sections and synthesizers.
        0..=7 | 16..=23 | 46 | 48..=51 | 80..=103
            if key_at(notes, 0.1) < 55 && key_at(notes, 0.9) > 64 =>
        {
            Writing::Grand
        }
        _ => Writing::Staff(clef_for(notes), 0),
    }
}

/// Share notes between the right and the left hand.
fn hands(notes: &[Played], ppq: u64) -> (Vec<Played>, Vec<Played>) {
    let (mut upper, mut lower) = (Vec::new(), Vec::new());
    let mut was_upper = true;
    let mut rest = notes;
    while let Some(first) = rest.first() {
        let together = |note: &Played| note.start <= first.start + ppq / 8;
        let count = rest.iter().take_while(|note| together(note)).count();
        let mut chord = rest[..count].to_vec();
        rest = &rest[count..];
        chord.sort_by_key(|note| note.key);
        let keys: Vec<i32> = chord.iter().map(|note| i32::from(note.key)).collect();
        // Within a hand's reach the chord stays whole, and near middle C it stays where the
        // music was. Otherwise it is parted at its widest gap.
        let split = if keys[keys.len() - 1] - keys[0] <= 12 {
            let mean = keys.iter().sum::<i32>() / keys.len() as i32;
            was_upper = mean >= if was_upper { MIDDLE_C - 4 } else { MIDDLE_C + 4 };
            if was_upper {
                0
            } else {
                keys.len()
            }
        } else {
            let gap = |i: &usize| (keys[*i] - keys[*i - 1], -(keys[*i] + keys[*i - 1] - 2 * MIDDLE_C).abs());
            (1..keys.len()).max_by_key(gap).unwrap_or(0)
        };
        lower.extend(&chord[..split]);
        upper.extend(&chord[split..]);
    }
    (upper, lower)
}

/// Letters in the order sharps are added.
const FIFTHS: [Step; 7] = [Step::F, Step::C, Step::G, Step::D, Step::A, Step::E, Step::B];

/// Many programs write C major into every file. If that is all a file says, or it says nothing,
/// take the key whose scale has the most of the notes.
fn guess_key(conductor: &mut Track, notes: &[Played], ppq: u64) {
    let mut stated = false;
    for event in conductor.iter() {
        if let TrackEventKind::Meta(MetaMessage::KeySignature(fifths, _)) = event.kind {
            if fifths != 0 {
                return;
            }
            stated = true;
        }
    }
    let mut length = [0_u64; 12];
    for note in notes {
        length[usize::from(note.key % 12)] += (note.end - note.start).min(4 * ppq);
    }
    let total = length.iter().sum::<u64>().max(1) as f32;
    let share = |fifths: i32| {
        let scale = (0..7).map(|i| ((fifths + 11 + i) * 7).rem_euclid(12) as usize);
        scale.map(|class| length[class]).sum::<u64>() as f32 / total
    };
    // Of equally good keys the one with fewer sharps or flats is taken.
    let Some(best) = (-5..=6).min_by(|a: &i32, b| share(*b).total_cmp(&share(*a)).then(a.abs().cmp(&b.abs())))
    else {
        return;
    };
    let needed = if stated { 0.05 } else { 0.02 };
    if notes.len() < 16 || share(best) < 0.8 || share(best) - share(0) < needed {
        return;
    }
    let mut events = timed(conductor);
    events.retain(|(_, kind)| !matches!(kind, TrackEventKind::Meta(MetaMessage::KeySignature(..))));
    events.insert(0, (0, TrackEventKind::Meta(MetaMessage::KeySignature(best as i8, false))));
    *conductor = untimed(events);
}

/// A file has keys and no note names: name each note as its key signature suggests.
fn spell_notes(score: &mut Score) {
    let opening = score.settings.key_signature.fifths;
    for staff in score.parts.iter_mut().flat_map(|part| &mut part.staves) {
        let octave = staff.transpose_semitones;
        let mut fifths = opening;
        for measure in &mut staff.measures {
            fifths = measure.key_sig.as_ref().map_or(fifths, |key| key.fifths);
            for note in measure.voices.iter_mut().flatten().filter(|note| !note.is_unpitched) {
                for pitch in &mut note.pitches {
                    *pitch = spelled(pitch.to_midi() - i16::from(octave), fifths);
                }
            }
        }
    }
}

fn spelled(midi: i16, fifths: i8) -> Pitch {
    // Twelve names a fifth apart: from the flat third of the key to its sharp fifth.
    let lowest = i16::from(fifths - 3).clamp(-8, 1);
    let name = (lowest..lowest + 12).find(|name| (name * 7 - midi).rem_euclid(12) == 0).unwrap_or(0);
    let step = FIFTHS[(name + 1).rem_euclid(7) as usize].clone();
    let alter = (name + 1).div_euclid(7);
    let octave = (midi - alter - i16::from(step.to_semitone())).div_euclid(12) - 1;
    Pitch::with_alter(step, octave as i8, alter as i8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::{written_key_fifths, NoteHead};

    /// `track` playing `notes` instead of its own.
    fn with_notes<'a>(track: &Track<'a>, notes: &[Played]) -> Track<'a> {
        let is_note = |kind: &TrackEventKind| {
            let TrackEventKind::Midi { message, .. } = kind else {
                return false;
            };
            matches!(message, MidiMessage::NoteOn { .. } | MidiMessage::NoteOff { .. })
        };
        let kept = timed(track).into_iter().filter(|(_, kind)| !is_note(kind));
        let mut events: Vec<(u64, u8, TrackEventKind)> = kept.map(|(tick, kind)| (tick, 0, kind)).collect();
        for note in notes {
            let (channel, key) = (note.channel, u7::from_int_lossy(note.key));
            let off = MidiMessage::NoteOff { key, vel: 0.into() };
            let on = MidiMessage::NoteOn { key, vel: note.loudness.into() };
            events.push((note.end, 1, TrackEventKind::Midi { channel, message: off }));
            events.push((note.start, 2, TrackEventKind::Midi { channel, message: on }));
        }
        events.sort_by_key(|(tick, order, _)| (*tick, *order));
        untimed(events.into_iter().map(|(tick, _, kind)| (tick, kind)).collect())
    }

    /// Start and length in sixteenths, and key.
    type Sound = (u64, u64, u8);

    /// A MIDI file with a track for each `(channel, program, notes)`. `key` is the key signature
    /// it states.
    fn midi(key: Option<i8>, tracks: &[(u8, u8, &[Sound])]) -> Vec<u8> {
        let mut file = Smf::new(midly::Header::new(Format::Parallel, Timing::Metrical(480.into())));
        let key = key.map(|k| (0, TrackEventKind::Meta(MetaMessage::KeySignature(k, false))));
        file.tracks.push(untimed(key.into_iter().collect()));
        for (channel, program, notes) in tracks {
            let channel = u4::from(*channel);
            let program = MidiMessage::ProgramChange { program: (*program).into() };
            let track = untimed(vec![(0, TrackEventKind::Midi { channel, message: program })]);
            let notes: Vec<Played> = notes
                .iter()
                .map(|&(start, length, key)| Played {
                    start: start * 120,
                    end: (start + length) * 120,
                    channel,
                    key,
                    loudness: 80,
                })
                .collect();
            file.tracks.push(with_notes(&track, &notes));
        }
        let mut out = Vec::new();
        file.write_std(&mut out).unwrap();
        out
    }

    fn import(bytes: &[u8]) -> Score {
        crate::import_bytes(bytes, "mid").unwrap()
    }

    fn sounding(staff: &Staff) -> Vec<Vec<i16>> {
        let notes = staff.measures.iter().flat_map(|m| m.voices.iter().flatten()).filter(|n| !n.is_rest);
        let shift = i16::from(staff.transpose_semitones);
        notes.map(|n| n.pitches.iter().map(|p| p.to_midi() + shift).collect()).collect()
    }

    #[test]
    fn midi_instruments_get_their_clefs() {
        let score = import(&midi(
            None,
            &[
                (0, 33, &[(0, 4, 28), (4, 4, 40)]),
                (1, 25, &[(0, 4, 40), (4, 4, 64)]),
                (2, 73, &[(0, 4, 72)]),
                (3, 57, &[(0, 4, 48)]),
                (4, 41, &[(0, 4, 60)]),
                (5, 72, &[(0, 4, 96)]),
            ],
        ));
        let staves: Vec<(Clef, i8)> =
            score.parts.iter().map(|p| (p.staves[0].clef.clone(), p.staves[0].transpose_semitones)).collect();
        assert_eq!(
            staves,
            [
                (Clef::Bass, -12),
                (Clef::Treble8vb, 0),
                (Clef::Treble, 0),
                (Clef::Bass, 0),
                (Clef::Alto, 0),
                (Clef::Treble8va, 0),
            ]
        );
        assert_eq!(sounding(&score.parts[0].staves[0]), [[28], [40]]);
        assert_eq!(sounding(&score.parts[1].staves[0]), [[40], [64]]);
    }

    #[test]
    fn a_wide_keyboard_part_gets_two_staves() {
        // A melody over a bass line, then a chord for both hands.
        let notes = [
            (0, 4, 72),
            (0, 16, 40),
            (4, 4, 74),
            (8, 8, 76),
            (16, 16, 43),
            (16, 16, 50),
            (16, 16, 67),
            (16, 16, 71),
        ];
        let score = import(&midi(None, &[(0, 0, &notes)]));
        assert_eq!(score.parts.len(), 1);
        let part = &score.parts[0];
        assert_eq!((part.name.as_str(), part.staves.len(), part.staff_groups.len()), ("Piano", 2, 1));
        assert_eq!((&part.staves[0].clef, &part.staves[1].clef), (&Clef::Treble, &Clef::Bass));
        assert_eq!(sounding(&part.staves[0]), [vec![72], vec![74], vec![76], vec![67, 71]]);
        assert_eq!(sounding(&part.staves[1]), [vec![40], vec![43, 50]]);
        assert_eq!(part.staves[0].measures.len(), part.staves[1].measures.len());
        // One hand alone needs one staff.
        let score = import(&midi(None, &[(0, 0, &notes[..1])]));
        assert_eq!(score.parts[0].staves.len(), 1);
    }

    #[test]
    fn drums_are_written_on_a_drum_staff() {
        // Hi-hats in eighths, bass drum and snare, a cowbell, all cut off at once as usual.
        let notes = [
            (0, 1, 42),
            (0, 1, 36),
            (2, 1, 42),
            (4, 1, 42),
            (4, 1, 38),
            (6, 1, 46),
            (6, 1, 56),
            (8, 1, 36),
        ];
        let score = import(&midi(Some(2), &[(9, 0, &notes)]));
        let part = &score.parts[0];
        let staff = &part.staves[0];
        assert_eq!((part.name.as_str(), &staff.clef, part.midi_channel), ("Drum Kit", &Clef::Percussion, 9));
        assert_eq!(written_key_fifths(&score, 0, 0, 0), 0);
        let played = |voice: usize| -> Vec<Vec<u8>> {
            let notes = staff.measures[0].voices[voice].iter().filter(|n| !n.is_rest);
            notes
                .map(|n| {
                    let mut keys: Vec<u8> =
                        (0..n.pitches.len()).filter_map(|i| part.percussion_key(n, i)).collect();
                    keys.sort_unstable();
                    keys
                })
                .collect()
        };
        assert_eq!(played(0), [vec![42], vec![42], vec![38, 42], vec![46, 56]]);
        assert_eq!(played(1), [[36], [36]]);
        let hands = &staff.measures[0].voices[0];
        assert_eq!((&hands[0].duration, &hands[0].note_head), (&ruscore_core::Duration::Eighth, &NoteHead::X));
        assert_eq!(staff.measures[0].voices[1][0].duration, ruscore_core::Duration::Quarter);
    }

    #[test]
    fn the_key_is_found_from_the_notes() {
        let scale = |tonic: u8| -> Vec<Sound> {
            let steps = [0, 2, 4, 5, 7, 9, 11, 12, 11, 9, 7, 5, 4, 2, 0, 7, 0];
            steps.iter().enumerate().map(|(i, step)| (i as u64, 1, tonic + step)).collect()
        };
        let fifths = |stated, tonic| {
            import(&midi(stated, &[(0, 73, &scale(tonic))])).settings.key_signature.fifths
        };
        assert_eq!(fifths(None, 60), 0);
        assert_eq!(fifths(Some(0), 69), 3);
        assert_eq!(fifths(None, 63), -3);
        // A file that says more than C major is right.
        assert_eq!(fifths(Some(-1), 69), -1);

        let score = import(&midi(None, &[(0, 73, &scale(63))]));
        let first = &score.parts[0].staves[0].measures[0].voices[0][0].pitches[0];
        assert_eq!((&first.step, first.alter, first.octave), (&Step::E, -1, 4));
    }

    #[test]
    fn spelling_keeps_the_sound() {
        for fifths in -7..=7 {
            for midi in 0..=127 {
                let pitch = spelled(midi, fifths);
                assert_eq!(pitch.to_midi(), midi);
                assert!(pitch.alter.abs() <= 1, "{fifths} {midi} {pitch:?}");
            }
        }
        assert_eq!(spelled(68, 0).step, Step::G);
        assert_eq!(spelled(70, 0).step, Step::B);
    }

    #[test]
    fn a_file_with_one_track_gets_a_part_for_each_channel() {
        let bytes = midi(None, &[(0, 73, &[(0, 4, 72)]), (1, 33, &[(0, 4, 30)]), (9, 0, &[(0, 1, 36)])]);
        let mut file = Smf::parse(&bytes).unwrap();
        let mut all: Vec<_> = file.tracks.iter().flat_map(timed).collect();
        all.sort_by_key(|(tick, _)| *tick);
        file.tracks = vec![untimed(all)];
        file.header.format = Format::SingleTrack;
        let mut single = Vec::new();
        file.write_std(&mut single).unwrap();
        let score = import(&single);
        let names: Vec<&str> = score.parts.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Flute", "Bass Guitar", "Drum Kit"]);
    }

    #[test]
    fn notes_keep_their_loudness() {
        let file = |channel: u8, notes: &[(u64, u8, u8)]| {
            let track = untimed(Vec::new());
            let notes: Vec<Played> = notes
                .iter()
                .map(|&(beat, key, loudness)| Played {
                    start: beat * 480,
                    end: beat * 480 + 480,
                    channel: channel.into(),
                    key,
                    loudness,
                })
                .collect();
            let mut file = Smf::new(midly::Header::new(Format::Parallel, Timing::Metrical(480.into())));
            file.tracks = vec![untimed(Vec::new()), with_notes(&track, &notes)];
            let mut out = Vec::new();
            file.write_std(&mut out).unwrap();
            out
        };
        for (channel, keys) in [(0, [60, 64, 67]), (9, [42, 38, 36])] {
            let notes = [(0, keys[0], 40), (0, keys[1], 120), (1, keys[2], 64), (2, keys[0], 90)];
            let score = import(&file(channel, &notes));
            let mut events = ruscore_core::to_playback_events(&score, &Default::default());
            ruscore_core::details::play_details(&score, &mut events);
            let mut heard: Vec<(u64, u8, u8)> =
                events.iter().map(|e| (e.time_beats.round() as u64, e.pitch_midi, e.velocity)).collect();
            let mut played = notes.to_vec();
            heard.sort_unstable();
            played.sort_unstable();
            assert_eq!(heard, played, "channel {channel}");
        }
    }

    #[test]
    fn music_that_is_a_sixteenth_late_starts_on_the_beat() {
        let late: Vec<Sound> = (0..64).map(|i| (1 + 2 * i, 2, 60 + (i % 5) as u8)).collect();
        let score = import(&midi(None, &[(0, 73, &late)]));
        let first = &score.parts[0].staves[0].measures[0].voices[0];
        assert_eq!(first.len(), 8);
        assert!(first.iter().all(|note| !note.is_rest && note.duration == ruscore_core::Duration::Eighth));
        // Running sixteenths and a few late notes are as they should be.
        let running: Vec<Sound> = (0..128).map(|i| (4 + i, 1, 60 + (i % 5) as u8)).collect();
        for notes in [&running[..], &late[..8]] {
            let score = import(&midi(None, &[(0, 73, notes)]));
            assert!(score.parts[0].staves[0].measures[0].voices[0][0].is_rest);
        }
    }
}
