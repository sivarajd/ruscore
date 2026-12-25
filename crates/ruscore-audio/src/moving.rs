//! Follows the volume changes and pitch bends of a performance.

use crate::SAMPLE_RATE;
use ruscore_core::moves::Move;

pub(crate) struct PartMoves {
    moves: Vec<Move>,
    next: usize,
    now: Vec<Move>,
}

impl PartMoves {
    /// `moves` in order of time.
    pub(crate) fn new(moves: Vec<Move>) -> Self {
        let parts = moves.iter().map(|m| m.part + 1).max().unwrap_or(0);
        Self { moves, next: 0, now: (0..parts).map(Move::plain).collect() }
    }

    pub(crate) fn go_to(&mut self, frame: u64) {
        let secs = frame as f64 / f64::from(SAMPLE_RATE);
        while let Some(next) = self.moves.get(self.next).filter(|m| m.secs <= secs) {
            self.now[next.part] = *next;
            self.next += 1;
        }
    }

    pub(crate) fn of(&self, part: usize) -> Move {
        self.now.get(part).copied().unwrap_or_else(|| Move::plain(part))
    }
}

/// The volume of a mixer strip while its part plays like `now`.
pub(crate) fn moved_volume(volume: u8, now: &Move) -> u8 {
    (f32::from(volume) * now.volume).round().clamp(0.0, 127.0) as u8
}
