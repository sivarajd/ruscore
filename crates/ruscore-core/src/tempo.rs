//! Tempo words and gradual tempo changes, such as "rit." and "accel.".
//!
//! A gradual change is a text with a position in its bar, whose enclosure names the kind, the
//! speed reached and the length. The slower and slower notes come from small tempo steps
//! ([`Measure::tempo_changes`]) worked out again after every edit.

use crate::signatures::{staves, staves_mut, tempo_in_force, WrittenTempo};
use crate::AppScore;
use acorde_core::*;
use std::borrow::Cow;

/// Places closer than this are the same, in quarter notes.
const EPS: f64 = 1e-6;
const MARKER: &str = "tempo:";
/// Quarter notes between two steps of a gradual change, and the most steps it gets.
const STEP: f64 = 0.5;
const MOST_STEPS: f64 = 64.0;

/// Gradual changes by MuseScore's name: how much of the speed is left at the end, and the usual
/// word. All of them are MuseScore's own numbers.
const KINDS: [(&str, f64, &str); 12] = [
    ("ritardando", 0.75, "rit."),
    ("rallentando", 0.75, "rall."),
    ("accelerando", 1.33, "accel."),
    ("allargando", 0.75, "allarg."),
    ("ritenuto", 0.5, "riten."),
    ("stringendo", 1.5, "string."),
    ("calando", 0.5, "calando"),
    ("lentando", 0.75, "lentando"),
    ("morendo", 0.5, "morendo"),
    ("precipitando", 1.15, "precipitando"),
    ("smorzando", 0.5, "smorz."),
    ("sostenuto", 0.95, "sost."),
];

/// The usual word for a kind of gradual change.
pub fn gradual_word(kind: &str) -> &str {
    KINDS.iter().find(|(name, ..)| *name == kind).map_or(kind, |(.., word)| word)
}

/// The kind of gradual change `words` ask for, such as "poco rit.".
pub fn gradual_kind(words: &str) -> Option<&'static str> {
    let words = words.to_lowercase();
    let mut each = words.split(|c: char| !c.is_alphabetic()).filter(|w| w.len() >= 3);
    each.find_map(|word| {
        // Shortened words end anywhere; "ritardando" is the first that starts with "rit".
        let known = KINDS.iter().find(|(name, ..)| name.starts_with(word));
        known.map(|(name, ..)| *name)
    })
}

/// A place in the score: a bar, and quarter notes from its start.
pub type Place = (usize, f64);

/// A tempo that changes bit by bit from the place of its text on.
#[derive(Debug, Clone, PartialEq)]
pub struct Gradual {
    /// MuseScore's name for it, such as "ritardando".
    pub kind: String,
    /// Speed at the end as a share of that at the start, if not the usual one for the kind.
    pub factor: Option<f64>,
    /// Length in quarter notes.
    pub beats: f64,
    /// Whether a dashed line shows the length.
    pub line: bool,
}

impl Gradual {
    pub fn new(kind: &str, beats: f64) -> Self {
        Self { kind: kind.to_string(), factor: None, beats, line: true }
    }

    pub fn of(text: &StyledText) -> Option<Self> {
        let mut fields = text.enclosure.as_deref()?.strip_prefix(MARKER)?.split(':');
        let kind = fields.next()?.to_string();
        let factor = fields.next()?.parse().ok();
        let beats = fields.next()?.parse().ok()?;
        Some(Self { kind, factor, beats, line: fields.next() != Some("0") })
    }

    /// The text that stands for this change, `beat` quarter notes into its bar.
    pub fn text(&self, words: &str, beat: f64) -> StyledText {
        let mut text = StyledText::new(TextStyle::Generic, words);
        text.position_beats = Some(beat);
        text.placement = Some("above".to_string());
        self.mark(&mut text);
        text
    }

    /// Make `text` stand for this change.
    pub fn mark(&self, text: &mut StyledText) {
        let factor = self.factor.map(|f| f.to_string()).unwrap_or_default();
        let kind = self.kind.replace(':', "");
        let line = u8::from(self.line);
        text.enclosure = Some(format!("{MARKER}{kind}:{factor}:{}:{line}", self.beats));
    }

    /// Speed at the end as a share of that at the start.
    pub fn reached(&self) -> f64 {
        let usual = KINDS.iter().find(|(name, ..)| *name == self.kind).map_or(1.0, |(_, f, _)| *f);
        self.factor.filter(|f| f.is_finite() && *f > 0.0).unwrap_or(usual)
    }
}

/// The steps of gradual changes are told from written tempos by the end of their number.
const TAG: f64 = 0.0125;

