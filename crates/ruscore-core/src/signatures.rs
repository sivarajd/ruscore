//! Clefs, key and time signatures, and tempo marks: which one is in force at a bar, and
//! changing them from a bar on.
//!
//! The opening clef lives on the staff and the opening key, meter and tempo in the score's
//! settings; later changes live on the bar where they start. A change lasts until the next one.

use crate::editing::decompose_beats;
use crate::percussion::is_percussion_staff;
use crate::written::written_key_fifths;
use crate::{tab, AppScore};
use acorde_core::*;
use std::collections::HashMap;
use std::ops::Range;

const EPS: f64 = 1e-6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureKind {
    Clef,
    Key,
    Time,
}

/// A clef or signature of the score, found at the bar where it takes effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignatureAddr {
    pub kind: SignatureKind,
    pub part: usize,
    pub staff: usize,
    pub measure: usize,
}

/// A tempo as written: beats per minute of a given note value.
#[derive(Debug, Clone, PartialEq)]
pub struct WrittenTempo {
    pub unit: Duration,
    pub dots: u8,
    pub per_minute: u16,
}

impl WrittenTempo {
    pub fn quarter(per_minute: u16) -> Self {
        Self { unit: Duration::Quarter, dots: 0, per_minute }
    }

    /// The same speed counted in quarter notes, as playback needs it.
    pub fn quarters_per_minute(&self) -> u16 {
        let quarters = f64::from(self.per_minute) * self.unit.beats(self.dots);
        quarters.round().clamp(1.0, f64::from(u16::MAX)) as u16
    }

    pub fn mark(&self) -> MetronomeMark {
        let mut mark = MetronomeMark::new(self.unit.clone(), self.per_minute);
        mark.beat_unit_dots = self.dots;
        mark
    }

    pub fn of(mark: &MetronomeMark) -> Option<Self> {
        (mark.per_minute > 0).then(|| Self {
            unit: mark.beat_unit.clone(),
            dots: mark.beat_unit_dots,
            per_minute: mark.per_minute,
        })
    }
}

fn invalid(why: impl Into<String>) -> Error {
    Error::InvalidCommand(why.into())
}

fn staff_at(score: &Score, part: usize, staff: usize) -> Option<&Staff> {
    score.parts.get(part)?.staves.get(staff)
}

fn staves(score: &Score) -> impl Iterator<Item = &Staff> {
    score.parts.iter().flat_map(|p| &p.staves)
}

fn staves_mut(score: &mut Score) -> impl Iterator<Item = &mut Staff> {
    score.parts.iter_mut().flat_map(|p| &mut p.staves)
}

/// Clef in force at the start of `measure`.
pub fn clef_in_force(staff: &Staff, measure: usize) -> Clef {
    let mut clef = &staff.clef;
    for (i, m) in staff.measures.iter().enumerate().take(measure + 1) {
        clef = m.clef.as_ref().unwrap_or(clef);
        if i < measure {
            clef = m.mid_clefs.last().map_or(clef, |c| &c.clef);
        }
    }
    clef.clone()
}

/// Clef a note is read in, allowing for changes inside its bar.
pub fn clef_at_note(staff: &Staff, measure: usize, voice: usize, note: usize) -> Clef {
    let start = clef_in_force(staff, measure);
    let Some(m) = staff.measures.get(measure).filter(|m| !m.mid_clefs.is_empty()) else {
        return start;
    };
    let beats = m.voices.get(voice).map_or(0.0, |v| v.iter().take(note).map(Note::beats).sum());
    m.clef_at(&start, beats)
}

/// Meter in force at `measure`, with its C or cut-C symbol when it is written with one.
pub fn time_in_force(score: &Score, measure: usize) -> (TimeSignature, Option<TimeSymbol>) {
    let opening = score.settings.time_signature.clone();
    let Some(staff) = staves(score).next() else {
        return (opening, None);
    };
    let mut now = (opening, None);
    for m in staff.measures.iter().take(measure + 1) {
        if let Some(time) = &m.time_sig {
            now = (time.clone(), m.time_symbol);
        } else if m.time_symbol.is_some() {
            now.1 = m.time_symbol;
        }
    }
    now
}

/// Concert key (in fifths) in force at `measure`, read from the given staff.
pub fn key_in_force(score: &Score, part: usize, staff: usize, measure: usize) -> i8 {
    let opening = &score.settings.key_signature;
    let Some(s) = staff_at(score, part, staff) else {
        return opening.fifths;
    };
    let changed = s.measures.iter().take(measure + 1).rev().find_map(|m| m.key_sig.as_ref());
    changed.map_or(opening.fifths, |k| transpose_fifths(k.fifths, &k.mode, s.transpose_semitones))
}

/// Tempo in force at `measure`, as it is written there.
pub fn tempo_in_force(score: &Score, measure: usize) -> WrittenTempo {
    let mut now = WrittenTempo::quarter(score.settings.tempo_bpm);
    let bars = score.measure_count().min(measure + 1);
    for bar in 0..bars {
        let here = || staves(score).filter_map(move |s| s.measures.get(bar));
        let marks = here().flat_map(|m| {
            m.metronome_mark.iter().chain(m.texts.iter().filter_map(|t| t.metronome.as_ref()))
        });
        let written = marks.filter_map(WrittenTempo::of).next();
        let played = here().find_map(|m| m.tempo).map(WrittenTempo::quarter);
        now = written.or(played).unwrap_or(now);
    }
    now
}

/// The bar where the clef or signature in force at `at.measure` was set.
pub fn signature_source(score: &Score, at: SignatureAddr) -> SignatureAddr {
    let bars = staff_at(score, at.part, at.staff).map_or(&[][..], |s| &s.measures);
    let set_here = |m: &Measure| match at.kind {
        SignatureKind::Clef => m.clef.is_some(),
        SignatureKind::Key => m.key_sig.is_some(),
        SignatureKind::Time => m.time_sig.is_some(),
    };
    let upto = &bars[..bars.len().min(at.measure + 1)];
    SignatureAddr { measure: upto.iter().rposition(set_here).unwrap_or(0), ..at }
}

