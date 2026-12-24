mod mix;
mod output;
mod timbre;

pub use mix::{volume_gain, MixLevels};

use mix::{stereo_gains, Frames, SharedMix, Stereo, Strip};
use output::{DefaultDevice, Output};
use timbre::Voice;

use oxisynth::{MidiEvent, SoundFont, Synth, SynthDescriptor};
use rodio::{Decoder, Source};
use ruscore_core::{
    mixer::StripMix, percussion::DRUM_CHANNEL, tab::without_doubled_tabs, to_playback_events, written_score, MetronomeConfig, NoteAddr,
    PlaybackEvent, PlaybackOptions, Score,
};
use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SAMPLE_RATE: u32 = 44100;
/// Frames between two looks at the mixer in the built-in synthesizer.
const MIX_BLOCK: u64 = 256;
/// Share of the way to a new level covered per frame, some ten milliseconds in all.
const GAIN_GLIDE: f32 = 0.01;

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
    output: RefCell<Output>,
    default_device: DefaultDevice,
    /// When a new device was last looked for, not to try all the time while there is none.
    looked: Cell<Option<Instant>>,
    /// The score being played or paused, to go on with on another device.
    events: RefCell<Option<Arc<Vec<PlaybackEvent>>>>,
    soundfont: Mutex<Option<SharedFont>>,
    state: Arc<Mutex<PlaybackState>>,
    mix: SharedMix,
}

struct PlaybackState {
    playing: bool,
    volume: f32,
    start_time: Option<Instant>,
    paused_offset_secs: f64,
    origin_secs: f64,
    total_duration_secs: f64,
}

/// Keep Windows from unloading its sound system when the thread that first used it ends: `cpal`
/// goes on using an object it made there, which would then crash.
fn keep_sound_system_loaded() {
    #[cfg(windows)]
    {
        #[link(name = "ole32")]
        extern "system" {
            fn CoIncrementMTAUsage(cookie: *mut *mut std::ffi::c_void) -> i32;
        }
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let mut cookie = std::ptr::null_mut();
            // SAFETY: `cookie` is valid for the call. It is never given back, so this lasts
            // until the program ends. If the call fails, things are as they were without it.
            unsafe { CoIncrementMTAUsage(&mut cookie) };
        });
    }
}

impl AudioEngine {
    pub fn new() -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        keep_sound_system_loaded();
        let output = Output::open()?;
        let default_device = DefaultDevice::watch(output.device());

