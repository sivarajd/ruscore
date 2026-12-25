//! One sounding note.

use crate::noise::{Noise, LOOP};
use crate::section::{Crowd, Section};
use crate::tone::{Tone, BANDS, CURVE_STEP, PARTIALS, SILENT, STEPS, TIMES};
use crate::{random, BLOCK, RATE, SAMPLE_RATE};
use std::f32::consts::TAU;

/// Partials handled together, so that the compiler can use vector instructions.
const LANES: usize = 8;
type Lane = [f32; LANES];
/// A partial or noise band below this level is left out.
const FAINT: f32 = 3e-6;
const FAINT_NOISE: f32 = 1e-5;
/// Frames after the start for which levels are renewed every block, and blocks per renewal later.
const ATTACK: usize = 6400;
const HELD_BLOCKS: usize = 4;
/// Frames in which a voice fades when another note needs its place.
const FADE: usize = 256;

/// What a voice is told when its note starts.
pub struct Start {
    pub channel: usize,
    pub key: u8,
    pub hz: f32,
    pub level: f32,
    /// How much goes to the reverb.
    pub send: f32,
    /// Plays to its end whatever happens to the key.
    pub is_drum: bool,
    pub section: Option<Section>,
    pub seed: u32,
}

/// Sound of a block: left, right, and to the reverb.
pub type Block = [[f32; BLOCK]; 3];
pub const SILENCE: Block = [[0.0; BLOCK]; 3];

pub struct Voice {
    pub active: bool,
    pub channel: usize,
    pub key: u8,
    /// Whether the key is down.
    pub held: bool,
    /// Whether the key is up and only the pedal holds the note.
    pub pedalled: bool,
    /// When it started, counted in notes.
    pub order: u64,
    is_drum: bool,
    in_section: bool,
    hz: f32,
    /// Times the pitch it started with.
    bend: f32,
    level: f32,
    send: f32,
    seed: u32,
    tone: Tone,
    crowd: Crowd,
    /// Frames made so far, and the frame at which the note was released.
    made: usize,
    released: Option<usize>,
    /// Blocks until levels are renewed.
    renew_in: usize,
    noise_at: usize,

    // The partials: a turning pointer each, how far it turns per frame, and its level.
    sin: [f32; PARTIALS],
    cos: [f32; PARTIALS],
    turn_sin: [f32; PARTIALS],
    turn_cos: [f32; PARTIALS],
    gain: [f32; PARTIALS],
    gain_step: [f32; PARTIALS],
    waver: [f32; PARTIALS],
    noise_gain: [f32; BANDS],
    noise_step: [f32; BANDS],

    block: Block,
    /// Frames of `block` already used.
    used: usize,
    power: f32,
    /// Frames left to live once its place is needed.
    fading: Option<usize>,
}

fn from_decibels(db: f32) -> f32 {
    if db <= SILENT {
        0.0
    } else {
        (db * 0.166_096_4).exp2()
    }
}

fn lane(all: &mut [f32], at: usize) -> &mut Lane {
    (&mut all[at..at + LANES]).try_into().expect("a lane")
}

fn sum(v: &Lane) -> f32 {
    (v[0] + v[4]) + (v[1] + v[5]) + (v[2] + v[6]) + (v[3] + v[7])
}

/// Turn all pointers of a lane by one frame.
#[inline(always)]
fn turn(sin: &mut Lane, cos: &mut Lane, turn_sin: &Lane, turn_cos: &Lane) {
    for q in 0..LANES {
        let s = sin[q] * turn_cos[q] + cos[q] * turn_sin[q];
        cos[q] = cos[q] * turn_cos[q] - sin[q] * turn_sin[q];
        sin[q] = s;
    }
}

impl Voice {
    pub const EMPTY: Self = Self {
        active: false,
        channel: 0,
        key: 0,
        held: false,
        pedalled: false,
        order: 0,
        is_drum: false,
        in_section: false,
        hz: 0.0,
        bend: 1.0,
        level: 0.0,
        send: 0.0,
        seed: 1,
        tone: Tone::EMPTY,
        crowd: Crowd::EMPTY,
        made: 0,
        released: None,
        renew_in: 0,
        noise_at: 0,
        sin: [0.0; PARTIALS],
        cos: [1.0; PARTIALS],
        turn_sin: [0.0; PARTIALS],
        turn_cos: [1.0; PARTIALS],
        gain: [0.0; PARTIALS],
        gain_step: [0.0; PARTIALS],
        waver: [0.0; PARTIALS],
        noise_gain: [0.0; BANDS],
        noise_step: [0.0; BANDS],
        block: SILENCE,
        used: BLOCK,
        power: 0.0,
        fading: None,
    };

