//! What a note sounds like: the course of its partials and noise.

/// Moments, in seconds after the start, for which levels are stored.
pub const TIMES: [f64; STEPS] = [0.0, 0.003, 0.008, 0.016, 0.03, 0.06, 0.12, 0.22, 0.4, 0.7, 1.1, 1.7, 2.6, 3.8];
pub const STEPS: usize = 14;
/// Partials of one note at most.
pub const PARTIALS: usize = 80;
/// Noise bands.
pub const BANDS: usize = 24;
/// Entries of a pitch or loudness curve at most.
pub const CURVE: usize = 128;
/// Frames between two entries of a curve.
pub const CURVE_STEP: usize = 11 * 128;
/// A level, in decibels, that means silence.
pub const SILENT: f32 = -100.0;

/// Added to a section, whose players partly cancel each other.
const SECTION_LIFT: f32 = 0.8;

/// Values every [`CURVE_STEP`] frames.
#[derive(Clone, Copy)]
pub struct Curve {
    values: [f32; CURVE],
    len: usize,
}

impl Curve {
    const EMPTY: Self = Self { values: [0.0; CURVE], len: 0 };

    pub fn fill(&mut self, values: impl ExactSizeIterator<Item = f32>) {
        self.len = values.len().min(CURVE);
        for (to, v) in self.values.iter_mut().zip(values) {
            *to = v;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn mean(&self) -> f32 {
        self.values[..self.len].iter().sum::<f32>() / self.len.max(1) as f32
    }

    /// The value at `at` entries from the start, on the line between its neighbours.
    pub fn at(&self, at: f32) -> f32 {
        let get = |i: f32| self.values[..self.len].get(i.max(0.0) as usize).copied().unwrap_or(0.0);
        let (a, b) = (get(at), get(at + 1.0));
        a + (b - a) * at.max(0.0).fract()
    }

    /// Like [`Self::at`], staying near the last value after the end.
    pub fn at_or_last(&self, at: f32) -> f32 {
        self.at(at.min(self.len as f32 - 2.0))
    }
}

/// One note's sound. Levels are in decibels at each of [`TIMES`].
#[derive(Clone, Copy)]
pub struct Tone {
    /// Partials in use. The first `harmonics` belong to the harmonic series, the rest are extra
    /// tones of the instrument.
    pub partials: usize,
    pub harmonics: usize,
    /// Frequency relative to the note.
    pub ratio: [f32; PARTIALS],
    pub phase: [f32; PARTIALS],
    /// How much the level wavers while the note is held, in decibels.
    pub wobble: [f32; PARTIALS],
    pub level: [[f32; STEPS]; PARTIALS],
    pub noise: [[f32; STEPS]; BANDS],
    pub cents: Curve,
    pub loudness: Curve,
    /// Seconds in which a released note falls by 30 decibels.
    pub release: f32,
    /// Decibels per second after the last of [`TIMES`].
    pub tail: f32,
    /// How far partials spread to the sides, 0 to 1.
    pub width: f32,
}

impl Tone {
    pub const EMPTY: Self = Self {
        partials: 0,
        harmonics: 0,
        ratio: [0.0; PARTIALS],
        phase: [0.0; PARTIALS],
        wobble: [0.0; PARTIALS],
        level: [[SILENT; STEPS]; PARTIALS],
        noise: [[SILENT; STEPS]; BANDS],
        cents: Curve::EMPTY,
        loudness: Curve::EMPTY,
        release: 0.0,
        tail: 0.0,
        width: 0.0,
    };

    fn copy_partial(&mut self, to: usize, from: &Tone, k: usize) {
        self.ratio[to] = from.ratio[k];
        self.phase[to] = from.phase[k];
        self.wobble[to] = from.wobble[k];
    }

    /// Whether the sound goes on for as long as it is held, instead of dying away.
    pub fn is_sustained(&self) -> bool {
        self.tail >= -3.0
    }

    /// Become the sound between `a` and `b`, at 0 and 1 of `share`.
    pub fn blend(&mut self, a: &Tone, b: &Tone, share: f32) {
        let (near, far) = if share < 0.5 { (a, b) } else { (b, a) };
        let mix = |x: &[f32; STEPS], y: &[f32; STEPS]| -> [f32; STEPS] {
            std::array::from_fn(|i| {
                if x[i] > SILENT && y[i] > SILENT {
                    x[i] + (y[i] - x[i]) * share
                } else if share < 0.5 {
                    x[i]
                } else {
                    y[i]
                }
            })
        };
        let line = |a: f32, b: f32| a + (b - a) * share;
        let level = |t: &Tone, k: usize| if k < t.harmonics { t.level[k] } else { [SILENT; STEPS] };

        self.harmonics = a.harmonics.max(b.harmonics);
        for k in 0..self.harmonics {
            self.copy_partial(k, if k < near.harmonics { near } else { far }, k);
            self.level[k] = mix(&level(a, k), &level(b, k));
        }
        // Extra tones do not correspond between notes.
        self.partials = self.harmonics;
        for k in (near.harmonics..near.partials).take(PARTIALS - self.harmonics) {
            self.copy_partial(self.partials, near, k);
            self.level[self.partials] = near.level[k];
            self.partials += 1;
        }
        for (to, (x, y)) in self.noise.iter_mut().zip(a.noise.iter().zip(&b.noise)) {
            *to = mix(x, y);
        }
        self.cents = near.cents;
        self.loudness = near.loudness;
        self.release = line(a.release, b.release);
        self.tail = line(a.tail, b.tail);
        self.width = line(a.width, b.width);
    }

    /// Take out the shimmer of the one recording this was measured from, as the players of a
    /// section bring their own.
    pub fn settle(&mut self) {
        /// The step at which a section has fully started.
        const HELD: usize = 8;
        let power = |db: f32| (db * 0.332_192_8).exp2();
        let decibels = |p: f32| p.max(1e-12).log2() * 3.010_3;

        self.partials = self.harmonics;
        let lift = 10.0 * (1.0 + self.width * self.width).log10() + SECTION_LIFT;
        let levels = &mut self.level[..self.harmonics];
        for v in levels.iter_mut().chain(self.noise.iter_mut()).flatten() {
            if *v > SILENT {
                *v += lift;
            }
        }
        for (k, ratio) in self.ratio[..self.harmonics].iter_mut().enumerate() {
            *ratio = (k + 1) as f32;
        }

        // The spectrum keeps its average shape; only the sum of all partials changes with time.
        let mut powers = [[0.0; STEPS]; PARTIALS];
        let mut total = [0.0; STEPS];
        for (powers, level) in powers.iter_mut().zip(levels.iter()) {
            for i in 0..STEPS {
                powers[i] = power(level[i]);
                total[i] += powers[i];
            }
        }
        let smooth: [f32; STEPS] = std::array::from_fn(|i| {
            if i < HELD {
                return total[i];
            }
            let around = &total[(i - 1).max(HELD)..=(i + 1).min(STEPS - 1)];
            around.iter().sum::<f32>() / around.len() as f32
        });
        for (level, powers) in levels.iter_mut().zip(&powers) {
            let share = (HELD..STEPS).map(|i| powers[i] / total[i]).sum::<f32>() / (STEPS - HELD) as f32;
            for i in (0..STEPS).filter(|i| TIMES[*i] >= 0.12) {
                let even = share * smooth[i];
                level[i] = decibels(if i < HELD { (powers[i] + even) * 0.5 } else { even }).max(SILENT);
            }
        }
    }
}
