//! How many bars go on a line. The renderer gives the bars of a line room by their length and
//! sets notes by their time, so a line can hold as many bars as its densest bar allows.

use crate::{sheet_config, SvgRenderConfig};
use ruscore_core::{Measure, Note, Score, Staff};
use ruscore_layout::{compute_layout, LayoutConfig, LayoutResult, RowLayout};
use std::collections::HashMap;

/// The least room for a bar, in staff spaces, so that empty bars do not crowd.
const NARROWEST: f32 = 15.0;
/// The most bars on a line. One that a break in the score asks to be full may have twice as many.
const MOST: usize = 8;
/// White at both ends of a bar.
const ENDS: f32 = 2.5;
/// Page margins of the renderer, both sides together.
const MARGINS: f32 = 5.0;
/// Room for each letter of lyrics and of chord symbols.
const LYRIC_LETTER: f32 = 0.68;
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
    if bars_per_line.is_none() {
        let width = config.options().width / config.options().staff_size - MARGINS;
        let most = (MOST as f32 * wider) as usize;
        layout.rows = fitting_rows(score, &layout, width, most);
    }
    (layout, config)
}

struct Bar {
    /// Room its notes need to be read with ease, in staff spaces.
    needed: f32,
    /// Room its notes need to clear each other.
    tight: f32,
    beats: f32,
    /// Room for a clef and a key signature when a line starts here.
    header: f32,
    /// Room for new key and time signatures within a line.
    change: f32,
    break_after: bool,
}

fn fitting_rows(score: &Score, layout: &LayoutResult, width: f32, most: usize) -> Vec<RowLayout> {
    let mut order = layout.vis_slots.clone();
    order.dedup();
    let bars = measure_bars(score, layout, order.len());
    if bars.len() != order.len() {
        return layout.rows.clone();
    }
    // Every bar of a line gets a share by its length, and none may get too little.
    let fits = |from: usize, to: usize, tight: bool| {
        let line = &bars[from..to];
        let time = if from == 0 { 3.0 } else { 0.0 };
        let changes: f32 = line.iter().skip(1).map(|bar| bar.change).sum();
        let room = width - line[0].header - time - changes;
        let beats: f32 = line.iter().map(|bar| bar.beats).sum();
        let most = if tight { 2 * most } else { most };
        let needed = |bar: &Bar| if tight { bar.tight } else { bar.needed };
        line.len() <= most && line.iter().all(|bar| needed(bar) <= room * bar.beats / beats)
    };
    let mut ends: Vec<usize> = Vec::new();
    let mut start = 0;
    // The line before the current one, if no break was asked for between them.
    let mut before: Option<usize> = None;
    while start < bars.len() {
        let mut end = start + 1;
        while end < bars.len() && !bars[end - 1].break_after && fits(start, end + 1, false) {
            end += 1;
        }
        // Whoever put a break in the score meant the bars before it to share a line.
        let until = bars[start..].iter().position(|bar| bar.break_after).map(|i| start + i + 1);
        if let Some(until) = until.filter(|until| before.is_none() && *until > end && fits(start, *until, true)) {
            end = until;
        }
        let last = end == bars.len() || bars[end - 1].break_after;
        if let Some(previous) = before.filter(|_| last) {
            // A last line with a bar or two looks lost: share the bars of the last two lines.
            let mut middle = start;
            while middle - previous > end - middle + 1 && fits(middle - 1, end, false) {
                middle -= 1;
            }
            if let Some(shared) = ends.last_mut() {
                *shared = middle;
            }
        }
        ends.push(end);
        before = (!last).then_some(start);
        start = end;
    }
    let mut start = 0;
    let rows = ends.into_iter().map(|end| {
        let measure_indices = order[start..end].to_vec();
        start = end;
        RowLayout { measure_indices }
    });
    rows.collect()
}

fn measure_bars(score: &Score, layout: &LayoutResult, count: usize) -> Vec<Bar> {
    let mut accidentals: HashMap<(usize, usize, usize, usize, usize), usize> = HashMap::new();
    let drawn = layout.accidentals.iter().map(|a| (a.part, a.staff, a.measure, a.voice, a.note_index));
    let courtesy = layout.courtesy_accidentals.iter();
    let courtesy = courtesy.map(|a| (a.part, a.staff, a.measure, a.voice, a.note_index));
    for note in drawn.chain(courtesy) {
        *accidentals.entry(note).or_default() += 1;
    }
    let mut bars: Vec<Bar> = (0..count)
        .map(|_| Bar { needed: NARROWEST, tight: 5.0, beats: 0.25, header: 0.0, change: 0.0, break_after: false })
        .collect();
    let opening = &score.settings;
    for (p, part) in score.parts.iter().enumerate() {
        for (s, staff) in part.staves.iter().enumerate() {
            let mut fifths = opening.key_signature.fifths;
            let mut time = opening.time_signature.clone();
            for (m, (measure, bar)) in staff.measures.iter().zip(&mut bars).enumerate() {
                let mut change = 0.0;
                if let Some(key) = &measure.key_sig {
                    let signs = key.fifths.unsigned_abs().max(fifths.unsigned_abs());
                    change += if m > 0 && key.fifths != fifths { f32::from(signs) + 0.5 } else { 0.0 };
                    fifths = key.fifths;
                }
                if let Some(new) = &measure.time_sig {
                    change += if m > 0 && *new != time { 3.0 } else { 0.0 };
                    time = new.clone();
                }
                change += if m > 0 && measure.clef.is_some() { 3.0 } else { 0.0 };
                bar.change = bar.change.max(change);
                bar.header = bar.header.max(4.0 + f32::from(fifths.unsigned_abs()));
                bar.break_after |= measure.system_break || measure.page_break;
                let signs = |voice, note| accidentals.get(&(p, s, m, voice, note)).copied().unwrap_or(0);
                if (p, s) == (0, 0) {
                    bar.beats = (staff.measure_beats(m, &opening.time_signature) as f32).max(0.25);
                }
                if staff.presentation.visible {
                    let (needed, tight) = room(staff, measure, bar.beats, signs);
                    bar.needed = bar.needed.max(needed);
                    bar.tight = bar.tight.max(tight);
                }
            }
        }
    }
    bars
}

