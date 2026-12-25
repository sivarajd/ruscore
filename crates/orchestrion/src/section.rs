//! A note played by a group, such as the strings of an orchestra.
//!
//! Each player has their own tuning, vibrato and seat. Instead of making every player's sound, the
//! turns of all players are added up for each harmonic. That sum changes slowly, so it is renewed
//! only every second block and costs little more than a single player.

use crate::tone::PARTIALS;
use crate::{random, BLOCK, RATE};
use std::f32::consts::TAU;

/// Players at most.
const PLAYERS: usize = 16;
const RENEW: usize = 2 * BLOCK;
/// Strokes per second of a tremolo.
const TREMOLO: f32 = 11.6;

type Players = [f32; PLAYERS];
type Partials = [f32; PARTIALS];

/// How much the players of a section differ.
#[derive(Clone, Copy)]
pub struct Section {
    players: usize,
    /// Spread of tuning and depth of vibrato, in cents.
    tuning: f32,
    vibrato: f32,
    /// Milliseconds between the ears, for a player at the side.
    gap: f32,
    /// Width of the seating, 0 to 1.
    seats: f32,
    tremolo: bool,
}

impl Section {
    /// The section that plays a General MIDI program, if it is not a solo instrument.
    pub fn of(program: u8) -> Option<Self> {
        let strings = Self { players: 16, tuning: 14.0, vibrato: 18.0, gap: 5.0, seats: 1.0, tremolo: false };
        match program {
            44 => Some(Self { tremolo: true, ..strings }),
            48..=53 => Some(strings),
            61 => Some(Self { players: 5, tuning: 6.0, vibrato: 4.0, gap: 0.0, seats: 0.6, tremolo: false }),
            _ => None,
        }
    }
}

/// A turn in the plane as cosine and sine, for all players.
#[derive(Clone, Copy)]
struct Turns {
    cos: Players,
    sin: Players,
}

impl Turns {
    const NONE: Self = Self { cos: [1.0; PLAYERS], sin: [0.0; PLAYERS] };

    fn then(&self, other: &Self) -> Self {
        let mut out = Self::NONE;
        for i in 0..PLAYERS {
            out.cos[i] = self.cos[i] * other.cos[i] - self.sin[i] * other.sin[i];
            out.sin[i] = self.cos[i] * other.sin[i] + self.sin[i] * other.cos[i];
        }
        out
    }

    fn weighted(&self, weight: &Players) -> (f32, f32) {
        (dot(&self.cos, weight), dot(&self.sin, weight))
    }
}

fn dot(a: &Players, b: &Players) -> f32 {
    let mut lanes = [0.0; PLAYERS / 2];
    for i in 0..PLAYERS / 2 {
        lanes[i] = a[i] * b[i] + a[i + PLAYERS / 2] * b[i + PLAYERS / 2];
    }
    lanes.iter().sum()
}

/// The players of one note.
pub struct Crowd {
    tremolo: bool,
    pitch: f32,
    seed: u32,
    cents: Players,
    vibrato: Players,
    vibrato_rate: Players,
    vibrato_phase: Players,
    drift: Players,
    /// How far each player is ahead of the written pitch, as a phase.
    ahead: Players,
    stroke: Players,
    /// How much later the right ear hears a player.
    late: Turns,
    left: Players,
    right: Players,
    start: [Turns; PARTIALS],
    renew: bool,
    /// The sum of all players for each harmonic: a cosine and a sine part, left and then right.
    pub now: [Partials; 4],
    pub step: [Partials; 4],
}

impl Crowd {
    pub const EMPTY: Self = Self {
        tremolo: false,
        pitch: 0.0,
        seed: 1,
        cents: [0.0; PLAYERS],
        vibrato: [0.0; PLAYERS],
        vibrato_rate: [0.0; PLAYERS],
        vibrato_phase: [0.0; PLAYERS],
        drift: [0.0; PLAYERS],
        ahead: [0.0; PLAYERS],
        stroke: [0.0; PLAYERS],
        late: Turns::NONE,
        left: [0.0; PLAYERS],
        right: [0.0; PLAYERS],
        start: [Turns::NONE; PARTIALS],
        renew: true,
        now: [[0.0; PARTIALS]; 4],
        step: [[0.0; PARTIALS]; 4],
    };