fn tagged(bpm: f64) -> f64 {
    ((bpm * 1000.0).floor() + TAG) / 1000.0
}

/// Whether a tempo step belongs to a gradual change instead of being written.
pub fn is_step(change: &TempoChange) -> bool {
    ((change.bpm * 1000.0).fract() - TAG).abs() < 0.001
}

/// Tempos written inside a bar, after its start.
pub fn written_changes(bar: &Measure) -> impl Iterator<Item = &TempoChange> {
    let written = |c: &&TempoChange| c.position_beats > EPS && c.bpm.is_finite() && c.bpm > 0.0 && !is_step(c);
    bar.tempo_changes.iter().filter(written)
}

fn place_of(text: &StyledText) -> f64 {
    text.position_beats.unwrap_or(0.0)
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < EPS
}

/// Whether `text` is printed with a tempo: "a tempo" or "Presto" inside a bar, say.
pub fn is_tempo_text(bar: &Measure, text: &StyledText) -> bool {
    let at = place_of(text);
    let marks_change = text.style == TextStyle::Generic && written_changes(bar).any(|c| same(c.position_beats, at));
    // Some files give the words at the start of a bar twice.
    let repeats = at < EPS && !text.text.is_empty() && bar.tempo_text.as_deref() == Some(text.text.as_str());
    Gradual::of(text).is_none() && (text.metronome.is_some() || marks_change || repeats)
}

/// `score` with its gradual changes as words only. The renderer and the file formats would take
/// their note for a frame around the words.
pub fn without_notes(score: &Score) -> Cow<'_, Score> {
    let mut bars = score.parts.iter().flat_map(|p| &p.staves).flat_map(|s| &s.measures);
    if !bars.any(|m| m.texts.iter().any(|t| Gradual::of(t).is_some())) {
        return Cow::Borrowed(score);
    }
    let mut out = score.clone();
    let bars = out.parts.iter_mut().flat_map(|p| &mut p.staves).flat_map(|s| &mut s.measures);
    for text in bars.flat_map(|m| &mut m.texts).filter(|t| Gradual::of(t).is_some()) {
        text.enclosure = None;
    }
    Cow::Owned(out)
}

/// Show a second metronome mark in a bar as words, by its own note. The renderer would join it
/// to the first as a range. Three or more are left, as they do write a range.
pub(crate) fn separate_marks(bar: &mut Measure) {
    let later = bar.texts.iter().filter(|t| t.metronome.is_some()).count();
    if bar.metronome_mark.is_none() || later != 1 {
        return;
    }
    let Some(text) = bar.texts.iter_mut().find(|t| t.metronome.is_some()) else {
        return;
    };
    let note = |unit: &Duration| match unit {
        Duration::Whole => '\u{1D15D}',
        Duration::Half => '\u{1D15E}',
        Duration::Eighth => '\u{266A}',
        Duration::Sixteenth => '\u{1D161}',
        _ => '\u{2669}',
    };
    if let Some(mark) = text.metronome.take() {
        let dots = "\u{1D16D}".repeat(usize::from(mark.beat_unit_dots));
        let written = mark.written.as_ref();
        let number = written.map_or(mark.per_minute.to_string(), |w| w.per_minute.clone());
        let before = written.map_or(text.text.as_str(), |w| w.before.as_str());
        let after = written.map_or("", |w| w.after.as_str());
        let (open, close) = if mark.parentheses { ("(", ")") } else { ("", "") };
        let equation = format!("{open}{}{dots} = {number}{close}", note(&mark.beat_unit));
        text.text = format!("{before} {equation} {after}").trim().to_string();
    }
}

/// The words of the tempo mark at the start of `bar`, without those after its number.
pub fn tempo_words(bar: &Measure) -> &str {
    let written = bar.metronome_mark.as_ref().and_then(|m| m.written.as_ref());
    written.map_or(bar.tempo_text.as_deref().unwrap_or(""), |w| w.before.as_str())
}

/// The words of the tempo mark at the start of bar `measure`, on whichever staff it stands.
pub fn tempo_words_at(score: &Score, measure: usize) -> &str {
    let bars = staves(score).filter_map(|s| s.measures.get(measure));
    bars.map(tempo_words).find(|w| !w.is_empty()).unwrap_or("")
}