        Ok(Self {
            output: RefCell::new(output),
            default_device,
            looked: Cell::new(None),
            events: RefCell::new(None),
            soundfont: Mutex::new(None),
            state: Arc::new(Mutex::new(PlaybackState {
                playing: false,
                volume: 1.0,
                start_time: None,
                paused_offset_secs: 0.0,
                origin_secs: 0.0,
                total_duration_secs: 0.0,
            })),
            mix: SharedMix::default(),
        })
    }

    /// Move to the current default device if the one in use is gone or no longer the default,
    /// going on with the score where it was.
    fn follow_device(&self) {
        if !self.output.borrow().is_outdated(self.default_device.name().as_deref()) {
            return;
        }
        if self.looked.get().is_some_and(|at| at.elapsed() < Duration::from_millis(500)) {
            return;
        }
        self.looked.set(Some(Instant::now()));
        let Ok(new) = Output::open() else { return };
        self.default_device.set(new.device());
        let secs = self.position_secs();
        let was_playing = self.state.lock().unwrap().playing;
        let nothing_to_play = self.output.replace(new).sink.empty();
        if nothing_to_play {
            return;
        }
        let events = self.events.borrow().clone();
        let resumed = events.is_some_and(|events| self.start_events(&events, secs).is_ok());
        if !resumed {
            self.stop();
        } else if !was_playing {
            self.pause();
        }
    }

    /// Play an audio file from disk.
    pub fn play(&self, path: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.stop();
        self.follow_device();
        let file = File::open(path)?;
        let reader = BufReader::new(file);
        let source = Decoder::new(reader)?;
        let dur = source.total_duration().map_or(0.0, |d| d.as_secs_f64());
        let mut output = self.output.borrow_mut();
        let sink = output.renew_sink()?;
        sink.set_volume(self.volume());
        sink.append(source);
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

    /// Use a SoundFont from the next note or playback on. Without one, the built-in synthesizer
    /// plays.
    pub fn set_soundfont(&self, font: Option<LoadedSoundFont>) {
        *self.soundfont.lock().unwrap() = font.map(|f| f.0);
    }

    /// Play a score with full options (tempo multiplier, metronome click track, start offset).
    pub fn play_score_with_config(
        &self,
        score: &Score,
        cfg: ScorePlaybackConfig,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.stop();
        self.follow_device();
        let events = Arc::new(Self::compute_events(score, cfg.tempo_multiplier, cfg.metronome));
        self.start_events(&events, cfg.start_secs)?;
        *self.events.borrow_mut() = Some(events);
        Ok(())
    }

    /// Play `events` from `start_secs` on, instead of what was playing.
    fn start_events(&self, events: &[PlaybackEvent], start_secs: f64) -> Result<(), rodio::PlayError> {
        let total_score_secs = events
            .iter()
            .map(|e| e.time_secs + e.duration_secs)
            .fold(0.0_f64, f64::max);

        let origin = start_secs.max(0.0).min(total_score_secs);
        let shifted: Vec<PlaybackEvent> = events
            .iter()
            .cloned()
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
        let mut output = self.output.borrow_mut();
        let sink = output.renew_sink()?;
        sink.set_volume(self.volume());
        let mix = self.mix.clone();
        let remaining_secs = if let Some(sf) = sf_opt {
            let source = Stereo::new(SoundFontSource::new(sf, shifted, mix));
            let secs = source.total_duration().map_or(0.0, |d| d.as_secs_f64());
            sink.append(source);
            secs
        } else {
            let source = Stereo::new(PlaybackSource::new(shifted, mix));
            let secs = source.total_duration().map_or(0.0, |d| d.as_secs_f64());
            sink.append(source);
            secs
        };

        let mut state = self.state.lock().unwrap();
        state.playing = remaining_secs > 0.01;
        state.paused_offset_secs = 0.0;
        state.origin_secs = origin;
        state.total_duration_secs = total_score_secs;
        state.start_time = Some(Instant::now());
        Ok(())
    }

    pub fn stop(&self) {
        self.output.borrow().sink.stop();
        *self.events.borrow_mut() = None;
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
            self.output.borrow().sink.pause();
        }
    }

    pub fn resume(&self) {
        self.follow_device();
        let output = self.output.borrow();
        let mut state = self.state.lock().unwrap();
        if !state.playing && !output.sink.empty() {
            state.playing = true;
            state.start_time = Some(Instant::now());
            output.sink.play();
        }
    }

    /// Change instrument and metronome levels, also of what is playing.
    pub fn set_mix(&self, levels: MixLevels) {
        *self.mix.lock().unwrap() = levels;
    }

    /// Loudness of everything together, 1.0 as written.
    pub fn set_volume(&self, volume: f32) {
        let v = volume.clamp(0.0, 2.0);
        let output = self.output.borrow();
        output.sink.set_volume(v);
        output.preview.set_volume(v);
        self.state.lock().unwrap().volume = v;
    }

    pub fn volume(&self) -> f32 {
        self.state.lock().unwrap().volume
    }

    /// Also moves to another sound device if needed, so ask often while playing.
    pub fn is_playing(&self) -> bool {
        self.follow_device();
        let mut state = self.state.lock().unwrap();
        if state.playing && self.output.borrow().sink.empty() {
            state.playing = false;
            state.start_time = None;
            state.paused_offset_secs = 0.0;
            state.origin_secs = 0.0;
        }
        state.playing
    }

    /// Returns the estimated playback position in seconds on the full score timeline.
    pub fn get_position_secs(&self) -> f64 {
        self.follow_device();
        self.position_secs()
    }

    fn position_secs(&self) -> f64 {
        let mut state = self.state.lock().unwrap();
        if state.playing && self.output.borrow().sink.empty() {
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
    /// (`channel` 9 plays drum sounds) and level, without stopping score playback.
    pub fn play_preview(&self, midis: &[u8], channel: u8, program: u8, level: StripMix) {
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
        // The events carry no part, so they are all the first strip's.
        let mix = Arc::new(Mutex::new(MixLevels { parts: vec![level], ..Default::default() }));
        self.follow_device();
        let mut output = self.output.borrow_mut();
        let Ok(sink) = output.renew_preview() else { return };
        sink.set_volume(self.volume());
        if let Some(sf) = sf_opt {
            sink.append(Stereo::new(SoundFontSource::new(sf, events, mix)));
        } else {
            sink.append(Stereo::new(PlaybackSource::new(events, mix)));
        }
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
    /// Index into the source's strips.
    strip: usize,
}

struct ActiveEvent {
    start_sample: u64,
    end_sample: u64,
    phase: f64,
    noise: timbre::Noise,
    voice: Voice,
    freq: f64,
    gain: f32,
    /// Index into the source's strips.
    strip: usize,
}

/// One mixer strip in the built-in synthesizer.
struct SynthStrip {
    strip: Strip,
    /// This frame's sound before the level is applied.
    sample: f32,
    gains: (f32, f32),
    target: (f32, f32),
}

/// Sound that synthesizes each instrument family and drum sound, plus crisp
/// woodblock ticks for metronome events.
struct PlaybackSource {
    pending: Vec<ScheduledEvent>,
    next_pending: usize,
    active: Vec<ActiveEvent>,
    strips: Vec<SynthStrip>,
    mix: SharedMix,
    sample_rate: u32,
    current_sample: u64,
    total_samples: u64,
}

impl PlaybackSource {
    fn new(events: Vec<PlaybackEvent>, mix: SharedMix) -> Self {
        let sr = SAMPLE_RATE as f64;
        let mut strips: Vec<SynthStrip> = Vec::new();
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
                let owner = if e.is_metronome {
                    Strip::Metronome
                } else {
                    Strip::Part(e.part_index)
                };
                let strip = strips.iter().position(|s| s.strip == owner).unwrap_or_else(|| {
                    strips.push(SynthStrip {
                        strip: owner,
                        sample: 0.0,
                        gains: (0.0, 0.0),
                        target: (0.0, 0.0),
                    });
                    strips.len() - 1
                });
                Some(ScheduledEvent {
                    start_sample: start,
                    end_sample: end,
                    voice,
                    freq,
                    gain,
                    strip,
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
            strips,
            mix,
            sample_rate: SAMPLE_RATE,
            current_sample: 0,
            total_samples,
        }
    }

    fn midi_to_freq(midi: u8) -> f32 {
        440.0 * 2.0f32.powf((midi as f32 - 69.0) / 12.0)
    }
}

impl Frames for PlaybackSource {
    fn next_frame(&mut self) -> Option<(f32, f32)> {
        if self.current_sample >= self.total_samples {
            return None;
        }

        let now = self.current_sample;
        if now.is_multiple_of(MIX_BLOCK) {
            let mix = self.mix.lock().unwrap();
            for strip in &mut self.strips {
                strip.target = stereo_gains(mix.strip(strip.strip));
                if now == 0 {
                    strip.gains = strip.target;
                }
            }
        }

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
                strip: ev.strip,
            });
            self.next_pending += 1;
        }

        let sr = self.sample_rate as f32;
        for strip in &mut self.strips {
            strip.sample = 0.0;
            // Slide to a new level, as a jump would click.
            strip.gains.0 += (strip.target.0 - strip.gains.0) * GAIN_GLIDE;
            strip.gains.1 += (strip.target.1 - strip.gains.1) * GAIN_GLIDE;
        }

        let strips = &mut self.strips;
        self.active.retain_mut(|ev| {
            if now >= ev.end_sample {
                return false;
            }
            let elapsed = (now - ev.start_sample) as f32 / sr;
            let remaining = (ev.end_sample - now) as f32 / sr;
            strips[ev.strip].sample +=
                ev.gain * ev.voice.sample(ev.phase, elapsed, remaining, &mut ev.noise);
            ev.phase += std::f64::consts::TAU * ev.voice.pitch(ev.freq, elapsed) / f64::from(sr);
            true
        });

        self.current_sample += 1;
        Some(self.strips.iter().fold((0.0, 0.0), |(left, right), s| {
            (left + s.sample * s.gains.0, right + s.sample * s.gains.1)
        }))
    }

    fn position(&self) -> u64 {
        self.current_sample
    }

    fn total(&self) -> u64 {
        self.total_samples
    }
}

