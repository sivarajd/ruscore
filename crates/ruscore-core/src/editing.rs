use acorde_core::{
    AddMeasureCmd, Articulation, BatchCmd, Command, Duration, Note, NoteAddr, PasteVoiceCmd, Score, SetHiddenCmd,
};

const EPS: f64 = 1e-6;

/// What takes part in selections, and which marks are copied with the notes (F6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionFilter {
    // What can be selected.
    pub notes: bool,
    pub grace_notes: bool,
    pub rests: bool,
    pub voices: [bool; 4],
    // What notes take with them when copied.
    pub dynamics: bool,
    pub hairpins: bool,
    pub articulations: bool,
    pub ornaments: bool,
    pub ties: bool,
    pub slurs: bool,
    pub lyrics: bool,
    pub chord_symbols: bool,
    pub fingering: bool,
    pub lines: bool,
}

impl Default for SelectionFilter {
    fn default() -> Self {
        Self::all(true)
    }
}

impl SelectionFilter {
    /// Everything on or everything off.
    pub fn all(on: bool) -> Self {
        Self {
            notes: on,
            grace_notes: on,
            rests: on,
            voices: [on; 4],
            dynamics: on,
            hairpins: on,
            articulations: on,
            ornaments: on,
            ties: on,
            slurs: on,
            lyrics: on,
            chord_symbols: on,
            fingering: on,
            lines: on,
        }
    }

    pub fn is_all_enabled(&self) -> bool {
        *self == Self::default()
    }

    pub fn matches_note(&self, note: &Note, voice: usize) -> bool {
        let kind = if note.is_rest {
            self.rests
        } else if note.is_grace {
            self.grace_notes
        } else {
            self.notes
        };
        kind && self.voices.get(voice).copied().unwrap_or(true)
    }

    /// Take the marks that are switched off from a copied note.
    pub fn strip(&self, note: &mut Note) {
        if !self.dynamics {
            note.dynamic = None;
            note.dynamic_above = None;
        }
        if !self.hairpins {
            note.hairpin_start = None;
            note.hairpin_above = None;
            note.hairpin_end = false;
        }
        if !self.articulations || !self.ornaments {
            let hidden = std::mem::take(&mut note.hidden_articulations);
            let marks = std::mem::take(&mut note.articulations);
            for (index, mark) in marks.into_iter().enumerate() {
                let keep = if is_ornament(&mark) { self.ornaments } else { self.articulations };
                if keep {
                    if hidden.contains(&index) {
                        note.hidden_articulations.push(note.articulations.len());
                    }
                    note.articulations.push(mark);
                }
            }
        }
        if !self.ornaments {
            note.tremolo_pair = None;
            note.trill_interval_semitones = None;
            note.trill_line_start = false;
            note.trill_line_end = false;
            note.arpeggiate = None;
            note.arpeggio_number = None;
            note.glissando_start = false;
            note.glissando_end = false;
        }
        if !self.ties {
            note.tie_start = false;
            note.tie_end = false;
            note.pitch_tie_starts.clear();
            note.pitch_tie_ends.clear();
            note.pitch_incoming_partial_ties.clear();
            note.pitch_tie_sources.clear();
        }
        if !self.slurs {
            note.slur_start = false;
            note.slur_end = false;
        }
        if !self.lyrics {
            note.lyric = None;
            note.additional_lyrics.clear();
        }
        if !self.chord_symbols {
            note.chord_symbol = None;
        }
        if !self.fingering {
            note.fingering = None;
            note.fingerings.clear();
            note.pitch_fingerings.clear();
        }
        if !self.lines {
            note.ottava_start = None;
            note.ottava_end = false;
            note.pedal_start = false;
            note.pedal_end = false;
        }
    }
}

fn is_ornament(mark: &Articulation) -> bool {
    use Articulation::*;
    matches!(mark, Trill | Mordent | InvertedMordent | Turn | InvertedTurn | Shake | Tremolo(_))
}

/// Decompose a positive beat duration into standard (possibly dotted) note values.
pub fn decompose_beats(mut beats: f64) -> Vec<(Duration, u8)> {
    const CANDIDATES: &[(Duration, u8, f64)] = &[
        (Duration::Whole, 1, 6.0),
        (Duration::Whole, 0, 4.0),
        (Duration::Half, 1, 3.0),
        (Duration::Half, 0, 2.0),
        (Duration::Quarter, 1, 1.5),
        (Duration::Quarter, 0, 1.0),
        (Duration::Eighth, 1, 0.75),
        (Duration::Eighth, 0, 0.5),
        (Duration::Sixteenth, 1, 0.375),
        (Duration::Sixteenth, 0, 0.25),
        (Duration::ThirtySecond, 1, 0.1875),
        (Duration::ThirtySecond, 0, 0.125),
        (Duration::SixtyFourth, 0, 0.0625),
        (Duration::HundredTwentyEighth, 0, 0.03125),
    ];

    let mut out = Vec::new();
    let mut guard = 0;
    while beats > EPS && guard < 32 {
        guard += 1;
        if let Some((dur, dots, val)) = CANDIDATES.iter().find(|(_, _, v)| *v <= beats + EPS) {
            out.push((dur.clone(), *dots));
            beats -= *val;
        } else {
            break;
        }
    }
    out
}