/// Move the opening clef and meter from the first bar, where files put them, to where changes
/// are made. Left in the bar they would hide every later change.
pub(crate) fn normalize_opening(score: &mut Score) {
    for staff in staves_mut(score) {
        if let Some(clef) = staff.measures.first_mut().and_then(|m| m.clef.take()) {
            staff.clef = clef;
        }
    }
    let first = |s: &Staff| s.measures.first().map(|m| (m.time_sig.clone(), m.time_sig_hidden));
    let openings: Vec<_> = staves(score).filter_map(first).collect();
    let Some((Some(time), false)) = openings.first().cloned() else {
        return;
    };
    let agree = openings.into_iter().all(|(t, hidden)| !hidden && t.is_none_or(|t| t == time));
    if agree {
        score.settings.time_signature = time;
        for bar in staves_mut(score).filter_map(|s| s.measures.first_mut()) {
            bar.time_sig = None;
        }
    }
}

impl AppScore {
    /// Change the whole score in one undo step, for edits no engine command can make.
    pub(crate) fn edit_score(
        &mut self,
        label: &str,
        edit: impl FnOnce(&mut Score) -> Result<(), Error>,
    ) -> Result<ChangeHint, Error> {
        let mut after = self.score().clone();
        edit(&mut after)?;
        if !validate(&after).is_valid() {
            return Err(Error::InvalidScore);
        }
        // The history keeps the score from before each step and, on undo, the one after it, so
        // an empty step marks the place and the new score goes in behind it.
        let step = BatchCmd { commands: Vec::new(), label: Some(label.to_string()) };
        let hint = self.engine_mut().apply(Command::Batch(step))?;
        self.engine_mut().score = after;
        Ok(hint)
    }

    /// Add an empty staff below the others of an instrument. Its bars have the lengths, keys and
    /// barlines of the staff above.
    pub fn add_staff_below(&mut self, part: usize, clef: Clef) -> Result<ChangeHint, Error> {
        self.edit_score("Add Staff", |score| {
            let time = score.settings.time_signature.clone();
            let part = score.parts.get_mut(part).ok_or(Error::PartNotFound(part))?;
            let above = part.staves.last().ok_or(Error::StaffNotFound(0))?;
            let staff = empty_staff_like(above, clef, &time);
            part.staves.push(staff);
            Ok(())
        })
    }

    /// Set the clef of a staff from `measure` to its next clef change. A tab staff becomes a
    /// notation staff.
    pub fn set_clef_from(
        &mut self,
        part: usize,
        staff: usize,
        measure: usize,
        clef: Clef,
    ) -> Result<ChangeHint, Error> {
        self.set_clefs_from(&[(part, staff, measure)], clef)
    }

    /// The same for several staves, given as part, staff and measure, in one undo step.
    pub fn set_clefs_from(
        &mut self,
        places: &[(usize, usize, usize)],
        clef: Clef,
    ) -> Result<ChangeHint, Error> {
        for &(part, staff, _) in places {
            staff_at(self.score(), part, staff).ok_or(Error::StaffNotFound(staff))?;
        }
        self.edit_score("Set Clef", |score| {
            for &(part, staff, measure) in places {
                let staff = &mut score.parts[part].staves[staff];
                let from = if tab::is_tab_staff(staff) {
                    tab::to_notation(staff);
                    0
                } else {
                    measure
                };
                put_clef(staff, from, clef.clone());
            }
            Ok(())
        })
    }

    /// Show a staff as tablature in the usual tuning of its instrument.
    pub fn set_tab_staff(&mut self, part: usize, staff: usize) -> Result<ChangeHint, Error> {
        let score = self.score();
        let s = staff_at(score, part, staff).ok_or(Error::StaffNotFound(staff))?;
        if is_percussion_staff(&score.parts[part], s) {
            return Err(invalid("a percussion staff cannot be shown as tablature"));
        }
        self.edit_score("Set Tablature", |score| {
            let strings = tab::tunings_for_part(&score.parts[part])[0].strings;
            score.parts[part].staves[staff].tablature = Some(tab::tab_config(strings, 0));
            tab::normalize_tablature(score);
            Ok(())
        })
    }

    /// Set the concert key of every staff from `measure` to the next key change.
    pub fn set_key_from(&mut self, measure: usize, fifths: i8) -> Result<ChangeHint, Error> {
        self.edit_score("Set Key Signature", |score| {
            put_key(score, measure, fifths);
            Ok(())
        })
    }

    /// Set the meter from `measure` to the next time signature, moving the notes into bars of
    /// the new length. Notes reaching over a new barline are split and tied.
    pub fn set_time_from(
        &mut self,
        measure: usize,
        time: TimeSignature,
        symbol: Option<TimeSymbol>,
    ) -> Result<ChangeHint, Error> {
        if !(1..=32).contains(&time.numerator) || !matches!(time.denominator, 1 | 2 | 4 | 8 | 16 | 32) {
            return Err(invalid(format!(
                "{}/{} is not a time signature",
                time.numerator, time.denominator
            )));
        }
        self.edit_score("Set Time Signature", |score| put_time(score, measure, time, symbol))
    }

    /// Set the tempo from `measure` to the next tempo mark.
    pub fn set_tempo_from(
        &mut self,
        measure: usize,
        tempo: WrittenTempo,
    ) -> Result<ChangeHint, Error> {
        self.edit_score("Set Tempo", |score| {
            let bpm = tempo.quarters_per_minute();
            for bar in staves_mut(score).filter_map(|s| s.measures.get_mut(measure)) {
                bar.tempo = None;
                bar.metronome_mark = None;
                bar.tempo_changes.retain(|c| c.position_beats > EPS);
                bar.texts.retain(|t| t.metronome.is_none());
                // Words with a tempo of their own, such as "Allegro (♩ = 120)", are out of date.
                if bar.tempo_text.as_ref().is_some_and(|t| t.contains('=')) {
                    bar.tempo_text = None;
                }
            }
            // The page view writes a plain opening tempo by itself.
            let plain = measure == 0 && tempo.unit == Duration::Quarter && tempo.dots == 0;
            if measure == 0 {
                score.settings.tempo_bpm = bpm;
            }
            let first = staves_mut(score).next().and_then(|s| s.measures.get_mut(measure));
            let first = first.ok_or(Error::MeasureNotFound(measure))?;
            first.tempo = (measure > 0).then_some(bpm);
            first.metronome_mark = (!plain).then(|| tempo.mark());
            Ok(())
        })
    }