/// Speed at the start of every bar, played through without repeats, and after the last one.
fn speeds(score: &Score) -> Vec<f64> {
    let mut now = f64::from(score.settings.tempo_bpm.max(1));
    let mut out = Vec::new();
    for b in 0..score.measure_count() {
        let bars = || staves(score).filter_map(move |s| s.measures.get(b));
        if let Some(bpm) = bars().find_map(|m| m.tempo) {
            let changes = bars().find(|m| !m.tempo_changes.is_empty());
            let exact = changes.iter().flat_map(|m| &m.tempo_changes);
            let mut exact = exact.filter(|c| same(c.position_beats, 0.0) && (c.bpm - f64::from(bpm)).abs() <= 0.5);
            now = exact.next().map_or(f64::from(bpm.max(1)), |c| c.bpm);
        }
        out.push(now);
        let length = score.playback_measure_beats(b);
        let last = bars().find(|m| !m.tempo_changes.is_empty()).and_then(|m| {
            let inside = m.tempo_changes.iter().filter(|c| c.position_beats > EPS && c.position_beats < length);
            inside.max_by(|a, b| a.position_beats.total_cmp(&b.position_beats)).map(|c| c.bpm)
        });
        let ramp = bars().find_map(|m| m.tempo_ramp_to).map(f64::from);
        now = ramp.or(last).unwrap_or(now);
    }
    out.push(now);
    out
}

/// `score` with the speed of every bar written out, so that a repeat starts at the tempo of the
/// bar it goes back to, as MuseScore plays it.
pub fn with_bar_speeds(score: &Score) -> Cow<'_, Score> {
    let plain = |m: &Measure| m.tempo.is_none() && m.tempo_changes.is_empty() && m.tempo_ramp_to.is_none();
    if staves(score).flat_map(|s| &s.measures).all(plain) {
        return Cow::Borrowed(score);
    }
    let mut out = score.clone();
    for (b, speed) in speeds(score).into_iter().enumerate() {
        let bars = || staves(score).filter_map(move |s| s.measures.get(b));
        let changes = bars().map(|m| &m.tempo_changes).find(|c| !c.is_empty()).cloned();
        let ramp = bars().find_map(|m| m.tempo_ramp_to);
        // The first staff goes before the others.
        let Some(first) = staves_mut(&mut out).next().and_then(|s| s.measures.get_mut(b)) else {
            continue;
        };
        first.tempo = Some(speed.round().clamp(1.0, f64::from(u16::MAX)) as u16);
        first.tempo_ramp_to = ramp;
        first.tempo_changes = changes.unwrap_or_default();
        first.tempo_changes.retain(|c| c.position_beats > EPS);
        first.tempo_changes.insert(0, TempoChange::new(0.0, speed));
    }
    Cow::Owned(out)
}

/// Where every bar starts, in quarter notes, and where the last one ends.
fn bar_starts(score: &Score) -> Vec<f64> {
    let mut at = 0.0;
    let mut out = vec![0.0];
    for b in 0..score.measure_count() {
        at += score.playback_measure_beats(b);
        out.push(at);
    }
    out
}

/// The place `beats` after `from`, within the score. The end of a bar is the start of the next,
/// except at the very end.
pub fn place_after(score: &Score, from: Place, beats: f64) -> Place {
    let starts = bar_starts(score);
    let Some(last) = starts.len().checked_sub(2) else {
        return from;
    };
    let at = starts[from.0.min(last)] + from.1 + beats;
    let bar = starts[..=last].partition_point(|s| *s <= at + EPS).saturating_sub(1);
    (bar, (at - starts[bar]).clamp(0.0, starts[bar + 1] - starts[bar]))
}

/// How far `to` is after `from`.
pub fn beats_between(score: &Score, from: Place, to: Place) -> f64 {
    let starts = bar_starts(score);
    let at = |(bar, beat): Place| starts.get(bar).or(starts.last()).copied().unwrap_or(0.0) + beat;
    at(to) - at(from)
}

/// Whether any tempo in the score changes bit by bit.
pub(crate) fn has_gradual(score: &Score) -> bool {
    staves(score).flat_map(|s| &s.measures).any(|m| {
        m.texts.iter().any(|t| Gradual::of(t).is_some()) || m.tempo_changes.iter().any(is_step)
    })
}