/// Clone a note with a fresh unique ID and a specific duration/dot count.
fn clone_with_duration(template: &Note, duration: Duration, dot_count: u8) -> Note {
    let mut n = if template.is_rest {
        Note::rest(duration)
    } else if let Some(first_pitch) = template.pitches.first() {
        let mut built = Note::new(first_pitch.clone(), duration);
        built.pitches = template.pitches.clone();
        built
    } else {
        Note::rest(duration)
    };
    n.dot_count = dot_count;
    n.is_unpitched = template.is_unpitched;
    n.instrument_id = template.instrument_id.clone();
    n.hidden = template.hidden;
    n.is_cue = template.is_cue;
    n.is_grace = template.is_grace;
    n.dynamic = template.dynamic;
    n.articulations = template.articulations.clone();
    n.tab_position = template.tab_position.clone();
    n.tab_positions = template.tab_positions.clone();
    n.lyric = template.lyric.clone();
    n.additional_lyrics = template.additional_lyrics.clone();
    n.tie_start = template.tie_start;
    n.tie_end = template.tie_end;
    n
}

fn make_rest_segments(beats: f64) -> Vec<Note> {
    decompose_beats(beats)
        .into_iter()
        .map(|(dur, dots)| {
            let mut r = Note::rest(dur);
            r.dot_count = dots;
            r
        })
        .collect()
}

/// Split `note` so up to `room` beats stay in the current bar and the remainder
/// carries over to the next bar, automatically setting `tie_start` / `tie_end`
/// on pitched notes.
pub fn split_note_at_boundary(note: &Note, room: f64) -> (Vec<Note>, Vec<Note>) {
    let total = note.beats();
    if total <= room + EPS {
        return (vec![note.clone()], Vec::new());
    }
    let left_beats = room.max(0.0);
    let right_beats = (total - left_beats).max(0.0);

    let left_parts = decompose_beats(left_beats);
    let right_parts = decompose_beats(right_beats);

    if left_parts.is_empty() {
        return (Vec::new(), vec![note.clone()]);
    }
    if right_parts.is_empty() {
        return (vec![note.clone()], Vec::new());
    }

    let total_segs = left_parts.len() + right_parts.len();
    let mut left_notes = Vec::with_capacity(left_parts.len());
    let mut right_notes = Vec::with_capacity(right_parts.len());

    for (i, (dur, dots)) in left_parts
        .into_iter()
        .chain(right_parts)
        .enumerate()
    {
        let mut seg = clone_with_duration(note, dur, dots);
        if !note.is_rest {
            seg.tie_end = if i == 0 { note.tie_end } else { true };
            seg.tie_start = if i + 1 == total_segs {
                note.tie_start
            } else {
                true
            };
            // Only carry lyrics/dynamics/articulations on their natural edges.
            if i > 0 {
                seg.dynamic = None;
                seg.lyric = None;
                seg.additional_lyrics.clear();
            }
            if i + 1 < total_segs {
                seg.articulations.clear();
            }
        }
        if i < total_segs - right_note_count(total_segs, left_notes.len(), right_beats) {
            left_notes.push(seg);
        } else {
            right_notes.push(seg);
        }
    }

    (left_notes, right_notes)
}

fn right_note_count(total_segs: usize, left_so_far: usize, right_beats: f64) -> usize {
    let expected_right = decompose_beats(right_beats).len();
    let _ = left_so_far;
    expected_right.min(total_segs)
}