    /// Remove a clef or signature change; what came before it carries on.
    pub fn remove_signature(&mut self, at: SignatureAddr) -> Result<ChangeHint, Error> {
        let at = signature_source(self.score(), at);
        if at.measure == 0 {
            return Err(invalid("the first one of a score can be changed but not removed"));
        }
        let before = at.measure - 1;
        match at.kind {
            SignatureKind::Clef => self.edit_score("Remove Clef", |score| {
                let staff = &mut score.parts[at.part].staves[at.staff];
                staff.measures[at.measure].clef = None;
                drop_repeated_clef(staff, at.measure);
                Ok(())
            }),
            SignatureKind::Key => self.edit_score("Remove Key Signature", |score| {
                for staff in staves_mut(score) {
                    staff.measures[at.measure].key_sig = None;
                }
                drop_repeated_keys(score, at.measure);
                Ok(())
            }),
            SignatureKind::Time => {
                let (time, symbol) = time_in_force(self.score(), before);
                self.edit_score("Remove Time Signature", |score| {
                    put_time(score, at.measure, time, symbol)
                })
            }
        }
    }
}

/// A staff without notes whose bars have the lengths, keys and barlines of `above`.
pub(crate) fn empty_staff_like(above: &Staff, clef: Clef, time: &TimeSignature) -> Staff {
    let mut staff = Staff::new(clef);
    staff.transpose_semitones = above.transpose_semitones;
    for (index, old) in above.measures.iter().enumerate() {
        let meter = above.meter_at(index, time);
        let mut new = Measure::empty(meter.numerator, meter.denominator);
        new.number = old.number;
        new.time_sig.clone_from(&old.time_sig);
        new.time_sig_hidden = old.time_sig_hidden;
        new.time_symbol = old.time_symbol;
        new.key_sig.clone_from(&old.key_sig);
        new.barline_left = old.barline_left.clone();
        new.barline_right = old.barline_right.clone();
        new.volta.clone_from(&old.volta);
        new.volta_hidden = old.volta_hidden;
        new.navigation.clone_from(&old.navigation);
        new.system_break = old.system_break;
        new.page_break = old.page_break;
        new.section_break = old.section_break;
        if let Some(beats) = old.actual_length.as_ref().and_then(|l| l.beats()) {
            new.actual_length = old.actual_length;
            new.voices[0] = rests(beats).collect();
        }
        staff.measures.push(new);
    }
    staff
}

fn clef_before(staff: &Staff, measure: usize) -> Clef {
    let before = clef_in_force(staff, measure - 1);
    staff.measures[measure - 1].mid_clefs.last().map_or(before, |c| c.clef.clone())
}

pub(crate) fn put_clef(staff: &mut Staff, measure: usize, clef: Clef) {
    if measure == 0 {
        if let Some(first) = staff.measures.first_mut() {
            first.clef = None;
        }
        staff.clef = clef;
    } else if measure < staff.measures.len() {
        let new = (clef_before(staff, measure) != clef).then_some(clef);
        staff.measures[measure].clef = new;
    }
    drop_repeated_clef(staff, measure);
}

/// Drop the next clef change after `measure` when it no longer changes anything.
fn drop_repeated_clef(staff: &mut Staff, measure: usize) {
    let next = (measure + 1..staff.measures.len()).find(|&m| staff.measures[m].clef.is_some());
    if let Some(next) = next {
        if staff.measures[next].clef.as_ref() == Some(&clef_before(staff, next)) {
            staff.measures[next].clef = None;
        }
    }
}

fn put_key(score: &mut Score, measure: usize, fifths: i8) {
    let concert = KeySignature { fifths, ..Default::default() };
    if measure == 0 {
        score.settings.key_signature = concert.clone();
    }
    for p in 0..score.parts.len() {
        for s in 0..score.parts[p].staves.len() {
            let staff = &score.parts[p].staves[s];
            if is_percussion_staff(&score.parts[p], staff) || measure >= staff.measures.len() {
                continue;
            }
            let mut key = concert.clone();
            let transpose = staff.transpose_semitones.saturating_neg();
            key.fifths = transpose_fifths(fifths, &key.mode, transpose);
            let new = measure > 0 && written_key_fifths(score, p, s, measure - 1) != key.fifths;
            score.parts[p].staves[s].measures[measure].key_sig = new.then_some(key);
        }
    }
    drop_repeated_keys(score, measure);
}

fn drop_repeated_keys(score: &mut Score, measure: usize) {
    for p in 0..score.parts.len() {
        for s in 0..score.parts[p].staves.len() {
            let bars = &score.parts[p].staves[s].measures;
            let next = (measure + 1..bars.len()).find(|&m| bars[m].key_sig.is_some());
            let Some(next) = next else { continue };
            let before = written_key_fifths(score, p, s, next - 1);
            if written_key_fifths(score, p, s, next) == before {
                score.parts[p].staves[s].measures[next].key_sig = None;
            }
        }
    }
}

fn put_time(
    score: &mut Score,
    from: usize,
    time: TimeSignature,
    symbol: Option<TimeSymbol>,
) -> Result<(), Error> {
    let count = score.measure_count();
    if from >= count {
        return Err(Error::MeasureNotFound(from));
    }
    let starts_meter = |m: usize| staves(score).any(|s| s.measures.get(m).is_some_and(|b| b.time_sig.is_some()));
    let to = (from + 1..count).find(|&m| starts_meter(m)).unwrap_or(count);
    let old = time_in_force(score, from).0;
    if (old.total_beats() - time.total_beats()).abs() > EPS {
        Rebar { score, from, to, time: &time }.run()?;
    }
    let same = from > 0 && time_in_force(score, from - 1) == (time.clone(), symbol);
    for bar in staves_mut(score).filter_map(|s| s.measures.get_mut(from)) {
        bar.time_sig = (from > 0 && !same).then(|| time.clone());
        bar.time_symbol = symbol.filter(|_| !same);
        bar.time_sig_hidden = false;
    }
    if from == 0 {
        score.settings.time_signature = time;
    }
    Ok(())
}