/// Work out the steps of all gradual changes anew.
///
/// A change starts from the tempo in force and keeps the one it reaches, until the next tempo
/// mark. One that already has written tempos inside, as some MusicXML files do, is left to them.
pub fn retime(score: &mut Score) {
    if !has_gradual(score) {
        return;
    }
    for bar in staves_mut(score).flat_map(|s| &mut s.measures) {
        bar.tempo_changes.retain(|c| !is_step(c));
    }
    let starts = bar_starts(score);
    let end = starts[starts.len() - 1];
    // Every written tempo, and every gradual change with its staff, by where they are.
    let mut tempos = vec![(0.0, f64::from(score.settings.tempo_bpm.max(1)))];
    let mut graduals: Vec<(f64, usize, Gradual)> = Vec::new();
    for (b, &bar) in starts[..starts.len() - 1].iter().enumerate() {
        let bars = || staves(score).enumerate().filter_map(move |(s, staff)| Some((s, staff.measures.get(b)?)));
        tempos.extend(bars().find_map(|(_, m)| m.tempo).map(|bpm| (bar, f64::from(bpm.max(1)))));
        if let Some((_, m)) = bars().find(|(_, m)| !m.tempo_changes.is_empty()) {
            tempos.extend(written_changes(m).map(|c| (bar + c.position_beats, c.bpm)));
        }
        for (s, m) in bars() {
            let here = m.texts.iter().filter_map(|t| Some((bar + place_of(t), s, Gradual::of(t)?)));
            graduals.extend(here);
        }
    }
    graduals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let next: Vec<f64> = graduals.iter().skip(1).map(|g| g.0).chain([end]).collect();
    for ((start, staff, gradual), next) in graduals.into_iter().zip(next) {
        let stop = (start + gradual.beats).min(next).min(end);
        let length = stop - start;
        if length < EPS || tempos.iter().any(|(at, _)| *at > start + EPS && *at < stop - EPS) {
            continue;
        }
        let before = tempos.iter().filter(|(at, _)| *at < start + EPS);
        let from = before.max_by(|a, b| a.0.total_cmp(&b.0)).map_or(120.0, |(_, bpm)| *bpm);
        let to = (from * gradual.reached()).clamp(5.0, 1000.0);
        let count = (length / STEP).round().clamp(4.0, MOST_STEPS);
        let step = length / count;
        for i in 0..count as usize {
            // Each step holds the speed in its middle.
            let mut at = start + (i as f64 + 0.5) * step;
            let bpm = tagged(from + (to - from) * (i as f64 + 1.0) / count);
            let bar = starts.partition_point(|s| *s <= at + EPS).saturating_sub(1).min(starts.len() - 2);
            // The start of a bar has a tempo of its own.
            at = (at - starts[bar]).max(1e-3);
            add_step(score, bar, staff, TempoChange::new(at, bpm));
            tempos.push((starts[bar] + at, bpm));
        }
    }
}

/// Playback takes a bar's changes from the first staff that has any, so all go to that one.
fn add_step(score: &mut Score, bar: usize, staff: usize, change: TempoChange) {
    let has = |s: &Staff| s.measures.get(bar).is_some_and(|m| !m.tempo_changes.is_empty());
    let staff = staves(score).position(has).unwrap_or(staff);
    if let Some(m) = staves_mut(score).nth(staff).and_then(|s| s.measures.get_mut(bar)) {
        let at = m.tempo_changes.partition_point(|c| c.position_beats <= change.position_beats);
        m.tempo_changes.insert(at, change);
    }
}

fn is_a_tempo(words: &str) -> bool {
    words.trim().trim_end_matches('.').eq_ignore_ascii_case("a tempo")
}

/// A tempo written somewhere: its speed, and whether it says "a tempo".
struct Written {
    at: Place,
    bpm: f64,
    back: bool,
}

/// All written tempos in order, the opening one first.
fn written_tempos(score: &Score) -> Vec<Written> {
    let mut out = vec![Written { at: (0, 0.0), bpm: f64::from(score.settings.tempo_bpm.max(1)), back: false }];
    for b in 0..score.measure_count() {
        let bars = || staves(score).filter_map(move |s| s.measures.get(b));
        if let Some((m, bpm)) = bars().find_map(|m| Some((m, m.tempo?))) {
            out.push(Written { at: (b, 0.0), bpm: f64::from(bpm), back: is_a_tempo(tempo_words(m)) });
        }
        if let Some(m) = bars().find(|m| !m.tempo_changes.is_empty()) {
            for c in written_changes(m) {
                let mut here = m.texts.iter().filter(|t| same(place_of(t), c.position_beats));
                let back = here.any(|t| is_a_tempo(&t.text));
                out.push(Written { at: (b, c.position_beats), bpm: c.bpm, back });
            }
        }
    }
    out
}

fn is_before(a: Place, b: Place) -> bool {
    a.0 < b.0 || (a.0 == b.0 && a.1 < b.1 - EPS)
}

/// The tempo that "a tempo" at `place` goes back to: the last one written with a speed.
fn earlier_tempo(score: &Score, place: Place) -> f64 {
    let before = written_tempos(score).into_iter().rev().find(|w| !w.back && is_before(w.at, place));
    before.map_or(f64::from(score.settings.tempo_bpm.max(1)), |w| w.bpm)
}