/// Pack a flat stream of notes across measures starting at `start_measure`,
/// auto-splitting/tying notes that cross barlines. Returns the packed voices
/// (one per measure from `start_measure` onward).
pub fn pack_stream_across_measures(
    stream: Vec<Note>,
    score: &Score,
    part: usize,
    staff: usize,
    start_measure: usize,
) -> Vec<Vec<Note>> {
    let default_cap = score.settings.time_signature.total_beats().max(0.25);
    let cap_for = |m_idx: usize| -> f64 {
        score
            .parts
            .get(part)
            .and_then(|p| p.staves.get(staff))
            .map_or(default_cap, |s| {
                s.measure_beats(m_idx, &score.settings.time_signature)
                    .max(0.25)
            })
    };

    // Drop trailing rests so empty overflow bars aren't fabricated unnecessarily.
    let mut trimmed = stream;
    while trimmed.last().is_some_and(|n| n.is_rest) {
        trimmed.pop();
    }

    let mut queue: std::collections::VecDeque<Note> = trimmed.into_iter().collect();
    let mut measures: Vec<Vec<Note>> = Vec::new();
    let mut cur_measure = start_measure;

    while !queue.is_empty() {
        let cap = cap_for(cur_measure);
        let mut used = 0.0;
        let mut bar: Vec<Note> = Vec::new();

        while let Some(front) = queue.pop_front() {
            let room = cap - used;
            if room <= EPS {
                queue.push_front(front);
                break;
            }
            let (fit, overflow) = split_note_at_boundary(&front, room);
            if fit.is_empty() {
                queue.push_front(front);
                break;
            }
            for n in fit {
                used += n.beats();
                bar.push(n);
            }
            if !overflow.is_empty() {
                for n in overflow.into_iter().rev() {
                    queue.push_front(n);
                }
                break;
            }
        }

        if cap - used > EPS {
            bar.extend(make_rest_segments(cap - used));
        }
        measures.push(bar);
        cur_measure += 1;
    }

    if measures.is_empty() {
        measures.push(make_rest_segments(cap_for(start_measure)));
    }

    measures
}

/// Build a `Command::Batch` replacing voices from `start_measure` onward, appending
/// new measures at the end of the score if `packed` spills past the last bar.
pub fn build_reflow_batch(
    score: &Score,
    part: usize,
    staff: usize,
    voice: usize,
    start_measure: usize,
    packed: Vec<Vec<Note>>,
    label: &str,
) -> Command {
    let existing_measures = score.measure_count();
    let needed_end = start_measure + packed.len();
    let mut commands = Vec::new();

    if needed_end > existing_measures {
        let to_add = needed_end - existing_measures;
        for after_idx in (existing_measures.saturating_sub(1)..).take(to_add) {
            commands.push(Command::AddMeasure(AddMeasureCmd {
                after_index: after_idx,
            }));
        }
    }

    for (offset, notes) in packed.into_iter().enumerate() {
        if let Ok(cmd) = build_paste_voice_cmd(part, staff, start_measure + offset, voice, notes) {
            commands.push(cmd);
        }
    }

    Command::Batch(BatchCmd {
        commands,
        label: Some(label.to_string()),
    })
}

/// Collect all notes from `(start_measure, start_note)` through the end of the staff's voice.
pub fn flatten_voice_from(
    score: &Score,
    part: usize,
    staff: usize,
    voice: usize,
    start_measure: usize,
) -> (Vec<Vec<Note>>, usize) {
    let Some(staff_obj) = score.parts.get(part).and_then(|p| p.staves.get(staff)) else {
        return (Vec::new(), 0);
    };
    let bars: Vec<Vec<Note>> = staff_obj
        .measures
        .iter()
        .skip(start_measure)
        .map(|m| m.voices.get(voice).cloned().unwrap_or_default())
        .collect();
    let count = bars.len();
    (bars, count)
}

/// Helper to build a `PasteVoiceCmd` (non-exhaustive in `acorde-core`).
pub fn build_paste_voice_cmd(
    part_index: usize,
    staff_index: usize,
    measure_index: usize,
    voice_index: usize,
    notes: Vec<Note>,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": part_index,
        "staff_index": staff_index,
        "measure_index": measure_index,
        "voice_index": voice_index,
        "notes": notes,
    });
    serde_json::from_value::<PasteVoiceCmd>(val)
        .map(Command::PasteVoice)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