/// Whether a note is an ordinary rest carrying nothing of its own.
fn is_plain_rest(note: &Note) -> bool {
    if !note.is_rest {
        return false;
    }
    let mut plain = Note::rest(note.duration.clone());
    plain.id.clone_from(&note.id);
    plain.dot_count = note.dot_count;
    plain == *note
}

fn rests(beats: f64) -> impl Iterator<Item = Note> {
    decompose_beats(beats).into_iter().map(|(duration, dots)| {
        let mut rest = Note::rest(duration);
        rest.dot_count = dots;
        rest
    })
}

/// Moves the music of bars `from..to` into bars of another length.
struct Rebar<'a> {
    score: &'a mut Score,
    from: usize,
    to: usize,
    time: &'a TimeSignature,
}

type Slot = (usize, usize, usize, usize, usize);

/// Bars that stay together between barlines the music depends on (repeats, endings, jumps).
struct Stretch {
    bars: Range<usize>,
    /// Beats from the start of the stretch to the start of each of its bars, then its length.
    starts: Vec<f64>,
    new_count: usize,
}

impl Rebar<'_> {
    fn run(self) -> Result<(), Error> {
        let bar = self.time.total_beats();
        let count = self.score.measure_count();
        let mut from = self.from;
        // An upbeat keeps its length.
        let is_upbeat = |m: &Measure| {
            m.actual_length.and_then(|l| l.beats()).is_some_and(|beats| beats < bar - EPS)
        };
        if from == 0 && self.to > 1 && staves(self.score).all(|s| is_upbeat(&s.measures[0])) {
            from = 1;
        }
        // Empty bars at the end stay as many as they were.
        let mut end = self.to;
        while end > from && self.is_empty(end - 1) {
            end -= 1;
        }
        if self.to < count && end > from {
            end = self.to;
        }

        let stretches = self.stretches(from..end, bar);
        let mut moved: HashMap<Slot, NoteAddr> = HashMap::new();
        let mut rebuilt = Vec::new();
        for (p, part) in self.score.parts.iter().enumerate() {
            for (s, staff) in part.staves.iter().enumerate() {
                let mut bars = Vec::new();
                for stretch in &stretches {
                    let at = (p, s, from + bars.len());
                    bars.extend(self.refill(staff, stretch, bar, at, &mut moved)?);
                }
                bars.extend(staff.measures[end..self.to].iter().map(|m| self.resized(m, bar)));
                rebuilt.push(bars);
            }
        }
        let new_to = from + rebuilt.first().map_or(0, Vec::len);
        let shift = |measure: usize| measure - self.to + new_to;
        for (staff, bars) in staves_mut(self.score).zip(rebuilt) {
            staff.measures.splice(from..self.to, bars);
            for (i, m) in staff.measures.iter_mut().enumerate() {
                m.renumber(i as u32 + 1);
            }
        }

        // Lines and styles that name notes by address follow them.
        let follow = |a: &NoteAddr| {
            if a.measure < from {
                Some(a.clone())
            } else if a.measure >= self.to {
                Some(NoteAddr { measure: shift(a.measure), ..a.clone() })
            } else {
                moved.get(&(a.part, a.staff, a.measure, a.voice, a.note)).cloned()
            }
        };
        self.score.spanners.retain_mut(|line| match (follow(&line.start), follow(&line.end)) {
            (Some(start), Some(end)) => {
                (line.start, line.end) = (start, end);
                true
            }
            _ => false,
        });
        self.score.object_style_overrides.retain_mut(|style| match &mut style.target {
            ObjectStyleTarget::Note { address } => match follow(address) {
                Some(new) => {
                    *address = new;
                    true
                }
                None => false,
            },
            ObjectStyleTarget::MeasureText { measure, .. } if *measure >= from => {
                let after = *measure >= self.to;
                if after {
                    *measure = shift(*measure);
                }
                after
            }
            _ => true,
        });
        Ok(())
    }

    fn is_empty(&self, measure: usize) -> bool {
        staves(self.score).all(|s| s.measures[measure].voices.iter().flatten().all(is_plain_rest))
    }

    /// Cut `range` where a barline, ending or jump must stay on a barline.
    fn stretches(&self, range: Range<usize>, bar: f64) -> Vec<Stretch> {
        let starts_at_sign = |m: &Measure| matches!(m.navigation.as_deref(), Some("Segno" | "Coda"));
        let bars_at = |m: usize| staves(self.score).map(move |s| &s.measures[m]);
        let cut_before = |m: usize| {
            bars_at(m).any(|b| b.barline_left != Barline::Normal || starts_at_sign(b))
                || bars_at(m).zip(bars_at(m - 1)).any(|(b, last)| {
                    b.volta != last.volta
                        || last.barline_right != Barline::Normal
                        || last.section_break
                        || (last.navigation.is_some() && !starts_at_sign(last))
                })
        };
        let mut out: Vec<Stretch> = Vec::new();
        for m in range.clone() {
            if m == range.start || cut_before(m) {
                out.push(Stretch { bars: m..m, starts: vec![0.0], new_count: 0 });
            }
            let default = &self.score.settings.time_signature;
            let length = staves(self.score)
                .flat_map(|s| {
                    let voices = s.measures[m].voices.iter();
                    voices
                        .map(|v| v.iter().map(Note::beats).sum())
                        .chain([s.measure_beats(m, default)])
                })
                .fold(0.0, f64::max);
            if let Some(stretch) = out.last_mut() {
                stretch.bars.end = m + 1;
                stretch.starts.push(stretch.starts.last().copied().unwrap_or(0.0) + length);
            }
        }
        for stretch in &mut out {
            let total = stretch.starts.last().copied().unwrap_or(0.0);
            stretch.new_count = ((total / bar - EPS).ceil() as usize).max(1);
        }
        out
    }

    /// An empty bar with everything `m` carries, in the new length.
    fn resized(&self, m: &Measure, bar: f64) -> Measure {
        let mut out = m.clone();
        out.actual_length = None;
        out.voices = Default::default();
        out.voices[0] = rests(bar).collect();
        out.mid_clefs.retain(|c| c.offset.beats().is_some_and(|b| b < bar - EPS));
        for text in &mut out.texts {
            text.position_beats = text.position_beats.filter(|b| *b < bar - EPS);
        }
        out
    }

    /// The bars one staff gets for a stretch.
    fn refill(
        &self,
        staff: &Staff,
        stretch: &Stretch,
        bar: f64,
        (part, staff_index, first_bar): (usize, usize, usize),
        moved: &mut HashMap<Slot, NoteAddr>,
    ) -> Result<Vec<Measure>, Error> {
        let mut out: Vec<Measure> = (0..stretch.new_count)
            .map(|_| {
                let mut m = Measure::empty(self.time.numerator, self.time.denominator);
                m.voices[0].clear();
                m
            })
            .collect();
        let last_bar = stretch.new_count - 1;
        let bar_of = |beat: f64| ((beat / bar + EPS) as usize).min(last_bar);

        for voice in 0..4 {
            let mut used = vec![0.0_f64; stretch.new_count];
            let mut tuplet_end = 0.0;
            for (old, &start) in stretch.bars.clone().zip(&stretch.starts) {
                let mut beat = start;
                let notes = &staff.measures[old].voices[voice];
                for (n, note) in notes.iter().enumerate() {
                    let length = note.beats();
                    let onset = beat;
                    beat += length;
                    if is_plain_rest(note) && note.tuplet.is_none() {
                        continue; // Gaps are filled with rests below.
                    }
                    let crosses = |a: f64, b: f64| b > (bar_of(a) + 1) as f64 * bar + EPS;
                    if note.tuplet.is_some() && onset > tuplet_end - EPS {
                        tuplet_end = onset + tuplet_length(&notes[n..]);
                        if crosses(onset, tuplet_end) {
                            return Err(invalid(format!(
                                "a tuplet in bar {} would cross a barline",
                                old + 1
                            )));
                        }
                    }
                    let to = bar_of(onset);
                    let gap = onset - to as f64 * bar - used[to];
                    if gap > EPS {
                        out[to].voices[voice].extend(rests(gap));
                        used[to] += gap;
                    }
                    let address = NoteAddr {
                        part,
                        staff: staff_index,
                        measure: first_bar + to,
                        voice,
                        note: out[to].voices[voice].len(),
                    };
                    moved.insert((part, staff_index, old, voice, n), address);
                    if !crosses(onset, onset + length) {
                        out[to].voices[voice].push(note.clone());
                        used[to] += length;
                        continue;
                    }
                    let mut pieces = Vec::new();
                    let (mut at, end) = (onset, onset + length);
                    while end - at > EPS {
                        let to = bar_of(at);
                        let part_beats = ((to + 1) as f64 * bar).min(end) - at;
                        let parts = decompose_beats(part_beats);
                        let covered: f64 = parts.iter().map(|(d, dots)| d.beats(*dots)).sum();
                        if note.tuplet.is_some() || (covered - part_beats).abs() > EPS {
                            return Err(invalid(format!(
                                "a note in bar {} cannot be split at the new barline",
                                old + 1
                            )));
                        }
                        pieces.extend(parts.into_iter().map(|p| (to, p)));
                        at += part_beats;
                    }
                    let last = pieces.len() - 1;
                    for (i, (to, (duration, dots))) in pieces.into_iter().enumerate() {
                        let piece = tied_piece(note, duration, dots, i == 0, i == last);
                        used[to] += piece.beats();
                        out[to].voices[voice].push(piece);
                    }
                }
            }
            for (m, used) in out.iter_mut().zip(used) {
                let notes = &mut m.voices[voice];
                if notes.is_empty() && voice > 0 {
                    continue;
                }
                if bar - used > EPS {
                    notes.extend(rests(bar - used));
                }
                mend_beams(notes);
            }
        }
        for (old, &start) in stretch.bars.clone().zip(&stretch.starts) {
            let end = stretch.starts[old - stretch.bars.start + 1];
            carry_marks(&staff.measures[old], start, end, bar, &mut out);
        }
        Ok(out)
    }
}