    pub fn start(&mut self, start: &Start, tone: &Tone, order: u64) {
        self.active = true;
        self.channel = start.channel;
        self.key = start.key;
        self.held = !start.is_drum;
        self.pedalled = false;
        self.order = order;
        self.is_drum = start.is_drum;
        self.in_section = start.section.is_some();
        self.hz = start.hz;
        self.level = start.level;
        self.send = start.send;
        self.seed = start.seed;
        self.tone = *tone;
        if let Some(section) = start.section {
            self.crowd.begin(section, self.lanes(), start.hz, start.seed);
        }
        (self.made, self.released, self.renew_in) = (0, None, 0);
        self.noise_at = (start.seed as usize).wrapping_mul(7919) % LOOP;
        for k in 0..PARTIALS {
            let phase = if k < tone.partials { tone.phase[k] } else { 0.0 };
            (self.sin[k], self.cos[k]) = phase.sin_cos();
        }
        (self.turn_sin, self.turn_cos) = ([0.0; PARTIALS], [1.0; PARTIALS]);
        (self.gain, self.gain_step, self.waver) = ([0.0; PARTIALS], [0.0; PARTIALS], [0.0; PARTIALS]);
        (self.noise_gain, self.noise_step) = ([0.0; BANDS], [0.0; BANDS]);
        (self.used, self.power, self.fading) = (BLOCK, 0.0, None);
    }

    /// Partials in use, rounded up to whole lanes.
    fn lanes(&self) -> usize {
        self.tone.partials.next_multiple_of(LANES)
    }

    pub fn release(&mut self) {
        (self.held, self.pedalled) = (false, false);
        self.released = Some(self.made - (BLOCK - self.used));
        self.renew_in = 0;
    }

    /// Whether its place is already being freed.
    pub fn is_fading(&self) -> bool {
        self.fading.is_some()
    }

    pub fn fade_out(&mut self) {
        self.fading.get_or_insert(FADE);
    }

    /// How much the note would be missed. New notes come first, as they are still growing.
    pub fn importance(&self) -> f32 {
        if self.made < SAMPLE_RATE as usize / 10 { 1.0 + self.power } else { self.power }
    }

    /// Add this voice's next `frames` to `out`, from `at` on. `bend` multiplies its pitch.
    pub fn mix(&mut self, bend: f32, out: &mut Block, at: usize, frames: usize, noise: &Noise) {
        self.bend = bend;
        let mut done = 0;
        while done < frames {
            if self.used == BLOCK {
                if !self.make_block(noise) {
                    self.active = false;
                    return;
                }
                self.used = 0;
            }
            let n = (frames - done).min(BLOCK - self.used);
            for (out, made) in out.iter_mut().zip(&self.block) {
                let pairs = out[at + done..at + done + n].iter_mut().zip(&made[self.used..self.used + n]);
                if let Some(left) = self.fading {
                    for (j, (out, v)) in pairs.enumerate() {
                        *out += v * (left.saturating_sub(j) as f32 / FADE as f32);
                    }
                } else {
                    for (out, v) in pairs {
                        *out += v;
                    }
                }
            }
            self.used += n;
            done += n;
            if let Some(left) = &mut self.fading {
                *left = left.saturating_sub(n);
                if *left == 0 {
                    self.active = false;
                    return;
                }
            }
        }
    }

