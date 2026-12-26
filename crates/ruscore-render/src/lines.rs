//! How many bars go on a line, how wide each is and where its notes stand.
//!
//! Every note asks for white after it by its length, and things side by side keep clear of each
//! other. Lines have room to spare beyond that, each about as much as its neighbours; then their
//! white is stretched to fill them.

use crate::voices::{middle_step, steps};
use crate::words::width;
use crate::{sheet_config, MeasureSpacing, SvgRenderConfig};
use ruscore_core::{clef_at_note, Barline, Duration, Measure, Note, Score, Staff};
use ruscore_layout::{compute_layout, LayoutConfig, LayoutResult, RowLayout};
use std::collections::{HashMap, HashSet};

/// The white of a bar without notes, in staff spaces.
const EMPTY: f32 = 9.0;
/// The same with the sign for several empty bars.
const LONG_REST: f32 = 17.0;
/// The most bars on a line. One that a break in the score asks to be full may have twice as many.
const MOST: usize = 8;
/// How much of its white a line may give up when a break asks it to be full.
const TIGHT: f32 = 0.6;
/// How much wider than its bars ask for a line should be, and how much it matters that lines
/// next to each other are alike.
const ROOMY: f32 = 1.2;
const ALIKE: f32 = 1.0;
/// How many lines are looked at to choose the first of them.
const AHEAD: usize = 3;
/// Page margins of the renderer, both sides together.
const MARGINS: f32 = 5.0;
/// What the renderer keeps free at the end of a bar.
const END: f32 = 0.85;
/// Half a notehead.
const HEAD: f32 = 0.65;
/// Half a rest shorter than a quarter.
const SHORT_REST: f32 = 0.7;
/// How far the flag of an upward stem goes past the notehead.
const FLAG: f32 = 1.1;
/// The same before a note that is lower than the flag.
const FLAG_ABOVE: f32 = 0.35;
/// White between things side by side, and between a barline and what follows it.
const GAP: f32 = 0.3;
const AFTER_BARLINE: f32 = 0.8;
/// Size of the lyrics, half the white between two words, and room for a hyphen.
const LYRICS: f32 = 1.6;
const BESIDE_WORD: f32 = 0.15;
const HYPHEN: f32 = 0.6;
/// Room for each letter of chord symbols.
const CHORD_LETTER: f32 = 1.1;

/// The lines of a score and how to draw them: with this many bars on each, or as many as fit.
pub fn sheet_layout(score: &Score, bars_per_line: Option<usize>) -> (LayoutResult, SvgRenderConfig) {
    wide_sheet_layout(score, bars_per_line, 1.0)
}

/// As [`sheet_layout`], on a sheet `wider` times as wide.
pub fn wide_sheet_layout(
    score: &Score,
    bars_per_line: Option<usize>,
    wider: f32,
) -> (LayoutResult, SvgRenderConfig) {
    let config = sheet_config(bars_per_line.unwrap_or(4), wider);
    let options = LayoutConfig { measures_per_row: config.measures_per_system, ..Default::default() };
    let mut layout = compute_layout(score, &options);
    let mut order = layout.vis_slots.clone();
    order.dedup();
    let bars = measure_bars(score, &layout, order.len());
    if bars.len() != order.len() {
        return (layout, config);
    }
    let width = config.options().width / config.options().staff_size - MARGINS;
    if bars_per_line.is_none() {
        let most = (MOST as f32 * wider) as usize;
        let mut start = 0;
        layout.rows = line_ends(&bars, width, most)
            .into_iter()
            .map(|end| {
                let measure_indices = order[start..end].to_vec();
                start = end;
                RowLayout { measure_indices }
            })
            .collect();
    }
    let mut spacing = vec![MeasureSpacing::default(); order.iter().max().map_or(0, |last| last + 1)];
    let mut start = 0;
    for row in &layout.rows {
        let end = (start + row.measure_indices.len()).min(bars.len());
        let line = &bars[start..end];
        let stretch = stretch(line, room(line, start == 0, width));
        for (i, bar) in line.iter().enumerate() {
            spacing[order[start + i]] = bar.spacing(stretch, i == 0);
        }
        start = end;
    }
    (layout, config.with_measure_spacing(Some(spacing)))
}

