//! How long notes ring under the sustain pedal.

use acorde_core::*;
use std::collections::BTreeMap;

/// Times closer than this count as the same, in seconds.
const SAME: f64 = 0.005;

const PEDAL_CONTROLLER: u8 = 64;

/// A time during which a part's pedal is down.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    part: usize,
    start: f64,
    end: f64,
}

/// How many seconds each of `events` sounds: as long as written, or until the pedal goes up.
///
/// `events` and `options` must belong to `score`. A pedal line on any staff of a part holds the
/// notes of all of them.
pub fn sounding_secs(score: &Score, options: &PlaybackOptions, events: &[PlaybackEvent]) -> Vec<f64> {
    let spans = spans(score, options);
    let ring = |e: &PlaybackEvent| {
        if e.is_metronome || e.channel == crate::percussion::DRUM_CHANNEL {
            return e.duration_secs;
        }
        let end = e.time_secs + e.duration_secs;
        // A note that ends just as the pedal goes down is not caught by it.
        let holds = |s: &&Span| s.part == e.part_index && s.start + SAME < end && end < s.end;
        let until = spans.iter().filter(holds).map(|s| s.end).fold(end, f64::max);
        until - e.time_secs
    };
    events.iter().map(ring).collect()
}

fn spans(score: &Score, options: &PlaybackOptions) -> Vec<Span> {
    let Some(score) = with_exact_pedals(score) else { return Vec::new() };
    let request = OfflineRenderRequest::default();
    let Ok(manifest) = build_offline_render_manifest(&score, options, &request) else { return Vec::new() };
    let mut moves: BTreeMap<(usize, usize), Vec<(u64, bool)>> = BTreeMap::new();
    // Whether a player's pedal is down, by part. Files repeat that while the foot moves.
    let mut played: BTreeMap<usize, bool> = BTreeMap::new();
    for event in manifest.semantic_events {
        let down = match event.kind {
            OfflineRenderSemanticEventKind::Pedal { down } => down,
            // Pedalling in a MIDI file.
            OfflineRenderSemanticEventKind::Controller { controller: PEDAL_CONTROLLER, value, .. } => {
                let down = value >= 64;
                let part = event.measure.as_ref().map_or(0, |at| at.part);
                if played.insert(part, down).unwrap_or(false) == down {
                    continue;
                }
                down
            }
            _ => continue,
        };
        if let Some(at) = event.measure {
            moves.entry((at.part, at.staff)).or_default().push((event.frame, down));
        }
    }
    let mut spans = Vec::new();
    for ((part, _), mut moves) in moves {
        // Up before down: that is how the pedal is changed.
        moves.sort_unstable();
        let mut pressed = None;
        for (frame, down) in moves {
            let now = frame as f64 / f64::from(request.sample_rate_hz);
            if let Some(start) = pressed.take() {
                spans.push(Span { part, start, end: now });
            }
            pressed = down.then_some(now);
        }
        // A last pedal that never goes up is left out, as it would blur all that follows.
    }
    spans
}

