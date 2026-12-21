mod timbre;

use timbre::Voice;

use rodio::{Decoder, OutputStream, Sink, Source};
use ruscore_core::{
    percussion::DRUM_CHANNEL, tab::without_doubled_tabs, to_playback_events, written_score, MetronomeConfig, NoteAddr,
    PlaybackEvent, PlaybackOptions, Score,
};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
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
    preview_sink: Sink,
    soundfont: Mutex<Option<Arc<rustysynth::SoundFont>>>,
    soundfont_path: Mutex<Option<PathBuf>>,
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
        let preview_sink = Sink::try_new(&stream_handle)?;

        Ok(Self {
            _stream: stream,
            sink,
            preview_sink,
            soundfont: Mutex::new(None),
            soundfont_path: Mutex::new(None),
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

    /// Load or clear an optional SoundFont (`.sf2`) used for synthesis.
    /// When `None`, playback falls back to the built-in synthesizer.
    pub fn set_soundfont(&self, path: Option<&Path>) -> Result<(), String> {
        let Some(p) = path.filter(|p| !p.as_os_str().is_empty()) else {
            *self.soundfont.lock().unwrap() = None;
            *self.soundfont_path.lock().unwrap() = None;
            return Ok(());
        };
        if self.soundfont_path.lock().unwrap().as_deref() == Some(p)
            && self.soundfont.lock().unwrap().is_some()
        {
            return Ok(());
        }
        let mut file = File::open(p).map_err(|e| format!("Failed to open SoundFont: {e}"))?;
        let sf = rustysynth::SoundFont::new(&mut file)
            .map_err(|e| format!("Invalid SoundFont file: {e}"))?;
        *self.soundfont.lock().unwrap() = Some(Arc::new(sf));
        *self.soundfont_path.lock().unwrap() = Some(p.to_path_buf());
        Ok(())
    }

    pub fn has_soundfont(&self) -> bool {
        self.soundfont.lock().unwrap().is_some()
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

        let sf_opt = self.soundfont.lock().unwrap().clone();
        self.sink.set_volume(self.state.lock().unwrap().volume);
        let remaining_secs = if let Some(sf) = sf_opt {
            let source = SoundFontSource::new(sf, shifted);
            let secs = source.total_duration().map_or(0.0, |d| d.as_secs_f64());
            self.sink.append(source);
            secs
        } else {
            let source = PlaybackSource::new(shifted);
            let secs = source.total_duration().map_or(0.0, |d| d.as_secs_f64());
            self.sink.append(source);
            secs
        };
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

    /// Play a short preview of sounding MIDI keys with a part's own instrument sound
    /// (`channel` 9 plays drum sounds) without stopping score playback.
    pub fn play_preview(&self, midis: &[u8], channel: u8, program: u8) {
        if midis.is_empty() {
            return;
        }
        let events: Vec<PlaybackEvent> = midis
            .iter()
            .map(|&midi| {
                let mut ev = PlaybackEvent::default();
                ev.time_secs = 0.0;
                ev.duration_secs = 0.24;
                ev.pitch_midi = midi;
                ev.velocity = 92;
                ev.channel = channel;
                ev.program = program;
                ev
            })
            .collect();
        let sf_opt = self.soundfont.lock().unwrap().clone();
        self.preview_sink.stop();
        self.preview_sink.set_volume(self.state.lock().unwrap().volume);
        if let Some(sf) = sf_opt {
            self.preview_sink.append(SoundFontSource::new(sf, events));
        } else {
            self.preview_sink.append(PlaybackSource::new(events));
        }
        self.preview_sink.play();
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
        to_playback_events(&without_doubled_tabs(&written_score(score)), &Default::default())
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
        to_playback_events(&without_doubled_tabs(&written_score(score)), &options)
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
    voice: Voice,
    freq: f64,
    gain: f32,
}

struct ActiveEvent {
    start_sample: u64,
    end_sample: u64,
    phase: f64,
    noise: timbre::Noise,
    voice: Voice,
    freq: f64,
    gain: f32,
}

/// A rodio `Source` that synthesizes each instrument family and drum sound, plus crisp
/// woodblock ticks for metronome events.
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
                let voice = if e.is_metronome {
                    Voice::Click
                } else if e.channel == DRUM_CHANNEL {
                    Voice::drum(e.pitch_midi)
                } else {
                    Voice::instrument(e.program)
                };
                let level = e.velocity as f32 / 127.0;
                let (freq, gain) = match voice {
                    // Accented high tick on the downbeat, softer low tick otherwise.
                    Voice::Click if e.pitch_midi <= 76 => (1320.0, level * 0.45),
                    Voice::Click => (880.0, level * 0.45),
                    _ => (f64::from(Self::midi_to_freq(e.pitch_midi)), level * 0.3),
                };
                // Drums and clicks ring for their own length, not the written one.
                let secs = voice.ring_secs().unwrap_or(e.duration_secs);
                let end = ((e.time_secs.max(0.0) + secs) * sr).ceil() as u64;
                if end <= start {
                    return None;
                }
                Some(ScheduledEvent {
                    start_sample: start,
                    end_sample: end,
                    voice,
                    freq,
                    gain,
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
                noise: timbre::Noise::new(ev.start_sample),
                voice: ev.voice,
                freq: ev.freq,
                gain: ev.gain,
            });
            self.next_pending += 1;
        }

        let mut sample: f32 = 0.0;
        let sr = self.sample_rate as f32;

        self.active.retain_mut(|ev| {
            if now >= ev.end_sample {
                return false;
            }
            let elapsed = (now - ev.start_sample) as f32 / sr;
            let remaining = (ev.end_sample - now) as f32 / sr;
            sample += ev.gain * ev.voice.sample(ev.phase, elapsed, remaining, &mut ev.noise);
            ev.phase += std::f64::consts::TAU * ev.voice.pitch(ev.freq, elapsed) / f64::from(sr);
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

struct SfMidiEvent {
    sample: u64,
    is_on: bool,
    channel: i32,
    /// General MIDI program the channel must be set to, or `None` for drums and clicks.
    program: Option<i32>,
    key: i32,
    velocity: i32,
}

/// Gives every (part, program) pair its own synthesizer channel, whatever channel numbers the
/// score stores, so parts never share or overwrite each other's sound.
#[derive(Default)]
struct ChannelMap {
    pairs: Vec<(usize, u8)>,
}

impl ChannelMap {
    /// Channels wrap after fifteen pairs; the program is then reselected note by note.
    fn channel_for(&mut self, part: usize, program: u8) -> i32 {
        let pair = (part, program);
        let slot = self.pairs.iter().position(|p| *p == pair).unwrap_or_else(|| {
            self.pairs.push(pair);
            self.pairs.len() - 1
        });
        let channel = (slot % 15) as i32;
        if channel >= i32::from(DRUM_CHANNEL) {
            channel + 1
        } else {
            channel
        }
    }
}

/// Optional SoundFont (`.sf2`) synthesizer `Source` backed by pure-Rust `rustysynth`.
struct SoundFontSource {
    synth: rustysynth::Synthesizer,
    events: Vec<SfMidiEvent>,
    next_event: usize,
    /// Program currently selected on each synthesizer channel.
    programs: [Option<i32>; 16],
    left: Vec<f32>,
    right: Vec<f32>,
    buf_pos: usize,
    buf_len: usize,
    current_sample: u64,
    total_samples: u64,
}

impl SoundFontSource {
    const BLOCK_SIZE: usize = 256;

    fn new(soundfont: Arc<rustysynth::SoundFont>, playback_events: Vec<PlaybackEvent>) -> Self {
        let settings = rustysynth::SynthesizerSettings::new(SAMPLE_RATE as i32);
        let synth = rustysynth::Synthesizer::new(&soundfont, &settings)
            .expect("valid soundfont synthesizer settings");
        let sr = SAMPLE_RATE as f64;
        let mut events = Vec::with_capacity(playback_events.len() * 2);
        let mut max_end = 0u64;

        let mut channels = ChannelMap::default();

        for e in playback_events {
            let start = (e.time_secs.max(0.0) * sr).round() as u64;
            let (end, channel, program, key, velocity) = if e.is_metronome {
                // GM percussion channel 9: high/low woodblock (76 / 77)
                let key = if e.pitch_midi <= 76 { 76 } else { 77 };
                let end = start + (0.08 * sr).ceil() as u64;
                (end, i32::from(DRUM_CHANNEL), None, key, i32::from(e.velocity))
            } else {
                let end = ((e.time_secs + e.duration_secs).max(0.0) * sr).ceil() as u64;
                let key = i32::from(e.pitch_midi);
                let velocity = i32::from(e.velocity);
                if e.channel == DRUM_CHANNEL {
                    (end, i32::from(DRUM_CHANNEL), None, key, velocity)
                } else {
                    let channel = channels.channel_for(e.part_index, e.program);
                    (end, channel, Some(i32::from(e.program)), key, velocity)
                }
            };
            if end <= start {
                continue;
            }
            max_end = max_end.max(end);
            events.push(SfMidiEvent {
                sample: start,
                is_on: true,
                channel,
                program,
                key,
                velocity,
            });
            events.push(SfMidiEvent {
                sample: end,
                is_on: false,
                channel,
                program,
                key,
                velocity: 0,
            });
        }
        events.sort_by_key(|e| (e.sample, e.is_on));
        // Allow short natural release tail.
        let tail = (0.35 * sr) as u64;
        let total_samples = (max_end + tail).max(1);

        Self {
            synth,
            events,
            next_event: 0,
            programs: [None; 16],
            left: vec![0.0; Self::BLOCK_SIZE],
            right: vec![0.0; Self::BLOCK_SIZE],
            buf_pos: 0,
            buf_len: 0,
            current_sample: 0,
            total_samples,
        }
    }

    fn render_next_block(&mut self) {
        let now = self.current_sample;
        while let Some(ev) = self.events.get(self.next_event) {
            if ev.sample > now {
                break;
            }
            if ev.is_on {
                let current = &mut self.programs[ev.channel as usize];
                if ev.program.is_some() && *current != ev.program {
                    *current = ev.program;
                    self.synth
                        .process_midi_message(ev.channel, 0xC0, ev.program.unwrap_or(0), 0);
                }
                self.synth.note_on(ev.channel, ev.key, ev.velocity);
            } else {
                self.synth.note_off(ev.channel, ev.key);
            }
            self.next_event += 1;
        }
        let next_ev_sample = self
            .events
            .get(self.next_event)
            .map_or(self.total_samples, |e| e.sample);
        let remaining = self.total_samples.saturating_sub(now) as usize;
        let to_ev = next_ev_sample.saturating_sub(now) as usize;
        let count = Self::BLOCK_SIZE.min(remaining).min(to_ev.max(1));
        self.synth
            .render(&mut self.left[..count], &mut self.right[..count]);
        self.buf_pos = 0;
        self.buf_len = count;
    }
}

impl Iterator for SoundFontSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.current_sample >= self.total_samples {
            return None;
        }
        if self.buf_pos >= self.buf_len {
            self.render_next_block();
        }
        let sample = ((self.left[self.buf_pos] + self.right[self.buf_pos]) * 0.5).clamp(-1.0, 1.0);
        self.buf_pos += 1;
        self.current_sample += 1;
        Some(sample)
    }
}

impl Source for SoundFontSource {
    fn current_frame_len(&self) -> Option<usize> {
        Some((self.total_samples - self.current_sample) as usize)
    }

    fn channels(&self) -> u16 {
        CHANNELS
    }

    fn sample_rate(&self) -> u32 {
        SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f64(
            self.total_samples as f64 / SAMPLE_RATE as f64,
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
    fn parts_get_separate_channels_that_skip_the_drum_channel() {
        let mut map = ChannelMap::default();
        let channels: Vec<i32> = (0..15).map(|p| map.channel_for(p, 40)).collect();
        assert!(!channels.contains(&9));
        assert_eq!(channels.iter().max(), Some(&15));
        assert_eq!(map.channel_for(3, 40), 3);
        assert_eq!(map.channel_for(3, 41), 0, "sixteenth pair wraps");
    }

    #[test]
    fn instruments_and_drums_sound_different() {
        let render = |channel: u8, program: u8, midi: u8| -> Vec<f32> {
            let mut ev = PlaybackEvent::default();
            ev.duration_secs = 0.3;
            ev.pitch_midi = midi;
            ev.velocity = 100;
            ev.channel = channel;
            ev.program = program;
            PlaybackSource::new(vec![ev]).collect()
        };
        let sounds = [
            render(0, 0, 60),
            render(0, 40, 60),
            render(0, 73, 60),
            render(0, 71, 60),
            render(0, 56, 60),
            render(9, 0, 36),
            render(9, 0, 38),
            render(9, 0, 42),
            render(9, 0, 49),
        ];
        for (i, a) in sounds.iter().enumerate() {
            let peak = a.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
            assert!((0.02..0.6).contains(&peak), "sound {i} peaks at {peak}");
            for b in &sounds[i + 1..] {
                let n = a.len().min(b.len()).min(4000);
                let diff: f32 = a[..n].iter().zip(&b[..n]).map(|(x, y)| (x - y).abs()).sum();
                assert!(diff / n as f32 > 0.002, "sound {i} matches a later one");
            }
        }
        // A crash cymbal rings on after a short written note; a closed hi-hat does not.
        assert!(sounds[8].len() > 40_000 && sounds[7].len() < 8_000);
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