/// Things side by side: when each starts, and its reach to the left and the right.
type Lane = Vec<(f32, f32, f32)>;

/// Room for everything on a staff in one bar: to be read with ease, and to clear each other.
fn room(staff: &Staff, measure: &Measure, beats: f32, signs: impl Fn(usize, usize) -> usize) -> (f32, f32) {
    const EASY: f32 = 1.5;
    const TIGHT: f32 = 1.2;
    let (mut tight, mut easy): (f32, f32) = (0.0, 0.0);
    let mut chords: Lane = Vec::new();
    let tablature = staff.tablature.is_some();
    for (v, voice) in measure.voices.iter().enumerate() {
        let mut notes: Lane = Vec::new();
        let mut verses: HashMap<u8, Lane> = HashMap::new();
        let (mut at, mut comfortable, mut grace) = (0.0, 0.0, 0.0);
        for (n, note) in voice.iter().enumerate() {
            if note.is_grace {
                grace += 1.3 + signs(v, n) as f32;
                continue;
            }
            let length = note.beats() as f32;
            if !note.hidden {
                comfortable += white(length);
                // Accidentals of a chord share columns.
                let columns = signs(v, n).min(3) as f32;
                let head = if note.is_rest { 0.6 } else { 0.65 };
                let second = if has_second(note) && !tablature { 1.1 } else { 0.0 };
                let dots = 0.6 * f32::from(note.dot_count);
                notes.push((at, head + 1.1 * columns + grace, head + second + dots));
            }
            grace = 0.0;
            let first = note.lyric.iter().map(|lyric| (1, lyric));
            let others = note.additional_lyrics.iter().map(|entry| (entry.verse, &entry.lyric));
            for (verse, lyric) in first.chain(others) {
                let half = lyric.text.chars().count() as f32 * LYRIC_LETTER / 2.0;
                verses.entry(verse).or_default().push((at, half, half));
            }
            if let Some(symbol) = &note.chord_symbol {
                let width = symbol.display_text().chars().count() as f32 * CHORD_LETTER;
                chords.push((at, 0.5, width));
            }
            at += length;
        }
        easy = easy.max(comfortable);
        for lane in verses.values().chain([&notes]) {
            easy = easy.max(lane_width(lane, beats, EASY));
            tight = tight.max(lane_width(lane, beats, TIGHT));
        }
    }
    chords.sort_by(|a, b| a.0.total_cmp(&b.0));
    let easy = easy.max(lane_width(&chords, beats, EASY));
    (easy + ENDS, tight.max(lane_width(&chords, beats, TIGHT)) + ENDS)
}

/// The width of a bar in which the things of a lane clear each other. It may be `stretch` times as
/// wide as they are so that all of them stand by their time.
fn lane_width(lane: &Lane, beats: f32, stretch: f32) -> f32 {
    let (Some(first), Some(last)) = (lane.first(), lane.last()) else {
        return 0.0;
    };
    let mut packed = first.1 + last.2;
    let mut by_time: f32 = 0.0;
    for pair in lane.windows(2) {
        let apart = pair[0].2 + pair[1].1 + 0.3;
        packed += apart;
        by_time = by_time.max(apart * beats / (pair[1].0 - pair[0].0).max(0.01));
    }
    packed.max(by_time.min(stretch * packed))
}

/// Room after a note that is comfortable to read. Notes twice as long get about 1.4 times as much.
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
        assert_eq!(counts, [7, 5, 4, 3]);
        // One dense bar makes room on its own line only.
        let mut bars = [1; 18];
        bars[8] = 16;
        let mixed = lines(&score(&bars), None);
        assert!(mixed[0] == 7 && mixed.iter().sum::<usize>() == 18, "{mixed:?}");
        assert_eq!(lines(&score(&[16; 8]), Some(4)), [4, 4]);
        // A sheet made small to hold many staves is wide.
        let wide = wide_sheet_layout(&score(&[4; 24]), None, 2.0).0.rows;
        assert!(wide[0].measure_indices.len() >= 10);
    }

    #[test]
    fn breaks_are_kept_and_the_last_line_is_not_lost() {
        let mut tune = score(&[1; 13]);
        assert_eq!(lines(&tune, None), [7, 6]);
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
