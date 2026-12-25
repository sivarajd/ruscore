//! Writing the rhythm of played notes. People do not play exactly on time and MIDI files keep
//! what they did, so for each beat the plainest rhythm that explains its notes is taken, and
//! notes are written as long as is easy to read.

use ruscore_core::details::{NoteDetails, PLAIN_LOUDNESS};
use ruscore_core::{Articulation, Duration, Measure, Note, Pitch, TimeSignature, TupletBoundary, TupletInfo};
use std::collections::BTreeMap;

/// Units of a quarter note. Triplets and short notes are whole numbers of them.
pub const QUARTER: u32 = 96;
const SHORTEST: u32 = 6;

/// A note as played, in units from the start.
#[derive(Clone, Copy)]
pub struct Hit {
    pub start: f64,
    pub length: f64,
    pub key: u8,
    pub loudness: u8,
}

struct Beat {
    start: u32,
    length: u32,
    /// Distance between the places notes can start.
    step: u32,
    triplets: bool,
}

struct Bar {
    start: u32,
    beat: u32,
    /// Beats that divide in three, as in 6/8.
    compound: bool,
    first_beat: usize,
    beats: usize,
}

/// The bars of a score, with the rhythm of each beat of one of its parts.
pub struct Timeline {
    bars: Vec<Bar>,
    beats: Vec<Beat>,
}

impl Timeline {
    pub fn new(measures: &[Measure], opening: &TimeSignature) -> Option<Self> {
        let (mut bars, mut beats) = (Vec::new(), Vec::new());
        let mut time = opening;
        let mut start = 0;
        for measure in measures {
            time = measure.time_sig.as_ref().unwrap_or(time);
            let (count, value) = (u32::from(time.numerator), u32::from(time.denominator));
            if count == 0 || !matches!(value, 1 | 2 | 4 | 8 | 16) {
                return None;
            }
            let unit = 4 * QUARTER / value;
            let compound = value >= 8 && count.is_multiple_of(3);
            let beat = if compound { 3 * unit } else { unit.min(QUARTER) };
            let first_beat = beats.len();
            let end = start + count * unit;
            bars.push(Bar { start, beat, compound, first_beat, beats: ((end - start) / beat) as usize });
            while start < end {
                beats.push(Beat { start, length: beat, step: beat, triplets: false });
                start += beat;
            }
        }
        (!bars.is_empty()).then_some(Timeline { bars, beats })
    }

    fn end(&self) -> u32 {
        self.beats.last().map_or(0, |beat| beat.start + beat.length)
    }

    fn beat_at(&self, time: u32) -> usize {
        self.beats.partition_point(|beat| beat.start <= time).saturating_sub(1)
    }