    /// False when the note is over.
    fn make_block(&mut self, noise: &Noise) -> bool {
        if self.renew_in == 0 {
            // Attacks and releases are followed closely; a held note moves slowly.
            self.renew_in = if self.made < ATTACK { 1 } else { HELD_BLOCKS };
            if !self.renew_levels(self.renew_in * BLOCK) {
                return false;
            }
        }
        self.renew_in -= 1;
        let [mut a, mut b] = [[0.0; BLOCK]; 2];
        if self.in_section {
            self.crowd.advance(self.lanes(), (self.made as f32 / RATE / 0.4).min(1.0));
            self.add_section(&mut a, &mut b);
            self.add_noise(noise, 0, &mut a);
            // The same gains again, for noise that differs between the sides.
            self.add_noise(noise, LOOP / 2, &mut b);
        } else {
            self.add_partials(&mut a, &mut b);
            self.add_noise(noise, 0, &mut a);
        }
        for (gain, step) in self.noise_gain.iter_mut().zip(&self.noise_step) {
            *gain += step * BLOCK as f32;
        }

        let [left, right, send] = &mut self.block;
        let width = self.tone.width * 0.8;
        let mut power = 0.0;
        for j in 0..BLOCK {
            let middle;
            (left[j], right[j], middle) = if self.in_section {
                (a[j], b[j], (a[j] + b[j]) * 0.5)
            } else {
                (a[j] + b[j] * width, a[j] - b[j] * width, a[j])
            };
            send[j] = middle * self.send;
            power += left[j] * left[j] + right[j] * right[j];
        }
        self.power = power / BLOCK as f32;
        self.made += BLOCK;
        true
    }

    /// Set out for the levels the note has `frames` later. False when it has died away.
    fn renew_levels(&mut self, frames: usize) -> bool {
        let first = self.made == 0;
        let end = TIMES[STEPS - 1];
        let now = (self.made + frames) as f64 / f64::from(SAMPLE_RATE);
        if self.is_drum && now > end {
            return false;
        }
        let sustained = self.tone.is_sustained();
        // A steady sound that outlasts its data moves back and forth over the end of it; others go
        // on fading.
        let (at, mut fade) = if now < end {
            (now, 0.0)
        } else if sustained {
            let q = (now - end) % 3.0;
            (if q < 1.5 { end - q } else { end - 3.0 + q }, 0.0)
        } else {
            (end, self.tone.tail * (now - end) as f32)
        };
        if let Some(released) = self.released {
            let seconds = (self.made + frames).saturating_sub(released) as f32 / RATE;
            fade -= 30.0 * seconds / self.tone.release.max(0.03);
        }
        if fade < -66.0 {
            return false;
        }

        let i = TIMES.iter().rposition(|t| *t <= at).unwrap_or(0).min(STEPS - 2);
        let share = ((at - TIMES[i]) / (TIMES[i + 1] - TIMES[i])) as f32;
        let level = |steps: &[f32; STEPS]| steps[i] + (steps[i + 1] - steps[i]) * share;

        let curve_at = (at * f64::from(SAMPLE_RATE) / CURVE_STEP as f64) as f32 - 0.5;
        let (cents, louder) = if self.in_section {
            (self.tone.cents.mean(), 0.0)
        } else if self.tone.loudness.is_empty() {
            (self.tone.cents.at(curve_at), 0.0)
        } else {
            (self.tone.cents.at(curve_at), self.tone.loudness.at_or_last(curve_at))
        };
        let turn = self.hz * self.bend * (cents / 1200.0).exp2() * TAU / RATE;

        let (keep, change) = if frames == BLOCK { (0.988, 0.268) } else { (0.953, 0.525) };
        let wavers = !self.in_section && sustained && now > 0.12;
        let mut loudest = 0.0_f32;
        for k in 0..self.tone.partials {
            let chance = random(&mut self.seed) * 2.0 - 1.0;
            self.waver[k] = self.waver[k] * keep + chance * change;
            let waver = if wavers { self.waver[k] * self.tone.wobble[k] } else { 0.0 };
            let steps = &self.tone.level[k];
            let angle = turn * self.tone.ratio[k];
            // Leave out what is too high to be played.
            let gain =
                if angle > 2.7 { 0.0 } else { from_decibels(level(steps) + fade + louder + waver) * self.level };
            loudest = loudest.max(gain);
            if first {
                self.gain[k] = from_decibels(steps[0]) * self.level;
            }
            self.gain_step[k] = (gain - self.gain[k]) / frames as f32;
            (self.turn_sin[k], self.turn_cos[k]) = angle.sin_cos();
            // Keep rounding errors from adding up.
            let length = self.sin[k] * self.sin[k] + self.cos[k] * self.cos[k];
            self.sin[k] *= 1.5 - 0.5 * length;
            self.cos[k] *= 1.5 - 0.5 * length;
        }
        for (b, steps) in self.tone.noise.iter().enumerate() {
            if first {
                self.noise_gain[b] = from_decibels(steps[0]) * self.level;
            }
            self.noise_step[b] = (from_decibels(level(steps) + fade) * self.level - self.noise_gain[b]) / frames as f32;
        }
        let over = self.released.is_some() && loudest < 1e-5 && self.noise_gain.iter().all(|g| *g < 1e-5);
        first || self.is_drum || !over
    }

