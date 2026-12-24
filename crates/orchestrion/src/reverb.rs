//! The room: a feedback delay network, as described by Jot and Chaigne in "Digital delay networks
//! for designing artificial reverberators" (1991).
//!
//! Sixteen delays of different lengths feed each other through a Hadamard matrix, which spreads
//! the sound evenly without adding any.

use crate::RATE;

const LINES: usize = 16;
/// Lengths in frames. Primes, so that echoes do not fall together.
const LENGTHS: [usize; LINES] =
    [1103, 1181, 1259, 1327, 1409, 1493, 1571, 1657, 1747, 1831, 1931, 2027, 2129, 2243, 2357, 2477];
/// Seconds in which the sound of the room falls by 60 decibels.
const DECAY: f32 = 0.82;
/// Delays that smear a sharp start.
const SMEAR: [usize; 3] = [142, 379, 607];
const SMEAR_GAIN: f32 = 0.6;
const LEVEL: f32 = 1.47;
/// Part of the sound that is the same on both sides.
const MIDDLE: f32 = 0.9;
/// Keeps numbers from becoming so small that processors handle them slowly.
const TINY: f32 = 1e-18;

struct Delay {
    past: Vec<f32>,
    at: usize,
}

impl Delay {
    fn new(length: usize) -> Self {
        Self { past: vec![0.0; length], at: 0 }
    }

    fn oldest(&self) -> f32 {
        self.past[self.at]
    }

    fn replace_oldest(&mut self, v: f32) {
        self.past[self.at] = v;
        self.at += 1;
        if self.at == self.past.len() {
            self.at = 0;
        }
    }
}

pub struct Reverb {
    smear: [Delay; SMEAR.len()],
    lines: [Delay; LINES],
    fall: [f32; LINES],
}

impl Reverb {
    pub fn new() -> Self {
        Self {
            smear: SMEAR.map(Delay::new),
            lines: LENGTHS.map(Delay::new),
            fall: LENGTHS.map(|n| 10_f32.powf(-3.0 * n as f32 / (DECAY * RATE))),
        }
    }

    pub fn clear(&mut self) {
        for delay in self.smear.iter_mut().chain(&mut self.lines) {
            delay.past.fill(0.0);
        }
    }

    pub fn next(&mut self, input: f32) -> (f32, f32) {
        let mut x = input + TINY;
        for delay in &mut self.smear {
            let old = delay.oldest();
            let new = x + old * SMEAR_GAIN;
            delay.replace_oldest(new);
            x = old - new * SMEAR_GAIN;
        }
        let mut v: [f32; LINES] = std::array::from_fn(|i| self.lines[i].oldest() * self.fall[i]);
        let sum = |pick: fn(usize) -> bool| (0..LINES).map(|i| if pick(i) { v[i] } else { -v[i] }).sum::<f32>();
        let middle = sum(|i| i & 1 == 0) * MIDDLE;
        let side = sum(|i| i & 2 == 0) * (1.0 - MIDDLE * MIDDLE).sqrt();

        let mut half = 1;
        while half < LINES {
            for i in (0..LINES).filter(|i| i & half == 0) {
                (v[i], v[i + half]) = (v[i] + v[i + half], v[i] - v[i + half]);
            }
            half *= 2;
        }
        for (i, line) in self.lines.iter_mut().enumerate() {
            let input = if i & 4 == 0 { x } else { -x };
            line.replace_oldest(v[i] * 0.25 + input * 0.25);
        }
        ((middle + side) * LEVEL, (middle - side) * LEVEL)
    }
}