    /// Find the rhythm of each beat and move `notes` to it. Each has the number of its staff,
    /// so that both hands get the same rhythm.
    pub fn fit(&mut self, notes: &mut [(Hit, usize)]) {
        notes.sort_by(|(a, _), (b, _)| a.start.total_cmp(&b.start).then(a.key.cmp(&b.key)));
        // Notes of a chord are rarely played at exactly the same time.
        let mut chords: Vec<(f64, std::ops::Range<usize>)> = Vec::new();
        for i in 0..notes.len() {
            let (note, _) = notes[i];
            if let Some((first, range)) = chords.last_mut() {
                let near = note.start - *first < 8.0 && note.start - notes[i - 1].0.start < 5.0;
                if near && notes[range.clone()].iter().all(|(other, _)| other.key != note.key) {
                    range.end = i + 1;
                    continue;
                }
            }
            chords.push((note.start, i..i + 1));
        }
        for (time, range) in &mut chords {
            *time = notes[range.clone()].iter().map(|(note, _)| note.start).sum::<f64>() / range.len() as f64;
        }
        let lag = lag(&chords);
        chords.iter_mut().for_each(|(time, _)| *time = (*time - lag).max(0.0));
        let precision = precision(&chords);
        let last = self.beats.len() - 1;
        let mut of_beat = vec![0..0; self.beats.len()];
        let mut next = 0;
        for (i, beat) in self.beats.iter().enumerate() {
            let first = next;
            let end = f64::from(beat.start + beat.length);
            while next < chords.len() && (i == last || chords[next].0 < end) {
                next += 1;
            }
            of_beat[i] = first..next;
        }

        // Triplets come in groups: starting or ending them costs something, and so do fine
        // rhythms where a plainer one does.
        const CHANGE: f64 = 1.5;
        let mut paths: Vec<Vec<(f64, usize, u32, bool)>> = Vec::with_capacity(self.beats.len());
        for (beat, range) in self.beats.iter().zip(&of_beat) {
            let inside = &chords[range.clone()];
            let options = rhythms(beat.length, self.is_compound(beat), precision).into_iter().map(|(step, triplets, cost)| {
                let mut cost = cost;
                let mut before = None;
                for (time, _) in inside {
                    let offset = time - f64::from(beat.start);
                    let place = (offset / f64::from(step)).round();
                    cost += ((offset - place * f64::from(step)) / precision).powi(2);
                    if before == Some(place) {
                        cost += 4.0;
                    }
                    before = Some(place);
                }
                let from = paths.last().map(|previous: &Vec<(f64, usize, u32, bool)>| {
                    let costs = previous.iter().enumerate().map(|(i, option)| {
                        (option.0 + if option.3 == triplets { 0.0 } else { CHANGE }, i)
                    });
                    costs.min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((0.0, 0))
                });
                let (so_far, from) = from.unwrap_or((0.0, 0));
                (so_far + cost, from, step, triplets)
            });
            let options: Vec<_> = options.collect();
            paths.push(options);
        }
        let best = |options: &Vec<(f64, usize, u32, bool)>| {
            (0..options.len()).min_by(|a, b| options[*a].0.total_cmp(&options[*b].0)).unwrap_or(0)
        };
        let mut choice = paths.last().map_or(0, best);
        for (beat, options) in self.beats.iter_mut().zip(&paths).rev() {
            let (_, from, step, triplets) = options[choice];
            (beat.step, beat.triplets) = (step, triplets);
            choice = from;
        }

        let end = self.end();
        for (beat, range) in self.beats.iter().zip(of_beat) {
            for (time, range) in &chords[range] {
                let places = ((time - f64::from(beat.start)) / f64::from(beat.step)).round() as u32;
                let start = (beat.start + places * beat.step).min(end - beat.step);
                for (note, _) in &mut notes[range.clone()] {
                    note.start = f64::from(start);
                }
            }
        }
    }

    fn is_compound(&self, beat: &Beat) -> bool {
        let bar = self.bars.partition_point(|bar| bar.start <= beat.start).saturating_sub(1);
        self.bars[bar].compound
    }

    /// Write notes that were moved by [`Timeline::fit`] on a staff, in up to two voices.
    pub fn write(&self, notes: &[Hit], measures: &mut [Measure]) {
        let mut voices = in_voices(notes);
        for voice in &mut voices {
            for i in 0..voice.len() {
                let next = voice.get(i + 1).map_or(self.end(), |chord| chord.start);
                voice[i].end = self.written_end(&voice[i], next);
            }
        }
        self.upper_voice_first(&mut voices);
        self.write_voices(&voices, measures);
    }

    /// Write the hands and feet of a drummer. Each note lasts until the next one or the end of
    /// its beat, whichever is first.
    pub fn write_drums(&self, hands: &[Hit], feet: &[Hit], measures: &mut [Measure]) {
        let voices = [hands, feet].map(|notes| {
            let mut voice: Vec<Chord> =
                at_once(notes).into_iter().map(|(start, notes)| Chord::new(start, &notes, false)).collect();
            for i in 0..voice.len() {
                let beat = &self.beats[self.beat_at(voice[i].start)];
                let next = voice.get(i + 1).map_or(u32::MAX, |chord| chord.start);
                voice[i].end = next.min(beat.start + beat.length);
                // A drum sounds as long as it does, whatever is written.
                voice[i].sounds_until = f64::from(voice[i].end);
            }
            voice
        });
        self.write_voices(&voices, measures);
    }

