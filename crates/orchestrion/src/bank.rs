//! The sound data of all instruments.

use crate::noise::Noise;
use crate::section::Section;
use crate::tone::{Tone, BANDS, CURVE, PARTIALS, STEPS};
use std::borrow::Cow;
use std::sync::Arc;

const MAGIC: &[u8] = b"RSYN1";
const PROGRAMS: usize = 128;
/// Keys are stored from `FIRST_KEY` on, `KEY_STEP` apart, at three velocities.
const KEYS: usize = 14;
const FIRST_KEY: f32 = 24.0;
const KEY_STEP: f32 = 6.0;
const VELOCITIES: usize = 3;
/// The three velocities.
const SOFT: f32 = 45.0;
const MIDDLE: f32 = 80.0;
const VELOCITY_STEP: f32 = 35.0;

/// Why [`Bank::from_bytes`] did not accept its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BankError;

impl std::fmt::Display for BankError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not valid sound data")
    }
}

impl std::error::Error for BankError {}

/// The sounds of all instruments. Reading them takes a moment, so keep the bank and give each
/// [`Synth`](crate::Synth) a copy of the `Arc`.
pub struct Bank {
    data: Cow<'static, [u8]>,
    /// Where each melodic tone starts, by program, key and velocity.
    tones: Vec<usize>,
    /// Where each drum starts, by key.
    drums: Vec<Option<usize>>,
    /// How much of each program goes to the reverb, and of the drums at the end.
    sends: Vec<f32>,
    pub(crate) noise: Noise,
}

impl std::fmt::Debug for Bank {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bank({} bytes)", self.data.len())
    }
}

/// Bells and the like: their partials are not a harmonic series, so they cannot be blended
/// between keys.
fn is_free(program: u8) -> bool {
    matches!(program, 8..=15 | 47 | 108 | 112..=127)
}

/// Lengths at the start of a stored tone.
struct Header {
    partials: usize,
    harmonics: usize,
    cents: usize,
    loudness: usize,
}

impl Header {
    const SIZE: usize = 4;

    fn read(data: &[u8]) -> Self {
        let [partials, harmonics, cents, loudness] = [0, 1, 2, 3].map(|i| usize::from(data[i]));
        Self { partials, harmonics, cents, loudness }
    }

    fn is_valid(&self) -> bool {
        self.partials <= PARTIALS && self.harmonics <= self.partials && self.cents <= CURVE && self.loudness <= CURVE
    }

    /// Bytes of the whole tone.
    fn total(&self) -> usize {
        Self::SIZE + self.partials * (4 + STEPS) + BANDS * STEPS + self.cents + self.loudness + 3
    }
}

impl Bank {
    /// The sounds that come with this crate, measured from MuseScore General.
    #[cfg(feature = "built-in")]
    pub fn built_in() -> Arc<Self> {
        let data = include_bytes!("../data/sounds.bin");
        Arc::new(Self::new(Cow::Borrowed(data)).expect("the built-in sounds are valid"))
    }

    /// Sounds in the format of this crate's `data/sounds.bin`.
    pub fn from_bytes(data: Vec<u8>) -> Result<Arc<Self>, BankError> {
        Self::new(Cow::Owned(data)).map(Arc::new)
    }

    fn new(data: Cow<'static, [u8]>) -> Result<Self, BankError> {
        let sends_end = MAGIC.len() + (PROGRAMS + 1) * 4;
        if data.len() < sends_end || !data.starts_with(MAGIC) {
            return Err(BankError);
        }
        let sends = data[MAGIC.len()..sends_end].as_chunks().0.iter();
        let sends: Vec<f32> = sends.map(|b| f32::from_le_bytes(*b)).collect();
        if !sends.iter().all(|s| (0.0..=1.0).contains(s)) {
            return Err(BankError);
        }

        let mut at = sends_end;
        let skip_tone = |at: &mut usize| {
            let start = *at;
            let rest = data.get(start..).filter(|rest| rest.len() >= Header::SIZE).ok_or(BankError)?;
            let header = Header::read(rest);
            if !header.is_valid() || rest.len() < header.total() {
                return Err(BankError);
            }
            *at += header.total();
            Ok(start)
        };
        let tones = (0..PROGRAMS * KEYS * VELOCITIES).map(|_| skip_tone(&mut at)).collect::<Result<_, _>>()?;
        let mut drums = Vec::with_capacity(128);
        for _ in 0..128 {
            let exists = *data.get(at).ok_or(BankError)? > 0;
            at += 1;
            drums.push(if exists { Some(skip_tone(&mut at)?) } else { None });
        }
        if at != data.len() {
            return Err(BankError);
        }
        Ok(Self { tones, drums, sends, noise: Noise::new(), data })
    }

