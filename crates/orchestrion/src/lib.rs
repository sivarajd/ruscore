//! A small General MIDI synthesizer that needs no SoundFont.
//!
//! ```
//! use orchestrion::{Bank, Program, Synth};
//!
//! let mut synth = Synth::new(Bank::built_in(), 1);
//! synth.set_program(0, Program::Melodic(56));
//! synth.note_on(0, 60, 100);
//! let (mut left, mut right) = ([0.0; 512], [0.0; 512]);
//! synth.render(&mut left, &mut right);
//! assert!(left.iter().any(|v| *v != 0.0));
//! ```
//!
//! Every note is a sum of sine waves and bands of noise. The sound data says how loud each of them
//! is over time, for every sixth key at three velocities; notes in between are blended.

#![forbid(unsafe_code)]

mod bank;
mod limiter;
mod noise;
mod reverb;
mod section;
mod synth;
#[cfg(all(test, feature = "built-in"))]
mod tests;
mod tone;
mod voice;

pub use bank::{Bank, BankError};
pub use synth::{Program, Synth, MAX_VOICES};

/// Frames per second of the sound that [`Synth::render`] makes.
pub const SAMPLE_RATE: u32 = 44_100;

/// Frames for which levels change in a straight line.
const BLOCK: usize = 64;
const RATE: f32 = SAMPLE_RATE as f32;

/// Quick random numbers; the state must not be 0.
fn random_bits(state: &mut u32) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state
}

/// A random number from 0 to 1.
fn random(state: &mut u32) -> f32 {
    random_bits(state) as f32 / u32::MAX as f32
}
