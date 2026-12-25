//! Turning notes into sound.

use crate::bank::{Bank, Workspace};
use crate::limiter::Limiter;
use crate::reverb::Reverb;
use crate::section::Section;
use crate::voice::{Block, Start, Voice, SILENCE};
use crate::BLOCK;
use std::sync::Arc;

/// Notes sounding at once at most. Beyond that, the quietest one makes room.
pub const MAX_VOICES: usize = 128;
/// Voices that may still be fading out for others.
const SPARE: usize = 32;
/// The pitch of drums is in their sound data, relative to this.
const DRUM_HZ: f32 = 100.0;
/// Share of the way to a new volume or pan covered in a block, some ten milliseconds in all.
const GLIDE: f32 = 0.15;
const DEFAULT_VOLUME: u8 = 100;
const CENTRE: u8 = 64;

/// What a channel plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    /// A General MIDI instrument, counted from 0 to 127.
    Melodic(u8),
    /// The General MIDI drums, one for each key.
    Drums,
}

struct Channel {
    program: Program,
    volume: u8,
    expression: u8,
    pan: u8,
    /// Times the pitch of its notes.
    bend: f32,
    pedal: bool,
    /// Levels of the left and right side at the start of the block, and for the next one.
    gains: [f32; 2],
    next_gains: [f32; 2],
    sounding: bool,
    block: Block,
}

impl Channel {
    fn new() -> Self {
        let mut channel = Self {
            program: Program::Melodic(0),
            volume: DEFAULT_VOLUME,
            expression: 127,
            pan: CENTRE,
            bend: 1.0,
            pedal: false,
            gains: [0.0; 2],
            next_gains: [0.0; 2],
            sounding: false,
            block: SILENCE,
        };
        channel.settle();
        channel
    }

    /// Levels as MIDI defines them, both 1 for the default volume in the centre.
    fn wanted_gains(&self) -> [f32; 2] {
        let volume = f32::from(self.volume) / f32::from(DEFAULT_VOLUME) * f32::from(self.expression) / 127.0;
        let volume = volume.powi(2) * std::f32::consts::SQRT_2;
        let side = f32::from(self.pan) - f32::from(CENTRE);
        let side = side / if side < 0.0 { 64.0 } else { 63.0 };
        let (right, left) = ((side + 1.0) * std::f32::consts::FRAC_PI_4).sin_cos();
        [volume * left, volume * right]
    }

    /// Take on the wanted levels at once.
    fn settle(&mut self) {
        self.gains = self.wanted_gains();
        self.next_gains = self.gains;
    }

    fn start_block(&mut self) {
        if !self.sounding {
            self.settle();
            return;
        }
        self.gains = self.next_gains;
        let wanted = self.wanted_gains();
        for (next, wanted) in self.next_gains.iter_mut().zip(wanted) {
            *next += (wanted - *next) * GLIDE;
        }
    }
}

/// Plays notes on any number of channels.
///
/// Only [`Synth::new`] allocates memory; everything else can be called on an audio thread.
/// Channels that do not exist and keys above 127 are ignored.
pub struct Synth {
    bank: Arc<Bank>,
    channels: Vec<Channel>,
    voices: Vec<Voice>,
    workspace: Box<Workspace>,
    reverb: Reverb,
    limiter: Limiter,
    notes: u64,
    /// Frames made of the current block.
    at: usize,
}

impl Synth {
    /// Frames between [`Synth::note_on`] and the note coming out, for the limiter to look ahead.
    pub const LATENCY: usize = 2 * BLOCK;

    pub fn new(bank: Arc<Bank>, channels: usize) -> Self {
        Self {
            bank,
            channels: (0..channels).map(|_| Channel::new()).collect(),
            voices: (0..MAX_VOICES + SPARE).map(|_| Voice::EMPTY).collect(),
            workspace: Workspace::new(),
            reverb: Reverb::new(),
            limiter: Limiter::new(),
            notes: 0,
            at: 0,
        }
    }