    /// A solo instrument, as the middle and the difference between the sides.
    fn add_partials(&mut self, middle: &mut [f32; BLOCK], side: &mut [f32; BLOCK]) {
        for at in (0..self.lanes()).step_by(LANES) {
            let (sin, cos) = (lane(&mut self.sin, at), lane(&mut self.cos, at));
            let gain = lane(&mut self.gain, at);
            let step = *lane(&mut self.gain_step, at);
            if gain.iter().zip(&step).all(|(g, d)| *g < FAINT && d.abs() < 1e-9) {
                continue;
            }
            let (turn_sin, turn_cos) = (*lane(&mut self.turn_sin, at), *lane(&mut self.turn_cos, at));
            for j in 0..BLOCK {
                let mut y = [0.0; LANES];
                for q in 0..LANES {
                    y[q] = sin[q] * gain[q];
                    gain[q] += step[q];
                }
                turn(sin, cos, &turn_sin, &turn_cos);
                let (one, other) = (y[0] + y[3] + y[4] + y[7], y[1] + y[2] + y[5] + y[6]);
                middle[j] += one + other;
                side[j] += one - other;
            }
        }
    }

    /// A section, as left and right.
    fn add_section(&mut self, left: &mut [f32; BLOCK], right: &mut [f32; BLOCK]) {
        for at in (0..self.lanes()).step_by(LANES) {
            let (mut sin, mut cos) = (*lane(&mut self.sin, at), *lane(&mut self.cos, at));
            let mut gain = *lane(&mut self.gain, at);
            let step = *lane(&mut self.gain_step, at);
            let mut players = self.crowd.now.each_mut().map(|sums| *lane(sums, at));
            let players_step = self.crowd.step.each_mut().map(|steps| *lane(steps, at));
            if gain.iter().zip(&step).any(|(g, d)| *g > FAINT || *d > 1e-9) {
                let (turn_sin, turn_cos) = (*lane(&mut self.turn_sin, at), *lane(&mut self.turn_cos, at));
                for j in 0..BLOCK {
                    let (mut x, mut y) = ([0.0; LANES], [0.0; LANES]);
                    for q in 0..LANES {
                        x[q] = gain[q] * (sin[q] * players[0][q] + cos[q] * players[1][q]);
                        y[q] = gain[q] * (sin[q] * players[2][q] + cos[q] * players[3][q]);
                        gain[q] += step[q];
                    }
                    turn(&mut sin, &mut cos, &turn_sin, &turn_cos);
                    for (sums, steps) in players.iter_mut().zip(&players_step) {
                        for q in 0..LANES {
                            sums[q] += steps[q];
                        }
                    }
                    left[j] += sum(&x);
                    right[j] += sum(&y);
                }
            } else {
                for q in 0..LANES {
                    gain[q] += step[q] * BLOCK as f32;
                    for (sums, steps) in players.iter_mut().zip(&players_step) {
                        sums[q] += steps[q] * BLOCK as f32;
                    }
                }
            }
            (*lane(&mut self.sin, at), *lane(&mut self.cos, at), *lane(&mut self.gain, at)) = (sin, cos, gain);
            for (sums, new) in self.crowd.now.iter_mut().zip(players) {
                *lane(sums, at) = new;
            }
        }
    }

    fn add_noise(&self, noise: &Noise, offset: usize, out: &mut [f32; BLOCK]) {
        for (band, (gain, step)) in self.noise_gain.iter().zip(&self.noise_step).enumerate() {
            if gain.max(gain + step * BLOCK as f32) < FAINT_NOISE {
                continue;
            }
            let from = noise.block(band, self.noise_at + self.made + offset);
            for j in 0..BLOCK {
                out[j] += from[j] * (gain + step * j as f32);
            }
        }
    }
}
