//! Playing a score with the built-in sounds, from the `orchestrion` synthesizer.

use crate::moving::{moved_volume, PartMoves};
use crate::mix::{volume_gain, Frames, SharedMix, Strip};
use crate::SAMPLE_RATE;
use orchestrion::{Bank, Program, Synth};
use ruscore_core::{moves::Move, percussion::DRUM_CHANNEL, PlaybackEvent};
use std::sync::{Arc, OnceLock};

/// Frames between two looks at the mixer.
const BLOCK: usize = 256;
/// Seconds for the last notes and the reverb to die away.
const TAIL: f64 = 2.0;
/// Frames in which whatever still sounds at the very end fades out.
const FADE: u64 = 4000;
/// Share of the way to a new metronome level covered per frame, some ten milliseconds in all.
const GLIDE: f32 = 0.01;

/// The sound data, made ready on first use. That takes about a tenth of a second.
pub(crate) fn sounds() -> Arc<Bank> {
    static SOUNDS: OnceLock<Arc<Bank>> = OnceLock::new();
    SOUNDS.get_or_init(Bank::built_in).clone()
}

fn frame(secs: f64) -> u64 {
    (secs.max(0.0) * f64::from(SAMPLE_RATE)).round() as u64
}

struct NoteChange {
    frame: u64,
    is_on: bool,
    channel: usize,
    key: u8,
    velocity: u8,
}

/// A metronome tick.
struct Click {
    start: u64,
    hz: f32,
    level: f32,
}

impl Click {
    const SECS: f32 = 0.045;

    fn new(event: &PlaybackEvent) -> Self {
        // A higher tick on the first beat.
        let hz = if event.pitch_midi <= 76 { 1320.0 } else { 880.0 };
        Self { start: frame(event.time_secs), hz, level: f32::from(event.velocity) / 127.0 * 0.45 }
    }

    fn end(&self) -> u64 {
        self.start + frame(Self::SECS.into())
    }

    fn at(&self, now: u64) -> f32 {
        let secs = (now - self.start) as f32 / SAMPLE_RATE as f32;
        let left = (1.0 - secs / Self::SECS).max(0.0);
        (std::f32::consts::TAU * self.hz * secs).sin() * left.powi(3) * self.level
    }
}

/// A score played with the built-in sounds.
pub(crate) struct BuiltInSource {
    synth: Synth,
    /// The part each channel of the synthesizer belongs to.
    parts: Vec<usize>,
    changes: Vec<NoteChange>,
    next_change: usize,
    moves: PartMoves,
    clicks: Vec<Click>,
    next_click: usize,
    click_gain: Option<f32>,
    click_target: f32,
    mix: SharedMix,
    left: [f32; BLOCK],
    right: [f32; BLOCK],
    /// Frames of the block made, and how many of them are used.
    made: usize,
    used: usize,
    position: u64,
    total: u64,
}

impl BuiltInSource {
    pub(crate) fn new(events: &[PlaybackEvent], moves: Vec<Move>, mix: SharedMix) -> Self {
        let (ticks, notes): (Vec<_>, Vec<_>) = events.iter().partition(|e| e.is_metronome);
        let mut clicks: Vec<Click> = ticks.into_iter().map(Click::new).collect();
        clicks.sort_by_key(|c| c.start);

        // Every sound of every part gets a channel of its own, whatever the score says.
        let mut sounds_used: Vec<(usize, Program)> = Vec::new();
        let mut changes = Vec::with_capacity(notes.len() * 2);
        for e in notes {
            let (start, end) = (frame(e.time_secs), frame(e.time_secs + e.duration_secs));
            if end <= start {
                continue;
            }
            let program = if e.channel == DRUM_CHANNEL { Program::Drums } else { Program::Melodic(e.program) };
            let sound = (e.part_index, program);
            let channel = sounds_used.iter().position(|s| *s == sound).unwrap_or_else(|| {
                sounds_used.push(sound);
                sounds_used.len() - 1
            });
            let (key, velocity) = (e.pitch_midi, e.velocity);
            changes.push(NoteChange { frame: start, is_on: true, channel, key, velocity });
            changes.push(NoteChange { frame: end, is_on: false, channel, key, velocity });
        }
        // Notes end before the next ones start, so a repeated note is not cut off at once.
        changes.sort_by_key(|c| (c.frame, c.is_on));

        let mut synth = Synth::new(sounds(), sounds_used.len());
        for (channel, (_, program)) in sounds_used.iter().enumerate() {
            synth.set_program(channel, *program);
        }
        let end = changes.last().map_or(0, |c| c.frame + frame(TAIL));
        let total = clicks.last().map_or(0, Click::end).max(end).max(1);
        Self {
            synth,
            parts: sounds_used.into_iter().map(|(part, _)| part).collect(),
            changes,
            next_change: 0,
            moves: PartMoves::new(moves),
            clicks,
            next_click: 0,
            click_gain: None,
            click_target: 1.0,
            mix,
            left: [0.0; BLOCK],
            right: [0.0; BLOCK],
            made: 0,
            used: 0,
            position: 0,
            total,
        }
    }