    /// Change what later notes of a channel sound like. Every channel starts as a grand piano.
    pub fn set_program(&mut self, channel: usize, program: Program) {
        if let Some(channel) = self.channels.get_mut(channel) {
            channel.program = match program {
                Program::Melodic(n) => Program::Melodic(n.min(127)),
                Program::Drums => Program::Drums,
            };
        }
    }

    /// Volume from 0 to 127, 100 at the start. Also changes what is playing.
    pub fn set_volume(&mut self, channel: usize, volume: u8) {
        if let Some(channel) = self.channels.get_mut(channel) {
            channel.volume = volume.min(127);
        }
    }

    /// Expression from 0 to 127, the start: a player's changes within the volume.
    pub fn set_expression(&mut self, channel: usize, expression: u8) {
        if let Some(channel) = self.channels.get_mut(channel) {
            channel.expression = expression.min(127);
        }
    }

    /// Bend all notes of a channel by so many cents, also those sounding. Drums stay as they are.
    pub fn set_bend(&mut self, channel: usize, cents: f32) {
        if let Some(channel) = self.channels.get_mut(channel).filter(|_| cents.is_finite()) {
            channel.bend = (cents.clamp(-4800.0, 4800.0) / 1200.0).exp2();
        }
    }

    /// Pan from 0, left, over 64 to 127, right. Also changes what is playing.
    pub fn set_pan(&mut self, channel: usize, pan: u8) {
        if let Some(channel) = self.channels.get_mut(channel) {
            channel.pan = pan.min(127);
        }
    }

    /// Start a note. As in MIDI, a velocity of 0 ends it instead.
    pub fn note_on(&mut self, channel: usize, key: u8, velocity: u8) {
        if velocity == 0 {
            return self.note_off(channel, key);
        }
        let Some(program) = self.channels.get(channel).map(|c| c.program) else { return };
        if key > 127 {
            return;
        }
        let velocity = velocity.min(127);
        let (hz, level, send, section) = match program {
            Program::Drums => {
                if !self.bank.drum(key, &mut self.workspace) {
                    return;
                }
                (DRUM_HZ, (f32::from(velocity) / 100.0).powi(2), self.bank.drum_send(), None)
            }
            Program::Melodic(program) => {
                self.bank.melodic(program, key, velocity, &mut self.workspace);
                let hz = 440.0 * ((f32::from(key) - 69.0) / 12.0).exp2();
                (hz, 1.0, self.bank.melodic_send(program), Section::of(program))
            }
        };
        self.notes += 1;
        // Never 0, and different for each note.
        let seed = (self.notes as u32).wrapping_mul(2_654_435_761) | 1;
        let is_drum = program == Program::Drums;
        let start = Start { channel, key, hz, level, send, is_drum, section, seed };
        let place = self.free_place();
        self.voices[place].start(&start, &self.workspace.tone, self.notes);
        let channel = &mut self.channels[channel];
        if !channel.sounding {
            channel.settle();
            channel.sounding = true;
        }
    }

    /// A voice to use, after making sure that not too many sound at once.
    fn free_place(&mut self) -> usize {
        let channels = &self.channels;
        let importance = |v: &Voice| {
            let [left, right] = channels[v.channel].gains;
            v.importance() * (left * left + right * right)
        };
        let least = |fading: bool| {
            let voices = self.voices.iter().enumerate().filter(|(_, v)| v.active && v.is_fading() == fading);
            voices.min_by(|a, b| importance(a.1).total_cmp(&importance(b.1))).map(|(i, _)| i)
        };
        let sounding = self.voices.iter().filter(|v| v.active && !v.is_fading()).count();
        let quietest = if sounding >= MAX_VOICES { least(false) } else { None };
        let place = self.voices.iter().position(|v| !v.active).or_else(|| least(true)).or(quietest).unwrap_or(0);
        if let Some(quietest) = quietest.filter(|i| *i != place) {
            self.voices[quietest].fade_out();
        }
        place
    }

