use rodio::{Decoder, OutputStream, Sink, Source};
use ruscore_core::{
    to_playback_events, MetronomeConfig, NoteAddr, PlaybackEvent, PlaybackOptions, Score,
};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SAMPLE_RATE: u32 = 44100;
const CHANNELS: u16 = 1;

/// Options controlling score playback.
#[derive(Debug, Clone, Copy)]
pub struct ScorePlaybackConfig {
    pub tempo_multiplier: f64,
    pub metronome: bool,
    pub start_secs: f64,
}

impl Default for ScorePlaybackConfig {
    fn default() -> Self {
        Self {
            tempo_multiplier: 1.0,
            metronome: false,
            start_secs: 0.0,
        }
    }
}

/// Audio playback engine backed by rodio.
///
/// Handles play/pause/stop/volume, tempo multiplier, optional metronome clicks,
/// and play-from-offset with accurate score-timeline position reporting.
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
    origin_secs: f64,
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
                origin_secs: 0.0,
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
        state.origin_secs = 0.0;
        state.total_duration_secs = dur;
        state.start_time = Some(Instant::now());
        Ok(())
    }

    /// Play a score from the beginning at written tempo.
    pub fn play_score(&self, score: &Score) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.play_score_with_config(score, ScorePlaybackConfig::default())
    }

    /// Play a score with a tempo multiplier (1.0 = written tempo).
    pub fn play_score_with_tempo(
        &self,
        score: &Score,
        tempo_multiplier: f64,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.play_score_with_config(
            score,
            ScorePlaybackConfig {
                tempo_multiplier,
                ..Default::default()
            },
        )
    }

    /// Play a score with full options (tempo multiplier, metronome click track, start offset).
    pub fn play_score_with_config(
        &self,
        score: &Score,
        cfg: ScorePlaybackConfig,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.sink.stop();
        let events = Self::compute_events(score, cfg.tempo_multiplier, cfg.metronome);
        let total_score_secs = events
            .iter()
            .map(|e| e.time_secs + e.duration_secs)
            .fold(0.0_f64, f64::max);

        let origin = cfg.start_secs.max(0.0).min(total_score_secs);
        let shifted: Vec<PlaybackEvent> = events
            .into_iter()
            .filter_map(|mut e| {
                let end = e.time_secs + e.duration_secs;
                if end <= origin {
                    return None;
                }
                if e.time_secs < origin {
                    let cut = origin - e.time_secs;
                    e.time_secs = 0.0;
                    e.duration_secs = (e.duration_secs - cut).max(0.0);
                } else {
                    e.time_secs -= origin;
                }
                Some(e)
            })
            .collect();

        let source = PlaybackSource::new(shifted);
        let remaining_secs = source.total_duration().map_or(0.0, |d| d.as_secs_f64());
        self.sink.set_volume(self.state.lock().unwrap().volume);
        self.sink.append(source);
        self.sink.play();

        let mut state = self.state.lock().unwrap();
        state.playing = remaining_secs > 0.01;
        state.paused_offset_secs = 0.0;
        state.origin_secs = origin;
        state.total_duration_secs = total_score_secs;
        state.start_time = Some(Instant::now());
        Ok(())
    }

    pub fn stop(&self) {
        self.sink.stop();
        let mut state = self.state.lock().unwrap();
        state.playing = false;
        state.start_time = None;
        state.paused_offset_secs = 0.0;
        state.origin_secs = 0.0;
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
            state.origin_secs = 0.0;
        }
        state.playing
    }

    /// Returns the estimated playback position in seconds on the full score timeline.
    pub fn get_position_secs(&self) -> f64 {
        let mut state = self.state.lock().unwrap();
        if state.playing && self.sink.empty() {
            state.playing = false;
            state.start_time = None;
            state.paused_offset_secs = 0.0;
            state.origin_secs = 0.0;
            return 0.0;
        }
        let pos = state.origin_secs
            + state.paused_offset_secs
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

    pub fn set_position_secs(&self, secs: f64) {
        let mut state = self.state.lock().unwrap();
        let clamped = if state.total_duration_secs > 0.0 {
            secs.clamp(0.0, state.total_duration_secs)
        } else {
            secs.max(0.0)
        };
        state.paused_offset_secs = 0.0;
        state.origin_secs = clamped;
    }

    /// Seek playback to `secs`. If currently playing, restarts playback from `secs`;
    /// otherwise updates the stored timeline offset.
    pub fn seek_score(
        &self,
        score: &Score,
        secs: f64,
        mut config: ScorePlaybackConfig,
    ) -> Result<(), String> {
        let was_playing = self.is_playing();
        if was_playing {
            config.start_secs = secs.max(0.0);
            self.play_score_with_config(score, config)
                .map_err(|e| e.to_string())
        } else {
            self.set_position_secs(secs);
            Ok(())
        }
    }

    /// Compute playback events from a score with default options.
    pub fn compute_playback_events(score: &Score) -> Vec<PlaybackEvent> {
        to_playback_events(score, &Default::default())
    }

    /// Compute playback events with tempo multiplier and optional metronome clicks.
    pub fn compute_events(
        score: &Score,
        tempo_multiplier: f64,
        metronome: bool,
    ) -> Vec<PlaybackEvent> {
        let mut options = PlaybackOptions::default();
        options.tempo_multiplier = tempo_multiplier.clamp(0.25, 4.0);
        if metronome {
            options.metronome = Some(MetronomeConfig::default());
        }
        to_playback_events(score, &options)
    }

    /// Return the start time (in seconds) of `addr` in `events`, if present.
    pub fn event_start_secs(events: &[PlaybackEvent], addr: &NoteAddr) -> Option<f64> {
        events
            .iter()
            .filter(|e| !e.is_metronome)
            .find(|e| e.source.as_ref() == Some(addr))
            .map(|e| e.time_secs)
    }

    /// Return every unique note address actively sounding at `position_secs`.
    pub fn active_note_addrs_at(events: &[PlaybackEvent], position_secs: f64) -> Vec<NoteAddr> {
        let mut out = Vec::new();
        for e in events {
            if e.is_metronome {
                continue;
            }
            if position_secs >= e.time_secs && position_secs < e.time_secs + e.duration_secs {
                if let Some(addr) = &e.source {
                    if !out.contains(addr) {
                        out.push(addr.clone());
                    }
                }
            }
        }
        out
    }
}

