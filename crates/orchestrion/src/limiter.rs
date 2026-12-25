//! Turns the sound down just before a peak that would distort, and slowly back up.

use crate::BLOCK;

/// The highest level that comes out.
pub const CEILING: f32 = 0.97;
/// Share of the way back to full level covered in a block, a few hundred milliseconds in all.
const RECOVERY: f32 = 0.007;

type Pair = [[f32; BLOCK]; 2];

/// Frames come out two blocks after they go in.
pub struct Limiter {
    incoming: Pair,
    waiting: Pair,
    outgoing: Pair,
    /// What `waiting` has to be multiplied by to stay below the ceiling.
    need: f32,
    gain: f32,
    at: usize,
}

impl Limiter {
    pub fn new() -> Self {
        let silent = [[0.0; BLOCK]; 2];
        Self { incoming: silent, waiting: silent, outgoing: silent, need: 1.0, gain: 1.0, at: 0 }
    }

    pub fn next(&mut self, left: f32, right: f32) -> (f32, f32) {
        let out = (self.outgoing[0][self.at], self.outgoing[1][self.at]);
        (self.incoming[0][self.at], self.incoming[1][self.at]) = (left, right);
        self.at += 1;
        if self.at == BLOCK {
            self.at = 0;
            self.turn();
        }
        out
    }

    fn turn(&mut self) {
        let peak = self.incoming.iter().flatten().fold(0.0_f32, |most, v| most.max(v.abs()));
        let need = (CEILING / peak.max(1e-9)).min(1.0);
        let from = self.gain.min(self.need);
        self.gain = (from + RECOVERY * (1.0 - from)).min(self.need).min(need);
        self.need = need;
        for (out, side) in self.outgoing.iter_mut().zip(&self.waiting) {
            for (j, (out, v)) in out.iter_mut().zip(side).enumerate() {
                *out = v * (from + (self.gain - from) * (j as f32 / BLOCK as f32));
            }
        }
        self.waiting = self.incoming;
    }
}
