//! Loops of noise, one for each frequency band, shared by all notes.

use crate::tone::BANDS;
use crate::{random_bits, BLOCK, SAMPLE_RATE};
use std::f64::consts::{PI, TAU};

/// Frames in a loop.
pub const LOOP: usize = 65_536;

pub struct Noise(Vec<Vec<f32>>);

impl Noise {
    pub fn new() -> Self {
        let mut seed = 7;
        // Frequencies from 60 Hz to 18 kHz, in steps that sound equal.
        let edge = |band: usize| {
            let hz = 60.0 * (18_000.0_f64 / 60.0).powf(band as f64 / BANDS as f64);
            (hz / (f64::from(SAMPLE_RATE) / LOOP as f64)) as usize
        };
        Self((0..BANDS).map(|band| band_loop(edge(band)..edge(band + 1), &mut seed)).collect())
    }

    /// A block of a band, from any position.
    pub fn block(&self, band: usize, at: usize) -> &[f32; BLOCK] {
        let at = at % (LOOP - BLOCK);
        self.0[band][at..at + BLOCK].try_into().expect("a block")
    }
}

/// Noise with a level of 1 and only the given frequencies, in multiples of the loop's own.
fn band_loop(bins: std::ops::Range<usize>, seed: &mut u32) -> Vec<f32> {
    let (mut re, mut im) = (vec![0.0; LOOP], vec![0.0; LOOP]);
    let level = 1.0 / (bins.len() as f64 * 2.0).sqrt();
    for k in bins {
        let (sin, cos) = (f64::from(random_bits(seed)) / f64::from(u32::MAX) * TAU).sin_cos();
        (re[k], im[k]) = (level * cos, level * sin);
        (re[LOOP - k], im[LOOP - k]) = (re[k], -im[k]);
    }
    fourier(&mut re, &mut im);
    re.into_iter().map(|v| v as f32).collect()
}

/// The fast Fourier transform, for lengths that are a power of two.
fn fourier(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        let turns: Vec<(f64, f64)> = (0..half).map(|k| (-PI * k as f64 / half as f64).sin_cos()).collect();
        for start in (0..n).step_by(half * 2) {
            for (k, (sin, cos)) in turns.iter().enumerate() {
                let (a, b) = (start + k, start + k + half);
                let (x, y) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        half *= 2;
    }
}
