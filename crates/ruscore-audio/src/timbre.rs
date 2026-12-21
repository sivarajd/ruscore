//! Built-in sounds used when no SoundFont is loaded: one timbre per General MIDI family and
//! simple synthesized drums.

/// White noise for drum sounds (xorshift; no need for real randomness).
pub(crate) struct Noise {
    state: u32,
    previous: f32,
}

impl Noise {
    pub(crate) fn new(seed: u64) -> Self {
        Self {
            state: (seed as u32).wrapping_mul(2_654_435_761) | 1,
            previous: 0.0,
        }
    }

    fn white(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        self.state as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    /// Noise with the low end removed, for cymbals and hi-hats.
    fn bright(&mut self) -> f32 {
        let white = self.white();
        let out = (white - self.previous) * 0.5;
        self.previous = white;
        out
    }
}

/// Harmonic recipe and envelope of a pitched instrument.
#[derive(Debug, PartialEq)]
pub(crate) struct Timbre {
    /// Strength of harmonics 1, 2, 3, ...
    harmonics: &'static [f32],
    attack_secs: f32,
    release_secs: f32,
    /// How fast the tone fades per second, down to `sustain`.
    decay: f32,
    sustain: f32,
}

const PLUCKED: Timbre = Timbre {
    harmonics: &[1.0, 0.32, 0.14, 0.05],
    attack_secs: 0.005,
    release_secs: 0.015,
    decay: 2.2,
    sustain: 0.2,
};
const MALLET: Timbre = Timbre {
    harmonics: &[1.0, 0.04, 0.02, 0.32],
    attack_secs: 0.002,
    release_secs: 0.03,
    decay: 5.0,
    sustain: 0.02,
};
const ORGAN: Timbre = Timbre {
    harmonics: &[1.0, 0.7, 0.35, 0.45, 0.0, 0.2, 0.0, 0.2],
    attack_secs: 0.012,
    release_secs: 0.03,
    decay: 0.0,
    sustain: 1.0,
};
const GUITAR: Timbre = Timbre {
    harmonics: &[1.0, 0.6, 0.4, 0.22, 0.14, 0.08],
    attack_secs: 0.003,
    release_secs: 0.02,
    decay: 3.0,
    sustain: 0.08,
};
const BASS: Timbre = Timbre {
    harmonics: &[1.0, 0.55, 0.2, 0.08],
    attack_secs: 0.006,
    release_secs: 0.025,
    decay: 1.6,
    sustain: 0.25,
};
const STRINGS: Timbre = Timbre {
    harmonics: &[1.0, 0.55, 0.42, 0.3, 0.22, 0.16, 0.1],
    attack_secs: 0.06,
    release_secs: 0.05,
    decay: 0.3,
    sustain: 0.8,
};
const VOICE: Timbre = Timbre {
    harmonics: &[1.0, 0.45, 0.2, 0.05],
    attack_secs: 0.07,
    release_secs: 0.06,
    decay: 0.2,
    sustain: 0.85,
};
const BRASS: Timbre = Timbre {
    harmonics: &[1.0, 0.9, 0.75, 0.55, 0.38, 0.24, 0.14],
    attack_secs: 0.03,
    release_secs: 0.035,
    decay: 0.5,
    sustain: 0.75,
};
/// Clarinets: mostly odd harmonics.
const CLARINET: Timbre = Timbre {
    harmonics: &[1.0, 0.04, 0.5, 0.04, 0.26, 0.03, 0.12],
    attack_secs: 0.025,
    release_secs: 0.03,
    decay: 0.2,
    sustain: 0.85,
};
const REED: Timbre = Timbre {
    harmonics: &[1.0, 0.75, 0.6, 0.45, 0.25, 0.18],
    attack_secs: 0.025,
    release_secs: 0.03,
    decay: 0.3,
    sustain: 0.8,
};
const FLUTE: Timbre = Timbre {
    harmonics: &[1.0, 0.18, 0.05],
    attack_secs: 0.04,
    release_secs: 0.04,
    decay: 0.1,
    sustain: 0.9,
};

/// What one scheduled event sounds like.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Voice {
    /// Metronome tick.
    Click,
    Pitched(&'static Timbre),
    /// Drum with a skin: a tone falling to `hz`, plus some noise for the stick or snare wires.
    Skin { hz: f32, noise: f32, secs: f32 },
    /// Cymbal, hi-hat, or stick: bright noise.
    Metal { secs: f32 },
}

impl Voice {
    /// Sound for a zero-based General MIDI program.
    pub(crate) fn instrument(program: u8) -> Self {
        Voice::Pitched(match program {
            8..=15 | 47 | 108 | 112..=119 => &MALLET,
            16..=23 => &ORGAN,
            24..=31 | 45 | 46 | 104..=107 => &GUITAR,
            32..=39 => &BASS,
            40..=44 | 48..=51 | 110 => &STRINGS,
            52..=54 | 85 | 91 => &VOICE,
            55..=63 => &BRASS,
            71 => &CLARINET,
            64..=70 | 109 | 111 => &REED,
            72..=79 => &FLUTE,
            _ => &PLUCKED,
        })
    }

