//! Notes that sound together in several voices stand in one column.
//!
//! The renderer moves simultaneous voices apart by the width of everything attached to them, so
//! a lyric under one voice makes the others look like later notes. Here its distance is taken
//! back; only notes that would run into each other are set side by side, one notehead apart.

use std::borrow::Cow;
use std::collections::HashMap;

use ruscore_core::tempo::without_notes;
use ruscore_core::{clef_at_note, Clef, Duration, Measure, Note, Score, Step};
use ruscore_layout::{LayoutConfig, LayoutResult};

use crate::{compute_layout_for_score, AddressBounds, SvgRenderConfig};

/// Distance the renderer leaves between voices without anything wide, in staff spaces.
const PLAIN_GAP: f32 = 0.65;
/// Distance between the centres of two noteheads that touch.
const HEAD: f32 = 1.12;
/// How far a rest keeps from the middle line and from the heads of other voices, in staff steps.
const REST_CLEARANCE: i32 = 4;

type Key = (usize, usize, usize, usize, usize);

/// The notes of one bar that begin at the same moment, as (voice, note index).
type Beat = Vec<(usize, usize)>;

/// `score` with offsets on the notes of bars that have several voices, and the renderer's page
/// of it if that had to be made to find out where notes go: `draw` makes it, and `bounds` finds
/// its notes. Only the bars that are `shown` matter.
pub(crate) fn align<'a, P>(
    score: &'a Score,
    layout: &LayoutResult,
    config: &SvgRenderConfig,
    shown: &dyn Fn(usize) -> bool,
    draw: &dyn Fn(&Score) -> Option<P>,
    bounds: fn(&P) -> &[AddressBounds],
) -> (Cow<'a, Score>, Option<P>) {
    let mut beats: Vec<((usize, usize, usize), Beat)> = Vec::new();
    for (p, part) in score.parts.iter().enumerate() {
        for (s, staff) in part.staves.iter().enumerate() {
            for (m, measure) in staff.measures.iter().enumerate().filter(|(m, _)| shown(*m)) {
                if measure.voices.iter().filter(|v| !v.is_empty()).count() > 1 {
                    beats.extend(beats_of(measure).into_iter().map(|beat| ((p, s, m), beat)));
                }
            }
        }
    }
    if beats.is_empty() {
        return (Cow::Borrowed(score), None);
    }

    let gaps = renderer_gaps(score, &beats, config);
    let mut accidentals: HashMap<Key, f32> = HashMap::new();
    let shown = layout.accidentals.iter().map(|a| {
        ((a.part, a.staff, a.measure, a.voice, a.note_index), a.alter)
    });
    let courtesy = layout.courtesy_accidentals.iter().map(|a| {
        ((a.part, a.staff, a.measure, a.voice, a.note_index), a.alter)
    });
    for (key, alter) in shown.chain(courtesy) {
        let width = accidentals.entry(key).or_default();
        *width = width.max(if alter == -2 { 1.6 } else { 1.1 });
    }

    let mut out = score.clone();
    let mut wanted: HashMap<Key, (usize, f32)> = HashMap::new();
    for (index, (((p, s, m), beat), gap)) in beats.into_iter().zip(gaps).enumerate() {
        let measure = &score.parts[p].staves[s].measures[m];
        let slots: Vec<usize> = (0..measure.voices.len())
            .filter(|&v| !measure.voices[v].is_empty())
            .collect();
        let sounding = |v: &usize| measure.voices[*v].iter().any(|n| !n.is_rest);
        let several = slots.iter().filter(|v| sounding(v)).count() > 1;
        let heads: Vec<Head> = beat
            .iter()
            .map(|&(v, n)| {
                let note = &measure.voices[v][n];
                Head {
                    note,
                    stem_up: note.stem_up.unwrap_or(!several || v % 2 == 0),
                    accidental: accidentals.get(&(p, s, m, v, n)).copied().unwrap_or(0.0),
                }
            })
            .collect();
        // Moved to the right, a note with something wide in its beat would be pushed on by the
        // width of that; to the left it stays where it is put.
        let mut columns = columns(&heads, gap > PLAIN_GAP + 0.01);
        if beat.iter().all(|&(v, n)| measure.voices[v][..n].iter().all(|g| g.is_grace)) {
            // Nothing may go left of a bar's first beat, onto the barline.
            let left = columns.iter().copied().fold(0.0, f32::min);
            columns.iter_mut().for_each(|x| *x -= left);
        }

        for (order, (&(v, n), column)) in beat.iter().zip(columns).enumerate() {
            let rank = slots.iter().position(|&i| i == v).unwrap_or(0) as f32;
            let pushed = (rank - (slots.len() - 1) as f32 / 2.0) * gap;
            // A hair to the left of the voice before, for the same reason.
            let shift = f64::from(column - pushed - 0.01 * order as f32) * 10.0;
            let voice = &mut out.parts[p].staves[s].measures[m].voices[v];
            move_right(voice, n, shift);
            if heads.len() > 1 {
                wanted.insert((p, s, m, v, n), (index, column));
            }
            let rest = &mut voice[n];
            let placed = rest.offset_y.is_some() || rest.relative_y.is_some();
            if rest.is_rest && !rest.hidden && !placed {
                let middle = middle_step(&clef_at_note(&score.parts[p].staves[s], m, v, n));
                let others = heads.iter().filter(|h| !h.note.is_rest && !h.note.hidden);
                let others = others.flat_map(|h| steps(h.note)).map(|step| step - middle);
                let away = if v % 2 == 0 {
                    others.max().unwrap_or(0).max(0) + REST_CLEARANCE
                } else {
                    REST_CLEARANCE - others.min().unwrap_or(0).min(0)
                };
                // Whole staff spaces, so that rests sit on the lines as usual.
                let spaces = f64::from((away + 1) / 2);
                rest.offset_y = Some(if v % 2 == 0 { -spaces } else { spaces } * 10.0);
            }
        }
    }
    let page = catch_up(&mut out, &wanted, config.options().staff_size, draw, bounds);
    (Cow::Owned(out), page)
}

