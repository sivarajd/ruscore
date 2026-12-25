//! Room between a barline and the accidentals of the notes right after it. The renderer sets
//! them so close that they touch.

use crate::SvgRenderConfig;
use ruscore_core::Score;
use ruscore_layout::LayoutResult;
use std::borrow::Cow;
use std::collections::HashSet;

/// `score` with more room at the start of the bars that need it, on all staves alike.
///
/// The renderer leaves such room for a tie that comes in from nowhere. A mark for one after the
/// last pitch of a chord makes the room, and nothing is drawn.
pub fn make_room<'a>(score: &'a Score, layout: &LayoutResult, config: &SvgRenderConfig) -> Cow<'a, Score> {
    if config.measure_spacing().is_some() {
        // Bars spaced by us have the room.
        return Cow::Borrowed(score);
    }
    let mandatory = layout.accidentals.iter().map(|a| (a.part, a.staff, a.measure, a.voice, a.note_index));
    let courtesy = layout.courtesy_accidentals.iter();
    let courtesy = courtesy.map(|a| (a.part, a.staff, a.measure, a.voice, a.note_index));
    // The first bar of a line comes after a clef, which stands further off.
    let first: HashSet<usize> = layout.rows.iter().filter_map(|r| r.measure_indices.first().copied()).collect();
    let mut done = HashSet::new();
    let mut out = Cow::Borrowed(score);
    for (part, staff, measure, voice, index) in mandatory.chain(courtesy) {
        if first.contains(&measure) || done.contains(&measure) {
            continue;
        }
        let notes = &score.parts[part].staves[staff].measures[measure].voices[voice];
        if notes.iter().position(|n| !n.is_grace) != Some(index) {
            continue;
        }
        done.insert(measure);
        let note = &mut out.to_mut().parts[part].staves[staff].measures[measure].voices[voice][index];
        let pitches = note.pitches.len();
        note.pitch_incoming_partial_ties.resize(pitches, false);
        note.pitch_incoming_partial_ties.push(true);
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::svg::walk;
    use ruscore_core::{Duration, Note, Pitch, Score, Step};

    #[test]
    fn an_accidental_keeps_off_the_barline() {
        let mut score = Score::new("Test", 120, 4, 4, 0, 2);
        for (m, measure) in score.parts[0].staves[0].measures.iter_mut().enumerate() {
            let pitch = Pitch::with_alter(Step::F, 4, m as i8);
            measure.voices[0] = vec![Note::new(pitch, Duration::Quarter); 4];
        }
        let (layout, config) = crate::sheet_layout(&score, Some(2));
        let (svg, _) = crate::render_page(&score, &layout, &config).unwrap();
        let (mut barline, mut sign, mut ties) = (f32::MAX, None, 0);
        walk(&svg, |e, _| {
            let x = |name| e.number::<f32>(name).map(|x| e.place.point(x, 0.0).0);
            if e.has_class("acorde-barline") {
                barline = barline.min(x("x1").unwrap());
            } else if e.has_class("acorde-accidental") {
                sign = sign.or(x("data-x"));
            }
            ties += usize::from(e.attrs.contains("tie"));
        });
        let space = config.options().staff_size;
        let gap = (sign.expect("a sharp") - barline) / space;
        // The sign is set by its middle, about half a space from its edge.
        assert!(gap > 1.0 && gap < 3.0, "{gap}");
        assert_eq!(ties, 0);
    }
}