fn put_speed(bar: &mut Measure, beat: f64, bpm: f64) {
    bar.tempo_changes.retain(|c| !same(c.position_beats, beat));
    if beat < EPS {
        bar.tempo = Some(bpm.round().clamp(1.0, f64::from(u16::MAX)) as u16);
    } else {
        let at = bar.tempo_changes.partition_point(|c| c.position_beats < beat);
        bar.tempo_changes.insert(at, TempoChange::new(beat, bpm));
    }
}

/// Let every "a tempo" after bar `measure` that went back to `old` go back to `new`.
fn follow_tempo(score: &mut Score, measure: usize, old: f64, new: f64) {
    let later = written_tempos(score).into_iter().filter(|w| is_before((measure, 0.0), w.at));
    let backs: Vec<Written> = later.take_while(|w| w.back).collect();
    for back in backs.into_iter().filter(|w| (w.bpm - old).abs() <= 0.5) {
        let (b, beat) = back.at;
        let has = |m: &&mut Measure| {
            if beat < EPS { m.tempo.is_some() } else { !m.tempo_changes.is_empty() }
        };
        if let Some(bar) = staves_mut(score).filter_map(|s| s.measures.get_mut(b)).find(has) {
            put_speed(bar, beat, new);
        }
    }
}

fn joined(before: &str, after: &str) -> Option<String> {
    let words = format!("{} {}", before.trim(), after.trim());
    Some(words.trim().to_string()).filter(|w| !w.is_empty())
}

/// Give the mark at the start of `bar` other words before its number.
fn put_words(bar: &mut Measure, words: &str) {
    let old = bar.tempo_text.take();
    // Where the same words were also kept as a text, they go too.
    bar.texts.retain(|t| place_of(t) > EPS || Gradual::of(t).is_some() || old.as_ref() != Some(&t.text));
    let written = bar.metronome_mark.as_mut().and_then(|m| m.written.as_mut());
    let after = written.map_or(String::new(), |w| {
        w.before = words.to_string();
        w.after.clone()
    });
    bar.tempo_text = joined(words, &after);
}

/// Set the tempo at the start of `measure`; `words` of `None` keep those that are there.
pub(crate) fn put_tempo(
    score: &mut Score,
    measure: usize,
    words: Option<&str>,
    tempo: &WrittenTempo,
) -> Result<(), Error> {
    let old_words = tempo_words_at(score, measure).to_string();
    let old_speed = earlier_tempo(score, (measure, 2.0 * EPS));
    let bpm = tempo.quarters_per_minute();
    let mut old_mark = None;
    for bar in staves_mut(score).filter_map(|s| s.measures.get_mut(measure)) {
        put_words(bar, "");
        bar.tempo = None;
        bar.tempo_text = None;
        old_mark = old_mark.or(bar.metronome_mark.take());
        bar.tempo_changes.retain(|c| c.position_beats > EPS);
        bar.texts.retain(|t| t.metronome.is_none() || place_of(t) > EPS);
    }
    // Words with a tempo of their own, such as "Allegro (♩ = 120)", are out of date.
    let kept = if old_words.contains('=') { "" } else { old_words.as_str() };
    let words = words.unwrap_or(kept).trim();
    // The page view writes a plain opening tempo by itself.
    let plain = measure == 0 && tempo.unit == Duration::Quarter && tempo.dots == 0;
    if measure == 0 {
        score.settings.tempo_bpm = bpm;
    }
    let first = staves_mut(score).next().and_then(|s| s.measures.get_mut(measure));
    let first = first.ok_or(Error::MeasureNotFound(measure))?;
    first.tempo = (measure > 0).then_some(bpm);
    let mut mark = tempo.mark();
    if let Some(old) = &old_mark {
        mark.parentheses = old.parentheses;
        mark.written = old.written.clone().filter(|w| !w.after.is_empty()).map(|mut written| {
            written.per_minute = tempo.per_minute.to_string();
            written
        });
    }
    let needed = !plain || !words.is_empty() || old_mark.is_some();
    first.metronome_mark = needed.then_some(mark);
    put_words(first, words);
    follow_tempo(score, measure, old_speed, f64::from(bpm));
    Ok(())
}

impl AppScore {
    /// Set the tempo from `measure` to the next tempo mark, with words such as "Allegro".
    pub fn set_tempo_mark(
        &mut self,
        measure: usize,
        words: &str,
        tempo: WrittenTempo,
    ) -> Result<ChangeHint, Error> {
        self.edit_score("Set Tempo", |score| put_tempo(score, measure, Some(words), &tempo))
    }

