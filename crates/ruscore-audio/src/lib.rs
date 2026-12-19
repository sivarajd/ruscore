use rodio::{Decoder, OutputStream, Sink, Source};
use ruscore_core::{to_playback_events, PlaybackEvent, PlaybackOptions, Score};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SAMPLE_RATE: u32 = 44100;
const CHANNELS: u16 = 1;

/// Audio playback engine backed by rodio.
///
/// Handles play/pause/stop/volume/tempo-multiplier for score playback.
pub struct AudioEngine {
    _stream: OutputStream,
    sink: Sink,
    state: Arc<Mutex<PlaybackState>>,
}

struct PlaybackState {
    playing: bool,
    volume: f32,
    start_time: Option<Instant>,
    paused_offset_secs: f64,
    total_duration_secs: f64,
}

impl AudioEngine {
    pub fn new() -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let (stream, stream_handle) = OutputStream::try_default()?;
        let sink = Sink::try_new(&stream_handle)?;

        Ok(Self {
            _stream: stream,
            sink,
            state: Arc::new(Mutex::new(PlaybackState {
                playing: false,
                volume: 1.0,
                start_time: None,
                paused_offset_secs: 0.0,
                total_duration_secs: 0.0,
            })),
        })
    }

    /// Play an audio file from disk.
    pub fn play(&self, path: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.sink.stop();
        let file = File::open(path)?;
        let reader = BufReader::new(file);
        let source = Decoder::new(reader)?;
        let dur = source.total_duration().map_or(0.0, |d| d.as_secs_f64());
        self.sink.append(source);
        self.sink.play();
        let mut state = self.state.lock().unwrap();
        state.playing = true;
        state.paused_offset_secs = 0.0;
        state.total_duration_secs = dur;
        state.start_time = Some(Instant::now());
        Ok(())
    }

    /// Play a score by synthesizing sine-wave tones from its playback events.
    pub fn play_score(&self, score: &Score) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.play_score_with_tempo(score, 1.0)
    }

    /// Play a score with a tempo multiplier (1.0 = written tempo).
    pub fn play_score_with_tempo(
        &self,
        score: &Score,
        tempo_multiplier: f64,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.sink.stop();
        let mut options = PlaybackOptions::default();
        options.tempo_multiplier = tempo_multiplier.clamp(0.25, 4.0);
        let events = to_playback_events(score, &options);
        let source = PlaybackSource::new(events);
        let total_secs = source.total_duration().map_or(0.0, |d| d.as_secs_f64());
        self.sink.set_volume(self.state.lock().unwrap().volume);
        self.sink.append(source);
        self.sink.play();
        let mut state = self.state.lock().unwrap();
        state.playing = total_secs > 0.0;
        state.paused_offset_secs = 0.0;
        state.total_duration_secs = total_secs;
        state.start_time = Some(Instant::now());
        Ok(())
    }

    pub fn stop(&self) {
        self.sink.stop();
        let mut state = self.state.lock().unwrap();
        state.playing = false;
        state.start_time = None;
        state.paused_offset_secs = 0.0;
    }

    pub fn pause(&self) {
        let mut state = self.state.lock().unwrap();
        if state.playing {
            if let Some(start) = state.start_time.take() {
                state.paused_offset_secs += start.elapsed().as_secs_f64();
            }
            state.playing = false;
            self.sink.pause();
        }
    }

    pub fn resume(&self) {
        let mut state = self.state.lock().unwrap();
        if !state.playing && !self.sink.empty() {
            state.playing = true;
            state.start_time = Some(Instant::now());
            self.sink.play();
        }
    }

    pub fn set_volume(&self, volume: f32) {
        let v = volume.clamp(0.0, 2.0);
        self.sink.set_volume(v);
        self.state.lock().unwrap().volume = v;
    }

    pub fn volume(&self) -> f32 {
        self.state.lock().unwrap().volume
    }

    pub fn is_playing(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.playing && self.sink.empty() {
            state.playing = false;
            state.start_time = None;
            state.paused_offset_secs = 0.0;
        }
        state.playing
    }

    /// Returns the estimated playback position in seconds.
    pub fn get_position_secs(&self) -> f64 {
        let mut state = self.state.lock().unwrap();
        if state.playing && self.sink.empty() {
            state.playing = false;
            state.start_time = None;
            state.paused_offset_secs = 0.0;
            return 0.0;
        }
        let pos = state.paused_offset_secs
            + state.start_time.map_or(0.0, |s| s.elapsed().as_secs_f64());
        if state.total_duration_secs > 0.0 {
            pos.min(state.total_duration_secs)
        } else {
            pos
        }
    }

    pub fn total_duration_secs(&self) -> f64 {
        self.state.lock().unwrap().total_duration_secs
    }

    pub fn set_position_secs(&self, _secs: f64) {
        // Rodio sink doesn't expose direct seeking easily; placeholder.
    }

    /// Compute playback events from a score.
    pub fn compute_playback_events(score: &Score) -> Vec<PlaybackEvent> {
        to_playback_events(score, &Default::default())
    }
}

/// Precomputed voice data for O(active) per-sample synthesis.
struct ScheduledEvent {
    start_sample: u64,
    end_sample: u64,
    phase_inc: f64,
    gain: f32,
}

struct ActiveEvent {
    start_sample: u64,
    end_sample: u64,
    phase: f64,
    phase_inc: f64,
    gain: f32,
}