/// Precomputed voice data for O(active) per-sample synthesis.
struct ScheduledEvent {
    start_sample: u64,
    end_sample: u64,
    phase_inc: f64,
    gain: f32,
    is_metronome: bool,
}

struct ActiveEvent {
    start_sample: u64,
    end_sample: u64,
    phase: f64,
    phase_inc: f64,
    gain: f32,
    is_metronome: bool,
}

/// A rodio `Source` that synthesizes sine-wave tones for notes and crisp woodblock
/// ticks for metronome events.
struct PlaybackSource {
    pending: Vec<ScheduledEvent>,
    next_pending: usize,
    active: Vec<ActiveEvent>,
    sample_rate: u32,
    current_sample: u64,
    total_samples: u64,
}

impl PlaybackSource {
    fn new(events: Vec<PlaybackEvent>) -> Self {
        let sr = SAMPLE_RATE as f64;
        let mut pending: Vec<ScheduledEvent> = events
            .into_iter()
            .filter_map(|e| {
                let start = (e.time_secs.max(0.0) * sr).round() as u64;
                let (end, freq, gain) = if e.is_metronome {
                    // Short woodblock click: accented high tick on downbeat, softer low tick otherwise.
                    let dur_s = 0.045;
                    let end = start + (dur_s * sr).ceil() as u64;
                    let freq = if e.pitch_midi <= 76 { 1320.0 } else { 880.0 };
                    let gain = (e.velocity as f32 / 127.0) * 0.45;
                    (end, freq, gain)
                } else {
                    let end = ((e.time_secs + e.duration_secs).max(0.0) * sr).ceil() as u64;
                    let freq = Self::midi_to_freq(e.pitch_midi) as f64;
                    let gain = (e.velocity as f32 / 127.0) * 0.3;
                    (end, freq, gain)
                };
                if end <= start {
                    return None;
                }
                Some(ScheduledEvent {
                    start_sample: start,
                    end_sample: end,
                    phase_inc: 2.0 * std::f64::consts::PI * freq / sr,
                    gain,
                    is_metronome: e.is_metronome,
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
        }
    }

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
                is_metronome: ev.is_metronome,
            });
            self.next_pending += 1;
        }

        let mut sample: f32 = 0.0;
        let attack_samples = (0.005 * self.sample_rate as f32).max(1.0);
        let release_samples = (0.015 * self.sample_rate as f32).max(1.0);
        let sr = self.sample_rate as f32;

        self.active.retain_mut(|ev| {
            if now >= ev.end_sample {
                return false;
            }
            if ev.is_metronome {
                let t = (now - ev.start_sample) as f32 / (ev.end_sample - ev.start_sample) as f32;
                let env = (1.0 - t).powi(3);
                sample += (ev.phase.sin() as f32) * ev.gain * env;
            } else {
                let elapsed = (now - ev.start_sample) as f32;
                let remaining = (ev.end_sample - now) as f32;
                let attack = (elapsed / attack_samples).min(1.0);
                let release = (remaining / release_samples).min(1.0);
                let decay = (-((elapsed / sr) * 2.2)).exp().max(0.2);
                let env = attack * release * decay;
                // Warm piano/plucked harmonic blend (fundamental + 2nd..4th harmonics).
                let p = ev.phase;
                let wave = p.sin()
                    + 0.32 * (2.0 * p).sin()
                    + 0.14 * (3.0 * p).sin()
                    + 0.05 * (4.0 * p).sin();
                sample += (wave as f32 * 0.66) * ev.gain * env;
            }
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
        if let Ok(_engine) = AudioEngine::new() {}
    }

    #[test]
    fn metronome_events_and_active_addrs_work() {
        let score = score_with_notes();
        let events = AudioEngine::compute_events(&score, 1.0, true);
        assert!(events.iter().any(|e| e.is_metronome));
        let active = AudioEngine::active_note_addrs_at(&events, 0.1);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].note, 0);
        let active2 = AudioEngine::active_note_addrs_at(&events, 0.6);
        assert_eq!(active2.len(), 1);
        assert_eq!(active2[0].note, 1);
    }

    #[test]
    fn harmonic_synthesis_stays_bounded_and_seek_updates_position() {
        let score = score_with_notes();
        let events = to_playback_events(&score, &PlaybackOptions::default());
        let source = PlaybackSource::new(events);
        let samples: Vec<f32> = source.take(1024).collect();
        assert!(samples.iter().all(|s| (-1.0..=1.0).contains(s)));
        assert!(samples.iter().any(|s| s.abs() > 0.01));

        if let Ok(engine) = AudioEngine::new() {
            engine.set_position_secs(0.5);
            assert!((engine.get_position_secs() - 0.5).abs() < 0.01);
        }
    }
}