    /// Release a key. If the same key was started more than once, this ends the oldest note.
    pub fn note_off(&mut self, channel: usize, key: u8) {
        let Some(pedal) = self.channels.get(channel).map(|c| c.pedal) else { return };
        let held = self.voices.iter_mut().filter(|v| v.active && v.held && v.channel == channel && v.key == key);
        if let Some(voice) = held.min_by_key(|v| v.order) {
            if pedal {
                (voice.held, voice.pedalled) = (false, true);
            } else {
                voice.release();
            }
        }
    }

    /// Press or lift the sustain pedal, which holds released notes until it is lifted.
    pub fn set_pedal(&mut self, channel: usize, down: bool) {
        let Some(state) = self.channels.get_mut(channel) else { return };
        state.pedal = down;
        if !down {
            for voice in self.voices.iter_mut().filter(|v| v.active && v.pedalled && v.channel == channel) {
                voice.release();
            }
        }
    }

    /// Lift all pedals and release all keys. The notes die away as usual.
    pub fn release_all(&mut self) {
        for channel in &mut self.channels {
            channel.pedal = false;
        }
        for voice in self.voices.iter_mut().filter(|v| v.active && (v.held || v.pedalled)) {
            voice.release();
        }
    }

    /// Stop everything at once, with the reverb. Programs, volumes and pans stay.
    pub fn silence(&mut self) {
        for channel in &mut self.channels {
            (channel.pedal, channel.sounding) = (false, false);
        }
        for voice in &mut self.voices {
            voice.active = false;
        }
        self.reverb.clear();
        self.limiter = Limiter::new();
    }

    /// Notes still sounding, including those that are dying away.
    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    /// Write the next frames of sound over `left` and `right`. If one is longer, the rest of it
    /// becomes silent.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        left[frames..].fill(0.0);
        right[frames..].fill(0.0);
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(BLOCK - self.at);
            self.render_part(&mut left[done..done + n], &mut right[done..done + n]);
            done += n;
        }
    }

    /// Frames that all lie in the current block.
    fn render_part(&mut self, left: &mut [f32], right: &mut [f32]) {
        let (at, frames) = (self.at, left.len());
        if at == 0 {
            for channel in &mut self.channels {
                channel.start_block();
            }
        }
        for channel in self.channels.iter_mut().filter(|c| c.sounding) {
            channel.sounding = false;
            for side in &mut channel.block {
                side[at..at + frames].fill(0.0);
            }
        }
        for voice in self.voices.iter_mut().filter(|v| v.active) {
            let channel = &mut self.channels[voice.channel];
            channel.sounding = true;
            let bend = if channel.program == Program::Drums { 1.0 } else { channel.bend };
            voice.mix(bend, &mut channel.block, at, frames, &self.bank.noise);
        }

        let [mut dry_left, mut dry_right, mut send] = SILENCE;
        for channel in self.channels.iter().filter(|c| c.sounding) {
            let [from_left, from_right] = channel.gains;
            let [to_left, to_right] = channel.next_gains;
            for j in at..at + frames {
                let share = j as f32 / BLOCK as f32;
                let l = from_left + (to_left - from_left) * share;
                let r = from_right + (to_right - from_right) * share;
                dry_left[j] += channel.block[0][j] * l;
                dry_right[j] += channel.block[1][j] * r;
                send[j] += channel.block[2][j] * ((l * l + r * r) * 0.5).sqrt();
            }
        }
        for (j, (left, right)) in (at..).zip(left.iter_mut().zip(right)) {
            let (wet_left, wet_right) = self.reverb.next(send[j]);
            (*left, *right) = self.limiter.next(dry_left[j] + wet_left, dry_right[j] + wet_right);
        }
        self.at = (at + frames) % BLOCK;
    }
}