/// Helper to build a `SetHiddenCmd`.
pub fn build_set_hidden_cmd(
    addr: &NoteAddr,
    hidden: bool,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
        "hidden": hidden,
    });
    serde_json::from_value::<SetHiddenCmd>(val)
        .map(Command::SetHidden)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppScore;
    use acorde_core::{Pitch, Step};

    fn pitched(step: Step, octave: i8, dur: Duration) -> Note {
        Note::new(
            Pitch {
                step,
                octave,
                alter: 0,
                microtone_cents: 0,
            },
            dur,
        )
    }

    #[test]
    fn decompose_beats_prefers_exact_dotted_values() {
        assert_eq!(decompose_beats(1.5), vec![(Duration::Quarter, 1)]);
        assert_eq!(decompose_beats(3.0), vec![(Duration::Half, 1)]);
        assert_eq!(
            decompose_beats(2.5),
            vec![(Duration::Half, 0), (Duration::Eighth, 0)]
        );
    }

    #[test]
    fn split_note_sets_tie_start_and_tie_end() {
        let half = pitched(Step::C, 4, Duration::Half);
        let (left, right) = split_note_at_boundary(&half, 1.0);
        assert_eq!(left.len(), 1);
        assert_eq!(right.len(), 1);
        assert_eq!(left[0].duration, Duration::Quarter);
        assert!(left[0].tie_start);
        assert!(!left[0].tie_end);
        assert_eq!(right[0].duration, Duration::Quarter);
        assert!(right[0].tie_end);
        assert!(!right[0].tie_start);
    }

    #[test]
    fn insert_reflow_pushes_across_barline_with_auto_tie_and_undo() {
        let mut score = Score::new("Reflow", 120, 4, 4, 0, 2);
        score.parts[0].staves[0].measures[0].voices[0] = vec![
            pitched(Step::C, 4, Duration::Quarter),
            pitched(Step::D, 4, Duration::Quarter),
            pitched(Step::E, 4, Duration::Half),
        ];
        let mut app = AppScore::new_with_score(score);

        // Insert a Quarter F at beat 1 (between C and D) -> E half note spills across barline!
        let addr = NoteAddr {
            part: 0,
            staff: 0,
            measure: 0,
            voice: 0,
            note: 1,
        };
        app.insert_note_reflow(&addr, pitched(Step::F, 4, Duration::Quarter))
            .unwrap();

        let m0 = &app.score().parts[0].staves[0].measures[0].voices[0];
        let m1 = &app.score().parts[0].staves[0].measures[1].voices[0];
        assert_eq!(m0.len(), 4);
        assert_eq!(m0[0].pitches[0].step, Step::C);
        assert_eq!(m0[1].pitches[0].step, Step::F);
        assert_eq!(m0[2].pitches[0].step, Step::D);
        assert_eq!(m0[3].pitches[0].step, Step::E);
        assert_eq!(m0[3].duration, Duration::Quarter);
        assert!(m0[3].tie_start);

        assert_eq!(m1[0].pitches[0].step, Step::E);
        assert_eq!(m1[0].duration, Duration::Quarter);
        assert!(m1[0].tie_end);

        // Single undo reverts entire cross-bar reflow.
        app.undo().unwrap();
        let m0 = &app.score().parts[0].staves[0].measures[0].voices[0];
        assert_eq!(m0.len(), 3);
        assert_eq!(m0[2].duration, Duration::Half);
    }

    #[test]
    fn set_duration_reflow_lengthens_and_pushes_downstream() {
        let mut score = Score::new("LenReflow", 120, 4, 4, 0, 2);
        score.parts[0].staves[0].measures[0].voices[0] = vec![
            pitched(Step::C, 4, Duration::Quarter),
            pitched(Step::D, 4, Duration::Quarter),
            pitched(Step::E, 4, Duration::Quarter),
            pitched(Step::F, 4, Duration::Quarter),
        ];
        let mut app = AppScore::new_with_score(score);

        // Change C quarter -> half: F rolls cleanly into measure 2.
        let addr = NoteAddr {
            part: 0,
            staff: 0,
            measure: 0,
            voice: 0,
            note: 0,
        };
        app.set_duration_reflow(&addr, Duration::Half, 0).unwrap();

        let m0 = &app.score().parts[0].staves[0].measures[0].voices[0];
        let m1 = &app.score().parts[0].staves[0].measures[1].voices[0];
        assert_eq!(m0[0].duration, Duration::Half);
        assert_eq!(m0[1].pitches[0].step, Step::D);
        assert_eq!(m0[2].pitches[0].step, Step::E);
        assert_eq!(m1[0].pitches[0].step, Step::F);
    }

    #[test]
    fn cross_bar_ripple_delete_pulls_next_bar_left() {
        let mut score = Score::new("Ripple", 120, 4, 4, 0, 2);
        score.parts[0].staves[0].measures[0].voices[0] = vec![
            pitched(Step::C, 4, Duration::Quarter),
            pitched(Step::D, 4, Duration::Quarter),
            pitched(Step::E, 4, Duration::Quarter),
            pitched(Step::F, 4, Duration::Quarter),
        ];
        score.parts[0].staves[0].measures[1].voices[0] = vec![
            pitched(Step::G, 4, Duration::Quarter),
            Note::rest(Duration::Half),
            Note::rest(Duration::Quarter),
        ];
        let mut app = AppScore::new_with_score(score);

        app.remove_notes_ripple_cross_bar(&[NoteAddr {
            part: 0,
            staff: 0,
            measure: 0,
            voice: 0,
            note: 1,
        }])
        .unwrap();

        let m0 = &app.score().parts[0].staves[0].measures[0].voices[0];
        assert_eq!(m0[0].pitches[0].step, Step::C);
        assert_eq!(m0[1].pitches[0].step, Step::E);
        assert_eq!(m0[2].pitches[0].step, Step::F);
        assert_eq!(m0[3].pitches[0].step, Step::G);
    }

    #[test]
    fn selection_filter_matches_notes_rests_and_voices() {
        let mut f = SelectionFilter::default();
        assert!(f.is_all_enabled());

        let n = pitched(Step::C, 4, Duration::Quarter);
        let r = Note::rest(Duration::Quarter);

        f.rests = false;
        assert!(!f.is_all_enabled());
        assert!(f.matches_note(&n, 0));
        assert!(!f.matches_note(&r, 0));

        f.voices[1] = false;
        assert!(f.matches_note(&n, 0));
        assert!(!f.matches_note(&n, 1));
    }

    #[test]
    fn copies_leave_out_the_marks_switched_off() {
        let mut note = pitched(Step::C, 4, Duration::Quarter);
        note.articulations = vec![Articulation::Trill, Articulation::Staccato, Articulation::Accent];
        note.hidden_articulations = vec![2];
        note.slur_start = true;
        note.fingering = Some(3);
        let whole = note.clone();
        SelectionFilter::default().strip(&mut note);
        assert_eq!(note, whole);
        SelectionFilter { ornaments: false, slurs: false, ..Default::default() }.strip(&mut note);
        assert_eq!(note.articulations, [Articulation::Staccato, Articulation::Accent]);
        assert_eq!(note.hidden_articulations, [1]);
        assert!(!note.slur_start && note.fingering == Some(3));

        note.is_grace = true;
        let no_grace = SelectionFilter { grace_notes: false, ..Default::default() };
        assert!(!no_grace.matches_note(&note, 0) && no_grace.matches_note(&whole, 0));
    }

    #[test]
    fn hide_empty_voice_rests_skips_active_measures() {
        let mut score = Score::new("Voices", 120, 4, 4, 0, 2);
        score.parts[0].staves[0].measures[0].voices[0] = vec![pitched(Step::C, 4, Duration::Whole)];
        score.parts[0].staves[0].measures[1].voices[0] = vec![Note::rest(Duration::Whole)];
        let mut app = AppScore::new_with_score(score);

        let hidden = app.hide_empty_voice_rests(0, 0, 0).unwrap();
        assert_eq!(hidden, 1);
        assert!(!app.score().parts[0].staves[0].measures[0].voices[0][0].hidden);
        assert!(app.score().parts[0].staves[0].measures[1].voices[0][0].hidden);
    }

    #[test]
    fn clear_voice_removes_secondary_voice_completely_and_undoes() {
        let mut score = Score::new("ClearV2", 120, 4, 4, 0, 2);
        score.parts[0].staves[0].measures[0].voices[0] = vec![pitched(Step::C, 4, Duration::Whole)];
        score.parts[0].staves[0].measures[0].voices[1] = vec![
            Note::rest(Duration::Half),
            pitched(Step::E, 4, Duration::Quarter),
            Note::rest(Duration::Quarter),
        ];
        score.parts[0].staves[0].measures[1].voices[1] = vec![pitched(Step::G, 4, Duration::Whole)];
        let mut app = AppScore::new_with_score(score);

        // Clear V2 in measure 0 only: V1 untouched, measure 1 V2 untouched.
        assert_eq!(app.clear_voice_in_measures(0, 0, 1, &[0]).unwrap(), 1);
        assert_eq!(app.score().parts[0].staves[0].measures[0].voices[0].len(), 1);
        assert!(app.score().parts[0].staves[0].measures[0].voices[1].is_empty());
        assert_eq!(app.score().parts[0].staves[0].measures[1].voices[1].len(), 1);

        // Undo restores measure 0 V2.
        app.undo().unwrap();
        assert_eq!(app.score().parts[0].staves[0].measures[0].voices[1].len(), 3);

        // Clear V2 across entire staff in one atomic undoable batch.
        assert_eq!(app.clear_voice_all(0, 0, 1).unwrap(), 2);
        assert!(app.score().parts[0].staves[0].measures[0].voices[1].is_empty());
        assert!(app.score().parts[0].staves[0].measures[1].voices[1].is_empty());
    }
}