/// `score` with every pedal line written as moments in a bar, or `None` if it has none.
///
/// A line drawn from note to note lasts to the end of its last note, as in MuseScore, while
/// `acorde_core` would lift the pedal where that note starts.
fn with_exact_pedals(score: &Score) -> Option<Score> {
    let measures = || score.parts.iter().flat_map(|p| &p.staves).flat_map(|s| &s.measures);
    let has_pedal = |m: &Measure| {
        !m.timed_pedals.is_empty() || m.voices.iter().flatten().any(|n| n.pedal_start || n.pedal_end)
    };
    let is_played = |p: &Part| p.midi_control_changes.iter().any(|c| c.controller == PEDAL_CONTROLLER);
    if !measures().any(has_pedal) && !score.parts.iter().any(is_played) {
        return None;
    }
    let mut out = score.clone();
    out.spanners.retain(|s| s.kind != NotationSpannerKind::Pedal);
    let bars = score.parts.iter().flat_map(|p| &p.staves).map(|s| s.measures.len()).max().unwrap_or(0);
    let lengths: Vec<f64> = (0..bars).map(|m| score.playback_measure_beats(m)).collect();
    for staff in out.parts.iter_mut().flat_map(|p| &mut p.staves) {
        for (measure, length) in staff.measures.iter_mut().zip(&lengths) {
            // MusicXML gives the moments; its notes only repeat them.
            let given = measure.timed_pedals.clone();
            let is_given = |down: bool, beat: f64| {
                given.iter().any(|p| p.down == down && (p.position_beats - beat).abs() < 1e-6)
            };
            let mut moments = Vec::new();
            for voice in &mut measure.voices {
                let mut start = 0.0;
                for note in voice {
                    let end = start + note.beats();
                    if std::mem::take(&mut note.pedal_start) && !is_given(true, start) {
                        moments.push((start, true));
                    }
                    if std::mem::take(&mut note.pedal_end) && !is_given(false, start) {
                        moments.push((end, false));
                    }
                    start = end;
                }
            }
            for (beat, down) in moments {
                let mut pedal = TimedPedalDirection::default();
                pedal.position_beats = beat;
                pedal.down = down;
                measure.timed_pedals.push(pedal);
            }
            for pedal in &mut measure.timed_pedals {
                pedal.position_beats = pedal.position_beats.min(*length);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppScore, LineMark};

    /// Two staves of four bars at 60 beats a minute, with four quarter notes in each bar.
    fn song() -> AppScore {
        let mut score = Score::new("Test", 60, 4, 4, 0, 4);
        let quarter = |step| Note::new(Pitch::new(step, 4), Duration::Quarter);
        let mut staff = Staff::new(Clef::Treble);
        for _ in 0..4 {
            let mut measure = Measure::default();
            measure.voices[0] = [Step::C, Step::D, Step::E, Step::F].map(quarter).to_vec();
            staff.measures.push(measure);
        }
        let mut part = Part::new("Piano", "Pno.");
        part.staves = vec![staff.clone(), staff];
        score.parts = vec![part];
        AppScore::new_with_score(score)
    }

    fn at(staff: usize, measure: usize, note: usize) -> NoteAddr {
        NoteAddr { part: 0, staff, measure, voice: 0, note }
    }

    fn press(app: &mut AppScore, from: NoteAddr, to: NoteAddr) {
        app.toggle_line(&from, &to, LineMark::Pedal).unwrap();
    }

    /// When the notes of a staff stop sounding, in order.
    fn ends(score: &Score, staff: usize) -> Vec<f64> {
        let options = PlaybackOptions::default();
        let events = to_playback_events(score, &options);
        let secs = sounding_secs(score, &options, &events);
        let ends = events.iter().zip(secs).filter(|(e, _)| e.source.as_ref().unwrap().staff == staff);
        ends.map(|(e, secs)| ((e.time_secs + secs) * 1000.0).round() / 1000.0).collect()
    }

    #[test]
    fn a_line_holds_the_notes_of_both_hands_to_the_end_of_its_last_note() {
        let mut app = song();
        assert_eq!(ends(app.score(), 0)[..5], [1.0, 2.0, 3.0, 4.0, 5.0]);
        press(&mut app, at(1, 0, 0), at(1, 0, 2));
        for staff in [0, 1] {
            assert_eq!(ends(app.score(), staff)[..5], [3.0, 3.0, 3.0, 4.0, 5.0], "staff {staff}");
        }
    }

    #[test]
    fn changing_the_pedal_releases_what_it_held() {
        let mut app = song();
        press(&mut app, at(1, 0, 0), at(1, 0, 3));
        press(&mut app, at(1, 1, 0), at(1, 1, 3));
        assert_eq!(ends(app.score(), 0)[..9], [4.0, 4.0, 4.0, 4.0, 8.0, 8.0, 8.0, 8.0, 9.0]);
    }

    #[test]
    fn a_line_may_start_and_end_on_one_note() {
        let mut app = song();
        let mut score = app.score().clone();
        let voice = &mut score.parts[0].staves[1].measures[0].voices[0];
        *voice = vec![Note::new(Pitch::new(Step::C, 3), Duration::Whole)];
        (voice[0].pedal_start, voice[0].pedal_end) = (true, true);
        app = AppScore::new_with_score(score);
        assert_eq!(ends(app.score(), 0)[..5], [4.0, 4.0, 4.0, 4.0, 5.0]);
    }

    #[test]
    fn a_pedal_that_never_goes_up_is_ignored() {
        let mut score = song().score().clone();
        score.parts[0].staves[0].measures[0].voices[0][0].pedal_start = true;
        assert_eq!(ends(&score, 0), ends(song().score(), 0));
    }

    #[test]
    fn repeats_and_tempo_are_followed() {
        let mut app = song();
        press(&mut app, at(0, 0, 0), at(0, 0, 3));
        let mut score = app.score().clone();
        for staff in &mut score.parts[0].staves {
            staff.measures[0].barline_right = Barline::RepeatEnd;
        }
        assert_eq!(ends(&score, 0)[..9], [4.0, 4.0, 4.0, 4.0, 8.0, 8.0, 8.0, 8.0, 9.0]);
        let mut options = PlaybackOptions::default();
        options.tempo_multiplier = 2.0;
        let events = to_playback_events(&score, &options);
        assert!((sounding_secs(&score, &options, &events)[0] - 2.0).abs() < 1e-3);
    }

    #[test]
    fn a_players_pedal_is_followed() {
        let mut score = song().score().clone();
        let control = |tick, value| {
            MidiControlChange { tick, channel: 0, controller: PEDAL_CONTROLLER, value }
        };
        score.parts[0].midi_control_changes =
            vec![control(0, 0), control(10, 127), control(500, 90), control(1440, 0), control(1500, 0)];
        assert_eq!(ends(&score, 1)[..5], [3.0, 3.0, 3.0, 4.0, 5.0]);
    }

    #[test]
    fn exact_moments_win_over_the_notes_that_repeat_them() {
        let mut score = song().score().clone();
        let measure = &mut score.parts[0].staves[0].measures[0];
        for (beat, down) in [(0.0, true), (2.0, false)] {
            let mut pedal = TimedPedalDirection::default();
            (pedal.position_beats, pedal.down) = (beat, down);
            measure.timed_pedals.push(pedal);
        }
        measure.voices[0][0].pedal_start = true;
        measure.voices[0][2].pedal_end = true;
        assert_eq!(ends(&score, 0)[..4], [2.0, 2.0, 3.0, 4.0]);
    }
}