    /// Where a chord played until `chord.sounds_until` ends on paper, at most at `next`.
    fn written_end(&self, chord: &Chord, next: u32) -> u32 {
        let until = chord.sounds_until;
        if until >= f64::from(next) {
            return next;
        }
        let long = until - f64::from(chord.start) >= f64::from(2 * QUARTER);
        let quarter = f64::from(QUARTER);
        let cost = |end: u32| {
            let beat = &self.beats[self.beat_at(end)];
            let offset = end - beat.start;
            let place = if offset == 0 {
                0.0
            } else if (2 * offset).is_multiple_of(beat.length) || (beat.length > QUARTER && offset.is_multiple_of(beat.length / 3)) {
                0.1
            } else {
                0.3
            };
            let away = (f64::from(end) - until) / quarter;
            let away = if away > 0.0 { away / 2.0 } else { -away };
            // A short note and a short rest are harder to read than one longer note.
            let fills = match end == next {
                true if next - chord.start <= QUARTER / 2 => 0.35,
                true => 0.15,
                false => 0.0,
            };
            away + place * if long { 2.0 } else { 1.0 } - fills
        };
        let mut best = (cost(next), next);
        for beat in &self.beats[self.beat_at(chord.start)..] {
            if f64::from(beat.start) > until + 2.0 * quarter || beat.start >= next {
                break;
            }
            let ends = (0..beat.length / beat.step).map(|i| beat.start + i * beat.step);
            for end in ends.filter(|end| *end > chord.start && *end < next) {
                let cost = cost(end);
                if cost < best.0 {
                    best = (cost, end);
                }
            }
        }
        best.1
    }

    /// Between places where nothing is held over a barline, the higher voice becomes the first.
    fn upper_voice_first(&self, voices: &mut [Vec<Chord>; 2]) {
        let mut out: [Vec<Chord>; 2] = Default::default();
        let mut taken = [0, 0];
        let ends = self.bars.iter().skip(1).map(|bar| bar.start).chain([self.end()]);
        for end in ends {
            let held = voices.iter().flatten().any(|chord| chord.start < end && chord.end > end);
            if held {
                continue;
            }
            let passage: [&[Chord]; 2] = std::array::from_fn(|i| {
                let count = voices[i][taken[i]..].iter().take_while(|chord| chord.start < end).count();
                taken[i] += count;
                &voices[i][taken[i] - count..taken[i]]
            });
            let height = |chords: &[Chord]| {
                let keys = chords.iter().flat_map(|chord| &chord.keys);
                keys.clone().map(|key| f64::from(*key)).sum::<f64>() / keys.count().max(1) as f64
            };
            let swap = usize::from(height(passage[1]) > height(passage[0]));
            for (i, chords) in passage.into_iter().enumerate() {
                out[i ^ swap].extend(chords.iter().cloned());
            }
        }
        *voices = out;
    }

    fn write_voices(&self, voices: &[Vec<Chord>; 2], measures: &mut [Measure]) {
        for (index, chords) in voices.iter().enumerate() {
            let mut rest = chords.as_slice();
            for (bar, measure) in self.bars.iter().zip(measures.iter_mut()) {
                let end = bar.start + bar.beat * bar.beats as u32;
                while rest.first().is_some_and(|chord| chord.end <= bar.start) {
                    rest = &rest[1..];
                }
                let count = rest.iter().take_while(|chord| chord.start < end).count();
                if count > 0 {
                    measure.voices[index] = self.write_bar(bar, end, &rest[..count]);
                } else if index > 0 {
                    measure.voices[index].clear();
                } else {
                    let length = end - bar.start;
                    let time = (length / (4 * QUARTER / 16)) as u8;
                    measure.voices[index] = std::mem::take(&mut Measure::empty(time, 16).voices[0]);
                }
            }
            for measure in measures.iter_mut() {
                measure.voices[2].clear();
                measure.voices[3].clear();
            }
        }
    }