    /// Change the words of the tempo mark at bar `measure` and leave its speed. Without a mark
    /// there, one is made of the words alone; without words, a mark that had nothing else goes.
    pub fn set_tempo_words(&mut self, measure: usize, words: &str) -> Result<ChangeHint, Error> {
        let words = words.trim();
        self.edit_score("Set Tempo Words", |score| {
            let speed = speeds(score).get(measure).copied().ok_or(Error::MeasureNotFound(measure))?;
            let marked = |m: &Measure| m.tempo_text.is_some() || m.metronome_mark.is_some() || m.tempo.is_some();
            let at = |s: &Staff| s.measures.get(measure).is_some_and(marked);
            let staff = staves(score).position(at);
            let bar = staves_mut(score).nth(staff.unwrap_or(0)).and_then(|s| s.measures.get_mut(measure));
            let bar = bar.ok_or(Error::MeasureNotFound(measure))?;
            if staff.is_none() && measure > 0 {
                bar.tempo = Some(speed.round() as u16);
            }
            put_words(bar, words);
            if measure > 0 && words.is_empty() && bar.metronome_mark.is_none() {
                bar.tempo = None;
                bar.tempo_changes.retain(|c| c.position_beats > EPS);
            }
            Ok(())
        })
    }

    /// Whether this kind of gradual change starts at `place`.
    pub fn has_gradual_at(&self, place: Place, kind: &str) -> bool {
        let bars = staves(self.score()).filter_map(|s| s.measures.get(place.0));
        bars.flat_map(|m| &m.texts)
            .any(|t| same(place_of(t), place.1) && Gradual::of(t).is_some_and(|g| g.kind == kind))
    }

    /// Slow down or speed up from `place` for `beats` quarter notes, or stop doing so when this
    /// kind of change starts there already. Other gradual changes in that time make way.
    pub fn toggle_gradual(&mut self, place: Place, beats: f64, kind: &str) -> Result<ChangeHint, Error> {
        let on = self.has_gradual_at(place, kind);
        if !on && beats < EPS {
            return Err(Error::InvalidCommand("there is no time left for the tempo to change".into()));
        }
        self.edit_score("Change Tempo Gradually", |score| {
            let starts = bar_starts(score);
            let (from, to) = (starts.get(place.0).ok_or(Error::MeasureNotFound(place.0))? + place.1, beats);
            for staff in staves_mut(score) {
                for (bar, start) in staff.measures.iter_mut().zip(&starts) {
                    bar.texts.retain(|t| {
                        let at = start + place_of(t);
                        Gradual::of(t).is_none_or(|g| match on {
                            true => !same(at, from) || g.kind != kind,
                            false => at + g.beats < from + EPS || at > from + to - EPS,
                        })
                    });
                }
            }
            if !on {
                let bar = staves_mut(score).next().and_then(|s| s.measures.get_mut(place.0));
                let text = Gradual::new(kind, beats).text(gradual_word(kind), place.1);
                bar.ok_or(Error::MeasureNotFound(place.0))?.texts.push(text);
            }
            Ok(())
        })
    }

    /// Whether "a tempo" stands at `place`.
    pub fn has_a_tempo_at(&self, place: Place) -> bool {
        let starts = |w: &Written| w.back && w.at.0 == place.0 && same(w.at.1, place.1);
        written_tempos(self.score()).iter().any(starts)
    }

    /// Go back to the last written tempo at `place`, or take the "a tempo" there off again.
    pub fn toggle_a_tempo(&mut self, place: Place) -> Result<ChangeHint, Error> {
        let (measure, beat) = place;
        let on = self.has_a_tempo_at(place);
        if !on && measure == 0 && beat < EPS {
            return Err(Error::InvalidCommand("there is no earlier tempo to go back to".into()));
        }
        self.edit_score("A Tempo", |score| {
            let bpm = earlier_tempo(score, place);
            for bar in staves_mut(score).filter_map(|s| s.measures.get_mut(measure)) {
                if beat < EPS {
                    put_words(bar, "");
                    bar.tempo_text = None;
                    bar.metronome_mark = None;
                    bar.tempo = None;
                }
                let gone: Vec<bool> = bar.texts.iter().map(|t| same(place_of(t), beat) && is_tempo_text(bar, t)).collect();
                let mut gone = gone.into_iter();
                bar.texts.retain(|_| !gone.next().unwrap_or(false));
                bar.tempo_changes.retain(|c| !same(c.position_beats, beat));
            }
            if on {
                return Ok(());
            }
            let bar = staves_mut(score).next().and_then(|s| s.measures.get_mut(measure));
            let bar = bar.ok_or(Error::MeasureNotFound(measure))?;
            put_speed(bar, beat, bpm);
            if beat < EPS {
                bar.tempo_text = Some("a tempo".to_string());
            } else {
                let mut text = StyledText::new(TextStyle::Generic, "a tempo");
                text.position_beats = Some(beat);
                text.placement = Some("above".to_string());
                bar.texts.push(text);
            }
            Ok(())
        })
    }

