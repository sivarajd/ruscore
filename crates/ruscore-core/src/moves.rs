//! What a player of a MIDI file did while notes sounded: changes of volume and bent pitches.

use acorde_core::*;
use std::fmt::Write;

const VOLUME: u8 = 7;
const EXPRESSION: u8 = 11;
/// Select the bend range and set it, in semitones.
const SELECT: [u8; 2] = [101, 100];
const RANGE: u8 = 6;
const PLAYED: [u8; 6] = [VOLUME, EXPRESSION, 64, SELECT[0], SELECT[1], RANGE];

/// How a part plays from a moment on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Move {
    pub secs: f64,
    pub part: usize,
    /// Volume, as a share of the one the part starts with.
    pub volume: f32,
    /// Expression from 0 to 127, which is plain.
    pub expression: u8,
    /// How far the pitch is bent, in cents.
    pub cents: f32,
}

impl Move {
    pub fn plain(part: usize) -> Self {
        Self { secs: 0.0, part, volume: 1.0, expression: 127, cents: 0.0 }
    }
}

/// All moves of a performance, in order.
pub fn moves(score: &Score, options: &PlaybackOptions) -> Vec<Move> {
    let moving = |p: &Part| {
        let level = |c: &MidiControlChange| c.controller == EXPRESSION || (c.controller == VOLUME && c.tick > 0);
        !p.midi_pitch_bends.is_empty() || p.midi_control_changes.iter().any(level)
    };
    if !score.parts.iter().any(moving) {
        return Vec::new();
    }
    let request = OfflineRenderRequest::default();
    let Ok(manifest) = build_offline_render_manifest(score, options, &request) else { return Vec::new() };
    let mut events = manifest.semantic_events;
    events.sort_by_key(|event| event.frame);
    let mut now: Vec<Move> = (0..score.parts.len()).map(Move::plain).collect();
    // The bend range, whether it is selected, and the bend itself.
    let mut bends = vec![(2.0_f32, [false; 2], 0_i16); now.len()];
    let opening: Vec<f32> = score.parts.iter().map(|p| f32::from(crate::mixer::part_mix(p).volume).max(1.0)).collect();
    let mut moves: Vec<Move> = Vec::new();
    for event in events {
        let Some(at) = event.measure.filter(|at| at.staff == 0 && at.part < now.len()) else { continue };
        let (state, bend) = (&mut now[at.part], &mut bends[at.part]);
        let before = *state;
        match event.kind {
            OfflineRenderSemanticEventKind::Controller { controller, value, .. } => match controller {
                VOLUME => state.volume = f32::from(value) / opening[at.part],
                EXPRESSION => state.expression = value.min(127),
                RANGE if bend.1 == [true; 2] => bend.0 = f32::from(value.min(24)),
                _ => {
                    if let Some(i) = SELECT.iter().position(|c| *c == controller) {
                        bend.1[i] = value == 0;
                    }
                }
            },
            OfflineRenderSemanticEventKind::PitchBend { value, .. } => bend.2 = value,
            _ => continue,
        }
        state.cents = f32::from(bend.2) / 8192.0 * bend.0 * 100.0;
        if *state != before {
            state.secs = event.frame as f64 / f64::from(request.sample_rate_hz);
            moves.push(*state);
        }
    }
    moves
}

/// The moves and pedalling of a part as text, or `None` if there are none.
pub fn as_text(part: &Part) -> Option<String> {
    let mut out = String::new();
    // What the mixer keeps is saved with the mixer.
    let own = |c: &&MidiControlChange| PLAYED.contains(&c.controller) && (c.controller != VOLUME || c.tick > 0);
    for c in part.midi_control_changes.iter().filter(own) {
        let _ = write!(out, "{}:{}={} ", c.tick, c.controller, c.value);
    }
    for b in &part.midi_pitch_bends {
        let _ = write!(out, "{}:b={} ", b.tick, b.value);
    }
    out.pop().map(|_| out)
}

/// Give a part the moves that [`as_text`] wrote.
pub fn read_text(part: &mut Part, text: &str) {
    let channel = part.midi_channel;
    for word in text.split_whitespace() {
        let Some((tick, (what, value))) = word.split_once(':').and_then(|(t, w)| Some((t, w.split_once('=')?))) else {
            continue;
        };
        let Ok(tick) = tick.parse() else { continue };
        if what == "b" {
            if let Some(value) = value.parse().ok().filter(|v| (-8192..=8191).contains(v)) {
                part.midi_pitch_bends.push(MidiPitchBend { tick, channel, value });
            }
        } else if let (Ok(controller), Ok(value)) = (what.parse(), value.parse()) {
            if PLAYED.contains(&controller) && value <= 127 {
                part.midi_control_changes.push(MidiControlChange { tick, channel, controller, value });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Score {
        let mut score = Score::new("Test", 120, 4, 4, 0, 2);
        for measure in &mut score.parts[0].staves[0].measures {
            measure.voices[0] = vec![Note::new(Pitch::new(Step::A, 4), Duration::Whole)];
        }
        let part = &mut score.parts[0];
        let control = |tick, controller, value| MidiControlChange { tick, channel: 0, controller, value };
        part.midi_control_changes = vec![
            control(0, VOLUME, 50),
            control(480, EXPRESSION, 64),
            control(960, VOLUME, 100),
            control(1000, 101, 0),
            control(1000, 100, 0),
            control(1000, RANGE, 12),
        ];
        part.midi_pitch_bends = vec![MidiPitchBend { tick: 1920, channel: 0, value: -8192 }];
        score
    }

    #[test]
    fn volume_and_bends_change_at_their_time() {
        let score = song();
        let moves = moves(&score, &PlaybackOptions::default());
        let near = |a: f64, b: f64| assert!((a - b).abs() < 0.001, "{a} {b}");
        assert_eq!(moves.len(), 3, "{moves:?}");
        near(moves[0].secs, 0.5);
        assert_eq!((moves[0].expression, moves[0].volume, moves[0].cents), (64, 1.0, 0.0));
        near(moves[1].secs, 1.0);
        assert_eq!(moves[1].volume, 2.0);
        near(moves[2].secs, 2.0);
        assert_eq!(moves[2].cents, -1200.0);
        assert!(super::moves(&Score::new("", 120, 4, 4, 0, 1), &PlaybackOptions::default()).is_empty());
    }

    #[test]
    fn moves_come_back_from_text() {
        let score = song();
        let text = as_text(&score.parts[0]).unwrap();
        let mut part = score.parts[0].clone();
        part.midi_control_changes.truncate(1);
        part.midi_pitch_bends.clear();
        assert_eq!(as_text(&part), None);
        read_text(&mut part, &format!("{text} junk 5:7=900 6:b=x"));
        assert_eq!(part.midi_control_changes, score.parts[0].midi_control_changes);
        assert_eq!(part.midi_pitch_bends, score.parts[0].midi_pitch_bends);
    }
}