    fn write_bar(&self, bar: &Bar, end: u32, chords: &[Chord]) -> Vec<Note> {
        // Notes and the rests between them.
        let mut spans: Vec<(u32, u32, Option<&Chord>)> = Vec::new();
        let mut at = bar.start;
        for chord in chords {
            let start = chord.start.max(at);
            if start > at {
                spans.push((at, start, None));
            }
            at = chord.end.min(end);
            spans.push((start, at, Some(chord)));
        }
        if at < end {
            spans.push((at, end, None));
        }
        let groups = self.triplet_groups(bar, &spans);
        let mut out = Vec::new();
        for (start, stop, chord) in spans {
            let first = out.len();
            let mut at = start;
            while at < stop {
                let group = groups.iter().find(|group| group.1 > at && group.0 < stop);
                match group {
                    Some(&(from, to)) if from <= at => {
                        let until = stop.min(to);
                        let start_of_group = out.len();
                        for (value, dots) in plain_values((until - at) * 3 / 2) {
                            let mut note = written(chord, value, dots);
                            note.tuplet = Some(TupletInfo { actual_notes: 3, normal_notes: 2 });
                            out.push(note);
                        }
                        if at == from {
                            out[start_of_group].tuplet_boundary = Some(TupletBoundary::Start);
                        }
                        if let Some(note) = out.last_mut().filter(|_| until == to) {
                            note.tuplet_boundary = Some(TupletBoundary::Stop);
                        }
                        at = until;
                    }
                    _ => {
                        let until = group.map_or(stop, |group| group.0);
                        for (value, dots) in bar.values(at - bar.start, until - bar.start, chord.is_none()) {
                            out.push(written(chord, value, dots));
                        }
                        at = until;
                    }
                }
            }
            if let Some(chord) = chord {
                let last = out.len() - 1;
                for (i, note) in out.iter_mut().enumerate().skip(first) {
                    note.tie_end = i > first || start > chord.start;
                    note.tie_start = i < last || stop < chord.end;
                }
                if first == last && chord.is_short(stop - start) {
                    out[last].articulations.push(Articulation::Staccato);
                }
            }
        }
        out
    }

    /// The start and end of each group of triplets that the notes of a voice need in a bar.
    fn triplet_groups(&self, bar: &Bar, spans: &[(u32, u32, Option<&Chord>)]) -> Vec<(u32, u32)> {
        let inside = |from: u32, to: u32| {
            let starts = spans.iter().map(|span| span.0);
            starts.filter(move |start| *start > from && *start < to).map(move |start| start - from)
        };
        let beats = &self.beats[bar.first_beat..bar.first_beat + bar.beats];
        let mut groups = Vec::new();
        let mut i = 0;
        while let Some(beat) = beats.get(i) {
            let (from, length) = (beat.start, beat.length);
            i += 1;
            if !beat.triplets {
                continue;
            }
            // Three quarters in the time of two.
            let wide = bar.beats.is_multiple_of(2) && i % 2 == 1 && beats[i].triplets;
            let third = 2 * length / 3;
            if wide && inside(from, from + 2 * length).count() > 0 && inside(from, from + 2 * length).all(|at| at.is_multiple_of(third)) {
                groups.push((from, from + 2 * length));
                i += 1;
                continue;
            }
            let half = length / 2;
            if inside(from, from + length).any(|at| at == half) {
                let halves = [from, from + half].map(|from| (from, from + half));
                groups.extend(halves.into_iter().filter(|(from, to)| inside(*from, *to).count() > 0));
            } else if inside(from, from + length).count() > 0 {
                groups.push((from, from + length));
            }
        }
        groups
    }
}

impl Bar {
    /// Note values from `at` until `until`, that show where the beats are.
    fn values(&self, mut at: u32, until: u32, rest: bool) -> Vec<(Duration, u8)> {
        let mut out = Vec::new();
        while at < until {
            let left = until - at;
            let fits = |(_, dots, length): &&(Duration, u8, u32)| {
                *length <= left && (*length == SHORTEST || self.is_plain(at, *length, *dots > 0, *length == left, rest))
            };
            let all = note_values();
            let Some((value, dots, length)) = all.iter().find(fits) else {
                break;
            };
            out.push((value.clone(), *dots));
            at += length;
        }
        out
    }