/// Move a note, and the grace notes before it, by tenths of a staff space.
fn move_right(voice: &mut [Note], n: usize, by: f64) {
    let first = voice[..n].iter().rposition(|g| !g.is_grace).map_or(0, |i| i + 1);
    for note in &mut voice[first..=n] {
        note.offset_x = Some(note.offset_x.unwrap_or(0.0) + by);
    }
}

/// In a tight bar the renderer spreads a voice until its syllables fit, and leaves the others
/// behind. Bring those along to the `wanted` place: the beat a note belongs to and its distance
/// from it. Returns the page, unless notes were still moved after it was made.
fn catch_up<P>(
    score: &mut Score,
    wanted: &HashMap<Key, (usize, f32)>,
    space: f32,
    draw: &dyn Fn(&Score) -> Option<P>,
    bounds: fn(&P) -> &[AddressBounds],
) -> Option<P> {
    for _ in 0..2 {
        let page = draw(score)?;
        let places: Vec<(Key, usize, f32)> = bounds(&page)
            .iter()
            .filter_map(|b| {
                let key = (b.part, b.staff, b.measure, b.voice, b.note);
                let (beat, column) = wanted.get(&key)?;
                Some((key, *beat, b.x / space - column))
            })
            .collect();
        let mut furthest: HashMap<usize, f32> = HashMap::new();
        for (_, beat, x) in &places {
            let far = furthest.entry(*beat).or_insert(*x);
            *far = far.max(*x);
        }
        let mut moved = false;
        for ((p, s, m, v, n), beat, x) in places {
            let behind = furthest[&beat] - x;
            if behind > 0.1 {
                let voice = &mut score.parts[p].staves[s].measures[m].voices[v];
                move_right(voice, n, f64::from(behind) * 10.0);
                moved = true;
            }
        }
        if !moved {
            return Some(page);
        }
    }
    None
}

