//! Mixer levels, shared between the window and the sound that is playing.

use ruscore_core::mixer::{StripMix, DEFAULT_PAN, DEFAULT_VOLUME};
use rodio::Source;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Levels for every instrument of the score, and the metronome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixLevels {
    /// By part index; parts past the end play at the default level.
    pub parts: Vec<StripMix>,
    pub metronome: u8,
}

impl Default for MixLevels {
    fn default() -> Self {
        Self { parts: Vec::new(), metronome: DEFAULT_VOLUME }
    }
}

/// Which mixer strip a sound belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Strip {
    Part(usize),
    Metronome,
}

impl MixLevels {
    pub(crate) fn strip(&self, strip: Strip) -> StripMix {
        match strip {
            Strip::Part(index) => self.parts.get(index).copied().unwrap_or_default(),
            Strip::Metronome => StripMix { volume: self.metronome, pan: DEFAULT_PAN },
        }
    }
}

/// Loudness of a volume setting, 1.0 at the default. This is the MIDI volume curve, so the
/// built-in sounds and a SoundFont follow a slider alike.
pub fn volume_gain(volume: u8) -> f32 {
    (f32::from(volume.min(127)) / f32::from(DEFAULT_VOLUME)).powi(2)
}

/// Left and right gains of a strip, both 1.0 at the defaults.
pub(crate) fn stereo_gains(mix: StripMix) -> (f32, f32) {
    let side = f32::from(mix.pan.min(127)) - f32::from(DEFAULT_PAN);
    let side = (side / if side < 0.0 { 64.0 } else { 63.0 }).clamp(-1.0, 1.0);
    let angle = (side + 1.0) * std::f32::consts::FRAC_PI_4;
    let gain = volume_gain(mix.volume) * std::f32::consts::SQRT_2;
    (gain * angle.cos(), gain * angle.sin())
}

pub(crate) type SharedMix = Arc<Mutex<MixLevels>>;

/// Sound made one left and right pair at a time.
pub(crate) trait Frames {
    fn next_frame(&mut self) -> Option<(f32, f32)>;
    fn position(&self) -> u64;
    fn total(&self) -> u64;
}

/// Hands frames to `rodio`, which wants the two sides one after the other.
pub(crate) struct Stereo<F> {
    frames: F,
    right: Option<f32>,
}

impl<F> Stereo<F> {
    pub(crate) fn new(frames: F) -> Self {
        Self { frames, right: None }
    }

    #[cfg(test)]
    pub(crate) fn frames_total(&self) -> usize
    where
        F: Frames,
    {
        self.frames.total() as usize
    }
}

impl<F: Frames> Iterator for Stereo<F> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if let Some(right) = self.right.take() {
            return Some(right);
        }
        let (left, right) = self.frames.next_frame()?;
        self.right = Some(right.clamp(-1.0, 1.0));
        Some(left.clamp(-1.0, 1.0))
    }
}

impl<F: Frames> Source for Stereo<F> {
    fn current_frame_len(&self) -> Option<usize> {
        let left = self.frames.total() - self.frames.position();
        Some(left as usize * 2 + usize::from(self.right.is_some()))
    }

    fn channels(&self) -> u16 {
        2
    }

    fn sample_rate(&self) -> u32 {
        crate::SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f64(self.frames.total() as f64 / f64::from(crate::SAMPLE_RATE)))
    }
}