    /// Make the frames up to the next note that starts or ends.
    fn make_block(&mut self) {
        self.moves.go_to(self.position);
        {
            let mix = self.mix.lock().unwrap();
            for (channel, part) in self.parts.iter().enumerate() {
                let strip = mix.strip(Strip::Part(*part));
                let now = self.moves.of(*part);
                self.synth.set_volume(channel, moved_volume(strip.volume, &now));
                self.synth.set_expression(channel, now.expression);
                self.synth.set_bend(channel, now.cents);
                self.synth.set_pan(channel, strip.pan);
            }
            self.click_target = volume_gain(mix.metronome);
        }
        while let Some(c) = self.changes.get(self.next_change).filter(|c| c.frame <= self.position) {
            if c.is_on {
                self.synth.note_on(c.channel, c.key, c.velocity);
            } else {
                self.synth.note_off(c.channel, c.key);
            }
            self.next_change += 1;
        }
        let until = self.changes.get(self.next_change).map_or(u64::MAX, |c| c.frame - self.position);
        self.made = until.min(BLOCK as u64) as usize;
        self.used = 0;
        self.synth.render(&mut self.left[..self.made], &mut self.right[..self.made]);
    }

    fn click(&mut self) -> f32 {
        let gain = self.click_gain.get_or_insert(self.click_target);
        *gain += (self.click_target - *gain) * GLIDE;
        while self.clicks.get(self.next_click).is_some_and(|c| c.end() <= self.position) {
            self.next_click += 1;
        }
        let sounding = self.clicks[self.next_click..].iter().take_while(|c| c.start <= self.position);
        sounding.map(|c| c.at(self.position)).sum::<f32>() * *gain
    }
}

impl Frames for BuiltInSource {
    fn next_frame(&mut self) -> Option<(f32, f32)> {
        if self.position >= self.total {
            return None;
        }
        if self.used == self.made {
            self.make_block();
        }
        let fade = ((self.total - self.position) as f32 / FADE as f32).min(1.0);
        let click = self.click();
        let frame = (self.left[self.used] * fade + click, self.right[self.used] * fade + click);
        self.used += 1;
        self.position += 1;
        Some(frame)
    }

    fn position(&self) -> u64 {
        self.position
    }

    fn total(&self) -> u64 {
        self.total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much of 440 Hz and how much of 880 Hz there is in a middle A played with `moves`.
    fn heard(moves: Vec<Move>) -> [f32; 2] {
        let score = {
            use ruscore_core::{Duration, Note, Pitch, Score, Step};
            let mut score = Score::new("Test", 120, 4, 4, 0, 1);
            score.parts[0].midi_program = 73;
            score.parts[0].staves[0].measures[0].voices[0] = vec![Note::new(Pitch::new(Step::A, 4), Duration::Whole)];
            score
        };
        let events = ruscore_core::to_playback_events(&score, &Default::default());
        let mut source = BuiltInSource::new(&events, moves, SharedMix::default());
        let frames: Vec<f32> = std::iter::from_fn(|| source.next_frame()).map(|(l, r)| l + r).collect();
        let part = &frames[SAMPLE_RATE as usize..SAMPLE_RATE as usize * 3 / 2];
        [440.0, 880.0].map(|hz: f32| {
            let turn = |i: usize| (std::f32::consts::TAU * hz * i as f32 / SAMPLE_RATE as f32).sin_cos();
            let (a, b) = part.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, v)| (a + v * turn(i).0, b + v * turn(i).1));
            a.hypot(b) / part.len() as f32
        })
    }

    #[test]
    fn bends_and_expression_are_heard() {
        let plain = heard(Vec::new());
        let bent = heard(vec![Move { secs: 0.5, cents: 1200.0, ..Move::plain(0) }]);
        assert!(bent[0] < plain[0] * 0.05 && bent[1] > plain[1] * 2.0, "{plain:?} {bent:?}");
        let quiet = heard(vec![Move { secs: 0.5, expression: 64, ..Move::plain(0) }]);
        assert!((quiet[0] / plain[0] - 0.25).abs() < 0.08, "{plain:?} {quiet:?}");
    }
}