/// Beats taken by the tuplet that starts at the first of `notes`.
fn tuplet_length(notes: &[Note]) -> f64 {
    let Some(info) = notes.first().and_then(|n| n.tuplet.as_ref()) else {
        return 0.0;
    };
    let full = f64::from(info.normal_notes) * notes[0].duration.beats(0);
    let mut length = 0.0;
    for note in notes.iter().take_while(|n| n.tuplet.is_some() || n.beats() == 0.0) {
        length += note.beats();
        let stops = matches!(note.tuplet_boundary, Some(TupletBoundary::Stop | TupletBoundary::StartStop));
        if stops || (notes[0].tuplet_boundary.is_none() && length > full - EPS) {
            break;
        }
    }
    length
}

/// One of the tied notes a split note becomes. Marks stay on the first, line ends on the last.
pub(crate) fn tied_piece(note: &Note, duration: Duration, dots: u8, first: bool, last: bool) -> Note {
    let mut piece = if first {
        note.clone()
    } else {
        let mut next = Note::rest(duration.clone());
        next.is_rest = note.is_rest;
        next.is_unpitched = note.is_unpitched;
        next.instrument_id.clone_from(&note.instrument_id);
        next.pitches.clone_from(&note.pitches);
        next.tab_position.clone_from(&note.tab_position);
        next.tab_positions.clone_from(&note.tab_positions);
        next.pitch_parentheses.clone_from(&note.pitch_parentheses);
        next.stem_up = note.stem_up;
        next.cross_staff.clone_from(&note.cross_staff);
        next.string_number = note.string_number;
        next.note_head = note.note_head.clone();
        next.hidden = note.hidden;
        next
    };
    piece.duration = duration;
    piece.dot_count = dots;
    piece.beam = BeamState::None;
    piece.tremolo_pair = None;
    if first && !last {
        piece.slur_end = false;
        piece.hairpin_end = false;
        piece.ottava_end = false;
        piece.pedal_end = false;
        piece.trill_line_end = false;
        piece.glissando_start = false;
    }
    if last {
        // A line ending on the note reaches its new end. Lines starting here stay on the first.
        piece.slur_end = note.slur_end;
        piece.hairpin_end = note.hairpin_end;
        piece.ottava_end = note.ottava_end;
        piece.pedal_end = note.pedal_end;
        piece.trill_line_end = note.trill_line_end;
        piece.glissando_start = note.glissando_start;
    }
    if !note.is_rest {
        piece.tie_start = !last || note.tie_start;
        piece.tie_end = !first || note.tie_end;
        piece.pitch_tie_starts = if last { note.pitch_tie_starts.clone() } else { Vec::new() };
        piece.pitch_tie_ends = if first { note.pitch_tie_ends.clone() } else { Vec::new() };
    }
    piece
}