    /// Whether one note or rest of this length is easy to read here.
    fn is_plain(&self, at: u32, length: u32, dotted: bool, last: bool, rest: bool) -> bool {
        let beat = self.beat;
        let (offset, index) = (at % beat, at as usize / beat as usize);
        let whole_bar = at == 0 && length == beat * self.beats as u32;
        if whole_bar {
            return true;
        }
        if self.compound {
            let third = beat / 3;
            return if offset == 0 {
                length <= beat || (length.is_multiple_of(beat) && !rest)
            } else if offset.is_multiple_of(third) {
                offset + length <= beat
            } else {
                offset % third + length <= third
            };
        }
        if rest && dotted {
            return false;
        }
        let even = self.beats.is_multiple_of(2);
        if offset + length <= beat {
            return offset.is_multiple_of(length)
                || (!rest && offset + length == beat)
                || (!rest && !dotted && 4 * offset == beat && 2 * length == beat)
                || (!rest && offset + length == beat / 2);
        }
        if rest {
            return offset == 0 && length == 2 * beat && even && index.is_multiple_of(2);
        }
        if offset == 0 {
            // Beats two and three may be one note, but nothing shorter than a beat may follow.
            let shown = !even || index.is_multiple_of(2) || length.is_multiple_of(beat);
            return shown && (length.is_multiple_of(beat) || last);
        }
        2 * offset == beat && length == beat && (!even || index.is_multiple_of(2))
    }
}

/// Notes of a voice that start together.
#[derive(Clone)]
struct Chord {
    start: u32,
    end: u32,
    sounds_until: f64,
    /// Sounds on while other notes are played.
    held: bool,
    keys: Vec<u8>,
    /// How loud each key is.
    loudness: Vec<u8>,
}

impl Chord {
    fn new(start: u32, notes: &[Sound], held: bool) -> Self {
        let mut lengths: Vec<f64> = notes.iter().map(|note| note.1).collect();
        lengths.sort_by(f64::total_cmp);
        let length = lengths[lengths.len() / 2];
        let keys = notes.iter().map(|note| note.0).collect();
        let loudness = notes.iter().map(|note| note.2).collect();
        Chord { start, end: start, sounds_until: f64::from(start) + length, held, keys, loudness }
    }

    /// Whether the chord sounds for no more than half of what is written.
    fn is_short(&self, written: u32) -> bool {
        written <= QUARTER && 2.0 * (self.sounds_until - f64::from(self.start)) <= f64::from(written) + 4.0
    }
}

/// Key, length and loudness of a note.
type Sound = (u8, f64, u8);

/// The notes at each time.
fn at_once(notes: &[Hit]) -> BTreeMap<u32, Vec<Sound>> {
    let mut times: BTreeMap<u32, Vec<Sound>> = BTreeMap::new();
    for note in notes {
        let chord = times.entry(note.start as u32).or_default();
        match chord.iter_mut().find(|other| other.0 == note.key) {
            Some(other) => (other.1, other.2) = (other.1.max(note.length), other.2.max(note.loudness)),
            None => chord.push((note.key, note.length, note.loudness)),
        }
    }
    times.values_mut().for_each(|chord| chord.sort_by_key(|note| note.0));
    times
}

/// Share notes between two voices. The second is only used while a note sounds on through
/// others; notes that merely run into the next one are not meant to.
fn in_voices(notes: &[Hit]) -> [Vec<Chord>; 2] {
    let times: Vec<(u32, Vec<Sound>)> = at_once(notes).into_iter().collect();
    let mut voices: [Vec<Chord>; 2] = Default::default();
    for (i, (start, notes)) in times.iter().enumerate() {
        let next = |n: usize| times.get(i + n).map(|time| f64::from(time.0 - start));
        let is_held = |length: f64| match (next(1), next(2)) {
            (Some(first), Some(second)) => {
                length >= second - (second - first) / 4.0 || length >= first + f64::from(QUARTER)
            }
            (Some(first), None) => length >= first + f64::from(QUARTER) / 2.0,
            _ => false,
        };
        let (held, passing): (Vec<_>, Vec<_>) = notes.iter().partition(|note| is_held(note.1));
        let mut chords: Vec<Chord> = Vec::new();
        for (notes, held) in [(passing, false), (held, true)] {
            if !notes.is_empty() {
                chords.push(Chord::new(*start, &notes, held));
            }
        }
        for chord in chords {
            let sounds_on = |last: &&Chord| {
                let slack = ((last.sounds_until - f64::from(last.start)) / 5.0).clamp(12.0, 48.0);
                last.start == *start || (last.held && last.sounds_until > f64::from(*start) + slack)
            };
            let busy = |voice: usize| voices[voice].last().filter(sounds_on);
            let index = match (busy(0), busy(1)) {
                (None, _) => 0,
                (_, None) => 1,
                // Both are busy: cut the one that would end first.
                (Some(a), Some(b)) => {
                    let end = |chord: &Chord| if chord.start == *start { f64::MAX } else { chord.sounds_until };
                    usize::from(end(b) < end(a))
                }
            };
            voices[index].push(chord);
        }
    }
    voices
}