/// A rodio `Source` that synthesizes sine-wave tones from a list of [`PlaybackEvent`]s.
struct PlaybackSource {
    pending: Vec<ScheduledEvent>,
    next_pending: usize,
    active: Vec<ActiveEvent>,
    sample_rate: u32,
    current_sample: u64,
    total_samples: u64,
    attack_release_samples: u64,
}

impl PlaybackSource {
    fn new(events: Vec<PlaybackEvent>) -> Self {
        let sr = SAMPLE_RATE as f64;
        let mut pending: Vec<ScheduledEvent> = events
            .into_iter()
            .filter_map(|e| {
                let start = (e.time_secs.max(0.0) * sr).round() as u64;
                let end = ((e.time_secs + e.duration_secs).max(0.0) * sr).ceil() as u64;
                if end <= start {
                    return None;
                }
                let freq = Self::midi_to_freq(e.pitch_midi) as f64;
                Some(ScheduledEvent {
                    start_sample: start,
                    end_sample: end,
                    phase_inc: 2.0 * std::f64::consts::PI * freq / sr,
                    gain: (e.velocity as f32 / 127.0) * 0.3,
                })
            })
            .collect();

        pending.sort_by_key(|e| e.start_sample);

        let total_samples = pending
            .iter()
            .map(|e| e.end_sample)
            .max()
            .unwrap_or(0)
            .max(1);

        Self {
            pending,
            next_pending: 0,
            active: Vec::new(),
            sample_rate: SAMPLE_RATE,
            current_sample: 0,
            total_samples,
            attack_release_samples: (0.01 * sr) as u64,
        }
    }

    /// Convert MIDI pitch number to frequency in Hz.
    fn midi_to_freq(midi: u8) -> f32 {
        440.0 * 2.0f32.powf((midi as f32 - 69.0) / 12.0)
    }
}

impl Iterator for PlaybackSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.current_sample >= self.total_samples {
            return None;
        }

        let now = self.current_sample;

        while let Some(ev) = self.pending.get(self.next_pending) {
            if ev.start_sample > now {
                break;
            }
            self.active.push(ActiveEvent {
                start_sample: ev.start_sample,
                end_sample: ev.end_sample,
                phase: 0.0,
                phase_inc: ev.phase_inc,
                gain: ev.gain,
            });
            self.next_pending += 1;
        }

        let mut sample: f32 = 0.0;
        let ramp = self.attack_release_samples.max(1) as f32;

        self.active.retain_mut(|ev| {
            if now >= ev.end_sample {
                return false;
            }
            let elapsed = (now - ev.start_sample) as f32;
            let remaining = (ev.end_sample - now) as f32;
            let env = (elapsed / ramp).min(remaining / ramp).min(1.0);
            sample += (ev.phase.sin() as f32) * ev.gain * env;
            ev.phase += ev.phase_inc;
            true
        });

        self.current_sample += 1;
        Some(sample.clamp(-1.0, 1.0))
    }
}

impl Source for PlaybackSource {
    fn current_frame_len(&self) -> Option<usize> {
        Some((self.total_samples - self.current_sample) as usize)
    }

    fn channels(&self) -> u16 {
        CHANNELS
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f64(
            self.total_samples as f64 / self.sample_rate as f64,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::{
        to_playback_events, Clef, Duration, Measure, Note, Part, Pitch, PlaybackOptions, Score,
        Staff, Step,
    };

    fn score_with_notes() -> Score {
        let mut score = Score::new("Test", 120, 4, 4, 0, 1);
        let mut part = Part::new("Piano", "Pno.");
        let mut staff = Staff::new(Clef::Treble);
        let mut measure = Measure::default();
        let note1 = Note::new(
            Pitch {
                step: Step::C,
                octave: 4,
                alter: 0,
                microtone_cents: 0,
            },
            Duration::Quarter,
        );
        let note2 = Note::new(
            Pitch {
                step: Step::E,
                octave: 4,
                alter: 0,
                microtone_cents: 0,
            },
            Duration::Quarter,
        );
        measure.voices[0].push(note1);
        measure.voices[0].push(note2);
        staff.measures.push(measure);
        part.staves.push(staff);
        score.parts = vec![part];
        score
    }

    #[test]
    fn compute_playback_events_returns_events() {
        let score = score_with_notes();
        let events = to_playback_events(&score, &PlaybackOptions::default());
        assert_eq!(events.len(), 2);
    }

    #[test]
    fn midi_to_freq_converts_correctly() {
        let freq_a4 = PlaybackSource::midi_to_freq(69);
        assert!((freq_a4 - 440.0).abs() < 0.01);
        let freq_c4 = PlaybackSource::midi_to_freq(60);
        assert!(freq_c4 < freq_a4);
    }

    #[test]
    fn playback_source_produces_samples() {
        let score = score_with_notes();
        let events = to_playback_events(&score, &PlaybackOptions::default());
        let source = PlaybackSource::new(events);
        let samples: Vec<f32> = source.take(100).collect();
        assert_eq!(samples.len(), 100);
        assert!(samples.iter().any(|s| *s != 0.0));
    }

    #[test]
    fn playback_source_total_duration() {
        let score = score_with_notes();
        let events = to_playback_events(&score, &PlaybackOptions::default());
        let source = PlaybackSource::new(events);
        let duration = source.total_duration().unwrap();
        assert!(duration.as_secs_f64() > 0.0);
    }

    #[test]
    fn audio_engine_compute_playback_events() {
        let score = score_with_notes();
        let events = AudioEngine::compute_playback_events(&score);
        assert!(!events.is_empty());
        // Only exercise device construction when an output device is available.
        if let Ok(_engine) = AudioEngine::new() {}
    }
}