/// Let the renderer beam groups that a new barline has cut through.
fn mend_beams(notes: &mut [Note]) {
    let mut open: Option<usize> = None;
    for i in 0..notes.len() {
        match notes[i].beam {
            BeamState::Begin => {
                if let Some(start) = open {
                    notes[start..i].iter_mut().for_each(|n| n.beam = BeamState::None);
                }
                open = Some(i);
            }
            BeamState::Continue if open.is_none() => notes[i].beam = BeamState::None,
            BeamState::End if open.take().is_none() => notes[i].beam = BeamState::None,
            _ => {}
        }
    }
    if let Some(start) = open {
        notes[start..].iter_mut().for_each(|n| n.beam = BeamState::None);
    }
}

/// Put what an old bar carried besides its notes on the new bars covering `start..end`.
fn carry_marks(old: &Measure, start: f64, end: f64, bar: f64, out: &mut [Measure]) {
    let last = out.len() - 1;
    let place = |beat: f64| {
        let to = ((beat / bar + EPS) as usize).min(last);
        (to, (beat - to as f64 * bar).max(0.0))
    };
    let (first, offset) = place(start);
    let on_barline = offset < EPS;

    // Things that belong to the bar's start.
    let m = &mut out[first];
    if let Some(clef) = &old.clef {
        if on_barline {
            m.clef = Some(clef.clone());
        } else if let Some(offset) = MeasureLength::from_beats(offset) {
            m.mid_clefs.push(MidMeasureClef { offset, clef: clef.clone() });
        }
    }
    m.key_sig = old.key_sig.clone().or(m.key_sig.take());
    m.instrument_change = old.instrument_change.clone().or(m.instrument_change.take());
    m.tablature_change = old.tablature_change.clone().or(m.tablature_change.take());
    m.tempo_ramp_to = old.tempo_ramp_to.or(m.tempo_ramp_to);
    if let Some(bpm) = old.tempo {
        if on_barline {
            m.tempo = Some(bpm);
        } else {
            m.tempo_changes.push(TempoChange::new(offset, f64::from(bpm)));
        }
    }
    if let Some(mark) = &old.metronome_mark {
        if on_barline {
            m.metronome_mark = Some(mark.clone());
        } else {
            let mut text = StyledText::new(TextStyle::Generic, "");
            text.metronome = Some(mark.clone());
            text.position_beats = Some(offset);
            m.texts.push(text);
        }
    }
    let words = [
        (&old.rehearsal, &mut m.rehearsal, TextStyle::RehearsalMark),
        (&old.tempo_text, &mut m.tempo_text, TextStyle::Generic),
        (&old.expression_text, &mut m.expression_text, TextStyle::Expression),
    ];
    for (from, to, style) in words {
        let Some(text) = from else { continue };
        if on_barline && to.is_none() {
            *to = Some(text.clone());
        } else {
            let mut styled = StyledText::new(style, text.clone());
            styled.position_beats = Some(offset);
            m.texts.push(styled);
        }
    }
    m.figured_bass.extend(old.figured_bass.iter().cloned());
    m.harp_pedal_diagrams.extend(old.harp_pedal_diagrams.iter().cloned());
    if old.source_voice_numbers.iter().any(Option::is_some) {
        m.source_voice_numbers = old.source_voice_numbers;
    }
    if old.barline_left != Barline::Normal {
        m.barline_left = old.barline_left.clone();
    }

    // Things with a place of their own inside the bar.
    let sort = |a: f64, b: f64| a.total_cmp(&b);
    for clef in &old.mid_clefs {
        let (to, offset) = place(start + clef.offset.beats().unwrap_or(0.0));
        match MeasureLength::from_beats(offset) {
            Some(offset) => out[to].mid_clefs.push(MidMeasureClef { offset, clef: clef.clef.clone() }),
            None => out[to].clef = Some(clef.clef.clone()),
        }
    }
    macro_rules! carry {
        ($($list:ident),*) => {$(
            for value in &old.$list {
                let (to, offset) = place(start + value.position_beats);
                let mut value = value.clone();
                value.position_beats = offset;
                out[to].$list.push(value);
            }
        )*};
    }
    carry!(tempo_changes, figured_bass_groups, channel_switches, timed_pedals, timed_dynamics);
    for text in &old.texts {
        let (to, offset) = place(start + text.position_beats.unwrap_or(0.0));
        let mut text = text.clone();
        if text.position_beats.is_some() || offset > EPS {
            text.position_beats = Some(offset);
        }
        out[to].texts.push(text);
    }
    for m in out.iter_mut() {
        m.tempo_changes.sort_by(|a, b| sort(a.position_beats, b.position_beats));
        m.mid_clefs.sort_by(|a, b| {
            sort(a.offset.beats().unwrap_or(0.0), b.offset.beats().unwrap_or(0.0))
        });
        // An ending covers its whole stretch.
        m.volta.clone_from(&old.volta);
        m.volta_hidden = old.volta_hidden;
    }

    // Things that belong to the bar's end.
    let m = &mut out[place(end - 2.0 * EPS * bar - EPS).0];
    if old.barline_right != Barline::Normal {
        m.barline_right = old.barline_right.clone();
    }
    m.system_break |= old.system_break;
    m.page_break |= old.page_break;
    m.section_break |= old.section_break;
    match old.navigation.as_deref() {
        Some("Segno" | "Coda") => out[first].navigation.clone_from(&old.navigation),
        Some(_) => m.navigation.clone_from(&old.navigation),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruments::{add_instrument_command, preset};

    fn note(step: Step, duration: Duration) -> Note {
        Note::new(Pitch::new(step, 4), duration)
    }

    /// Bars of C D E F quarters with lyrics, then two empty bars.
    fn song(bars: usize) -> AppScore {
        let mut score = Score::new("T", 120, 4, 4, 0, bars as u32 + 2);
        let mut word = 0;
        for m in 0..bars {
            score.parts[0].staves[0].measures[m].voices[0] = [Step::C, Step::D, Step::E, Step::F]
                .into_iter()
                .map(|step| {
                    let mut n = note(step, Duration::Quarter);
                    word += 1;
                    n.lyric = Some(serde_json::from_value(serde_json::json!({"text": format!("w{word}"), "syllabic": "Single"})).unwrap());
                    n
                })
                .collect();
        }
        AppScore::new_with_score(score)
    }

    fn bars(app: &AppScore) -> &[Measure] {
        &app.score().parts[0].staves[0].measures
    }

    fn time(numerator: u8, denominator: u8) -> TimeSignature {
        TimeSignature { numerator, denominator }
    }

    fn json(app: &AppScore) -> String {
        serde_json::to_string(app.score()).unwrap()
    }

    #[test]
    fn a_new_staff_has_the_bars_of_the_one_above() {
        let mut score = Score::new("T", 120, 4, 4, 0, 6);
        score.parts[0].staves[0].measures[0].actual_length = MeasureLength::from_beats(1.0);
        score.parts[0].staves[0].measures[0].voices[0] = vec![Note::rest(Duration::Quarter)];
        let mut app = AppScore::new_with_score(score);
        app.set_time_from(2, TimeSignature { numerator: 3, denominator: 4 }, None).unwrap();
        app.set_key_from(3, 2).unwrap();
        let before = app.score().clone();
        app.add_staff_below(0, Clef::Bass).unwrap();
        let staves = &app.score().parts[0].staves;
        assert_eq!((staves.len(), &staves[1].clef), (2, &Clef::Bass));
        for bar in 0..staves[0].measures.len() {
            let beats = |s: &Staff| s.measure_beats(bar, &app.score().settings.time_signature);
            assert_eq!(beats(&staves[0]), beats(&staves[1]), "bar {bar}");
            assert_eq!(staves[0].measures[bar].key_sig, staves[1].measures[bar].key_sig);
        }
        app.undo().unwrap();
        assert_eq!(format!("{:?}", app.score()), format!("{before:?}"));
        assert!(app.add_staff_below(9, Clef::Bass).is_err());
    }

    #[test]
    fn a_shorter_bar_keeps_every_note_and_word() {
        let mut app = song(6);
        let before = json(&app);
        app.set_time_from(0, time(3, 4), None).unwrap();
        // 24 beats fill eight bars; the two empty bars stay two.
        assert_eq!(bars(&app).len(), 10);
        let words: Vec<_> = bars(&app)
            .iter()
            .flat_map(|m| &m.voices[0])
            .filter_map(|n| n.lyric.as_ref().map(|l| l.text.clone()))
            .collect();
        assert_eq!(words, (1..=24).map(|i| format!("w{i}")).collect::<Vec<_>>());
        for m in bars(&app) {
            assert!((m.voices[0].iter().map(Note::beats).sum::<f64>() - 3.0).abs() < EPS);
            assert!(m.voices[1..].iter().all(Vec::is_empty), "rests in an unused voice");
        }
        assert!(bars(&app)[8].voices[0].len() == 1, "one rest fills an empty bar");
        app.undo().unwrap();
        assert_eq!(json(&app), before);
        app.redo().unwrap();
        assert_eq!(bars(&app).len(), 10);
        app.undo().unwrap();
        // And the way back brings the same bars.
        app.set_time_from(0, time(3, 4), None).unwrap();
        app.set_time_from(0, time(4, 4), None).unwrap();
        assert_eq!(bars(&app).len(), 8);
        assert!(bars(&app)[..6].iter().all(|m| m.voices[0].len() == 4));
    }

    #[test]
    fn a_note_over_the_new_barline_is_tied() {
        let mut app = song(1);
        let mut score = app.score().clone();
        let mut whole = note(Step::G, Duration::Whole);
        whole.slur_start = true;
        whole.dynamic = Some(Dynamic::F);
        let mut end = note(Step::G, Duration::Whole);
        end.slur_end = true;
        score.parts[0].staves[0].measures[0].voices[0] = vec![whole];
        score.parts[0].staves[0].measures[1].voices[0] = vec![end];
        app = AppScore::new_with_score(score);
        app.set_time_from(0, time(3, 4), None).unwrap();
        let notes: Vec<&Note> = bars(&app).iter().flat_map(|m| &m.voices[0]).collect();
        let ties: Vec<_> = notes[..4].iter().map(|n| (n.beats(), n.tie_start, n.tie_end)).collect();
        assert_eq!(
            ties,
            [(3.0, true, false), (1.0, false, true), (2.0, true, false), (2.0, false, true)]
        );
        assert!(notes[0].dynamic.is_some() && notes[1].dynamic.is_none());
        assert!(notes[0].slur_start && !notes[2].slur_end && notes[3].slur_end);
    }

    #[test]
    fn a_meter_change_lasts_until_the_next_one() {
        let mut app = song(6);
        app.set_time_from(4, time(2, 4), None).unwrap();
        assert_eq!(bars(&app).len(), 4 + 4 + 2);
        app.set_time_from(2, time(3, 4), None).unwrap();
        // Bars 3-4 hold eight beats: three bars of 3/4.
        assert_eq!(bars(&app).len(), 2 + 3 + 6);
        assert_eq!(time_in_force(app.score(), 1).0, time(4, 4));
        assert_eq!(time_in_force(app.score(), 4).0, time(3, 4));
        assert_eq!(time_in_force(app.score(), 5).0, time(2, 4));
        let at = SignatureAddr { kind: SignatureKind::Time, part: 0, staff: 0, measure: 4 };
        app.remove_signature(at).unwrap();
        assert_eq!(time_in_force(app.score(), 3).0, time(4, 4));
        assert!(app.remove_signature(SignatureAddr { measure: 0, ..at }).is_err());
    }

    #[test]
    fn repeats_and_texts_stay_with_their_music() {
        let mut score = song(4).score().clone();
        let staff = &mut score.parts[0].staves[0];
        staff.measures[1].barline_right = Barline::RepeatEnd;
        let mut text = StyledText::new(TextStyle::Expression, "legato");
        text.position_beats = Some(1.0);
        staff.measures[1].texts.push(text);
        let mut app = AppScore::new_with_score(score);
        app.set_time_from(0, time(3, 4), None).unwrap();
        // Eight beats before the repeat need three bars, the last one filled up with a rest.
        assert_eq!(bars(&app)[2].barline_right, Barline::RepeatEnd);
        assert_eq!(bars(&app)[3].voices[0][0].lyric.as_ref().unwrap().text, "w9");
        assert_eq!(bars(&app)[1].texts[0].position_beats, Some(2.0));
        assert_eq!(bars(&app)[1].voices[0][2].lyric.as_ref().unwrap().text, "w6");
    }

    #[test]
    fn a_tuplet_over_the_new_barline_is_refused() {
        let mut app = song(1);
        let mut score = app.score().clone();
        let triplet = |_| {
            let mut n = note(Step::A, Duration::Half);
            n.tuplet = Some(TupletInfo { actual_notes: 3, normal_notes: 2 });
            n
        };
        score.parts[0].staves[0].measures[0].voices[0] = (0..3).map(triplet).collect();
        app = AppScore::new_with_score(score);
        let before = json(&app);
        assert!(app.set_time_from(0, time(3, 4), None).is_err());
        assert_eq!(json(&app), before);
        assert!(!app.can_undo());
        app.set_time_from(0, time(2, 2), Some(TimeSymbol::Cut)).unwrap();
        assert_eq!(time_in_force(app.score(), 0), (time(2, 2), Some(TimeSymbol::Cut)));
    }

    #[test]
    fn clefs_change_from_a_bar_on() {
        let mut score = song(4).score().clone();
        // As a file stores it.
        score.parts[0].staves[0].measures[0].clef = Some(Clef::Treble);
        crate::normalize_loaded_score(&mut score);
        let mut app = AppScore::new_with_score(score);
        app.set_clef_from(0, 0, 0, Clef::Bass).unwrap();
        let clef = |app: &AppScore, m| clef_in_force(&app.score().parts[0].staves[0], m);
        assert_eq!(clef(&app, 3), Clef::Bass);
        app.set_clef_from(0, 0, 2, Clef::Alto).unwrap();
        assert_eq!((clef(&app, 1), clef(&app, 3)), (Clef::Bass, Clef::Alto));
        // Setting the first clef to the same one makes the change pointless.
        app.set_clef_from(0, 0, 0, Clef::Alto).unwrap();
        assert!(bars(&app).iter().all(|m| m.clef.is_none()));
        app.undo().unwrap();
        let at = SignatureAddr { kind: SignatureKind::Clef, part: 0, staff: 0, measure: 3 };
        assert_eq!(signature_source(app.score(), at).measure, 2);
        app.remove_signature(at).unwrap();
        assert_eq!(clef(&app, 3), Clef::Bass);
    }

    #[test]
    fn keys_change_for_transposing_and_percussion_staves_too() {
        let mut app = song(4);
        for id in ["clarinet-bb", "drum-kit"] {
            let cmd = add_instrument_command(app.score(), preset(id).unwrap());
            app.apply(cmd).unwrap();
        }
        app.set_key_from(2, -1).unwrap();
        let written = |app: &AppScore, p, m| written_key_fifths(app.score(), p, 0, m);
        assert_eq!((written(&app, 0, 1), written(&app, 0, 2)), (0, -1));
        assert_eq!((written(&app, 1, 1), written(&app, 1, 2)), (2, 1));
        assert_eq!(key_in_force(app.score(), 1, 0, 3), -1);
        assert!(app.score().parts[2].staves[0].measures[2].key_sig.is_none());
        app.set_key_from(0, -1).unwrap();
        assert!(bars(&app).iter().all(|m| m.key_sig.is_none()));
    }

    #[test]
    fn tempo_counts_in_the_chosen_note() {
        let mut app = song(4);
        let half = WrittenTempo { unit: Duration::Half, dots: 0, per_minute: 60 };
        app.set_tempo_from(0, half.clone()).unwrap();
        assert_eq!(app.score().settings.tempo_bpm, 120);
        assert_eq!(tempo_in_force(app.score(), 3), half);
        let dotted = WrittenTempo { unit: Duration::Quarter, dots: 1, per_minute: 80 };
        app.set_tempo_from(2, dotted.clone()).unwrap();
        assert_eq!(bars(&app)[2].tempo, Some(120));
        assert_eq!(tempo_in_force(app.score(), 1), half);
        assert_eq!(tempo_in_force(app.score(), 2), dotted);
        app.set_tempo_from(0, WrittenTempo::quarter(90)).unwrap();
        assert!(bars(&app)[0].metronome_mark.is_none());
        assert_eq!(tempo_in_force(app.score(), 0), WrittenTempo::quarter(90));
    }

    #[test]
    fn a_staff_turns_into_tablature_and_back() {
        let mut app = song(2);
        app.set_tab_staff(0, 0).unwrap();
        let staff = &app.score().parts[0].staves[0];
        assert!(tab::is_tab_staff(staff));
        assert_eq!(tab::positions(&staff.measures[0].voices[0][0]).len(), 1);
        app.set_clef_from(0, 0, 0, Clef::Treble8vb).unwrap();
        let staff = &app.score().parts[0].staves[0];
        assert!(!tab::is_tab_staff(staff));
        assert_eq!(staff.presentation.lines, 5);
        assert!(tab::positions(&staff.measures[0].voices[0][0]).is_empty());
    }
}