    /// Sound for a General MIDI percussion key.
    pub(crate) fn drum(key: u8) -> Self {
        let skin = |hz, noise, secs| Voice::Skin { hz, noise, secs };
        match key {
            35 | 36 => skin(52.0, 0.05, 0.28),
            38 | 40 => skin(185.0, 0.75, 0.2),
            39 => skin(400.0, 0.9, 0.12),
            41 => skin(82.0, 0.08, 0.4),
            43 => skin(95.0, 0.08, 0.38),
            45 => skin(112.0, 0.08, 0.35),
            47 => skin(132.0, 0.08, 0.32),
            48 => skin(152.0, 0.08, 0.3),
            50 => skin(175.0, 0.08, 0.28),
            37 => Voice::Metal { secs: 0.03 },
            42 | 44 => Voice::Metal { secs: 0.07 },
            46 => Voice::Metal { secs: 0.45 },
            51 | 53 | 59 => Voice::Metal { secs: 0.7 },
            49 | 52 | 55 | 57 => Voice::Metal { secs: 1.3 },
            _ => skin(300.0, 0.3, 0.12),
        }
    }

    /// Fixed ring time, or `None` when the note's own length decides.
    pub(crate) fn ring_secs(self) -> Option<f64> {
        match self {
            Voice::Click => Some(0.045),
            Voice::Pitched(_) => None,
            Voice::Skin { secs, .. } | Voice::Metal { secs } => Some(f64::from(secs)),
        }
    }

    /// Frequency at `elapsed` seconds; drum skins start high and drop to pitch.
    pub(crate) fn pitch(self, freq: f64, elapsed: f32) -> f64 {
        match self {
            Voice::Skin { hz, .. } => f64::from(hz * (1.0 + 1.6 * (-elapsed * 45.0).exp())),
            _ => freq,
        }
    }

    /// Output level (roughly -1 to 1) at oscillator `phase`.
    pub(crate) fn sample(
        self,
        phase: f64,
        elapsed: f32,
        remaining: f32,
        noise: &mut Noise,
    ) -> f32 {
        match self {
            Voice::Click => {
                let left = remaining / (elapsed + remaining).max(f32::EPSILON);
                phase.sin() as f32 * left.powi(3)
            }
            Voice::Pitched(timbre) => {
                let mut wave = 0.0;
                let mut total = 0.0;
                for (i, level) in timbre.harmonics.iter().enumerate() {
                    wave += level * (phase * (i + 1) as f64).sin() as f32;
                    total += level;
                }
                let attack = (elapsed / timbre.attack_secs).min(1.0);
                let release = (remaining / timbre.release_secs).min(1.0);
                let decay = (-elapsed * timbre.decay).exp().max(timbre.sustain);
                wave / total * attack * release * decay
            }
            Voice::Skin { noise: amount, .. } => {
                let left = remaining / (elapsed + remaining).max(f32::EPSILON);
                let tone = phase.sin() as f32 * (1.0 - 0.5 * amount);
                (tone + noise.white() * amount * left) * left * left * 1.5
            }
            Voice::Metal { .. } => {
                let left = remaining / (elapsed + remaining).max(f32::EPSILON);
                noise.bright() * left.powi(3)
            }
        }
    }
}