/// Room for the notes of a line, beside its clefs and signatures.
fn room(line: &[Bar], opens_score: bool, width: f32) -> f32 {
    let header = line.first().map_or(0.0, |bar| bar.header);
    let time = if opens_score { 3.0 } else { 0.0 };
    width - header - time - line.iter().skip(1).map(|bar| bar.change).sum::<f32>()
}

/// The width of a line whose white is stretched this much.
fn line_width(line: &[Bar], stretch: f32) -> f32 {
    line.iter().enumerate().map(|(i, bar)| bar.width(stretch, i == 0)).sum()
}

/// How much to stretch the white of a line so that it is as wide as its room.
fn stretch(line: &[Bar], room: f32) -> f32 {
    let (mut low, mut high) = (0.1, 40.0);
    for _ in 0..24 {
        let middle = (low + high) / 2.0;
        if line_width(line, middle) < room {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

/// The bar after the last one of every line.
fn line_ends(bars: &[Bar], width: f32, most: usize) -> Vec<usize> {
    let mut ends: Vec<usize> = Vec::new();
    let mut start = 0;
    while start < bars.len() {
        let asked = bars[start..].iter().position(|bar| bar.break_after).map(|i| start + i + 1);
        let end = asked.unwrap_or(bars.len());
        // Whoever put a break in the score meant the bars before it to share a line.
        let line = &bars[start..end];
        if asked.is_some() && line.len() <= 2 * most && line_width(line, TIGHT) <= room(line, start == 0, width) {
            ends.push(end);
        } else {
            let passage = Passage {
                bars: line,
                widths: line.iter().map(|bar| bar.width(1.0, false)).collect(),
                opens_score: start == 0,
                width,
                most,
            };
            ends.extend(passage.line_ends().into_iter().map(|end| start + end));
        }
        start = end;
    }
    ends
}

/// The bars between two breaks of the score, to be divided into lines that are alike.
struct Passage<'a> {
    bars: &'a [Bar],
    /// Width of every bar within a line, with the white it asks for.
    widths: Vec<f32>,
    opens_score: bool,
    width: f32,
    most: usize,
}

/// Some lines in a row, while looking for the best ones.
#[derive(Clone, Copy)]
struct Lines {
    first_end: usize,
    end: usize,
    /// How roomy the last of them is.
    roomy: Option<f32>,
    /// How far they are from what is wanted, all bars together.
    off: f32,
}

impl Passage<'_> {
    /// Each line is chosen with the ones after it in mind, but only a few of them: a change in
    /// the score should not move the bars far before it.
    fn line_ends(&self) -> Vec<usize> {
        let mut ends = Vec::new();
        let (mut start, mut roomy) = (0, None);
        while start < self.bars.len() {
            let mut best = None;
            let none = Lines { first_end: 0, end: start, roomy, off: 0.0 };
            self.look_ahead(start, none, AHEAD, &mut best);
            let end = best.map_or(start + 1, |(_, end)| end);
            roomy = Some(self.roomy(start, end));
            ends.push(end);
            start = end;
        }
        ends
    }

    /// Try every way to go on after `lines`, keeping the end of the first line of the best.
    fn look_ahead(&self, from: usize, lines: Lines, more: usize, best: &mut Option<(f32, usize)>) {
        if more == 0 || lines.end == self.bars.len() {
            let off = lines.off / (lines.end - from) as f32;
            if best.is_none_or(|(least, _)| off < least) {
                *best = Some((off, lines.first_end));
            }
            return;
        }
        for end in lines.end + 1..=(lines.end + self.most).min(self.bars.len()) {
            let roomy = self.roomy(lines.end, end);
            if roomy < 1.0 && end > lines.end + 1 {
                break;
            }
            let change = lines.roomy.map_or(0.0, |before| (roomy / before).ln());
            let off = (roomy / ROOMY).ln().powi(2) + ALIKE * change.powi(2);
            let next = Lines {
                first_end: if lines.first_end == 0 { end } else { lines.first_end },
                end,
                roomy: Some(roomy),
                off: lines.off + off * (end - lines.end) as f32,
            };
            self.look_ahead(from, next, more - 1, best);
        }
    }

    /// The room for these bars as a line, by what they ask for.
    fn roomy(&self, from: usize, to: usize) -> f32 {
        let line = &self.bars[from..to];
        let opening = line[0].opening(true) - line[0].opening(false);
        let asked = self.widths[from..to].iter().sum::<f32>() + opening;
        room(line, self.opens_score && from == 0, self.width) / asked
    }
}

/// What one bar asks for. Its columns are the moments when something starts on any staff.
struct Bar {
    /// Beats at which the columns are.
    beats: Vec<f64>,
    /// White wanted after each column.
    white: Vec<f32>,
    /// Columns (the one after the last is the end of the bar) and how far apart they must be.
    apart: Vec<(usize, usize, f32)>,
    /// Reach of the first column to the left.
    left: f32,
    /// Room the renderer adds before the first column.
    lead: f32,
    /// Room for a clef and a key signature when a line starts here.
    header: f32,
    /// Room for new key and time signatures within a line.
    change: f32,
    break_after: bool,
}

impl Bar {
    /// Where the columns and the end of the bar are, counted from the first column.
    fn places(&self, stretch: f32) -> Vec<f32> {
        let mut at = vec![0.0; self.white.len() + 1];
        let mut apart = self.apart.iter().peekable();
        for k in 1..at.len() {
            at[k] = at[k - 1] + (self.white[k - 1] * stretch).max(0.1);
            while let Some(&(from, _, need)) = apart.next_if(|pair| pair.1 <= k) {
                let start = at[from];
                let has: f32 = at[k] - start;
                if has < need {
                    // What lies between moves along, so that no single gap gets it all.
                    at[from + 1..=k].iter_mut().for_each(|x| *x = start + (*x - start) * need / has);
                }
            }
        }
        at
    }

    /// From the start of the bar to its first column. After a clef or signature there is white
    /// already.
    fn opening(&self, opens_line: bool) -> f32 {
        if opens_line {
            (self.left + 0.1).max(0.85)
        } else {
            self.left + AFTER_BARLINE
        }
    }

    fn width(&self, stretch: f32, opens_line: bool) -> f32 {
        self.lead + self.opening(opens_line) + self.places(stretch).last().copied().unwrap_or(0.0) + END
    }

    fn spacing(&self, stretch: f32, opens_line: bool) -> MeasureSpacing {
        let places = self.places(stretch);
        let length = places.last().copied().unwrap_or(1.0);
        MeasureSpacing {
            width: self.lead + self.opening(opens_line) + length + END,
            lead: self.opening(opens_line),
            columns: self.beats.iter().copied().zip(places).collect(),
            length,
        }
    }
}

fn measure_bars(score: &Score, layout: &LayoutResult, count: usize) -> Vec<Bar> {
    let font = ruscore_core::lyrics::lyrics_font(score);
    let mut accidentals: HashMap<(usize, usize, usize, usize, usize), usize> = HashMap::new();
    let drawn = layout.accidentals.iter().map(|a| (a.part, a.staff, a.measure, a.voice, a.note_index));
    let courtesy = layout.courtesy_accidentals.iter();
    let courtesy = courtesy.map(|a| (a.part, a.staff, a.measure, a.voice, a.note_index));
    for note in drawn.chain(courtesy) {
        *accidentals.entry(note).or_default() += 1;
    }
    let beamed: HashSet<(usize, usize, usize, usize, usize)> = layout
        .beam_groups
        .iter()
        .flat_map(|g| g.note_indices.iter().map(move |&note| (g.part, g.staff, g.measure, g.voice, note)))
        .collect();
    let staves: Vec<(usize, usize, &Staff)> = score
        .parts
        .iter()
        .enumerate()
        .flat_map(|(p, part)| part.staves.iter().enumerate().map(move |(s, staff)| (p, s, staff)))
        .collect();
    let opening = &score.settings;
    let mut signatures = vec![(opening.key_signature.fifths, opening.time_signature.clone()); staves.len()];
    let shared = staves.iter().map(|(.., staff)| staff.measures.len()).min().unwrap_or(0);
    let mut bars = Vec::with_capacity(count);
    for m in 0..count.min(shared) {
        let mut bar = Bar {
            beats: Vec::new(),
            white: Vec::new(),
            apart: Vec::new(),
            left: 0.0,
            lead: 0.0,
            header: 0.0,
            change: 0.0,
            break_after: false,
        };
        let mut lanes: Vec<Lane> = Vec::new();
        let mut sounding: Vec<(f64, f64)> = Vec::new();
        let mut empty = EMPTY;
        for (&(p, s, staff), (fifths, time)) in staves.iter().zip(&mut signatures) {
            let measure = &staff.measures[m];
            let mut change = 0.0;
            if let Some(key) = &measure.key_sig {
                let signs = key.fifths.unsigned_abs().max(fifths.unsigned_abs());
                change += if m > 0 && key.fifths != *fifths { f32::from(signs) + 0.5 } else { 0.0 };
                *fifths = key.fifths;
            }
            if let Some(new) = &measure.time_sig {
                change += if m > 0 && new != time { 3.0 } else { 0.0 };
                *time = new.clone();
            }
            bar.change = bar.change.max(change);
            bar.header = bar.header.max(4.0 + f32::from(fifths.unsigned_abs()));
            bar.break_after |= measure.system_break || measure.page_break;
            let clef = if m > 0 && measure.clef.is_some() { 3.0 } else { 0.0 };
            let repeats = matches!(measure.barline_left, Barline::RepeatStart | Barline::RepeatBoth);
            bar.lead = bar.lead.max(clef + if repeats { 0.8 } else { 0.0 });
            if measure.multi_rest_count.is_some() {
                empty = LONG_REST;
            }
            if staff.presentation.visible && measure.measure_repeat.is_none() {
                let signs = |voice, note| accidentals.get(&(p, s, m, voice, note)).copied().unwrap_or(0);
                let flag = |voice, note| {
                    !beamed.contains(&(p, s, m, voice, note)) && flag_on_the_right(staff, m, voice, note)
                };
                lanes.extend(lanes_of(staff, measure, signs, flag, font.as_deref(), &mut sounding));
            }
        }
        let first_staff = staves[0].2;
        let end = first_staff.measure_beats(m, &opening.time_signature).max(0.25);
        bar.fill(&lanes, &sounding, end, empty);
        bars.push(bar);
    }
    bars
}

/// Things on one height of a staff: the beat of each, and its reach to the left and the right.
type Lane = Vec<(f64, f32, f32)>;

impl Bar {
    fn fill(&mut self, lanes: &[Lane], sounding: &[(f64, f64)], end: f64, empty: f32) {
        const SAME: f64 = 1e-6;
        let mut beats: Vec<f64> = sounding.iter().map(|note| note.0).filter(|at| *at < end - SAME).collect();
        beats.push(0.0);
        beats.sort_by(f64::total_cmp);
        beats.dedup_by(|a, b| (*a - *b).abs() < SAME);
        if sounding.is_empty() {
            self.white = vec![empty];
        }
        for (k, &at) in beats.iter().enumerate().take(if sounding.is_empty() { 0 } else { beats.len() }) {
            let until = beats.get(k + 1).copied().unwrap_or(end);
            // The shortest note going on here sets the pace.
            let going_on = sounding.iter().filter(|(start, length)| *start <= at + SAME && start + length > at + SAME);
            let shortest = going_on.map(|(_, length)| *length).fold(f64::INFINITY, f64::min);
            let shortest = if shortest.is_finite() { shortest } else { until - at };
            self.white.push(white(shortest as f32) * ((until - at) / shortest).min(1.0) as f32);
        }
        let column = |at: f64| beats.iter().position(|beat| (beat - at).abs() < SAME);
        for lane in lanes {
            if let Some((_, left, _)) = lane.first().filter(|thing| thing.0 < SAME) {
                self.left = self.left.max(*left);
            }
            for (i, &(at, _, right)) in lane.iter().enumerate() {
                let next = lane.get(i + 1).and_then(|next| Some((column(next.0)?, next.1 + GAP)));
                // The end of the content already keeps off the barline.
                let (to, left) = next.unwrap_or((beats.len(), GAP - END));
                if let Some(from) = column(at).filter(|from| *from < to) {
                    self.apart.push((from, to, right + left));
                }
            }
        }
        self.apart.sort_by_key(|pair| (pair.1, pair.0));
        self.beats = beats;
    }
}

/// Whether a note or rest is shorter than a quarter.
fn is_short(note: &Note) -> bool {
    use Duration::{Breve, Half, Quarter, Whole};
    !matches!(note.duration, Breve | Whole | Half | Quarter)
}

/// Whether an unbeamed note has a flag that reaches past its head. Flags of downward stems hang
/// below the head instead.
fn flag_on_the_right(staff: &Staff, measure: usize, voice: usize, number: usize) -> bool {
    let voices = &staff.measures[measure].voices;
    let note = &voices[voice][number];
    if note.is_rest || !is_short(note) || staff.tablature.is_some() {
        return false;
    }
    note.stem_up.unwrap_or_else(|| {
        if voices.iter().filter(|v| v.iter().any(|n| !n.is_rest)).count() > 1 {
            return voice.is_multiple_of(2);
        }
        let middle = middle_step(&clef_at_note(staff, measure, voice, number));
        let heights: Vec<i32> = steps(note).into_iter().map(|step| step - middle).collect();
        let (low, high) = (heights.iter().min(), heights.iter().max());
        low.zip(high).is_none_or(|(low, high)| low + high < 0)
    })
}

/// Whether `next` is a note too low to touch the flag of an upward stem on `note`.
fn is_below_flag(note: &Note, next: &Note) -> bool {
    // The flag ends about a space above the head.
    let (top, next_top) = (steps(note).last().copied(), steps(next).last().copied());
    !next.is_rest && top.zip(next_top).is_some_and(|(top, next)| next <= top + 1)
}

/// The notes, each verse and the chord symbols of a staff in one bar. The start and length of
/// every note and rest are added to `sounding`, except for a rest that fills the bar.
fn lanes_of(
    staff: &Staff,
    measure: &Measure,
    signs: impl Fn(usize, usize) -> usize,
    flag: impl Fn(usize, usize) -> bool,
    font: Option<&str>,
    sounding: &mut Vec<(f64, f64)>,
) -> Vec<Lane> {
    let tablature = staff.tablature.is_some();
    let mut chords: Lane = Vec::new();
    let mut notes: Lane = Vec::new();
    let mut verses: HashMap<(usize, u8), Lane> = HashMap::new();
    let alone = measure.voices.iter().filter(|voice| !voice.is_empty()).count() < 2;
    for (v, voice) in measure.voices.iter().enumerate() {
        if let (true, [rest]) = (alone, voice.as_slice()) {
            if rest.is_rest {
                continue;
            }
        }
        let (mut at, mut grace) = (0.0, 0.0);
        for (n, note) in voice.iter().enumerate() {
            if note.is_grace {
                grace += 1.3 + signs(v, n) as f32;
                continue;
            }
            if note.is_cue {
                continue;
            }
            let length = note.beats();
            if length > 0.0 {
                sounding.push((at, length));
            }
            if !note.hidden {
                // Accidentals of a chord share columns.
                let columns = signs(v, n).min(3) as f32;
                let rolled = if note.arpeggiate.is_some() { 0.8 } else { 0.0 };
                let clefs = measure.mid_clefs.iter().filter_map(|change| change.offset.beats());
                let clef = clefs.into_iter().any(|beat| beat > 0.0 && (beat - at).abs() < 1e-6);
                let clef = if clef { 2.4 } else { 0.0 };
                let second = if has_second(note) && !tablature { 1.1 } else { 0.0 };
                let dots = 0.6 * f32::from(note.dot_count);
                let next = voice[n + 1..].iter().find(|next| !next.is_cue);
                let flag = match next {
                    _ if !flag(v, n) => 0.0,
                    Some(next) if is_below_flag(note, next) => FLAG_ABOVE,
                    _ => FLAG,
                };
                let tie = if note.tie_start { 0.6 } else { 0.0 };
                let half = if note.is_rest && is_short(note) { SHORT_REST } else { HEAD };
                let right = half + second + dots.max(flag).max(tie);
                notes.push((at, half + 1.1 * columns + rolled + clef + grace, right));
            }
            grace = 0.0;
            let first = note.lyric.iter().map(|lyric| (1, lyric));
            let others = note.additional_lyrics.iter().map(|entry| (entry.verse, &entry.lyric));
            for (verse, lyric) in first.chain(others) {
                let half = width(&lyric.text, LYRICS, font) / 2.0 + BESIDE_WORD;
                let goes_on = matches!(lyric.syllabic.as_str(), "begin" | "middle");
                let hyphen = if goes_on { HYPHEN } else { 0.0 };
                verses.entry((v, verse)).or_default().push((at, half, half + hyphen));
            }
            if let Some(symbol) = &note.chord_symbol {
                let width = symbol.display_text().chars().count() as f32 * CHORD_LETTER;
                chords.push((at, 0.5, width));
            }
            at += length;
        }
    }
    let mut lanes = vec![together(notes, HEAD), together(chords, 0.0)];
    lanes.extend(verses.into_values());
    lanes
}

/// Sort a lane by time, and make one thing of those that start together. Notes of two voices may
/// have to stand side by side, which takes `beside` more on the right.
fn together(mut lane: Lane, beside: f32) -> Lane {
    lane.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Lane = Vec::new();
    for thing in lane {
        match out.last_mut().filter(|last| (last.0 - thing.0).abs() < 1e-6) {
            Some(last) => {
                last.1 = last.1.max(thing.1);
                last.2 = last.2.max(thing.2).max(HEAD + beside);
            }
            None => out.push(thing),
        }
    }
    out
}

/// White after a note that is comfortable to read. Notes twice as long get about 1.4 times as much.
fn white(beats: f32) -> f32 {
    (3.9 * beats.max(0.05).sqrt()).max(1.7)
}

/// Whether two notes of a chord are neighbours on the staff, so that one stands beside the stem.
fn has_second(note: &Note) -> bool {
    let mut steps: Vec<i32> =
        note.pitches.iter().map(|p| i32::from(p.octave) * 7 + p.step.clone() as i32).collect();
    steps.sort_unstable();
    steps.windows(2).any(|pair| pair[1] - pair[0] <= 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::{Duration, Lyric, Pitch};

    /// A score with this many equal notes in each bar.
    fn score(bars: &[usize]) -> Score {
        let mut score = Score::new("", 120, 4, 4, 0, bars.len() as u32);
        for (measure, count) in score.parts[0].staves[0].measures.iter_mut().zip(bars) {
            let duration = match count {
                1 => Duration::Whole,
                4 => Duration::Quarter,
                8 => Duration::Eighth,
                _ => Duration::Sixteenth,
            };
            measure.voices[0] = vec![Note::new(Pitch::from_midi(72, false), duration); *count];
        }
        score
    }

    fn lines(score: &Score, bars_per_line: Option<usize>) -> Vec<usize> {
        let rows = sheet_layout(score, bars_per_line).0.rows;
        let all: Vec<usize> = rows.iter().flat_map(|row| row.measure_indices.clone()).collect();
        assert_eq!(all, (0..all.len()).collect::<Vec<_>>());
        rows.iter().map(|row| row.measure_indices.len()).collect()
    }

    #[test]
    fn dense_bars_get_more_room() {
        let counts = [1, 4, 8, 16].map(|notes| lines(&score(&[notes; 24]), None)[0]);
        assert_eq!(counts, [8, 5, 4, 3]);
        // One dense bar makes room on its own line only.
        let mut bars = [1; 18];
        bars[8] = 16;
        let mixed = lines(&score(&bars), None);
        assert!(mixed.len() == 3 && mixed.iter().sum::<usize>() == 18, "{mixed:?}");
        assert_eq!(lines(&score(&[16; 8]), Some(4)), [4, 4]);
        // A sheet made small to hold many staves is wide.
        let wide = wide_sheet_layout(&score(&[4; 24]), None, 2.0).0.rows;
        assert!(wide[0].measure_indices.len() >= 10);
    }

    #[test]
    fn breaks_are_kept_and_the_last_line_is_not_lost() {
        let mut tune = score(&[1; 13]);
        assert_eq!(lines(&tune, None), [6, 7]);
        tune.parts[0].staves[0].measures[1].system_break = true;
        assert_eq!(lines(&tune, None), [2, 6, 5]);
        assert_eq!(lines(&score(&[1]), None), [1]);
        // Six bars before a break stay together if their notes clear each other.
        let mut eighths = score(&[8; 12]);
        assert_eq!(lines(&eighths, None), [4, 4, 4]);
        eighths.parts[0].staves[0].measures[5].system_break = true;
        assert_eq!(lines(&eighths, None), [6, 3, 3]);
    }

    #[test]
    fn neighbouring_lines_are_alike() {
        // Filled one after the other, the lines would take 3, 3 and 2 bars.
        let mut uneven = score(&[16, 16, 8, 16, 16, 8, 16, 16, 16, 8, 16, 16, 16, 16]);
        let roomy = |score: &Score| {
            let (layout, config) = sheet_layout(score, None);
            let spacing = config.measure_spacing().unwrap().to_vec();
            let bars = measure_bars(score, &layout, spacing.len());
            let asked = |row: &RowLayout| {
                let line = row.measure_indices.iter().enumerate();
                line.map(|(i, &m)| spacing[m].width / bars[m].width(1.0, i == 0)).fold(0.0, f32::max)
            };
            layout.rows.iter().map(asked).collect::<Vec<_>>()
        };
        for pair in roomy(&uneven).windows(2) {
            assert!((pair[0] / pair[1]).ln().abs() < 0.4, "{:?}", roomy(&uneven));
        }
        // A change does not move bars far before it.
        let before = lines(&uneven, None);
        let last = uneven.parts[0].staves[0].measures.last_mut().unwrap();
        last.voices[0].truncate(1);
        assert_eq!(lines(&uneven, None)[0], before[0]);
    }

    #[test]
    fn words_get_room() {
        let mut song = score(&[4; 12]);
        let without = lines(&song, None)[0];
        for note in song.parts[0].staves[0].measures.iter_mut().flat_map(|m| &mut m.voices[0]) {
            note.lyric = Some(Lyric {
                text: "strength".into(),
                syllabic: "single".into(),
                extend: false,
                placement_above: None,
            });
        }
        assert!(lines(&song, None)[0] < without, "{:?}", lines(&song, None));
    }

    fn note(duration: Duration) -> Note {
        Note::new(Pitch::from_midi(72, false), duration)
    }

    /// The left edge of every note and rest, in staff spaces, by staff, bar, voice and number.
    fn places(score: &Score, bars_per_line: Option<usize>) -> HashMap<(usize, usize, usize, usize), f32> {
        let (layout, config) = sheet_layout(score, bars_per_line);
        let (_, page) = crate::render_page(score, &layout, &config).unwrap();
        let space = config.options().staff_size;
        page.address_bounds.iter().map(|b| ((b.staff, b.measure, b.voice, b.note), b.x / space)).collect()
    }

    #[test]
    fn a_bar_with_few_notes_is_narrow() {
        let mut score = score(&[16, 1, 16, 16]);
        score.parts[0].staves[0].measures[1].voices[0] = vec![note(Duration::Half), note(Duration::Half)];
        for bars_per_line in [None, Some(3)] {
            let at = places(&score, bars_per_line);
            let dense = at[&(0, 1, 0, 0)] - at[&(0, 0, 0, 0)];
            let sparse = at[&(0, 2, 0, 0)] - at[&(0, 1, 0, 0)];
            assert!(sparse < 0.6 * dense, "{sparse} {dense}");
        }
    }

    #[test]
    fn short_notes_and_rests_get_room_beside_long_ones() {
        let short = Duration::SixtyFourth;
        let mut score = score(&[1, 1]);
        let mut long = note(Duration::Half);
        long.dot_count = 1;
        let grace = |mut n: Note| {
            n.is_grace = true;
            n
        };
        let voice = &mut score.parts[0].staves[0].measures[0].voices[0];
        *voice = (0..16).map(|i| if i % 2 == 0 { note(short.clone()) } else { Note::rest(short.clone()) }).collect();
        voice.extend([grace(note(Duration::Eighth)), grace(note(Duration::Eighth)), long]);
        let at = places(&score, None);
        for i in 1..=18 {
            let apart = at[&(0, 0, 0, i)] - at[&(0, 0, 0, i - 1)];
            // Grace notes are small.
            let least = if i >= 16 { 0.7 } else { 1.5 };
            assert!(apart > least, "note {i}: {apart}");
        }
    }

    #[test]
    fn a_rest_after_a_flag_keeps_clear_of_it() {
        let gap = |midi: u8| {
            let mut score = score(&[1]);
            let low = Note::new(Pitch::from_midi(midi, false), Duration::Sixteenth);
            let rest = Note::rest(Duration::Sixteenth);
            let eighth = Note::new(Pitch::from_midi(midi, false), Duration::Eighth);
            let voice = vec![low, rest, eighth, Note::rest(Duration::Quarter), Note::rest(Duration::Half)];
            score.parts[0].staves[0].measures[0].voices[0] = voice;
            // Many bars on the line leave it no white to spare.
            let staff = &mut score.parts[0].staves[0];
            staff.measures = vec![staff.measures[0].clone(); 8];
            let at = places(&score, Some(8));
            (at[&(0, 0, 0, 1)] - at[&(0, 0, 0, 0)], at[&(0, 0, 0, 2)] - at[&(0, 0, 0, 1)])
        };
        // Middle C has its flag at the height of the rest, high C has it on the left.
        let ((low, after), (high, _)) = (gap(60), gap(84));
        assert!(low > 2.6 && after > 1.6, "{low} {after}");
        assert!(high < low - 0.5, "{high} {low}");
    }

    #[test]
    fn words_of_a_verse_stay_on_one_line() {
        let mut app = ruscore_core::AppScore::new_with_score(score(&[4; 8]));
        for (n, word) in ["strength", "through", "Wimmer", "all"].iter().enumerate() {
            for measure in 0..8 {
                let at = ruscore_core::NoteAddr { part: 0, staff: 0, measure, voice: 0, note: n };
                app.set_lyric(&at, Some((*word).into())).unwrap();
            }
        }
        let (layout, config) = sheet_layout(app.score(), None);
        let (svg, _) = crate::render_page(app.score(), &layout, &config).unwrap();
        let mut heights: Vec<String> = Vec::new();
        crate::svg::walk(&svg, |e, _| {
            if e.has_class("acorde-lyric") {
                heights.extend(e.attr("y").map(String::from));
            }
        });
        assert_eq!(heights.len(), 32);
        heights.sort();
        heights.dedup();
        assert_eq!(heights.len(), layout.rows.len());
    }

    #[test]
    fn staves_keep_together() {
        use ruscore_core::setup::{InstrumentChoice, ScoreSetup};
        let piano = InstrumentChoice::new(ruscore_core::instruments::preset("piano").unwrap());
        let setup = ScoreSetup { instruments: vec![piano], bars: 2, ..Default::default() };
        let mut score = setup.build().unwrap();
        let staves = &mut score.parts[0].staves;
        let sharp = |duration| Note::new(Pitch::with_alter(ruscore_core::Step::F, 4, 1), duration);
        staves[0].measures[1].voices[0] = vec![sharp(Duration::Quarter); 4];
        staves[1].measures[1].voices[0] = vec![note(Duration::Eighth); 8];
        let at = places(&score, None);
        for beat in 0..4 {
            let apart = at[&(0, 1, 0, beat)] - at[&(1, 1, 0, 2 * beat)];
            assert!(apart.abs() < 0.1, "beat {beat}: {apart}");
        }
    }

    #[test]
    fn notes_on_a_fitted_line_clear_each_other() {
        for notes in [4, 8, 16] {
            let score = score(&[notes; 12]);
            let (layout, config) = sheet_layout(&score, None);
            let (_, page) = crate::render_page(&score, &layout, &config).unwrap();
            let bounds = page.address_bounds.iter().filter(|b| b.measure < 2);
            let mut xs: Vec<(usize, f32)> = bounds.map(|b| (b.measure, b.x)).collect();
            xs.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            for pair in xs.windows(2).filter(|pair| pair[0].0 == pair[1].0) {
                let apart = (pair[1].1 - pair[0].1) / config.options().staff_size;
                assert!(apart > 1.6, "{notes} notes: {apart}");
            }
        }
    }
}