    pub fn begin(&mut self, section: Section, partials: usize, pitch: f32, seed: u32) {
        let mut seed = seed;
        let mut chance = || random(&mut seed);
        self.pitch = pitch;
        self.tremolo = section.tremolo;
        (self.left, self.right, self.drift) = ([0.0; PLAYERS], [0.0; PLAYERS], [0.0; PLAYERS]);
        let players = section.players as f32;
        for i in 0..section.players {
            let seat = ((i as f32 + chance()) / players * 2.0 - 1.0) * section.seats;
            let level = (2.0 / players).sqrt();
            let (sin, cos) = (TAU / 8.0 * (1.0 + seat * 0.9)).sin_cos();
            (self.left[i], self.right[i]) = (cos * level, sin * level);
            self.cents[i] = (chance() + chance() + chance() - 1.5) * 2.0 * section.tuning;
            self.vibrato[i] = section.vibrato * (0.6 + 0.8 * chance());
            self.vibrato_rate[i] = 4.8 + 1.8 * chance();
            self.vibrato_phase[i] = chance() * TAU;
            self.ahead[i] = chance() * TAU;
            let late = (chance() * 2.0 - 1.0) * section.gap * 0.001;
            (self.late.sin[i], self.late.cos[i]) = (late * TAU * pitch).sin_cos();
        }
        for turns in &mut self.start[..partials] {
            for i in 0..PLAYERS {
                (turns.sin[i], turns.cos[i]) = (chance() * TAU).sin_cos();
            }
        }
        for stroke in &mut self.stroke {
            *stroke = (chance() - 0.5) * TAU * 0.6;
        }
        self.seed = seed;

        // The first sums are reached at once.
        (self.now, self.renew) = ([[0.0; PARTIALS]; 4], true);
        self.advance(partials, 0.0);
        for (now, step) in self.now.iter_mut().zip(&mut self.step) {
            for (now, step) in now.iter_mut().zip(step) {
                (*now, *step) = (*step * RENEW as f32, 0.0);
            }
        }
        self.renew = true;
    }

    /// Prepare `step` for the next block. `vibrato` is its depth, 0 to 1.
    pub fn advance(&mut self, partials: usize, vibrato: f32) {
        self.renew = !self.renew;
        if self.renew {
            return;
        }
        let seconds = RENEW as f32 / RATE;
        let mut ahead = Turns::NONE;
        let (mut left, mut right) = (self.left, self.right);
        for i in 0..PLAYERS {
            self.drift[i] = self.drift[i] * 0.996 + (random(&mut self.seed) - 0.5) * 0.62;
            self.vibrato_phase[i] = (self.vibrato_phase[i] + TAU * self.vibrato_rate[i] * seconds) % TAU;
            let cents = self.cents[i] + self.vibrato[i] * vibrato * self.vibrato_phase[i].sin() + self.drift[i];
            let hz = self.pitch * ((cents / 1200.0).exp2() - 1.0);
            self.ahead[i] = (self.ahead[i] + TAU * hz * seconds) % TAU;
            (ahead.sin[i], ahead.cos[i]) = self.ahead[i].sin_cos();
            if self.tremolo {
                self.stroke[i] = (self.stroke[i] + TAU * TREMOLO * (1.0 + self.cents[i] * 0.001) * seconds) % TAU;
                let level = 0.896 * (1.0 + 0.7 * self.stroke[i].sin());
                left[i] *= level;
                right[i] *= level;
            }
        }
        // The k-th harmonic turns k times as far.
        let (mut turn, mut late) = (Turns::NONE, Turns::NONE);
        for k in 0..partials {
            turn = turn.then(&ahead);
            late = late.then(&self.late);
            let here = turn.then(&self.start[k]);
            let (a, b) = here.weighted(&left);
            let (c, d) = here.then(&late).weighted(&right);
            for (q, sum) in [a, b, c, d].into_iter().enumerate() {
                self.step[q][k] = (sum - self.now[q][k]) / RENEW as f32;
            }
        }
    }
}