struct SfMidiEvent {
    sample: u64,
    is_on: bool,
    channel: u8,
    /// General MIDI program the channel must be set to, or `None` for a drum kit.
    program: Option<u8>,
    key: u8,
    velocity: u8,
}

/// Gives every (part, program) pair and every drum kit its own synthesizer channel, whatever
/// channel numbers the score stores, so parts never share or overwrite each other's sound and
/// each has its own volume. The metronome keeps the drum channel.
#[derive(Default)]
struct ChannelMap {
    /// Part and program; a kit has no program.
    pairs: Vec<(usize, Option<u8>)>,
}

impl ChannelMap {
    /// As many channels as the synthesizer can have.
    const MAX_CHANNELS: usize = 240;

    /// Channels wrap when they run out; the sound is then reselected note by note.
    fn channel_for(&mut self, part: usize, program: Option<u8>) -> u8 {
        let pair = (part, program);
        let slot = self.pairs.iter().position(|p| *p == pair).unwrap_or_else(|| {
            self.pairs.push(pair);
            self.pairs.len() - 1
        });
        let channel = (slot % (Self::MAX_CHANNELS - 1)) as u8;
        if channel >= DRUM_CHANNEL {
            channel + 1
        } else {
            channel
        }
    }

    /// Channels the synthesizer needs, which must be a multiple of sixteen.
    fn channel_count(&self) -> u8 {
        (self.pairs.len() + 1).next_multiple_of(16).min(Self::MAX_CHANNELS) as u8
    }