/// Step of the middle staff line in a clef.
pub(crate) fn middle_step(clef: &Clef) -> i32 {
    let (letter, octave) = match clef {
        Clef::Bass => (Step::D, 3),
        Clef::Bass8vb => (Step::D, 2),
        Clef::Bass8va => (Step::D, 4),
        Clef::Treble8vb => (Step::B, 3),
        Clef::Treble8va => (Step::B, 5),
        Clef::Alto => (Step::C, 4),
        Clef::Tenor => (Step::A, 3),
        Clef::Soprano => (Step::G, 4),
        Clef::MezzoSoprano => (Step::E, 4),
        Clef::Baritone => (Step::F, 3),
        _ => (Step::B, 4),
    };
    step(&letter, octave)
}

fn beats_of(measure: &Measure) -> Vec<Beat> {
    let mut beats: Vec<(f64, Beat)> = Vec::new();
    for (v, voice) in measure.voices.iter().enumerate() {
        let mut at = 0.0;
        for (n, note) in voice.iter().enumerate() {
            if !note.is_grace && !note.is_cue {
                match beats.iter_mut().find(|(b, _)| (b - at).abs() < 1e-6) {
                    Some((_, beat)) => beat.push((v, n)),
                    None => beats.push((at, vec![(v, n)])),
                }
            }
            at += note.beats();
        }
    }
    beats.into_iter().map(|(_, beat)| beat).collect()
}

/// The distance the renderer puts between neighbouring voices at each beat, in staff spaces.
/// It depends on fonts and on everything a note carries, so it is measured: each beat is laid
/// out in a bar of its own.
fn renderer_gaps(
    score: &Score,
    beats: &[((usize, usize, usize), Beat)],
    config: &SvgRenderConfig,
) -> Vec<f32> {
    let mut gaps = vec![PLAIN_GAP; beats.len()];
    let together: Vec<usize> = (0..beats.len()).filter(|&i| beats[i].1.len() > 1).collect();
    if together.is_empty() {
        return gaps;
    }
    let mut probe = Score::new("", 120, 4, 4, 0, 1);
    let bars = together.iter().map(|&i| {
        let ((p, s, m), beat) = &beats[i];
        let voices = &score.parts[*p].staves[*s].measures[*m].voices;
        let mut bar = Measure::empty(4, 4);
        for (slot, &(v, n)) in beat.iter().enumerate() {
            bar.voices[slot] = vec![alone(&voices[v][n])];
        }
        bar
    });
    probe.parts[0].staves[0].measures = bars.collect();
    let per_row = config.options().measures_per_system;
    let layout = compute_layout_for_score(
        &probe,
        &LayoutConfig { measures_per_row: per_row, ..Default::default() },
    );
    let Ok(metadata) =
        acorde_render_svg::render_svg_metadata_with_config(&without_notes(&probe), &layout, &config.clone().with_measure_spacing(None))
    else {
        return gaps;
    };
    let mut ends: HashMap<usize, (f32, f32)> = HashMap::new();
    for bound in &metadata.address_bounds {
        let last = beats[together[bound.measure]].1.len() - 1;
        let end = ends.entry(bound.measure).or_default();
        if bound.voice == 0 {
            end.0 = bound.x;
        } else if bound.voice == last {
            end.1 = bound.x;
        }
    }
    let space = config.options().staff_size;
    for (bar, (first, last)) in ends {
        let i = together[bar];
        // Rounded, so that it does not depend on where in the row the bar stood.
        gaps[i] = ((last - first) / (beats[i].1.len() - 1) as f32 / space * 1000.0).round() / 1000.0;
    }
    gaps
}

/// `note` without what joins it to others or moves it.
fn alone(note: &Note) -> Note {
    let mut note = note.clone();
    note.tuplet = None;
    note.cross_staff = None;
    note.offset_x = None;
    note.relative_x = None;
    note.offset_y = None;
    note.relative_y = None;
    note
}

struct Head<'a> {
    note: &'a Note,
    stem_up: bool,
    /// Room the note's accidentals take, 0 without any.
    accidental: f32,
}