/// How far a player usually is behind the beat, or before it if less than zero.
fn lag(chords: &[(f64, std::ops::Range<usize>)]) -> f64 {
    let sixteenth = f64::from(QUARTER / 4);
    let away = chords.iter().map(|(time, _)| time - (time / sixteenth).round() * sixteenth);
    let mut away: Vec<f64> = away.filter(|away| away.abs() < sixteenth / 3.0).collect();
    away.sort_by(f64::total_cmp);
    // A few notes do not show a habit.
    if away.len() < 32 {
        return 0.0;
    }
    away[away.len() / 2].clamp(-5.0, 5.0)
}

/// How closely notes of these times keep to a rhythm.
fn precision(chords: &[(f64, std::ops::Range<usize>)]) -> f64 {
    let mut errors: Vec<f64> = chords
        .iter()
        .map(|(time, _)| {
            let to = |step: f64| (time - (time / step).round() * step).abs();
            to(12.0).min(to(16.0))
        })
        .collect();
    errors.sort_by(f64::total_cmp);
    errors.get(errors.len() / 2).map_or(1.5, |median| (1.5 * median).clamp(1.5, 4.0))
}

/// Ways to divide a beat: the distance between notes, whether they are triplets, and how much
/// harder it is to read than the plainest. Loose playing fits very short notes by chance, so the
/// less precise it is, the less they are believed.
fn rhythms(beat: u32, compound: bool, precision: f64) -> Vec<(u32, bool, f64)> {
    let shortest = 5.0 * precision / 1.5;
    let mut all = if compound {
        vec![(beat / 3, false, 0.0), (beat / 6, false, 0.3), (beat / 12, false, shortest)]
    } else {
        vec![
            (beat / 2, false, 0.0),
            (beat / 4, false, 0.3),
            (beat / 8, false, shortest),
            (beat / 3, true, 2.5),
            (beat / 6, true, shortest + 1.0),
        ]
    };
    // Six triplets are written as notes of a quarter of the beat.
    all.retain(|(step, triplets, _)| if *triplets { step * 3 / 2 >= SHORTEST } else { *step >= SHORTEST });
    all
}

/// Note values with up to one dot and their lengths, longest first.
fn note_values() -> Vec<(Duration, u8, u32)> {
    let plain = [
        Duration::Breve,
        Duration::Whole,
        Duration::Half,
        Duration::Quarter,
        Duration::Eighth,
        Duration::Sixteenth,
        Duration::ThirtySecond,
        Duration::SixtyFourth,
    ];
    let mut length = 8 * QUARTER;
    let mut all = Vec::new();
    for value in plain {
        if length > SHORTEST {
            all.push((value.clone(), 1, length + length / 2));
        }
        all.push((value, 0, length));
        length /= 2;
    }
    all
}

/// The fewest values that make up a length.
fn plain_values(mut length: u32) -> Vec<(Duration, u8)> {
    let mut out = Vec::new();
    for (value, dots, each) in note_values() {
        if each <= length {
            out.push((value, dots));
            length -= each;
        }
    }
    out
}