    /// Every channel in use with the mixer strip it follows.
    fn strips(&mut self) -> Vec<ChannelStrip> {
        let mut strips = vec![ChannelStrip::new(DRUM_CHANNEL, Strip::Metronome)];
        for (part, program) in self.pairs.clone() {
            strips.push(ChannelStrip::new(self.channel_for(part, program), Strip::Part(part)));
        }
        strips
    }
}

/// A synthesizer channel following one mixer strip.
struct ChannelStrip {
    channel: u8,
    strip: Strip,
    /// What the synthesizer was last told; `None` before the first block.
    sent: Option<StripMix>,
}

impl ChannelStrip {
    const VOLUME: u8 = 7;
    const PAN: u8 = 10;
    /// Largest change per block, so a moved slider glides instead of clicking.
    const STEP: u8 = 16;

    fn new(channel: u8, strip: Strip) -> Self {
        Self { channel, strip, sent: None }
    }

    fn follow(&mut self, synth: &mut Synth, target: StripMix) {
        if self.sent == Some(target) {
            return;
        }
        let glide = |from: u8, to: u8| {
            to.clamp(from.saturating_sub(Self::STEP), from.saturating_add(Self::STEP))
        };
        let next = self.sent.map_or(target, |sent| StripMix {
            volume: glide(sent.volume, target.volume),
            pan: glide(sent.pan, target.pan),
        });
        for (ctrl, value) in [(Self::VOLUME, next.volume), (Self::PAN, next.pan)] {
            let _ = synth.send_event(MidiEvent::ControlChange { channel: self.channel, ctrl, value });
        }
        self.sent = Some(next);
    }
}

/// A loaded SoundFont shared by score playback and note previews. `oxisynth` fonts cannot be
/// cloned and may hold hundreds of megabytes, so the one copy is lent to a synthesizer just
/// while a note starts; sounding notes keep their own handle on the samples they need.
#[derive(Clone)]
struct SharedFont(Arc<Mutex<Option<SoundFont>>>);

impl SharedFont {
    fn new(font: SoundFont) -> Self {
        Self(Arc::new(Mutex::new(Some(font))))
    }

    /// Start a note with `program`'s sound, or a drum kit's when there is none. A note the font has
    /// no sound for is skipped, so the rest of the score still plays.
    fn note_on(&self, synth: &mut Synth, channel: u8, program: Option<u8>, key: u8, vel: u8) {
        let mut slot = self.0.lock().unwrap();
        let Some(font) = slot.take() else {
            return;
        };
        let id = synth.add_font(font, false);
        if program.is_none() {
            // Kits are in bank 128. The drum channel is there already and ignores this.
            for (ctrl, value) in [(0, 1), (32, 0)] {
                let _ = synth.send_event(MidiEvent::ControlChange { channel, ctrl, value });
            }
        }
        let _ = synth.send_event(MidiEvent::ProgramChange {
            channel,
            program_id: program.unwrap_or(0),
        });
        // `oxisynth` panics on a note for a channel without a preset.
        if synth.channel_preset(channel).is_some() {
            let _ = synth.send_event(MidiEvent::NoteOn { channel, key, vel });
        }
        *slot = synth.remove_font(id, false);
    }
}

/// A SoundFont in memory, ready for [`AudioEngine::set_soundfont`].
pub struct LoadedSoundFont(SharedFont);

impl LoadedSoundFont {
    /// Read a `.sf2` or `.sf3` file. A large or compressed one takes seconds, so do this away
    /// from the interface; `oxisynth` panics on some damaged `.sf3` files.
    pub fn open(path: &Path) -> Result<Self, String> {
        let mut file = File::open(path).map_err(|e| format!("Failed to open SoundFont: {e}"))?;
        let font =
            SoundFont::load(&mut file).map_err(|e| format!("Invalid SoundFont file: {e:?}"))?;
        Ok(Self(SharedFont::new(font)))
    }
}

/// SoundFont synthesizer. `oxisynth` is used because it applies the font's modulators:
/// some instruments, such as the MuseScore piano, are close to silent without them.
struct SoundFontSource {
    synth: Synth,
    font: SharedFont,
    mix: SharedMix,
    strips: Vec<ChannelStrip>,
    events: Vec<SfMidiEvent>,
    next_event: usize,
    left: Vec<f32>,
    right: Vec<f32>,
    buf_pos: usize,
    buf_len: usize,
    current_sample: u64,
    total_samples: u64,
}