/// Where each head goes, in staff spaces from the beat. All stand on it unless they collide.
fn columns(heads: &[Head], leftwards: bool) -> Vec<f32> {
    let mut placed: Vec<f32> = Vec::new();
    for (i, head) in heads.iter().enumerate() {
        let mut x = 0.0;
        // Step past whatever is in the way; each step clears at least one earlier note.
        for _ in 0..i {
            let Some(j) = (0..i).find(|&j| {
                let distance: f32 = x - placed[j];
                distance.abs() < HEAD - 0.01 && collide(&heads[j], head)
            }) else {
                break;
            };
            x = if leftwards {
                placed[j] - HEAD - heads[j].accidental
            } else {
                placed[j] + HEAD + head.accidental
            };
        }
        placed.push(x);
    }
    placed
}

fn collide(a: &Head, b: &Head) -> bool {
    if a.note.hidden || b.note.hidden {
        return false;
    }
    match (a.note.is_rest, b.note.is_rest) {
        (true, true) => return false,
        // Rests give way up or down, on the side of their voice.
        (true, false) | (false, true) => return a.stem_up == b.stem_up,
        _ => {}
    }
    let (steps_a, steps_b) = (steps(a.note), steps(b.note));
    let (Some(low_a), Some(low_b)) = (steps_a.first(), steps_b.first()) else { return false };
    let (high_a, high_b) = (steps_a[steps_a.len() - 1], steps_b[steps_b.len() - 1]);

    let open = |n: &Note| {
        matches!(n.duration, Duration::Longa | Duration::Breve | Duration::Whole | Duration::Half)
    };
    let same_look = open(a.note) == open(b.note)
        && (!open(a.note) || a.note.duration == b.note.duration)
        && a.note.dot_count == b.note.dot_count
        && a.note.note_head == b.note.note_head;
    let touching = steps_a.iter().any(|x| {
        steps_b.iter().any(|y| match (x - y).abs() {
            0 => !same_look || !same_pitch(a.note, b.note, *x),
            1 => true,
            _ => false,
        })
    });
    // Stems that pass the other voice's notes.
    let crossing = match (a.stem_up, b.stem_up) {
        (true, false) => *low_a < high_b,
        (false, true) => *low_b < high_a,
        _ => false,
    };
    // Accidentals of one column need three spaces.
    let near = steps_a.iter().any(|x| steps_b.iter().any(|y| (1..6).contains(&(x - y).abs())));
    touching || crossing || (near && a.accidental > 0.0 && b.accidental > 0.0)
}

/// Staff steps of a chord from the lowest, counted from C0.
pub(crate) fn steps(note: &Note) -> Vec<i32> {
    let mut steps: Vec<i32> = note.pitches.iter().map(|p| step(&p.step, p.octave)).collect();
    steps.sort_unstable();
    steps
}

fn step(step: &Step, octave: i8) -> i32 {
    let letter = match step {
        Step::C => 0,
        Step::D => 1,
        Step::E => 2,
        Step::F => 3,
        Step::G => 4,
        Step::A => 5,
        Step::B => 6,
    };
    i32::from(octave) * 7 + letter
}