fn written(chord: Option<&Chord>, value: Duration, dots: u8) -> Note {
    let mut note = match chord {
        Some(chord) => {
            let mut note = Note::new(Pitch::from_midi(chord.keys[0], false), value);
            note.pitches.extend(chord.keys[1..].iter().map(|key| Pitch::from_midi(*key, false)));
            if chord.loudness.iter().any(|l| *l != PLAIN_LOUDNESS) {
                NoteDetails { loudness: chord.loudness.clone(), ..Default::default() }.put(&mut note);
            }
            note
        }
        None => Note::rest(value),
    };
    note.dot_count = dots;
    note
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each voice of music in one meter, as text: `r` for a rest, the length as a fraction of a
    /// whole note, `.` for a dot, `'` for staccato, `(` and `)` for triplets, `~` for a tie.
    fn written(time: (u8, u8), bars: usize, notes: &[(f64, f64, u8)]) -> Vec<[String; 2]> {
        let mut measures = vec![Measure::empty(time.0, time.1); bars];
        let time = TimeSignature { numerator: time.0, denominator: time.1 };
        let mut timeline = Timeline::new(&measures, &time).unwrap();
        let quarter = f64::from(QUARTER);
        let hits = notes.iter().map(|&(start, length, key)| Hit { start: start * quarter, length: length * quarter, key, loudness: 64 });
        let mut hits: Vec<(Hit, usize)> = hits.map(|hit| (hit, 0)).collect();
        timeline.fit(&mut hits);
        let hits: Vec<Hit> = hits.into_iter().map(|(hit, _)| hit).collect();
        timeline.write(&hits, &mut measures);
        measures.iter().for_each(|measure| check(measure, &time));
        measures.iter().map(|m| [0, 1].map(|voice| m.voices[voice].iter().map(name).collect::<Vec<_>>().join(" "))).collect()
    }

    fn name(note: &Note) -> String {
        let starts = note.tuplet_boundary == Some(TupletBoundary::Start);
        let stops = note.tuplet_boundary == Some(TupletBoundary::Stop);
        format!(
            "{}{}{}{}{}{}{}",
            if starts { "(" } else { "" },
            if note.is_rest { "r" } else { "" },
            note.duration.as_fraction().1,
            ".".repeat(usize::from(note.dot_count)),
            if note.articulations.is_empty() { "" } else { "'" },
            if note.tie_start { "~" } else { "" },
            if stops { ")" } else { "" },
        )
    }

    /// Every voice with notes fills its bar.
    fn check(measure: &Measure, time: &TimeSignature) {
        for voice in measure.voices.iter().filter(|voice| !voice.is_empty()) {
            let full = f64::from(time.numerator) * 4.0 / f64::from(time.denominator);
            let beats = ruscore_core::voice_duration_beats(voice, full);
            assert!((beats - full).abs() < 1e-6, "{beats} {full} {:?}", voice.iter().map(name).collect::<Vec<_>>());
        }
    }

    fn one_bar(time: (u8, u8), notes: &[(f64, f64)]) -> String {
        let notes: Vec<_> = notes.iter().map(|&(start, length)| (start, length, 60)).collect();
        let [first, second] = written(time, 1, &notes).remove(0);
        assert_eq!(second, "");
        first
    }

    #[test]
    fn loose_playing_becomes_plain_notes() {
        let played = [(0.03, 0.8), (0.97, 0.45), (1.52, 0.4), (2.04, 1.7)];
        assert_eq!(one_bar((4, 4), &played), "4 8 8 2");
        // Short notes are staccato where a rest would be in the way.
        assert_eq!(one_bar((4, 4), &[(0.0, 0.2), (0.5, 0.2), (1.0, 0.4), (2.0, 1.0)]), "8' 8' 8 r8 4 r4");
        // Notes that run a little into the next one stay in one voice.
        assert_eq!(one_bar((4, 4), &[(0.0, 1.2), (1.0, 1.1), (2.0, 1.2), (3.0, 1.0)]), "4 4 4 4");
    }

    #[test]
    fn beats_can_be_seen() {
        assert_eq!(one_bar((4, 4), &[(0.0, 0.5), (0.5, 1.0), (1.5, 0.5), (2.0, 2.0)]), "8 4 8 2");
        assert_eq!(one_bar((4, 4), &[(0.0, 1.5), (1.5, 2.5)]), "4. 8~ 2");
        assert_eq!(one_bar((4, 4), &[(1.0, 3.0)]), "r4 2.");
        assert_eq!(one_bar((4, 4), &[(0.0, 1.0), (3.0, 1.0)]), "4 r4 r4 4");
        assert_eq!(one_bar((6, 8), &[(0.0, 1.0), (1.0, 0.5), (1.5, 1.5)]), "4 8 4.");
        assert_eq!(one_bar((3, 4), &[(0.0, 3.0)]), "2.");
        let over = written((4, 4), 2, &[(0.0, 3.0, 60), (3.0, 3.0, 62)]);
        assert_eq!(over.iter().map(|voices| voices[0].as_str()).collect::<Vec<_>>(), ["2. 4~", "2 r2"]);
    }

    #[test]
    fn triplets_are_found() {
        let third = 1.0 / 3.0;
        let eighths: Vec<_> = (0..3).map(|i| (f64::from(i) * third, third)).chain([(1.0, 3.0)]).collect();
        assert_eq!(one_bar((4, 4), &eighths), "(8 8 8) 2.");
        let loose = [(0.02, 0.3), (0.36, 0.3), (0.64, 0.3), (1.02, 0.3), (1.3, 0.3), (1.7, 0.3), (2.0, 2.0)];
        assert_eq!(one_bar((4, 4), &loose), "(8 8 8) (8 8 8) 2");
        let quarters = [(0.0, 0.66), (2.0 * third, 0.66), (4.0 * third, 0.66), (2.0, 2.0)];
        assert_eq!(one_bar((4, 4), &quarters), "(4 4 4) 2");
        // Someone who always plays a little late still plays triplets.
        let late: Vec<_> = (0..48).map(|i| (f64::from(i) * third + 0.05, third, 60)).collect();
        let late = written((4, 4), 4, &late);
        assert!(late.iter().all(|bar| bar[0] == "(8 8 8) (8 8 8) (8 8 8) (8 8 8)"), "{late:?}");
        let swing = [(0.0, 0.66), (2.0 * third, 0.33), (1.0, 0.66), (1.0 + 2.0 * third, 0.33), (2.0, 2.0)];
        assert_eq!(one_bar((4, 4), &swing), "(4 8) (4 8) 2");
        let sixth = third / 2.0;
        let sixteenths = [(0.0, 0.5), (0.5, sixth), (0.5 + sixth, sixth), (0.5 + 2.0 * sixth, sixth), (1.0, 3.0)];
        assert_eq!(one_bar((4, 4), &sixteenths), "8 (16 16 16) 2.");
    }

    #[test]
    fn a_held_note_gets_a_voice_below_the_melody() {
        let notes = [(0.0, 4.0, 48), (0.0, 1.0, 72), (1.0, 1.0, 74), (2.0, 2.0, 76), (4.0, 4.0, 72)];
        assert_eq!(written((4, 4), 2, &notes), [["4 4 2".to_string(), "1".into()], ["1".into(), String::new()]]);
        // Also if it starts first.
        let notes = [(0.0, 4.0, 48), (1.0, 1.0, 72), (2.0, 1.0, 74), (3.0, 1.0, 76)];
        assert_eq!(written((4, 4), 1, &notes), [["r4 4 4 4".to_string(), "1".into()]]);
    }

    #[test]
    fn any_playing_fills_the_bars_and_keeps_the_notes() {
        let mut seed = 7_u32;
        let mut random = |below: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % below
        };
        for round in 0..400 {
            let time = [(4, 4), (3, 4), (6, 8), (5, 8), (2, 2), (12, 8), (3, 8), (7, 16), (5, 4)][round % 9];
            let mut at = 0.0;
            let mut notes = Vec::new();
            for i in 0..24 {
                notes.push((at, f64::from(random(40) + 1) / 12.0, 40 + i));
                at += f64::from(random(16)) / 12.0;
            }
            // Each note has a key of its own, so none may be lost.
            let quarters = f64::from(time.0) * 4.0 / f64::from(time.1);
            let bars = (at / quarters) as usize + 1;
            let mut measures = vec![Measure::empty(time.0, time.1); bars];
            let time = TimeSignature { numerator: time.0, denominator: time.1 };
            let mut timeline = Timeline::new(&measures, &time).unwrap();
            let quarter = f64::from(QUARTER);
            let mut hits: Vec<(Hit, usize)> =
                notes.iter().map(|n| (Hit { start: n.0 * quarter, length: n.1 * quarter, key: n.2, loudness: 64 }, 0)).collect();
            timeline.fit(&mut hits);
            let hits: Vec<Hit> = hits.into_iter().map(|(hit, _)| hit).collect();
            timeline.write(&hits, &mut measures);
            measures.iter().for_each(|measure| check(measure, &time));
            let all = measures.iter().flat_map(|m| m.voices.iter().flatten());
            let struck = all.filter(|note| !note.is_rest && !note.tie_end);
            let mut keys: Vec<i16> = struck.flat_map(|note| note.pitches.iter().map(|p| p.to_midi())).collect();
            keys.sort_unstable();
            assert_eq!(keys, (40..64).collect::<Vec<i16>>(), "{notes:?}");
        }
    }
}