    /// The time the notes at `addrs` take: where it starts, and its length. A single note
    /// stands for the rest of its bar.
    pub fn time_of_notes(&self, addrs: &[NoteAddr]) -> Option<(Place, f64)> {
        let score = self.score();
        let spans: Vec<(Place, Place)> = addrs
            .iter()
            .filter_map(|a| {
                let staff = score.parts.get(a.part)?.staves.get(a.staff)?;
                let voice = staff.measures.get(a.measure)?.voices.get(a.voice)?;
                let start: f64 = voice.iter().take(a.note).map(Note::beats).sum();
                Some(((a.measure, start), (a.measure, start + voice.get(a.note)?.beats())))
            })
            .collect();
        let earlier = |a: Place, b: Place| if is_before(b, a) { b } else { a };
        let later = |a: Place, b: Place| if is_before(a, b) { b } else { a };
        let from = spans.iter().map(|s| s.0).reduce(earlier)?;
        let mut to = spans.iter().map(|s| s.1).reduce(later)?;
        if spans.len() == 1 {
            to = (from.0, score.playback_measure_beats(from.0));
        }
        Some((from, beats_between(score, from, to)))
    }

    /// Speed in quarter notes a minute at the start of bar `measure`.
    pub fn speed_at(&self, measure: usize) -> f64 {
        let fallback = f64::from(tempo_in_force(self.score(), measure).quarters_per_minute());
        speeds(self.score()).get(measure).copied().unwrap_or(fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Six bars of quarter notes on two staves at 120.
    fn app() -> AppScore {
        let mut score = Score::new("Test", 120, 4, 4, 0, 6);
        for measure in &mut score.parts[0].staves[0].measures {
            measure.voices[0] = vec![Note::new(Pitch::new(Step::C, 4), Duration::Quarter); 4];
        }
        let second = score.parts[0].clone();
        score.parts.push(second);
        AppScore::new_with_score(score)
    }

    /// When every beat of the first staff sounds.
    fn beats(score: &Score) -> Vec<f64> {
        let events = to_playback_events(&with_bar_speeds(score), &PlaybackOptions::default());
        events.iter().filter(|e| e.part_index == 0).map(|e| e.time_secs).collect()
    }

    fn gaps(score: &Score) -> Vec<f64> {
        beats(score).windows(2).map(|w| w[1] - w[0]).collect()
    }

    fn tempo(per_minute: u16) -> WrittenTempo {
        WrittenTempo::quarter(per_minute)
    }

    #[test]
    fn rit_slows_down_to_three_quarters_and_stays_there() {
        let mut app = app();
        app.toggle_gradual((1, 0.0), 4.0, "ritardando").unwrap();
        let gaps = gaps(app.score());
        assert!(gaps[..4].iter().all(|g| (g - 0.5).abs() < 1e-9), "{gaps:?}");
        assert!(gaps[4..9].windows(2).all(|w| w[0] < w[1]), "{gaps:?}");
        assert!(gaps[8..].iter().all(|g| (g - 0.5 / 0.75).abs() < 1e-3), "{gaps:?}");
        // The same length of time as an even change has.
        let even = 4.0 * 60.0 / (90.0 - 120.0) * (90.0_f64 / 120.0).ln();
        assert!((gaps[4..8].iter().sum::<f64>() - even).abs() < 0.02, "{gaps:?} {even}");
    }

    #[test]
    fn accel_in_the_middle_of_bars_and_a_tempo_after_it() {
        let mut app = app();
        app.toggle_gradual((1, 2.0), 4.0, "accelerando").unwrap();
        app.toggle_a_tempo((3, 1.0)).unwrap();
        let now = gaps(app.score());
        assert!((now[5] - 0.5).abs() < 1e-9 && now[6] < 0.5 && now[9] < now[6], "{now:?}");
        assert!((now[11] - 0.5 / 1.33).abs() < 1e-3 && (now[13] - 0.5).abs() < 1e-9, "{now:?}");
        // "A tempo" follows the tempo it goes back to, and so does the change.
        app.set_tempo_from(0, tempo(60)).unwrap();
        let now = gaps(app.score());
        assert!((now[11] - 1.0 / 1.33).abs() < 1e-3 && (now[13] - 1.0).abs() < 1e-9, "{now:?}");
        assert!(app.has_a_tempo_at((3, 1.0)));
        app.toggle_a_tempo((3, 1.0)).unwrap();
        app.toggle_gradual((1, 2.0), 4.0, "accelerando").unwrap();
        assert!(gaps(app.score()).iter().all(|g| (g - 1.0).abs() < 1e-9));
        assert!(app.score().parts[0].staves[0].measures.iter().all(|m| m.texts.is_empty() && m.tempo_changes.is_empty()));
    }

    #[test]
    fn every_edit_is_undone_in_one_step() {
        let mut app = app();
        app.set_tempo_mark(2, "Presto", tempo(168)).unwrap();
        type Edit = fn(&mut AppScore) -> Result<ChangeHint, Error>;
        let edits: [Edit; 7] = [
            |a| a.toggle_gradual((1, 1.0), 9.0, "rallentando"),
            |a| a.toggle_a_tempo((4, 0.0)),
            |a| a.toggle_a_tempo((4, 2.0)),
            |a| a.set_tempo_words(2, "Vivace"),
            |a| a.set_tempo_words(3, "Lively"),
            |a| a.set_tempo_mark(0, "Allegro", WrittenTempo::quarter(132)),
            |a| a.set_tempo_from(2, WrittenTempo::quarter(90)),
        ];
        for (i, edit) in edits.iter().enumerate() {
            let before = serde_json::to_string(app.score()).unwrap();
            edit(&mut app).unwrap();
            let after = serde_json::to_string(app.score()).unwrap();
            assert_ne!(before, after, "{i}");
            app.undo().unwrap();
            assert_eq!(serde_json::to_string(app.score()).unwrap(), before, "{i}");
            app.redo().unwrap();
            assert_eq!(serde_json::to_string(app.score()).unwrap(), after, "{i}");
        }
    }

    #[test]
    fn words_and_speed_change_apart() {
        let mut app = app();
        app.set_tempo_mark(0, "Allegro", tempo(132)).unwrap();
        app.set_tempo_words(0, "Allegro vivo").unwrap();
        assert_eq!((app.score().settings.tempo_bpm, tempo_words_at(app.score(), 0)), (132, "Allegro vivo"));
        app.set_tempo_from(0, tempo(140)).unwrap();
        assert_eq!((app.score().settings.tempo_bpm, tempo_words_at(app.score(), 0)), (140, "Allegro vivo"));
        // Words alone make a mark at the speed already played, and go without a trace.
        app.set_tempo_words(3, "Lively").unwrap();
        let bar = |app: &AppScore| app.score().parts[0].staves[0].measures[3].clone();
        assert_eq!((bar(&app).tempo, bar(&app).metronome_mark), (Some(140), None));
        app.set_tempo_words(3, " ").unwrap();
        assert!(bar(&app).tempo.is_none() && bar(&app).tempo_text.is_none());
    }

    #[test]
    fn repeats_go_back_to_the_tempo_of_their_bar() {
        let mut app = app();
        app.toggle_gradual((1, 0.0), 4.0, "ritardando").unwrap();
        app.edit_score("repeat", |score| {
            for part in &mut score.parts {
                part.staves[0].measures[1].barline_right = Barline::RepeatEnd;
            }
            Ok(())
        })
        .unwrap();
        let gaps = gaps(app.score());
        assert!((gaps[7] - 0.5 / 0.75).abs() < 0.03 && (gaps[8] - 0.5).abs() < 1e-9, "{gaps:?}");
    }

    #[test]
    fn inserted_bars_and_a_new_meter_keep_the_change_in_time() {
        let mut app = app();
        app.toggle_gradual((2, 0.0), 4.0, "ritardando").unwrap();
        app.set_time_from(0, TimeSignature { numerator: 3, denominator: 4 }, None).unwrap();
        // Bar 3 of 4/4 starts on beat 9, the last beat of bar 3 in 3/4.
        assert!(app.has_gradual_at((2, 2.0), "ritardando"));
        let gaps = gaps(app.score());
        assert!((gaps[7] - 0.5).abs() < 1e-9 && gaps[8] > 0.5, "{gaps:?}");
        assert!((gaps[13] - 0.5 / 0.75).abs() < 1e-3, "{gaps:?}");
    }

    #[test]
    fn words_name_their_kind() {
        for (words, kind) in [
            ("rit.", Some("ritardando")),
            ("poco rall.", Some("rallentando")),
            ("Accel", Some("accelerando")),
            ("riten.", Some("ritenuto")),
            ("cresc.", None),
            ("a tempo", None),
        ] {
            assert_eq!(gradual_kind(words), kind, "{words}");
        }
    }
}