/// Whether both notes have the same alteration on staff step `at`.
fn same_pitch(a: &Note, b: &Note, at: i32) -> bool {
    let alter = |n: &Note| {
        n.pitches.iter().find(|p| step(&p.step, p.octave) == at).map(|p| p.alter)
    };
    alter(a) == alter(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render_page, sheet_config_with_bars};
    use ruscore_core::{AppScore, NoteAddr, Pitch};

    fn quarters(notes: [(Step, i8); 4]) -> Vec<Note> {
        notes.map(|(s, o)| Note::new(Pitch::new(s, o), Duration::Quarter)).to_vec()
    }

    /// Centre of each note of the first bar in staff spaces, by voice.
    fn centres(score: &Score) -> Vec<Vec<f32>> {
        let config = sheet_config_with_bars(4);
        let layout = compute_layout_for_score(score, &LayoutConfig::default());
        let (_, metadata) = render_page(score, &layout, &config).unwrap();
        let mut out = vec![Vec::new(); 4];
        for b in metadata.address_bounds.iter().filter(|b| b.measure == 0) {
            out[b.voice].push((b.x + b.width / 2.0) / config.options().staff_size);
        }
        out
    }

    #[test]
    fn voices_with_lyrics_and_accidentals_share_their_beats() {
        use Step::*;
        let mut score = Score::new("T", 120, 4, 4, 0, 4);
        let voices = &mut score.parts[0].staves[0].measures[0].voices;
        voices[0] = quarters([(C, 5), (D, 5), (E, 5), (F, 5)]);
        voices[1] = quarters([(C, 4), (D, 4), (E, 4), (F, 4)]);
        voices[2] = quarters([(G, 4), (B, 4), (C, 5), (C, 5)]);
        voices[1][2].pitches[0].alter = -1;
        let mut app = AppScore::new_with_score(score);
        for (note, word) in ["ba", "ba", "black", "ship"].iter().enumerate() {
            let at = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note };
            app.set_lyric(&at, Some((*word).into())).unwrap();
        }
        let x = centres(app.score());
        for voice in &x[1..3] {
            for (other, first) in voice.iter().zip(&x[0]) {
                assert!((other - first).abs() < 0.1, "{x:?}");
            }
        }
    }

    #[test]
    fn notes_that_would_touch_stand_one_head_apart() {
        use Step::*;
        for word in [None, Some("strength")] {
            let mut score = Score::new("T", 120, 4, 4, 0, 4);
            let voices = &mut score.parts[0].staves[0].measures[0].voices;
            // A second, a unison, crossed voices, and a third.
            voices[0] = quarters([(D, 5), (G, 4), (E, 4), (B, 4)]);
            voices[1] = quarters([(C, 5), (G, 4), (B, 4), (G, 4)]);
            let mut app = AppScore::new_with_score(score);
            for note in 0..4 {
                let at = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note };
                app.set_lyric(&at, word.map(Into::into)).unwrap();
            }
            let x = centres(app.score());
            let distances: Vec<f32> = (0..4).map(|i| (x[1][i] - x[0][i]).abs()).collect();
            for (found, wanted) in distances.iter().zip([HEAD, 0.0, HEAD, 0.0]) {
                assert!((found - wanted).abs() < 0.1, "{word:?}: {distances:?}");
            }
        }
    }

    #[test]
    fn a_first_beat_stays_clear_of_the_barline() {
        let mut score = Score::new("T", 120, 4, 4, 0, 4);
        let voices = &mut score.parts[0].staves[0].measures[1].voices;
        voices[0] = quarters([0; 4].map(|_| (Step::C, 4)));
        voices[1] = quarters([0; 4].map(|_| (Step::D, 4)));
        let mut app = AppScore::new_with_score(score);
        let at = NoteAddr { part: 0, staff: 0, measure: 1, voice: 0, note: 0 };
        app.set_lyric(&at, Some("have".into())).unwrap();
        let config = sheet_config_with_bars(4);
        let layout = compute_layout_for_score(app.score(), &LayoutConfig::default());
        let (svg, metadata) = render_page(app.score(), &layout, &config).unwrap();
        let mut bar: f32 = 0.0;
        crate::svg::walk(&svg, |e, _| {
            let region = e.has_class("acorde-measure-hit-region");
            if region && e.number("data-measure") == Some(1) {
                bar = e.number("x").unwrap();
            }
        });
        let first = metadata.address_bounds.iter().filter(|b| b.measure == 1).map(|b| b.x);
        assert!(first.fold(f32::INFINITY, f32::min) > bar + 4.0);
    }

    #[test]
    fn single_voices_are_left_alone() {
        let score = Score::new("T", 120, 4, 4, 0, 4);
        let layout = compute_layout_for_score(&score, &LayoutConfig::default());
        let config = sheet_config_with_bars(4);
        assert!(matches!(crate::align(&score, &layout, &config).0, Cow::Borrowed(_)));
    }
}