impl SoundFontSource {
    const BLOCK_SIZE: usize = 256;
    /// Brings a typical General MIDI font to about the loudness of the built-in synthesizer.
    const GAIN: f32 = 1.0;

    fn new(font: SharedFont, playback_events: Vec<PlaybackEvent>, mix: SharedMix) -> Self {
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
                (end, DRUM_CHANNEL, None, key, e.velocity)
            } else {
                let end = ((e.time_secs + e.duration_secs).max(0.0) * sr).ceil() as u64;
                let key = e.pitch_midi;
                let velocity = e.velocity;
                let program = (e.channel != DRUM_CHANNEL).then_some(e.program);
                (end, channels.channel_for(e.part_index, program), program, key, velocity)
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
        let synth = Synth::new(SynthDescriptor {
            sample_rate: SAMPLE_RATE as f32,
            gain: Self::GAIN,
            midi_channels: channels.channel_count(),
            ..Default::default()
        })
        .expect("valid soundfont synthesizer settings");

        Self {
            synth,
            font,
            mix,
            strips: channels.strips(),
            events,
            next_event: 0,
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
        {
            let mix = self.mix.lock().unwrap();
            for strip in &mut self.strips {
                strip.follow(&mut self.synth, mix.strip(strip.strip));
            }
        }
        while let Some(ev) = self.events.get(self.next_event) {
            if ev.sample > now {
                break;
            }
            if ev.is_on {
                self.font
                    .note_on(&mut self.synth, ev.channel, ev.program, ev.key, ev.velocity);
            } else {
                let _ = self.synth.send_event(MidiEvent::NoteOff {
                    channel: ev.channel,
                    key: ev.key,
                });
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
            .write((&mut self.left[..count], &mut self.right[..count]));
        self.buf_pos = 0;
        self.buf_len = count;
    }
}

impl Frames for SoundFontSource {
    fn next_frame(&mut self) -> Option<(f32, f32)> {
        if self.current_sample >= self.total_samples {
            return None;
        }
        if self.buf_pos >= self.buf_len {
            self.render_next_block();
        }
        let frame = (self.left[self.buf_pos], self.right[self.buf_pos]);
        self.buf_pos += 1;
        self.current_sample += 1;
        Some(frame)
    }

    fn position(&self) -> u64 {
        self.current_sample
    }

    fn total(&self) -> u64 {
        self.total_samples
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::{
        to_playback_events, Clef, Duration, Measure, Note, Part, Pitch, PlaybackOptions, Score,
        Staff, Step,
    };

    /// Every frame of `source`, left and right apart.
    fn sides(mut source: impl Frames) -> (Vec<f32>, Vec<f32>) {
        std::iter::from_fn(|| source.next_frame()).unzip()
    }

    fn left(source: impl Frames) -> Vec<f32> {
        sides(source).0
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    fn event(part: usize, channel: u8, program: u8) -> PlaybackEvent {
        let mut ev = PlaybackEvent::default();
        ev.duration_secs = 0.5;
        ev.pitch_midi = 60;
        ev.velocity = 90;
        ev.part_index = part;
        ev.channel = channel;
        ev.program = program;
        ev
    }

    fn mix(parts: &[(u8, u8)]) -> SharedMix {
        let parts = parts.iter().map(|&(volume, pan)| StripMix { volume, pan }).collect();
        Arc::new(Mutex::new(MixLevels { parts, ..Default::default() }))
    }

    /// Both synthesizers playing `events`.
    fn both(events: &[PlaybackEvent], mix: &SharedMix) -> [(Vec<f32>, Vec<f32>); 2] {
        [
            sides(PlaybackSource::new(events.to_vec(), mix.clone())),
            sides(SoundFontSource::new(muffled_font(), events.to_vec(), mix.clone())),
        ]
    }

    #[test]
    fn a_default_mix_is_centred_and_as_loud_as_without_one() {
        let events = [event(0, 0, 0)];
        let plain = both(&events, &SharedMix::default());
        let set = both(&events, &mix(&[(100, 64)]));
        for ((l, r), (l2, r2)) in plain.iter().zip(&set) {
            assert!(peak(l) > 0.02);
            assert_eq!(l, l2);
            assert_eq!(r, r2);
            // A SoundFont's reverb is not quite the same on both sides.
            assert!((peak(l) / peak(r) - 1.0).abs() < 0.03, "{} and {}", peak(l), peak(r));
        }
        // The built-in sound itself, before any mixing.
        let voice = Voice::instrument(0);
        let mut noise = timbre::Noise::new(0);
        let mut phase = 0.0;
        for (i, sample) in plain[0].0.iter().take(500).enumerate() {
            let t = i as f32 / SAMPLE_RATE as f32;
            let raw = 90.0 / 127.0 * 0.3 * voice.sample(phase, t, 0.5 - t, &mut noise);
            let freq = f64::from(PlaybackSource::midi_to_freq(60));
            phase += std::f64::consts::TAU * voice.pitch(freq, t) / f64::from(SAMPLE_RATE);
            assert!((raw - sample).abs() < 1e-3, "frame {i}: {raw} became {sample}");
        }
    }

    #[test]
    fn volume_and_pan_act_on_their_own_instrument_only() {
        let events = [event(0, 0, 0), event(1, 0, 0)];
        let solo = both(&events[..1], &SharedMix::default());
        for (i, (l, r)) in both(&events, &mix(&[(100, 64), (0, 64)])).iter().enumerate() {
            assert!((peak(l) / peak(&solo[i].0) - 1.0).abs() < 0.02, "the second is silent");
            assert!((peak(r) / peak(&solo[i].1) - 1.0).abs() < 0.02);
        }
        for (i, (l, _)) in both(&events[..1], &mix(&[(50, 64)])).iter().enumerate() {
            let ratio = peak(l) / peak(&solo[i].0);
            assert!((ratio - volume_gain(50)).abs() < 0.03, "synth {i} plays at {ratio}");
        }
        for (l, r) in both(&events[..1], &mix(&[(100, 0)])) {
            assert!(peak(&l) > 0.05 && peak(&r) < 0.01);
        }
    }

    #[test]
    fn levels_change_while_playing() {
        let levels = mix(&[(100, 64)]);
        let sources: [Box<dyn Frames>; 2] = [
            Box::new(PlaybackSource::new(vec![event(0, 0, 0)], levels.clone())),
            Box::new(SoundFontSource::new(muffled_font(), vec![event(0, 0, 0)], levels.clone())),
        ];
        for mut source in sources {
            levels.lock().unwrap().parts[0].volume = 100;
            let mut run = |n: usize| -> Vec<f32> {
                (0..n).map_while(|_| source.next_frame()).map(|f| f.0).collect()
            };
            assert!(peak(&run(4000)) > 0.02);
            levels.lock().unwrap().parts[0].volume = 0;
            run(4000);
            assert!(peak(&run(2000)) < 1e-3, "muted within a tenth of a second");
            levels.lock().unwrap().parts[0].volume = 100;
            run(3000);
            assert!(peak(&run(2000)) > 0.01, "the held note comes back");
        }
    }

    #[test]
    fn the_metronome_has_its_own_level() {
        let mut click = event(0, 9, 0);
        click.is_metronome = true;
        click.pitch_midi = 76;
        let levels = mix(&[(0, 64)]);
        let loud = peak(&left(PlaybackSource::new(vec![click.clone()], levels.clone())));
        assert!(loud > 0.05, "an instrument's level leaves it alone");
        levels.lock().unwrap().metronome = 50;
        let soft = peak(&left(PlaybackSource::new(vec![click], levels)));
        assert!((soft / loud - 0.25).abs() < 0.01);
    }

    #[test]
    fn stereo_reports_its_length_in_samples() {
        let mut source = Stereo::new(PlaybackSource::new(vec![event(0, 0, 0)], SharedMix::default()));
        let total = source.current_frame_len().unwrap();
        assert_eq!(total, 2 * source.frames_total());
        source.next();
        assert_eq!(source.current_frame_len(), Some(total - 1));
        assert_eq!(source.count(), total - 1);
    }

    #[test]
    fn each_drum_kit_has_its_own_level() {
        let font = test_font(true);
        let events = [event(0, DRUM_CHANNEL, 0), event(1, DRUM_CHANNEL, 0)];
        let heard = |events: &[PlaybackEvent], levels: &SharedMix| {
            peak(&left(SoundFontSource::new(font.clone(), events.to_vec(), levels.clone())))
        };
        let one = heard(&events[..1], &SharedMix::default());
        assert!(one > 0.02, "a kit away from the drum channel finds the drums");
        assert!((heard(&events, &mix(&[(0, 64), (100, 64)])) / one - 1.0).abs() < 0.02);
        assert!(heard(&events, &mix(&[(0, 64), (0, 64)])) < 1e-3);
    }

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
        let channels: Vec<u8> = (0..239).map(|p| map.channel_for(p, Some(40))).collect();
        assert!(!channels.contains(&9));
        assert_eq!((channels.iter().max(), map.channel_count()), (Some(&239), 240));
        assert_eq!(map.channel_for(3, Some(40)), 3);
        assert_eq!(map.channel_for(3, Some(41)), 0, "wraps when channels run out");
        assert_eq!(ChannelMap::default().channel_count(), 16);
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
            left(PlaybackSource::new(vec![ev], SharedMix::default()))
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
        let source = Stereo::new(PlaybackSource::new(events, SharedMix::default()));
        let samples: Vec<f32> = source.take(100).collect();
        assert_eq!(samples.len(), 100);
        assert!(samples.iter().any(|s| *s != 0.0));
    }

    #[test]
    fn playback_source_total_duration() {
        let score = score_with_notes();
        let events = to_playback_events(&score, &PlaybackOptions::default());
        let source = Stereo::new(PlaybackSource::new(events, SharedMix::default()));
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

    /// Used to crash on Windows: the sound system was unloaded with the first thread.
    #[test]
    fn sound_can_start_again_after_the_thread_that_first_started_it_ends() {
        use rodio::cpal::traits::HostTrait;
        for _ in 0..5 {
            // Only look for a device: opening one keeps the sound system loaded by itself.
            let start = || {
                keep_sound_system_loaded();
                let _device = rodio::cpal::default_host().default_output_device();
            };
            std::thread::spawn(start).join().unwrap();
        }
    }

    /// Run `test` on a silent engine, and fail if it freezes.
    fn on_silent_engine(test: impl FnOnce(AudioEngine) + Send + 'static) {
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // Without a sound device there is nothing to test.
            if let Ok(engine) = AudioEngine::new() {
                engine.set_volume(0.0);
                test(engine);
            }
            done.send(()).unwrap();
        });
        wait.recv_timeout(std::time::Duration::from_secs(20)).expect("failed or froze");
    }

    /// Used to freeze the app: the second sound waited for the first to end on a dead device.
    #[test]
    fn unplugging_the_sound_device_does_not_freeze() {
        on_silent_engine(|engine| {
            let score = score_with_notes();
            engine.play_score(&score).unwrap();
            engine.output.borrow_mut().unplug();
            // As if no other device was there to move to.
            engine.looked.set(Some(Instant::now() + std::time::Duration::from_secs(60)));
            for _ in 0..3 {
                engine.play_score(&score).unwrap();
                engine.play_preview(&[60], 0, 0, StripMix::default());
                engine.pause();
                engine.resume();
                engine.stop();
            }
        });
    }

    #[test]
    fn playback_goes_on_after_the_sound_device_is_unplugged() {
        on_silent_engine(|engine| {
            let score = score_with_notes();
            for paused in [false, true] {
                let cfg = ScorePlaybackConfig { start_secs: 0.3, ..Default::default() };
                engine.play_score_with_config(&score, cfg).unwrap();
                if paused {
                    engine.pause();
                }
                engine.output.borrow_mut().unplug();
                engine.looked.set(None);
                assert_eq!(engine.is_playing(), !paused);
                assert!(!engine.output.borrow().is_outdated(None), "still on the old device");
                let at = engine.get_position_secs();
                assert!((0.3..1.0).contains(&at), "went on at {at}");
                engine.resume();
                assert!(engine.is_playing());
                // The new device really plays it to the end.
                let end = Instant::now() + std::time::Duration::from_secs(9);
                while engine.is_playing() && Instant::now() < end {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                assert!(!engine.is_playing());
            }
        });
    }

    #[test]
    fn another_default_device_is_followed() {
        on_silent_engine(|engine| {
            engine.play_score(&score_with_notes()).unwrap();
            let device = engine.output.borrow().device();
            assert!(!engine.output.borrow().is_outdated(device.as_deref()));
            assert!(engine.output.borrow().is_outdated(Some("Other headphones")));
            engine.default_device.set(Some("Other headphones".into()));
            assert!(engine.is_playing());
            assert_eq!(engine.default_device.name(), device);
        });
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
        let source = Stereo::new(PlaybackSource::new(events, SharedMix::default()));
        let samples: Vec<f32> = source.take(1024).collect();
        assert!(samples.iter().all(|s| (-1.0..=1.0).contains(s)));
        assert!(samples.iter().any(|s| s.abs() > 0.01));

        if let Ok(engine) = AudioEngine::new() {
            engine.set_position_secs(0.5);
            assert!((engine.get_position_secs() - 0.5).abs() < 0.01);
        }
    }

    /// A one-instrument SoundFont whose low-pass filter starts almost closed and is opened by a
    /// velocity modulator, as in the MuseScore General piano.
    fn muffled_font() -> SharedFont {
        test_font(false)
    }

    /// The same, with the sound also in the percussion bank if `kit`.
    fn test_font(kit: bool) -> SharedFont {
        fn chunk(id: &[u8], data: &[u8]) -> Vec<u8> {
            let mut out = id.to_vec();
            out.extend((data.len() as u32).to_le_bytes());
            out.extend(data);
            out.resize(out.len().next_multiple_of(2), 0);
            out
        }
        fn list(id: &[u8], chunks: &[Vec<u8>]) -> Vec<u8> {
            chunk(b"LIST", &[id.to_vec(), chunks.concat()].concat())
        }
        fn words(values: &[u16]) -> Vec<u8> {
            values.iter().flat_map(|v| v.to_le_bytes()).collect()
        }
        fn name(text: &str) -> Vec<u8> {
            let mut out = text.as_bytes().to_vec();
            out.resize(20, 0);
            out
        }
        const LEN: u32 = 44_100;
        // Harmonics from 1 kHz up only, so a closed filter leaves next to nothing.
        let wave: Vec<u16> = (0..LEN + 46)
            .map(|i| if i < LEN && i % 44 < 22 { 12_000_i16 } else { -12_000 } as u16)
            .collect();
        let sample = |text: &str, end: u32| {
            let mut out = name(text);
            for v in [0, end, 0, end, SAMPLE_RATE] {
                out.extend(v.to_le_bytes());
            }
            out.extend([60, 0]);
            out.extend(words(&[0, u16::from(end > 0)]));
            out
        };
        let preset = |text: &str, bank: u16, bag: u16| {
            [name(text), words(&[0, bank, bag, 0, 0, 0, 0, 0, 0])].concat()
        };
        let (mut presets, mut bags, mut zones) = (preset("Piano", 0, 0), vec![0, 0], vec![41, 0]);
        if kit {
            presets.extend(preset("Kit", 128, 1));
            bags.extend([1, 0]);
            zones.extend([41, 0]);
        }
        let last = bags.len() as u16 / 2;
        presets.extend(preset("EOP", 0, last));
        bags.extend([last, 0]);
        zones.extend([0, 0]);
        // Velocity (source 2, rising) to filter cutoff (generator 8), up to +12000 cents.
        let opens_filter = words(&[2, 8, 12_000, 0, 0]);
        let none = vec![0; 10];
        let body = [
            b"sfbk".to_vec(),
            list(
                b"INFO",
                &[
                    chunk(b"ifil", &words(&[2, 1])),
                    chunk(b"isng", b"EMU8000\0"),
                    chunk(b"INAM", b"Test\0\0"),
                ],
            ),
            list(b"sdta", &[chunk(b"smpl", &words(&wave))]),
            list(
                b"pdta",
                &[
                    chunk(b"phdr", &presets),
                    chunk(b"pbag", &words(&bags)),
                    chunk(b"pmod", &none),
                    chunk(b"pgen", &words(&zones)),
                    chunk(b"inst", &[name("Piano"), words(&[0]), name("EOI"), words(&[1])].concat()),
                    chunk(b"ibag", &words(&[0, 0, 2, 1])),
                    chunk(b"imod", &[opens_filter, none.clone()].concat()),
                    chunk(b"igen", &words(&[8, 1500, 53, 0, 0, 0])),
                    chunk(b"shdr", &[sample("Wave", LEN), sample("EOS", 0)].concat()),
                ],
            ),
        ]
        .concat();
        let bytes = chunk(b"RIFF", &body);
        SharedFont::new(SoundFont::load(&mut std::io::Cursor::new(bytes)).expect("test font loads"))
    }

    fn font_peak(font: &SharedFont, channel: u8, program: u8) -> f32 {
        let mut ev = PlaybackEvent::default();
        ev.duration_secs = 0.3;
        ev.pitch_midi = 60;
        ev.velocity = 90;
        ev.channel = channel;
        ev.program = program;
        peak(&left(SoundFontSource::new(font.clone(), vec![ev], SharedMix::default())))
    }

    #[test]
    fn soundfont_modulators_open_the_filter() {
        let peak = font_peak(&muffled_font(), 0, 0);
        assert!((0.02..=1.0).contains(&peak), "peaks at {peak}");
    }

    #[test]
    fn a_soundfont_without_the_instrument_or_drums_does_not_crash() {
        let font = muffled_font();
        assert!(font_peak(&font, 0, 40) > 0.0, "falls back to the piano");
        font_peak(&font, DRUM_CHANNEL, 0);
        assert!(font_peak(&font, 0, 0) > 0.0, "still plays afterwards");
    }

    #[test]
    fn playback_and_preview_share_one_soundfont() {
        let font = muffled_font();
        let source = || {
            let mut ev = PlaybackEvent::default();
            ev.duration_secs = 0.2;
            ev.pitch_midi = 60;
            ev.velocity = 90;
            Stereo::new(SoundFontSource::new(font.clone(), vec![ev], SharedMix::default()))
        };
        let (a, b): (Vec<f32>, Vec<f32>) = source().zip(source()).unzip();
        assert!(a.iter().any(|s| s.abs() > 0.02) && a == b);
    }
}
