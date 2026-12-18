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
/// Handles play/stop/seek/tempo for score playback.
pub struct AudioEngine {
    _stream: OutputStream,
    sink: Sink,
    state: Arc<Mutex<PlaybackState>>,
}

struct PlaybackState {
    playing: bool,
    volume: f32,
    start_time: Option<Instant>,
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
            })),
        })
    }

    /// Play an audio file from disk.
    pub fn play(&self, path: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.sink.stop();
        let file = File::open(path)?;
        let reader = BufReader::new(file);
        let source = Decoder::new(reader)?;
        self.sink.append(source);
        self.sink.play();
        self.state.lock().unwrap().playing = true;
        Ok(())
    }

    /// Play a score by synthesizing sine-wave tones from its playback events.
    pub fn play_score(&self, score: &Score) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.sink.stop();
        let events = to_playback_events(score, &PlaybackOptions::default());
        let source = PlaybackSource::new(events);
        self.sink.append(source);
        self.sink.play();
        let mut state = self.state.lock().unwrap();
        state.playing = true;
        state.start_time = Some(Instant::now());
        Ok(())
    }

    pub fn stop(&self) {
        self.sink.stop();
        let mut state = self.state.lock().unwrap();
        state.playing = false;
        state.start_time = None;
    }

    pub fn pause(&self) {
        self.sink.pause();
        let mut state = self.state.lock().unwrap();
        state.playing = false;
    }

    pub fn set_volume(&self, volume: f32) {
        self.sink.set_volume(volume);
        self.state.lock().unwrap().volume = volume;
    }

    pub fn is_playing(&self) -> bool {
        self.state.lock().unwrap().playing
    }

    /// Returns the estimated playback position in seconds.
    pub fn get_position_secs(&self) -> f64 {
        let state = self.state.lock().unwrap();
        if let Some(start) = state.start_time {
            start.elapsed().as_secs_f64()
        } else {
            0.0
        }
    }

    pub fn set_position_secs(&self, _secs: f64) {
        // Rodio sink doesn't expose direct seeking easily; placeholder.
    }

    /// Compute playback events from a score.
    pub fn compute_playback_events(score: &Score) -> Vec<PlaybackEvent> {
        to_playback_events(score, &Default::default())
    }
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new().expect("failed to initialize audio engine")
    }
}

/// A rodio `Source` that synthesizes sine-wave tones from a list of
/// [`PlaybackEvent`]s. Each event generates a sine wave at `pitch_midi`
/// for `duration_secs`, starting at `time_secs`.
struct PlaybackSource {
    events: Vec<PlaybackEvent>,
    sample_rate: u32,
    current_sample: u64,
    total_samples: u64,
}

impl PlaybackSource {
    fn new(events: Vec<PlaybackEvent>) -> Self {
        let total_samples = (events
            .iter()
            .map(|e| (e.time_secs + e.duration_secs) * SAMPLE_RATE as f64)
            .fold(0.0f64, f64::max)
            .ceil() as u64)
            .max(1);
        Self {
            events,
            sample_rate: SAMPLE_RATE,
            current_sample: 0,
            total_samples,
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

        let time_secs = self.current_sample as f64 / self.sample_rate as f64;
        let mut sample: f32 = 0.0;

        for event in &self.events {
            let start = event.time_secs;
            let end = start + event.duration_secs;
            if time_secs >= start && time_secs < end {
                // Apply a simple envelope (attack/release) to avoid clicks.
                let env: f32 = if time_secs - start < 0.01 {
                    ((time_secs - start) / 0.01) as f32
                } else if end - time_secs < 0.01 {
                    ((end - time_secs) / 0.01) as f32
                } else {
                    1.0
                };
                let freq = Self::midi_to_freq(event.pitch_midi);
                let velocity = event.velocity as f32 / 127.0_f32;
                let phase = 2.0_f32 * std::f32::consts::PI * freq * time_secs as f32;
                sample += (phase.sin() * velocity * env * 0.3_f32).clamp(-1.0, 1.0);
            }
        }

        self.current_sample += 1;
        Some(sample)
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
    use ruscore_core::{to_playback_events, PlaybackOptions, Score, Note, Pitch, Step, Duration, Clef, Staff, Measure, Part};

    fn score_with_notes() -> Score {
        let mut score = Score::new("Test", 120, 4, 4, 0, 1);
        let mut part = Part::new("Piano", "Pno.");
        let mut staff = Staff::new(Clef::Treble);
        let mut measure = Measure::default();
        let note1 = Note::new(
            Pitch { step: Step::C, octave: 4, alter: 0, microtone_cents: 0 },
            Duration::Quarter,
        );
        let note2 = Note::new(
            Pitch { step: Step::E, octave: 4, alter: 0, microtone_cents: 0 },
            Duration::Quarter,
        );
        measure.voices[0].push(note1);
        measure.voices[0].push(note2);
        staff.measures.push(measure);
        part.staves.push(staff);
        score.parts.push(part);
        score
    }

    #[test]
    fn compute_playback_events_returns_events() {
        let score = score_with_notes();
        let events = to_playback_events(&score, &PlaybackOptions::default());
        assert!(!events.is_empty());
        // Should have one event per pitch (2 notes = 2 events)
        assert_eq!(events.len(), 2);
    }

    #[test]
    fn midi_to_freq_converts_correctly() {
        // A4 = 69 = 440 Hz
        let freq_a4 = PlaybackSource::midi_to_freq(69);
        assert!((freq_a4 - 440.0).abs() < 0.01);
        // C4 = 60 should be lower than A4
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
        // Should not all be zero (some notes should be sounding)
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
        let engine = AudioEngine::new().unwrap();
        let events = AudioEngine::compute_playback_events(&score);
        assert!(!events.is_empty());
        let _ = engine;
    }
}