    fn read(&self, start: usize, tone: &mut Tone) {
        let header = Header::read(&self.data[start..]);
        let mut rest = &self.data[start + Header::SIZE..start + header.total()];
        let mut take = |n: usize| {
            let (now, later) = rest.split_at(n);
            rest = later;
            now
        };
        tone.partials = header.partials;
        tone.harmonics = header.harmonics;
        for (to, b) in tone.ratio.iter_mut().zip(take(header.partials * 2).as_chunks().0) {
            *to = f32::from(u16::from_le_bytes(*b)) / 512.0;
        }
        for (to, b) in tone.phase.iter_mut().zip(take(header.partials)) {
            *to = f32::from(*b) / 255.0 * std::f32::consts::TAU;
        }
        for (to, b) in tone.wobble.iter_mut().zip(take(header.partials)) {
            *to = f32::from(*b) / 32.0;
        }
        for table in [&mut tone.level[..header.partials], &mut tone.noise[..]] {
            for (step, row) in take(table.len() * STEPS).chunks_exact(table.len().max(1)).enumerate() {
                for (to, b) in table.iter_mut().zip(row) {
                    to[step] = f32::from(*b) - 120.0;
                }
            }
        }
        tone.cents.fill(take(header.cents).iter().map(|b| f32::from(*b) - 128.0));
        tone.loudness.fill(take(header.loudness).iter().map(|b| (f32::from(*b) - 128.0) / 8.0));
        let last = take(3);
        tone.release = f32::from(last[0]) / 50.0;
        tone.tail = -f32::from(last[1]) / 2.0;
        tone.width = f32::from(last[2]) / 255.0;
    }

    /// Write the sound of a melodic note into `room.tone`.
    pub(crate) fn melodic(&self, program: u8, key: u8, velocity: u8, room: &mut Workspace) {
        let velocity = f32::from(velocity);
        // Beyond the outer velocities the line goes on a little.
        let (layer, between) = if velocity < MIDDLE {
            (0, ((velocity - SOFT) / VELOCITY_STEP).max(-1.2))
        } else {
            (1, ((velocity - MIDDLE) / VELOCITY_STEP).min(1.34))
        };
        let at = ((f32::from(key) - FIRST_KEY) / KEY_STEP).clamp(0.0, (KEYS - 1) as f32);
        let low = (at as usize).min(KEYS - 2);
        let Workspace { tone, softer, louder, lower, upper } = room;
        let mut load = |key: usize, to: &mut Tone| {
            let first = (usize::from(program) * KEYS + key) * VELOCITIES + layer;
            self.read(self.tones[first], softer);
            self.read(self.tones[first + 1], louder);
            to.blend(softer, louder, between);
        };
        let share = at - low as f32;
        if is_free(program) {
            load(at.round() as usize, tone);
        } else if share < 0.01 {
            load(low, tone);
        } else {
            load(low, lower);
            load(low + 1, upper);
            tone.blend(lower, upper, share);
        }
        if Section::of(program).is_some() {
            tone.settle();
        }
    }

    /// Write the sound of a drum into `room.tone`, if there is one for `key`.
    pub(crate) fn drum(&self, key: u8, room: &mut Workspace) -> bool {
        let Some(start) = self.drums[usize::from(key)] else { return false };
        self.read(start, &mut room.tone);
        true
    }

    pub(crate) fn melodic_send(&self, program: u8) -> f32 {
        self.sends[usize::from(program)]
    }

    pub(crate) fn drum_send(&self) -> f32 {
        self.sends[PROGRAMS]
    }
}

/// Room to put a note's sound together without allocating.
pub(crate) struct Workspace {
    pub tone: Tone,
    softer: Tone,
    louder: Tone,
    lower: Tone,
    upper: Tone,
}

impl Workspace {
    pub fn new() -> Box<Self> {
        let empty = Tone::EMPTY;
        Box::new(Self { tone: empty, softer: empty, louder: empty, lower: empty, upper: empty })
    }
}
