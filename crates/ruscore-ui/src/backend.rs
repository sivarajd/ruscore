use ruscore_audio::keyboard::KeyboardChoice;
use ruscore_audio::{volume_gain, AudioEngine, LoadedSoundFont, MixLevels, ScorePlaybackConfig};
use ruscore_core::details::NoteDetails;
use ruscore_core::instruments::{abbreviation, add_instrument_with_tab_command, InstrumentPreset};
use ruscore_core::mixer::{part_mix, StripMix, DEFAULT_VOLUME, MAX_LEVEL};
use ruscore_core::paper::Paper;
use ruscore_core::percussion::{mark_kit_note, DRUM_CHANNEL};
use ruscore_core::player_parts::{part_file_names, player_name};
use ruscore_core::setup::{delete_part_command, ScoreSetup};
use ruscore_core::tab::{
    add_tab_staff_command, is_doubled_tab, is_tab_staff, linked_partner, set_tuning_command, tab_config,
    TabOptions,
};
use ruscore_core::{
    AddMeasureCmd, AppScore, Articulation, Clef, Command, DeleteMeasureCmd,
    Duration, Dynamic, NoteAddr, PlaybackEvent, Score,     SetPartNameCmd, SetTransposeCmd,
    SignatureAddr, SignatureKind, TimeSignature, TimeSymbol, WrittenTempo,
};
use ruscore_io::{load_app_score, overwrite_losses, save_app_score};
use ruscore_lilypond::{render_with_lilypond_at, to_ly};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub use ruscore_lilypond::LilypondFormat as LilyPondFormat;

/// Folder holding settings, the recovery snapshot, and the recent-scores list.
///
/// Unit tests use a per-process temp folder so they never touch the user's real files.
pub(crate) fn app_data_dir() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join(format!("ruscore_test_{}", std::process::id()));
    }
    let folder = |name| std::env::var_os(name).filter(|f| !f.is_empty()).map(PathBuf::from);
    let in_home = |inside| folder("HOME").map(|home| home.join(inside));
    let base = if cfg!(target_os = "windows") {
        folder("APPDATA")
    } else if cfg!(target_os = "macos") {
        in_home("Library/Application Support")
    } else {
        folder("XDG_CONFIG_HOME").or_else(|| in_home(".config"))
    };
    base.unwrap_or_else(std::env::temp_dir).join("RuScore")
}

/// Persisted application settings (`settings.ini` in [`app_data_dir`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    pub lilypond_path: String,
    pub soundfont_path: String,
    pub theme_mode: crate::ThemeMode,
    /// Titles of the palette sections switched off in the Palettes panel.
    pub hidden_palettes: Vec<String>,
    /// Lowest and highest key of the on-screen piano, as MIDI numbers of white keys.
    pub piano_range: (u8, u8),
    /// No sound when notes are typed, edited or selected.
    pub mute_entry: bool,
    /// Typing a note name starts Note Input mode.
    pub type_to_enter: bool,
    /// Notes entered push later ones on instead of replacing them.
    pub insert_mode: bool,
    /// Loudness of all playback, and of the metronome, from 0 to 127.
    pub master_volume: u8,
    pub metronome_volume: u8,
    pub midi_keyboard: KeyboardChoice,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            lilypond_path: String::new(),
            soundfont_path: String::new(),
            theme_mode: Default::default(),
            hidden_palettes: Vec::new(),
            piano_range: (47, 84), // B2 to C6
            mute_entry: false,
            type_to_enter: true,
            insert_mode: false,
            master_volume: DEFAULT_VOLUME,
            metronome_volume: DEFAULT_VOLUME,
            midi_keyboard: KeyboardChoice::Automatic,
        }
    }
}

impl AppSettings {
    pub fn config_path() -> PathBuf {
        app_data_dir().join("settings.ini")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::config_path()).map_or_else(|_| Self::default(), |raw| Self::parse(&raw))
    }

    fn parse(raw: &str) -> Self {
        let mut settings = Self::default();
        let level = |v: &str| v.trim().parse().ok().filter(|v| *v <= MAX_LEVEL);
        for line in raw.lines() {
            if let Some((k, v)) = line.split_once('=') {
                match k.trim() {
                    "lilypond_path" => settings.lilypond_path = v.trim().to_string(),
                    "soundfont_path" => settings.soundfont_path = v.trim().to_string(),
                    "theme_mode" => settings.theme_mode = crate::ThemeMode::from_key(v),
                    "midi_keyboard" => settings.midi_keyboard = KeyboardChoice::from_setting(v),
                    "mute_entry" => settings.mute_entry = v.trim() == "1",
                    "type_to_enter" => settings.type_to_enter = v.trim() != "0",
                    "insert_mode" => settings.insert_mode = v.trim() == "1",
                    "master_volume" => {
                        settings.master_volume = level(v).unwrap_or(DEFAULT_VOLUME);
                    }
                    "metronome_volume" => {
                        settings.metronome_volume = level(v).unwrap_or(DEFAULT_VOLUME);
                    }
                    "piano_range" => {
                        let ends = v.split_once('-').map(|(a, b)| (a.trim().parse(), b.trim().parse()));
                        if let Some((Ok(low), Ok(high))) = ends {
                            if (21..=108).contains(&low) && (21..=108).contains(&high) && low < high {
                                settings.piano_range = (low, high);
                            }
                        }
                    }
                    "hidden_palettes" => {
                        settings.hidden_palettes = v
                            .split(',')
                            .map(str::trim)
                            .filter(|t| !t.is_empty())
                            .map(str::to_string)
                            .collect();
                    }
                    _ => {}
                }
            }
        }
        settings
    }

    pub fn save(&self) {
        let dest = Self::config_path();
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(dest, self.to_text());
    }

    fn to_text(&self) -> String {
        format!(
            "theme_mode={}\nlilypond_path={}\nsoundfont_path={}\nhidden_palettes={}\npiano_range={}-{}\nmute_entry={}\ntype_to_enter={}\ninsert_mode={}\nmaster_volume={}\nmetronome_volume={}\nmidi_keyboard={}\n",
            self.theme_mode.as_str(),
            self.lilypond_path.trim(),
            self.soundfont_path.trim(),
            self.hidden_palettes.join(","),
            self.piano_range.0,
            self.piano_range.1,
            u8::from(self.mute_entry),
            u8::from(self.type_to_enter),
            u8::from(self.insert_mode),
            self.master_volume,
            self.metronome_volume,
            self.midi_keyboard.to_setting()
        )
    }
}

/// A MuseScore file that saving would strip of things RuScore cannot keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverwriteWarning {
    pub path: PathBuf,
    /// What would be lost, in words for the user.
    pub losses: Vec<String>,
}

/// Where to start playing: a note, or the beginning.
type PlayFrom = Option<NoteAddr>;

/// Backend owning the score state, audio engine, and command dispatch.
///
/// Tracks `score_revision` so views reliably re-render on every mutation,
/// undo, redo, load, or new score.
pub struct Backend {
    app: AppScore,
    audio: Option<AudioEngine>,
    dirty: bool,
    score_revision: u64,
    current_path: Option<PathBuf>,
    /// The file this session wrote last, which holds nothing RuScore would drop.
    own_file: Option<PathBuf>,
    /// Shown as a question until the user decides.
    overwrite_warning: Option<OverwriteWarning>,
    tempo_multiplier: f32,
    metronome_enabled: bool,
    /// `None` for as many as fit.
    bars_per_line: Option<usize>,
    /// The instrument whose part is on the page, by number and id; `None` for the full score.
    shown_part: Option<(usize, String)>,
    playback_events: Vec<PlaybackEvent>,
    status_message: Option<(String, bool)>,
    bg_tasks: Vec<std::sync::mpsc::Receiver<(String, bool)>>,
    /// The SoundFont being read in the background.
    font_loading: Option<std::sync::mpsc::Receiver<Result<LoadedSoundFont, String>>>,
    /// Playback that waits for the SoundFont.
    play_when_loaded: Option<PlayFrom>,
    settings: AppSettings,
    last_autosave: std::time::Instant,
    /// Ids of the instruments switched to mute and solo in the mixer, for this session only.
    muted: HashSet<String>,
    solo: HashSet<String>,
    /// The mix of an instrument whose slider is being dragged, not in the score yet.
    dragged_mix: Option<(usize, StripMix)>,
    /// What the audio engine was last told, with the master volume.
    sent_levels: Option<(MixLevels, u8)>,
}

impl Backend {
    pub fn new() -> Self {
        let settings = AppSettings::load();
        let (audio, status_message) = match AudioEngine::new() {
            Ok(engine) => (Some(engine), None),
            Err(e) => (
                None,
                Some((format!("Audio unavailable: {e}"), true)),
            ),
        };
        let mut backend = Self {
            app: AppScore::default_score(),
            audio,
            dirty: false,
            score_revision: 1,
            current_path: None,
            own_file: None,
            overwrite_warning: None,
            tempo_multiplier: 1.0,
            metronome_enabled: false,
            bars_per_line: None,
            shown_part: None,
            playback_events: Vec::new(),
            status_message,
            bg_tasks: Vec::new(),
            settings,
            last_autosave: std::time::Instant::now(),
            muted: HashSet::new(),
            solo: HashSet::new(),
            dragged_mix: None,
            sent_levels: None,
            font_loading: None,
            play_when_loaded: None,
        };
        backend.load_soundfont();
        backend
    }

    /// Read the SoundFont named in the settings on a background thread, or go back to the
    /// built-in synthesizer.
    fn load_soundfont(&mut self) {
        let path = self.settings.soundfont_path.trim();
        self.font_loading = None;
        let Some(audio) = &self.audio else {
            return;
        };
        if path.is_empty() {
            audio.set_soundfont(None);
            return;
        }
        let path = PathBuf::from(path);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(LoadedSoundFont::open(&path));
        });
        self.font_loading = Some(rx);
    }

    fn poll_soundfont(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = &self.font_loading else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("The SoundFont file is damaged".into()),
        };
        self.font_loading = None;
        let play = self.play_when_loaded.take();
        let font = match result {
            Ok(font) => Some(font),
            Err(e) => {
                self.set_status(format!("{e}. Using built-in sounds."), true);
                None
            }
        };
        let loaded = font.is_some();
        if let Some(audio) = &self.audio {
            audio.set_soundfont(font);
        }
        if let (Some(from), true) = (play, loaded) {
            let _ = self.play_score_from(from.as_ref());
        }
    }

    /// Whether something runs in the background whose end the window has to notice.
    pub fn is_waiting(&self) -> bool {
        self.font_loading.is_some() || !self.bg_tasks.is_empty()
    }

    /// The mix the mixer shows for an instrument, also while a slider is dragged.
    pub fn shown_mix(&self, part: usize) -> StripMix {
        match self.dragged_mix {
            Some((dragged, mix)) if dragged == part => mix,
            _ => self.score().parts.get(part).map(part_mix).unwrap_or_default(),
        }
    }

    /// Let a dragged slider be heard without storing its value.
    pub fn preview_mix(&mut self, part: usize, mix: StripMix) {
        self.dragged_mix = Some((part, mix));
        self.sync_mixer();
    }

    /// Store an instrument's volume and pan as one undo step.
    pub fn set_part_mix(&mut self, part: usize, mix: StripMix) {
        self.dragged_mix = None;
        if self.shown_mix(part) != mix {
            self.edit_sound("Mixer changed", |app| app.set_part_mix(part, mix));
        }
        self.sync_mixer();
    }

    /// Give an instrument another General MIDI sound and let it be heard.
    pub fn set_part_sound(&mut self, part: usize, program: u8) {
        if self.score().parts.get(part).is_none_or(|p| p.midi_program == program) {
            return;
        }
        let name = format!("Sound: {}", ruscore_core::program_name(program));
        self.edit_sound(&name, |app| app.set_part_sound(part, program));
        if let Some(audio) = self.audio.as_ref().filter(|_| !self.is_playing()) {
            audio.play_preview(&[60], 0, program, self.shown_mix(part));
        }
    }

    /// Like [`Self::edit`], for changes that are heard and not seen: the page stays as it is.
    fn edit_sound(
        &mut self,
        what: &str,
        edit: impl FnOnce(&mut AppScore) -> Result<ruscore_core::ChangeHint, ruscore_core::Error>,
    ) {
        match edit(&mut self.app) {
            Ok(_) => {
                self.dirty = true;
                self.set_status(what, false);
            }
            Err(e) => self.set_status(format!("{what}: {e}"), true),
        }
    }

    pub fn is_muted(&self, id: &str) -> bool {
        self.muted.contains(id)
    }

    pub fn is_solo(&self, id: &str) -> bool {
        self.solo.contains(id)
    }

    pub fn toggle_mute(&mut self, id: &str) {
        if !self.muted.remove(id) {
            self.muted.insert(id.to_string());
        }
        self.sync_mixer();
    }

    pub fn toggle_solo(&mut self, id: &str) {
        if !self.solo.remove(id) {
            self.solo.insert(id.to_string());
        }
        self.sync_mixer();
    }

    /// Mute, solo and the part on the page belong to the score that was open.
    fn forget_open_score(&mut self) {
        self.shown_part = None;
        self.muted.clear();
        self.solo.clear();
        self.dragged_mix = None;
    }

    /// Change the loudness of all playback; `done` saves it.
    pub fn set_master_volume(&mut self, volume: u8, done: bool) {
        self.settings.master_volume = volume;
        self.level_changed(done);
    }

    pub fn set_metronome_volume(&mut self, volume: u8, done: bool) {
        self.settings.metronome_volume = volume;
        self.level_changed(done);
    }

    fn level_changed(&mut self, done: bool) {
        if done {
            self.settings.save();
        }
        self.sync_mixer();
    }

    /// Levels as they should sound now. An instrument is heard unless it is muted, or others
    /// are solo and it is not.
    fn mix_levels(&self) -> MixLevels {
        let parts = &self.score().parts;
        let any_solo = parts.iter().any(|p| self.is_solo(&p.id));
        let level = |(index, part): (usize, &ruscore_core::Part)| {
            let mut mix = self.shown_mix(index);
            if self.is_muted(&part.id) || (any_solo && !self.is_solo(&part.id)) {
                mix.volume = 0;
            }
            mix
        };
        MixLevels {
            parts: parts.iter().enumerate().map(level).collect(),
            metronome: self.settings.metronome_volume,
        }
    }

    /// Tell the audio engine about changed levels, including those from undo or another score.
    fn sync_mixer(&mut self) {
        let levels = (self.mix_levels(), self.settings.master_volume);
        if self.sent_levels.as_ref() == Some(&levels) {
            return;
        }
        if let Some(audio) = &self.audio {
            audio.set_mix(levels.0.clone());
            audio.set_volume(volume_gain(levels.1));
        }
        self.sent_levels = Some(levels);
    }

    pub fn settings(&self) -> &AppSettings {
        &self.settings
    }

    pub fn set_settings(&mut self, settings: AppSettings) {
        let sf_changed = settings.soundfont_path.trim() != self.settings.soundfont_path.trim();
        settings.save();
        self.settings = settings;
        if sf_changed {
            self.load_soundfont();
        }
    }

    /// Location of the periodic auto-save snapshot used for crash recovery.
    pub fn recovery_path() -> PathBuf {
        app_data_dir().join("recovery").with_extension(ruscore_io::SNAPSHOT)
    }

    /// The snapshot to recover: ours, or one that an older version left.
    fn recovery_file() -> Option<PathBuf> {
        let old = app_data_dir().join("recovery.musicxml");
        [Self::recovery_path(), old].into_iter().find(|path| path.exists())
    }

    pub fn has_recovery_file() -> bool {
        Self::recovery_file().is_some()
    }

    pub fn clear_recovery_file() {
        while let Some(path) = Self::recovery_file() {
            if std::fs::remove_file(path).is_err() {
                break;
            }
        }
    }

    /// Periodically snapshot dirty scores (every 30s) for crash recovery.
    pub fn maybe_autosave(&mut self) {
        if !self.dirty || self.last_autosave.elapsed() < std::time::Duration::from_secs(30) {
            return;
        }
        let dest = Self::recovery_path();
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if save_app_score(&self.app, &dest).is_ok() {
            self.last_autosave = std::time::Instant::now();
        }
    }

    /// Load the crash-recovery snapshot as the active dirty score.
    pub fn recover_autosave(&mut self) -> bool {
        let path = Self::recovery_file().unwrap_or_else(Self::recovery_path);
        match load_app_score(&path) {
            Ok(app) => {
                self.stop_audio();
                self.app = app;
                self.forget_open_score();
                self.current_path = None;
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.last_autosave = std::time::Instant::now();
                Self::clear_recovery_file();
                self.set_status("Recovered unsaved score snapshot", false);
                true
            }
            Err(e) => {
                self.set_status(format!("Recovery failed: {e}"), true);
                false
            }
        }
    }

    pub fn app(&self) -> &AppScore {
        &self.app
    }

    pub fn score(&self) -> &Score {
        self.app.score()
    }

    pub fn audio(&self) -> Option<&AudioEngine> {
        self.audio.as_ref()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }

    pub fn score_revision(&self) -> u64 {
        self.score_revision
    }

    pub fn current_path(&self) -> Option<&Path> {
        self.current_path.as_deref()
    }

    pub fn status_message(&self) -> Option<(&str, bool)> {
        self.status_message
            .as_ref()
            .map(|(msg, is_err)| (msg.as_str(), *is_err))
    }

    pub fn set_status(&mut self, msg: impl Into<String>, is_error: bool) {
        self.status_message = Some((msg.into(), is_error));
    }

    pub fn clear_status(&mut self) {
        self.status_message = None;
    }

    pub fn tempo_multiplier(&self) -> f32 {
        self.tempo_multiplier
    }

    pub fn set_tempo_multiplier(&mut self, mult: f32) {
        self.tempo_multiplier = mult.clamp(0.5, 2.0);
    }

    pub fn metronome_enabled(&self) -> bool {
        self.metronome_enabled
    }

    pub fn set_metronome_enabled(&mut self, enabled: bool) {
        self.metronome_enabled = enabled;
    }

    /// How many bars go on each line, or `None` for as many as fit.
    pub fn bars_per_line(&self) -> Option<usize> {
        self.bars_per_line
    }

    pub fn set_bars_per_line(&mut self, count: Option<usize>) {
        let clamped = count.map(|count| count.clamp(1, 16));
        if self.bars_per_line != clamped {
            self.bars_per_line = clamped;
            self.score_revision = self.score_revision.wrapping_add(1);
        }
    }

    /// The instrument whose part is on the page, or `None` for the full score. It keeps to its
    /// instrument when others are added or deleted.
    pub fn shown_part(&self) -> Option<usize> {
        let (number, id) = self.shown_part.as_ref()?;
        let parts = &self.score().parts;
        let there = parts.get(*number).is_some_and(|p| p.id == *id);
        there.then_some(*number).or_else(|| parts.iter().position(|p| p.id == *id))
    }

    /// Show the part of one instrument, or the full score. The score itself stays as it is.
    pub fn show_part(&mut self, part: Option<usize>) {
        let shown = part.and_then(|p| Some((p, self.score().parts.get(p)?.id.clone())));
        self.set_status(
            match shown {
                Some((p, _)) => {
                    let name = crate::fonts::ui_text(&player_name(self.score(), p));
                    format!("Part for {name}. Changes to its notes go into the full score")
                }
                None => "Full score".to_string(),
            },
            false,
        );
        self.shown_part = shown;
        self.score_revision = self.score_revision.wrapping_add(1);
    }

    /// Parts choose their own lines and pages, so breaks can only be set where they are seen.
    fn breaks_are_shown(&mut self) -> bool {
        if self.shown_part().is_some() {
            self.set_status("A part makes its own lines and pages. Go to the full score to set breaks there", true);
            return false;
        }
        true
    }

    pub fn active_playback_addrs(&self) -> Vec<NoteAddr> {
        if !self.is_playing() {
            return Vec::new();
        }
        let mut addrs =
            AudioEngine::active_note_addrs_at(&self.playback_events, self.get_position_secs());
        // Light up the same notes on linked tab staves.
        for i in 0..addrs.len() {
            let addr = &addrs[i];
            let part = self.app.score().parts.get(addr.part);
            if part.is_some_and(|p| is_doubled_tab(p, addr.staff + 1)) {
                let tab = NoteAddr {
                    staff: addr.staff + 1,
                    ..addr.clone()
                };
                addrs.push(tab);
            }
        }
        addrs
    }

    pub fn apply_command(&mut self, cmd: Command) -> bool {
        match self.app.apply(cmd) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("Command failed: {e}"), true);
                false
            }
        }
    }

    /// Run one score edit, reporting `what` in the status bar and any error in its place.
    pub fn edit(
        &mut self,
        what: &str,
        edit: impl FnOnce(&mut AppScore) -> Result<ruscore_core::ChangeHint, ruscore_core::Error>,
    ) -> bool {
        match edit(&mut self.app) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(what, false);
                true
            }
            Err(e) => {
                self.set_status(format!("{what}: {e}"), true);
                false
            }
        }
    }

    pub fn undo(&mut self) -> bool {
        if !self.app.can_undo() {
            return false;
        }
        match self.app.undo() {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Undid last action", false);
                true
            }
            Err(e) => {
                self.set_status(format!("Undo failed: {e}"), true);
                false
            }
        }
    }

    pub fn redo(&mut self) -> bool {
        if !self.app.can_redo() {
            return false;
        }
        match self.app.redo() {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Redid action", false);
                true
            }
            Err(e) => {
                self.set_status(format!("Redo failed: {e}"), true);
                false
            }
        }
    }

    /// Replace the current score with one built from `setup`. The current score is left alone
    /// when the setup is incomplete.
    pub fn new_score_from(&mut self, setup: &ScoreSetup) -> bool {
        match setup.build() {
            Ok(score) => {
                self.start_score(AppScore::new_with_score(score));
                self.set_status(
                    format!(
                        "Created new score ({} instrument{}, {}/{}, {} bars)",
                        setup.instruments.len(),
                        if setup.instruments.len() == 1 { "" } else { "s" },
                        setup.numerator,
                        setup.denominator,
                        setup.bars
                    ),
                    false,
                );
                true
            }
            Err(problem) => {
                self.set_status(problem, true);
                false
            }
        }
    }

    /// Start a plain one-staff score without asking for any settings.
    pub fn new_score(&mut self) {
        self.start_score(AppScore::default_score());
        self.set_status("Created new score (4/4, 8 bars)", false);
    }

    fn start_score(&mut self, app: AppScore) {
        self.stop_audio();
        self.app = app;
        self.forget_open_score();
        self.current_path = None;
        self.dirty = false;
        self.score_revision = self.score_revision.wrapping_add(1);
        Self::clear_recovery_file();
    }

    pub fn delete_note(
        &mut self,
        part: usize,
        staff: usize,
        measure: usize,
        voice: usize,
        note: usize,
    ) -> bool {
        match self.app.delete_note(part, staff, measure, voice, note) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Deleted note", false);
                true
            }
            Err(e) => {
                self.set_status(format!("Delete failed: {e}"), true);
                false
            }
        }
    }

    pub fn delete_measure(&mut self, part: usize, staff: usize, measure: usize) -> bool {
        match self.app.delete_measure(part, staff, measure) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(format!("Deleted bar {}", measure + 1), false);
                true
            }
            Err(e) => {
                self.set_status(format!("Delete bar failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_note_duration(&mut self, addr: &NoteAddr, duration: Duration, dot_count: u8) -> bool {
        match self.app.set_note_duration(addr, duration, dot_count) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("Set duration failed: {e}"), true);
                false
            }
        }
    }

    pub fn toggle_tie(&mut self, addr: &NoteAddr) -> bool {
        match self.app.toggle_tie(addr) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("Toggle tie failed: {e}"), true);
                false
            }
        }
    }

    pub fn toggle_articulation(&mut self, addr: &NoteAddr, articulation: Articulation) -> bool {
        match self.app.toggle_articulation(addr, articulation) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("Toggle articulation failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_dynamic(&mut self, addr: &NoteAddr, dynamic: Option<Dynamic>) -> bool {
        match self.app.set_dynamic(addr, dynamic) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("Set dynamic failed: {e}"), true);
                false
            }
        }
    }

    pub fn transpose_note(&mut self, addr: &NoteAddr, semitones: i8) -> bool {
        match self.app.transpose_note(addr, semitones) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(_) => false,
        }
    }

    pub fn transpose_notes(&mut self, addrs: &[NoteAddr], semitones: i8) -> bool {
        if addrs.len() == 1 {
            return self.transpose_note(&addrs[0], semitones);
        }
        match self.app.transpose_notes(addrs, semitones) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(_) => false,
        }
    }

    pub fn transpose_pitches_in_note(
        &mut self,
        addr: &NoteAddr,
        pitch_indices: &[usize],
        semitones: i8,
    ) -> bool {
        match self
            .app
            .transpose_pitches_in_note(addr, pitch_indices, semitones)
        {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("{e}"), true);
                false
            }
        }
    }

    pub fn transpose_pitch_in_note(
        &mut self,
        addr: &NoteAddr,
        pitch_index: usize,
        semitones: i8,
    ) -> bool {
        self.transpose_pitches_in_note(addr, &[pitch_index], semitones)
    }

    pub fn delete_notes(&mut self, addrs: &[NoteAddr]) -> bool {
        if addrs.is_empty() {
            return false;
        }
        if addrs.len() == 1 {
            let a = &addrs[0];
            return self.delete_note(a.part, a.staff, a.measure, a.voice, a.note);
        }
        match self.app.delete_notes(addrs) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(format!("Deleted {} notes", addrs.len()), false);
                true
            }
            Err(e) => {
                self.set_status(format!("Delete failed: {e}"), true);
                false
            }
        }
    }

    pub fn remove_notes_ripple(&mut self, addrs: &[NoteAddr]) -> bool {
        if addrs.is_empty() {
            return false;
        }
        let res = self.app.remove_notes_ripple(addrs);
        match res {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(
                    if addrs.len() == 1 {
                        "Removed note/rest slot".to_string()
                    } else {
                        format!("Removed {} slots", addrs.len())
                    },
                    false,
                );
                true
            }
            Err(e) => {
                self.set_status(format!("Remove failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_notes_duration(
        &mut self,
        addrs: &[NoteAddr],
        duration: Duration,
        dot_count: u8,
    ) -> bool {
        if addrs.is_empty() {
            return false;
        }
        if addrs.len() == 1 {
            return self.set_note_duration(&addrs[0], duration, dot_count);
        }
        match self.app.set_notes_duration(addrs, duration, dot_count) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("Set duration failed: {e}"), true);
                false
            }
        }
    }

    pub fn toggle_notes_tie(&mut self, addrs: &[NoteAddr]) -> bool {
        if addrs.is_empty() {
            return false;
        }
        if addrs.len() == 1 {
            return self.toggle_tie(&addrs[0]);
        }
        match self.app.toggle_notes_tie(addrs) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("Toggle tie failed: {e}"), true);
                false
            }
        }
    }

    pub fn toggle_notes_articulation(
        &mut self,
        addrs: &[NoteAddr],
        articulation: Articulation,
    ) -> bool {
        if addrs.is_empty() {
            return false;
        }
        if addrs.len() == 1 {
            return self.toggle_articulation(&addrs[0], articulation);
        }
        match self.app.toggle_notes_articulation(addrs, articulation) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("Toggle articulation failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_notes_dynamic(&mut self, addrs: &[NoteAddr], dynamic: Option<Dynamic>) -> bool {
        if addrs.is_empty() {
            return false;
        }
        if addrs.len() == 1 {
            return self.set_dynamic(&addrs[0], dynamic);
        }
        match self.app.set_notes_dynamic(addrs, dynamic) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("Set dynamic failed: {e}"), true);
                false
            }
        }
    }

    pub fn insert_note_reflow(&mut self, addr: &NoteAddr, note: ruscore_core::Note) -> bool {
        match self.app.insert_note_reflow(addr, note) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("Insert reflow failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_duration_reflow(
        &mut self,
        addr: &NoteAddr,
        duration: Duration,
        dot_count: u8,
    ) -> bool {
        match self.app.set_duration_reflow(addr, duration, dot_count) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("Reflow duration failed: {e}"), true);
                false
            }
        }
    }

    pub fn overwrite_note_at(&mut self, addr: &NoteAddr, note: ruscore_core::Note) -> bool {
        match self.app.overwrite_note_at(addr, note) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("Overwrite failed: {e}"), true);
                false
            }
        }
    }

    fn finish_edit(
        &mut self,
        result: Result<ruscore_core::ChangeHint, ruscore_core::Error>,
    ) -> bool {
        match result {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(ruscore_core::Error::InvalidCommand(reason)) => {
                self.set_status(reason, true);
                false
            }
            Err(e) => {
                self.set_status(format!("{e}"), true);
                false
            }
        }
    }

    /// Change or add the fret on one string of an existing tab slot.
    pub fn set_fret(&mut self, addr: &NoteAddr, string: u8, fret: u8) -> bool {
        let result = self.app.set_fret(addr, string, fret);
        self.finish_edit(result)
    }

    /// Write a new tab note with the length of `rest`.
    pub fn enter_fret(
        &mut self,
        addr: &NoteAddr,
        rest: ruscore_core::Note,
        string: u8,
        fret: u8,
    ) -> bool {
        let result = self.app.enter_fret(addr, rest, string, fret);
        self.finish_edit(result)
    }

    pub fn remove_string(&mut self, addr: &NoteAddr, string: u8) -> bool {
        let result = self.app.remove_string(addr, string);
        self.finish_edit(result)
    }

    /// Play a tab note on the neighbouring string at the same pitch.
    pub fn move_to_string(&mut self, addr: &NoteAddr, string: u8, up: bool) -> bool {
        let result = self.app.move_to_string(addr, string, up);
        self.finish_edit(result)
    }

    /// Address that plays the note at `addr`: a linked tab staff is silent, its notation sounds.
    fn sounding_addr(&self, addr: &NoteAddr) -> NoteAddr {
        let part = self.app.score().parts.get(addr.part);
        let mut sounding = addr.clone();
        if part.is_some_and(|p| is_doubled_tab(p, addr.staff)) {
            sounding.staff -= 1;
        }
        sounding
    }

    pub fn remove_notes_ripple_cross_bar(&mut self, addrs: &[NoteAddr]) -> bool {
        match self.app.remove_notes_ripple_cross_bar(addrs) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Removed time (reflowed across bars)", false);
                true
            }
            Err(e) => {
                self.set_status(format!("Cross-bar delete failed: {e}"), true);
                false
            }
        }
    }

    pub fn hide_empty_voice_rests(&mut self, part: usize, staff: usize, voice: usize) -> usize {
        match self.app.hide_empty_voice_rests(part, staff, voice) {
            Ok(n) => {
                if n > 0 {
                    self.dirty = true;
                    self.score_revision = self.score_revision.wrapping_add(1);
                    self.set_status(format!("Hid {n} unused rest(s) in V{}", voice + 1), false);
                } else {
                    self.set_status(format!("No unused rests in V{}", voice + 1), false);
                }
                n
            }
            Err(e) => {
                self.set_status(format!("Hide rests failed: {e}"), true);
                0
            }
        }
    }

    pub fn clear_voice_in_measures(
        &mut self,
        part: usize,
        staff: usize,
        voice: usize,
        measures: &[usize],
    ) -> bool {
        match self.app.clear_voice_in_measures(part, staff, voice, measures) {
            Ok(n) if n > 0 => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(format!("Cleared V{} in {n} bar(s)", voice + 1), false);
                true
            }
            Ok(_) => false,
            Err(e) => {
                self.set_status(format!("Clear voice failed: {e}"), true);
                false
            }
        }
    }

    /// Clear every voice of the given bars on one staff (one undo step).
    pub fn clear_measures_all_voices(&mut self, part: usize, staff: usize, measures: &[usize]) -> bool {
        match self.app.clear_measures_all_voices(part, staff, measures) {
            Ok(n) if n > 0 => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(format!("Cleared {n} bar(s)"), false);
                true
            }
            Ok(_) => false,
            Err(e) => {
                self.set_status(format!("Clear bar failed: {e}"), true);
                false
            }
        }
    }

    pub fn clear_voice_all(&mut self, part: usize, staff: usize, voice: usize) -> bool {
        match self.app.clear_voice_all(part, staff, voice) {
            Ok(n) if n > 0 => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(format!("Cleared V{} across entire staff ({n} bars)", voice + 1), false);
                true
            }
            Ok(_) => false,
            Err(e) => {
                self.set_status(format!("Clear voice failed: {e}"), true);
                false
            }
        }
    }

    pub fn beam_notes_together(&mut self, addrs: &[NoteAddr]) -> bool {
        match self.app.beam_notes_together(addrs) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Grouped selected notes under one beam", false);
                true
            }
            Err(e) => {
                self.set_status(format!("{e}"), true);
                false
            }
        }
    }

    pub fn set_notes_beam(&mut self, addrs: &[NoteAddr], state: ruscore_core::BeamState) -> bool {
        match self.app.set_notes_beam(addrs, state) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("{e}"), true);
                false
            }
        }
    }

    pub fn add_pitch_to_note(&mut self, addr: &NoteAddr, pitch: ruscore_core::Pitch) -> bool {
        match self.app.add_pitch_to_note(addr, pitch) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("{e}"), true);
                false
            }
        }
    }

    pub fn remove_pitches_from_note(
        &mut self,
        addr: &NoteAddr,
        pitch_indices: &[usize],
    ) -> bool {
        match self.app.remove_pitches_from_note(addr, pitch_indices) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Removed chord notehead(s)", false);
                true
            }
            Err(e) => {
                self.set_status(format!("{e}"), true);
                false
            }
        }
    }

    pub fn remove_pitch_from_note(&mut self, addr: &NoteAddr, pitch_index: usize) -> bool {
        self.remove_pitches_from_note(addr, &[pitch_index])
    }

    pub fn add_diatonic_interval_above(&mut self, addr: &NoteAddr, diatonic_steps: i32) -> bool {
        match self.app.add_diatonic_interval_above(addr, diatonic_steps) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("{e}"), true);
                false
            }
        }
    }

    pub fn cycle_enharmonic_notes(&mut self, addrs: &[NoteAddr]) -> bool {
        match self.app.cycle_enharmonic_notes(addrs) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                true
            }
            Err(e) => {
                self.set_status(format!("{e}"), true);
                false
            }
        }
    }

    pub fn toggle_slur(&mut self, start: &NoteAddr, end: &NoteAddr) -> bool {
        match self.app.toggle_slur(start, end) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Toggled slur", false);
                true
            }
            Err(e) => {
                self.set_status(format!("Slur failed: {e}"), true);
                false
            }
        }
    }

    pub fn toggle_triplet(&mut self, addrs: &[NoteAddr]) -> bool {
        match self.app.toggle_triplet(addrs) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Toggled triplet", false);
                true
            }
            Err(e) => {
                self.set_status(format!("Triplet failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_metadata(
        &mut self,
        title: Option<String>,
        subtitle: Option<String>,
        composer: Option<String>,
        lyricist: Option<String>,
        copyright: Option<String>,
    ) -> bool {
        match self
            .app
            .set_metadata(title, subtitle, composer, lyricist, copyright)
        {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Updated score metadata", false);
                true
            }
            Err(e) => {
                self.set_status(format!("Metadata update failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_rehearsal_mark(&mut self, measure_index: usize, text: Option<String>) -> bool {
        match self.app.set_rehearsal_mark(measure_index, text) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(format!("Updated rehearsal mark on bar {}", measure_index + 1), false);
                true
            }
            Err(e) => {
                self.set_status(format!("Rehearsal mark failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_chord_symbol(
        &mut self,
        addr: &NoteAddr,
        chord: Option<ruscore_core::ChordSymbol>,
    ) -> bool {
        match self.app.set_chord_symbol(addr, chord) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Updated chord symbol", false);
                true
            }
            Err(e) => {
                self.set_status(format!("Chord symbol failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_barline(
        &mut self,
        measure_index: usize,
        side: &str,
        barline: ruscore_core::Barline,
    ) -> bool {
        match self.app.set_barline(measure_index, side, barline) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(format!("Updated barline on bar {}", measure_index + 1), false);
                true
            }
            Err(e) => {
                self.set_status(format!("Barline failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_system_break(&mut self, measure_index: usize, value: bool) -> bool {
        if !self.breaks_are_shown() {
            return false;
        }
        match self.app.set_system_break(measure_index, value) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(
                    format!(
                        "{} system break on bar {}",
                        if value { "Added" } else { "Removed" },
                        measure_index + 1
                    ),
                    false,
                );
                true
            }
            Err(e) => {
                self.set_status(format!("System break failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_page_break(&mut self, measure_index: usize, value: bool) -> bool {
        if !self.breaks_are_shown() {
            return false;
        }
        match self.app.set_page_break(measure_index, value) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(
                    format!(
                        "{} page break on bar {}",
                        if value { "Added" } else { "Removed" },
                        measure_index + 1
                    ),
                    false,
                );
                true
            }
            Err(e) => {
                self.set_status(format!("Page break failed: {e}"), true);
                false
            }
        }
    }

    /// Take away the words given by their notes and verses.
    pub fn remove_lyrics(&mut self, words: &[(NoteAddr, u8)]) -> bool {
        self.edit("Lyrics deleted", |app| app.remove_lyrics(words))
    }

    pub fn set_lyrics_font(&mut self, name: Option<&str>) -> bool {
        self.edit("Lyrics font changed", |app| app.set_lyrics_font(name))
    }

    pub fn set_lyric(&mut self, addr: &NoteAddr, text: Option<String>) -> bool {
        self.set_lyric_full(addr, text, "single", false, Some(1))
    }

    pub fn set_lyric_full(
        &mut self,
        addr: &NoteAddr,
        text: Option<String>,
        syllabic: &str,
        extend: bool,
        verse: Option<u8>,
    ) -> bool {
        match self.app.set_lyric_full(addr, text, syllabic, extend, verse) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Updated lyric", false);
                true
            }
            Err(e) => {
                self.set_status(format!("Lyric failed: {e}"), true);
                false
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_hairpin(
        &mut self,
        part: usize,
        staff: usize,
        measure: usize,
        voice: usize,
        start_note: usize,
        end_note: usize,
        kind: ruscore_core::HairpinKind,
    ) -> bool {
        match self
            .app
            .add_hairpin(part, staff, measure, voice, start_note, end_note, kind)
        {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Added hairpin", false);
                true
            }
            Err(e) => {
                self.set_status(format!("Hairpin failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_grace(&mut self, addr: &NoteAddr, is_grace: bool, slash: bool) -> bool {
        match self.app.set_grace(addr, is_grace, slash) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Updated grace note", false);
                true
            }
            Err(e) => {
                self.set_status(format!("Grace note failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_ottava(
        &mut self,
        start: &NoteAddr,
        end: Option<&NoteAddr>,
        kind: Option<ruscore_core::OttavaKind>,
    ) -> bool {
        match self.app.set_ottava(start, end, kind) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status("Updated ottava", false);
                true
            }
            Err(e) => {
                self.set_status(format!("Ottava failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_volta(&mut self, measure_index: usize, number: Option<u8>) -> bool {
        match self.app.set_volta(measure_index, number) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(format!("Updated ending on bar {}", measure_index + 1), false);
                true
            }
            Err(e) => {
                self.set_status(format!("Volta failed: {e}"), true);
                false
            }
        }
    }

    pub fn set_navigation_mark(&mut self, measure_index: usize, mark: Option<String>) -> bool {
        match self.app.set_navigation_mark(measure_index, mark) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(
                    format!("Updated navigation mark on bar {}", measure_index + 1),
                    false,
                );
                true
            }
            Err(e) => {
                self.set_status(format!("Navigation mark failed: {e}"), true);
                false
            }
        }
    }

    pub fn copy_measure_json(&self, part: usize, staff: usize, measure: usize) -> Option<String> {
        self.app.copy_measure_json(part, staff, measure)
    }

    pub fn paste_measure_json(
        &mut self,
        part: usize,
        staff: usize,
        measure: usize,
        data: &str,
    ) -> bool {
        match self.app.paste_measure_json(part, staff, measure, data) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(format!("Pasted into bar {}", measure + 1), false);
                true
            }
            Err(e) => {
                self.set_status(format!("Bar paste failed: {e}"), true);
                false
            }
        }
    }

    /// Paste notes copied from several voices or staves.
    pub fn paste_passage(
        &mut self,
        addr: &NoteAddr,
        passage: &ruscore_core::Passage,
        insert: bool,
    ) -> bool {
        let below = passage.lines.iter().map(|l| l.staff).max().unwrap_or(0);
        let staves = self.score().parts.get(addr.part).map_or(0, |p| p.staves.len());
        if self.shown_part().is_some() && addr.staff + below >= staves {
            self.set_status("These notes come from several staves. Paste them in the full score", true);
            return false;
        }
        match self.app.paste_passage(addr, passage, insert) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                let mode = if insert { " (insert)" } else { "" };
                let voices = passage.lines.len();
                self.set_status(format!("Pasted notes in {voices} voices{mode}"), false);
                true
            }
            Err(e) => {
                self.set_status(format!("Paste failed: {e}"), true);
                false
            }
        }
    }

    pub fn paste_notes_reflow(&mut self, addr: &NoteAddr, notes: Vec<ruscore_core::Note>) -> bool {
        let count = notes.len();
        match self.app.paste_notes_reflow(addr, notes) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(format!("Pasted {count} note(s) (insert)"), false);
                true
            }
            Err(e) => {
                self.set_status(format!("Paste failed: {e}"), true);
                false
            }
        }
    }

    pub fn paste_notes_overwrite(
        &mut self,
        addr: &NoteAddr,
        notes: Vec<ruscore_core::Note>,
    ) -> bool {
        let count = notes.len();
        match self.app.paste_notes_overwrite(addr, notes) {
            Ok(_) => {
                self.dirty = true;
                self.score_revision = self.score_revision.wrapping_add(1);
                self.set_status(format!("Pasted {count} note(s)"), false);
                true
            }
            Err(e) => {
                self.set_status(format!("Paste failed: {e}"), true);
                false
            }
        }
    }

    pub fn play_score(&mut self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.play_score_from(None)
    }

    pub fn play_score_from(
        &mut self,
        start_addr: Option<&NoteAddr>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.sync_mixer();
        let Some(audio) = &self.audio else {
            let err = "No audio output device available";
            self.set_status(err, true);
            return Err(err.into());
        };
        if self.font_loading.is_some() {
            self.play_when_loaded = Some(start_addr.cloned());
            self.set_status("Loading sounds...", false);
            return Ok(());
        }
        let events = AudioEngine::compute_events(
            self.app.score(),
            self.tempo_multiplier as f64,
            self.metronome_enabled,
        );
        let start_secs = start_addr
            .and_then(|addr| AudioEngine::event_start_secs(&events, &self.sounding_addr(addr)))
            .unwrap_or(0.0);
        let cfg = ScorePlaybackConfig {
            tempo_multiplier: self.tempo_multiplier as f64,
            metronome: self.metronome_enabled,
            start_secs,
        };
        if let Err(e) = audio.play_score_with_config(self.app.score(), cfg) {
            self.set_status(format!("Playback failed: {e}"), true);
            return Err(e);
        }
        self.playback_events = events;
        self.clear_status();
        Ok(())
    }

    pub fn pause_audio(&self) {
        if let Some(audio) = &self.audio {
            audio.pause();
        }
    }

    pub fn stop_audio(&mut self) {
        if let Some(audio) = &self.audio {
            audio.stop();
        }
        self.playback_events.clear();
        self.play_when_loaded = None;
    }

    pub fn is_playing(&self) -> bool {
        self.audio.as_ref().is_some_and(AudioEngine::is_playing)
    }

    pub fn get_position_secs(&self) -> f64 {
        self.audio
            .as_ref()
            .map_or(0.0, AudioEngine::get_position_secs)
    }

    pub fn seek_to(&mut self, secs: f64) {
        if let Some(audio) = &self.audio {
            let cfg = ScorePlaybackConfig {
                tempo_multiplier: self.tempo_multiplier as f64,
                metronome: self.metronome_enabled,
                start_secs: secs.max(0.0),
            };
            if let Err(e) = audio.seek_score(self.app.score(), secs, cfg) {
                self.set_status(format!("Seek failed: {e}"), true);
            }
        }
    }

    pub fn total_duration_secs(&self) -> f64 {
        self.audio
            .as_ref()
            .map_or(0.0, AudioEngine::total_duration_secs)
    }

    /// Sound a note that was typed, edited or selected, unless that is muted in Settings.
    pub fn preview_note(&self, addr: &NoteAddr, note: &ruscore_core::Note) {
        if !self.settings.mute_entry {
            self.audition(addr, note);
        }
    }

    /// Play `note` as the instrument at `addr` does: its sound, transposition, or drum.
    pub fn audition(&self, addr: &NoteAddr, note: &ruscore_core::Note) {
        let Some(audio) = &self.audio else {
            return;
        };
        let Some(part) = self.app.score().parts.get(addr.part) else {
            return;
        };
        if note.is_rest {
            return;
        }
        let mut note = note.clone();
        mark_kit_note(part, &mut note);
        let transpose = part
            .staves
            .get(addr.staff)
            .filter(|_| part.midi_channel != DRUM_CHANNEL)
            .map_or(0, |s| i16::from(s.transpose_semitones));
        let midis: Vec<u8> = (0..note.pitches.len())
            .map(|i| {
                part.percussion_key(&note, i)
                    .unwrap_or_else(|| (note.pitches[i].to_midi() + transpose).clamp(0, 127) as u8)
            })
            .collect();
        audio.play_preview(&midis, part.midi_channel, part.midi_program, part_mix(part));
    }

    pub fn preview_addr(&self, addr: &NoteAddr) {
        if let Some(note) = self.app.note_at(addr) {
            self.preview_note(addr, note);
        }
    }

    pub fn load_score(&mut self, path: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.stop_audio();
        match load_app_score(path) {
            Ok(app) => {
                self.app = app;
                self.forget_open_score();
                self.current_path = Some(path.to_path_buf());
                self.own_file = None;
                self.dirty = false;
                self.score_revision = self.score_revision.wrapping_add(1);
                Self::clear_recovery_file();
                crate::pages::start::record_recent_score(path);
                self.set_status(
                    format!(
                        "Opened {}",
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("score")
                    ),
                    false,
                );
                Ok(())
            }
            Err(e) => {
                self.set_status(format!("Failed to open score: {e}"), true);
                Err(e)
            }
        }
    }

    /// The open file, if saving can go straight to it. A MIDI file cannot hold a whole score,
    /// and compressed MusicXML can only be read.
    pub fn save_path(&self) -> Option<&Path> {
        let kept = |path: &&Path| {
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            ["mscz", "mscx", "musicxml", "xml"].iter().any(|e| extension.eq_ignore_ascii_case(e))
        };
        self.current_path().filter(kept)
    }

    /// Save to `path`, unless that would drop things from a MuseScore file there: then nothing
    /// is written and [`Self::overwrite_warning`] asks the user. Returns whether it was saved.
    pub fn save_or_ask(&mut self, path: &Path) -> bool {
        if self.own_file.as_deref() != Some(path) {
            let losses = overwrite_losses(path);
            if !losses.is_empty() {
                self.overwrite_warning = Some(OverwriteWarning { path: path.to_path_buf(), losses });
                return false;
            }
        }
        self.save_score(path).is_ok()
    }

    pub fn overwrite_warning(&self) -> Option<&OverwriteWarning> {
        self.overwrite_warning.as_ref()
    }

    pub fn dismiss_overwrite_warning(&mut self) {
        self.overwrite_warning = None;
    }

    /// Write a copy in another format. The open file, unsaved changes and the recovery
    /// snapshot stay as they are.
    pub fn export_copy(&mut self, path: &Path) -> bool {
        let result = save_app_score(&self.app, path);
        match &result {
            Ok(()) => self.set_status(format!("Exported to {}", path.display()), false),
            Err(e) => self.set_status(format!("Export failed: {e}"), true),
        }
        result.is_ok()
    }

    pub fn save_score(&mut self, path: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        match save_app_score(&self.app, path) {
            Ok(()) => {
                self.current_path = Some(path.to_path_buf());
                self.own_file = self.current_path.clone();
                self.overwrite_warning = None;
                self.dirty = false;
                Self::clear_recovery_file();
                crate::pages::start::record_recent_score(path);
                self.set_status(
                    format!(
                        "Saved {}",
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("score")
                    ),
                    false,
                );
                Ok(())
            }
            Err(e) => {
                self.set_status(format!("Failed to save score: {e}"), true);
                Err(e)
            }
        }
    }

    /// Write the full score, or the part of one instrument, as PDF.
    pub fn export_pdf(
        &mut self,
        path: &Path,
        part: Option<usize>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let (score, bars) = (self.app.score(), self.bars_per_line);
        let result = match part {
            Some(part) => crate::fonts::export_part_pdf(score, part, path, bars),
            None => crate::fonts::export_score_pdf_with_bars(score, path, bars),
        };
        match result {
            Ok(()) => {
                self.set_status(format!("Exported PDF to {}", path.display()), false);
                Ok(())
            }
            Err(e) => {
                self.set_status(format!("PDF export failed: {e}"), true);
                Err(e)
            }
        }
    }

    /// The PDF file of every part in `folder`.
    pub fn part_pdf_paths(&self, folder: &Path) -> Vec<PathBuf> {
        part_file_names(self.score()).iter().map(|name| folder.join(format!("{name}.pdf"))).collect()
    }

    /// Write a PDF for every instrument into `folder`, on a background thread. Files of the
    /// same name are replaced.
    pub fn export_part_pdfs_async(&mut self, folder: &Path) {
        let paths = self.part_pdf_paths(folder);
        let (score, bars, folder) = (self.score().clone(), self.bars_per_line, folder.to_path_buf());
        let (tx, rx) = std::sync::mpsc::channel();
        self.bg_tasks.push(rx);
        self.set_status(format!("Exporting {} parts...", paths.len()), false);
        std::thread::spawn(move || {
            let write = |(part, path): (usize, &PathBuf)| {
                let result = crate::fonts::export_part_pdf(&score, part, path, bars);
                result.err().map(|e| format!("{}: {e}", player_name(&score, part)))
            };
            let failed: Vec<String> = paths.iter().enumerate().filter_map(write).collect();
            let _ = tx.send(if failed.is_empty() {
                (format!("Exported {} parts to {}", paths.len(), folder.display()), false)
            } else {
                let done = paths.len() - failed.len();
                (format!("Exported {done} of {} parts. {}", paths.len(), failed.join("; ")), true)
            });
        });
    }

    pub fn export_lilypond(
        &mut self,
        path: &Path,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let ly = to_ly(self.app.score());
        std::fs::write(path, ly)?;
        self.set_status(format!("Exported LilyPond to {}", path.display()), false);
        Ok(())
    }

    pub fn compile_lilypond(
        &mut self,
        output_path: &Path,
        format: LilyPondFormat,
    ) -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
        let ly = to_ly(self.app.score());
        let custom_bin = if self.settings.lilypond_path.trim().is_empty() {
            None
        } else {
            Some(Path::new(self.settings.lilypond_path.trim()))
        };
        match render_with_lilypond_at(&ly, output_path, format, custom_bin) {
            Ok(out_path) => {
                self.set_status(format!("Compiled LilyPond: {}", out_path.display()), false);
                Ok(out_path)
            }
            Err(e) => {
                self.set_status(format!("LilyPond failed: {e}"), true);
                Err(e)
            }
        }
    }

    /// Run LilyPond compilation on a background thread so the UI stays responsive.
    pub fn compile_lilypond_async(&mut self, output_path: PathBuf, format: LilyPondFormat) {
        let ly = to_ly(self.app.score());
        let custom_bin = if self.settings.lilypond_path.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(self.settings.lilypond_path.trim()))
        };
        let (tx, rx) = std::sync::mpsc::channel();
        self.bg_tasks.push(rx);
        self.set_status("Compiling LilyPond...", false);
        std::thread::spawn(move || {
            let msg = match render_with_lilypond_at(&ly, &output_path, format, custom_bin.as_deref())
            {
                Ok(out_path) => (format!("Compiled LilyPond: {}", out_path.display()), false),
                Err(e) => (format!("LilyPond failed: {e}"), true),
            };
            let _ = tx.send(msg);
        });
    }

    /// Poll finished background IO/compile tasks and surface their status message.
    pub fn poll_background_tasks(&mut self) {
        self.sync_mixer();
        self.poll_soundfont();
        let mut finished = Vec::new();
        self.bg_tasks.retain(|rx| match rx.try_recv() {
            Ok(msg) => {
                finished.push(msg);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        });
        for (msg, is_err) in finished {
            self.set_status(msg, is_err);
        }
    }

    /// Set the meter from bar `measure` to the next time signature.
    pub fn set_time_signature(
        &mut self,
        measure: usize,
        time: TimeSignature,
        symbol: Option<TimeSymbol>,
    ) -> bool {
        let name = match symbol {
            Some(TimeSymbol::Common) => "Common time".to_string(),
            Some(TimeSymbol::Cut) => "Cut time".to_string(),
            _ => format!("{}/{}", time.numerator, time.denominator),
        };
        let what = format!("{name} from bar {}", measure + 1);
        self.edit(&what, |app| app.set_time_from(measure, time, symbol))
    }

    /// Set the concert key from bar `measure` to the next key change.
    pub fn set_key_signature(&mut self, measure: usize, fifths: i8) -> bool {
        let what = format!("Key changed from bar {}", measure + 1);
        self.edit(&what, |app| app.set_key_from(measure, fifths))
    }

    /// Set the tempo from bar `measure` to the next tempo mark.
    pub fn set_tempo(&mut self, measure: usize, tempo: WrittenTempo) -> bool {
        let what = format!("Tempo changed from bar {}", measure + 1);
        self.edit(&what, |app| app.set_tempo_from(measure, tempo))
    }

    /// Remove a clef or signature change; the one before it carries on.
    pub fn remove_signature(&mut self, at: SignatureAddr) -> bool {
        let what = match at.kind {
            SignatureKind::Clef => "Clef removed",
            SignatureKind::Key => "Key signature removed",
            SignatureKind::Time => "Time signature removed",
        };
        self.edit(what, |app| app.remove_signature(at))
    }

    /// Append a built-in instrument with its clefs, transposition, sound, and drum map.
    /// A blank `name` keeps the instrument's own name.
    pub fn add_instrument(&mut self, preset: &InstrumentPreset, name: &str) -> bool {
        self.add_instrument_with_tab(preset, name, None)
    }

    pub fn add_instrument_with_tab(
        &mut self,
        preset: &InstrumentPreset,
        name: &str,
        tab: Option<TabOptions>,
    ) -> bool {
        let part_index = self.app.score().parts.len();
        let mut command = add_instrument_with_tab_command(self.app.score(), preset, tab);
        let name = name.trim();
        if let (Command::Batch(batch), false) = (&mut command, name.is_empty()) {
            batch.commands.push(Command::SetPartName(SetPartNameCmd {
                part_index,
                name: name.to_string(),
                short_name: abbreviation(preset, name),
            }));
        }
        let ok = self.apply_command(command);
        if ok && preset.drum_kit {
            self.set_status(
                "Added Drum Kit: press P for drum pads, or N then A-G to enter drums",
                false,
            );
        }
        ok
    }

    /// Rename a part: its name on the first line, and the short one on the others.
    pub fn set_part_names(&mut self, part_index: usize, name: &str, short_name: &str) -> bool {
        let (name, short_name) = (name.trim().to_string(), short_name.trim().to_string());
        self.apply_command(Command::SetPartName(SetPartNameCmd { part_index, name, short_name }))
    }

    /// Give a part another instrument, keeping the sound of its notes.
    pub fn change_instrument(&mut self, part: usize, preset: &InstrumentPreset) -> bool {
        let what = format!("Changed to {}", preset.name);
        let ok = self.edit(&what, |app| app.change_instrument(part, preset));
        let staves = self.score().parts.get(part).map_or(0, |p| p.staves.iter().filter(|s| !is_tab_staff(s)).count());
        if ok && staves > preset.clefs.len() {
            self.set_status(format!("{what}. Staves with notes were kept"), false);
        }
        ok
    }

    /// Another instrument for a part from `measure` on, or `None` to go on with the one before.
    pub fn change_instrument_from(&mut self, part: usize, measure: usize, preset: Option<&InstrumentPreset>) -> bool {
        let bar = measure + 1;
        let what = match preset {
            Some(preset) => format!("{} from bar {bar}", preset.name),
            None => format!("No new instrument at bar {bar}"),
        };
        self.edit(&what, |app| app.change_instrument_from(part, measure, preset))
    }

    pub fn set_paper(&mut self, paper: Paper) -> bool {
        self.edit("Paper changed", |app| app.set_paper(paper))
    }

    pub fn set_repeat_times(&mut self, measure: usize, times: u8) -> bool {
        self.edit("Repeat count changed", |app| app.set_repeat_times(measure, times))
    }

    /// Set the loudness, muting and color of the notes at `addrs`.
    pub fn set_note_details(&mut self, addrs: &[NoteAddr], what: &str, change: impl Fn(&mut NoteDetails)) -> bool {
        self.edit(what, |app| {
            app.edit_notes(what, addrs, |_, note| {
                let mut details = NoteDetails::of(note);
                change(&mut details);
                details.put(note);
            })
        })
    }

    pub fn delete_part(&mut self, part_index: usize) -> bool {
        self.apply_command(delete_part_command(self.app.score(), part_index))
    }

    pub fn add_staff(&mut self, part_index: usize, clef: Clef) -> bool {
        self.edit("Staff added", |app| app.add_staff_below(part_index, clef))
    }

    /// Add a tab staff that shows the same notes as the part's last staff.
    pub fn add_tab_staff(&mut self, part_index: usize, strings: &[i16]) -> bool {
        match add_tab_staff_command(self.app.score(), part_index, tab_config(strings, 0)) {
            Ok(command) => self.apply_command(command),
            Err(e) => {
                self.set_status(format!("{e}"), true);
                false
            }
        }
    }

    /// Retune a tab staff; notes keep their pitch and get new frets.
    pub fn set_tuning(
        &mut self,
        part_index: usize,
        staff_index: usize,
        strings: &[i16],
        capo: u8,
    ) -> bool {
        let config = tab_config(strings, capo);
        set_tuning_command(self.app.score(), part_index, staff_index, config)
            .is_some_and(|command| self.apply_command(command))
    }

    pub fn delete_staff(&mut self, part_index: usize, staff_index: usize) -> bool {
        self.edit("Staff deleted", |app| app.delete_staff(part_index, staff_index))
    }

    pub fn add_measure(&mut self, after_index: usize) -> bool {
        self.apply_command(Command::AddMeasure(AddMeasureCmd { after_index }))
    }

    pub fn append_measure(&mut self) -> bool {
        let count = self.app.score().measure_count();
        self.add_measure(count.saturating_sub(1))
    }

    pub fn delete_measure_by_index(&mut self, measure_index: usize) -> bool {
        self.apply_command(Command::DeleteMeasure(DeleteMeasureCmd { measure_index }))
    }

    /// Set the clef of a staff from bar `measure` to its next clef change.
    /// Set the clef from each of `places` (part, staff, measure) on.
    pub fn set_clefs(&mut self, places: &[(usize, usize, usize)], clef: Clef) -> bool {
        let what = match places {
            [(.., measure)] => format!("Clef changed from bar {}", measure + 1),
            _ => format!("Clef changed on {} staves", places.len()),
        };
        self.edit(&what, |app| app.set_clefs_from(places, clef))
    }

    /// Show a staff as tablature, in the usual tuning of its instrument.
    pub fn set_tab_staff(&mut self, part: usize, staff: usize) -> bool {
        self.edit("Staff shown as tablature", |app| app.set_tab_staff(part, staff))
    }

    pub fn set_transpose(&mut self, part_index: usize, staff_index: usize, semitones: i8) -> bool {
        let set = |staff_index| {
            Command::SetTranspose(SetTransposeCmd {
                part_index,
                staff_index,
                semitones,
            })
        };
        // Linked staves show the same instrument, so they transpose together.
        let part = self.app.score().parts.get(part_index);
        match part.and_then(|p| linked_partner(p, staff_index)) {
            Some(partner) => self.apply_command(Command::Batch(ruscore_core::BatchCmd {
                commands: vec![set(staff_index), set(partner)],
                label: Some("Set Transpose".to_string()),
            })),
            None => self.apply_command(set(staff_index)),
        }
    }
}

impl Default for Backend {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn piano_range_and_mute_are_remembered() {
        assert_eq!(AppSettings::default().piano_range, (47, 84));
        let text = AppSettings { piano_range: (36, 96), mute_entry: true, ..Default::default() };
        assert_eq!(AppSettings::parse(&text.to_text()), text);
        // Nonsense in the file is ignored.
        assert_eq!(AppSettings::parse("piano_range=90-20\nmute_entry=x\nmidi_keyboard="), AppSettings::default());
        let loud = AppSettings { master_volume: 120, metronome_volume: 0, ..Default::default() };
        assert_eq!(AppSettings::parse(&loud.to_text()), loud);
        assert_eq!(AppSettings::parse("master_volume=200"), AppSettings::default());
        let entry = AppSettings { type_to_enter: false, insert_mode: true, ..Default::default() };
        assert_eq!(AppSettings::parse(&entry.to_text()), entry);
    }

    /// Poll as the window does until nothing runs in the background.
    fn settle(backend: &mut Backend) {
        for _ in 0..500 {
            backend.poll_background_tasks();
            if !backend.is_waiting() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("still waiting");
    }

    #[test]
    fn a_new_user_hears_the_score_at_the_first_play() {
        let mut backend = Backend::new();
        if backend.audio.is_none() {
            return; // No sound card, as on the build servers.
        }
        backend.set_settings(AppSettings { master_volume: 0, ..Default::default() });
        let first = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        let note = ruscore_core::Note::new(ruscore_core::Pitch::new(ruscore_core::Step::C, 4), Duration::Whole);
        assert!(backend.overwrite_note_at(&first, note));
        backend.play_score().unwrap();
        assert!(backend.is_playing() && !backend.is_waiting());
        backend.stop_audio();
    }

    #[test]
    fn a_damaged_soundfont_falls_back_to_the_built_in_sounds() {
        let path = std::env::temp_dir().join(format!("ruscore_bad_{}.sf2", std::process::id()));
        std::fs::write(&path, "not a font").unwrap();
        let mut backend = Backend::new();
        if backend.audio.is_none() {
            return; // No sound card, as on the build servers.
        }
        backend.settings.soundfont_path = path.to_string_lossy().to_string();
        backend.load_soundfont();
        settle(&mut backend);
        let (text, is_error) = backend.status_message().unwrap();
        assert!(is_error && text.contains("Using built-in sounds"), "{text}");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn exporting_leaves_the_open_file_and_unsaved_changes_alone() {
        let dir = std::env::temp_dir().join(format!("ruscore_export_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let song = dir.join("song.mscz");
        let mut backend = Backend::new();
        assert!(backend.save_or_ask(&song));
        backend.append_measure();
        assert!(backend.is_dirty());
        for name in ["song.mid", "song.musicxml"] {
            assert!(backend.export_copy(&dir.join(name)));
            assert!(dir.join(name).exists());
            assert_eq!(backend.current_path(), Some(song.as_path()), "{name}");
            assert!(backend.is_dirty(), "{name}");
        }
        // Saving still goes to the score.
        let saved = std::fs::read(&song).unwrap();
        let path = backend.save_path().unwrap().to_path_buf();
        assert!(backend.save_or_ask(&path));
        assert_ne!(std::fs::read(&song).unwrap(), saved);
        assert!(!backend.is_dirty());

        // An opened MIDI file is not a place to save a score.
        backend.current_path = Some(dir.join("song.mid"));
        assert_eq!(backend.save_path(), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_musescore_file_is_not_stripped_without_asking() {
        let path = std::env::temp_dir().join(format!("ruscore_ask_{}.mscx", std::process::id()));
        let mut backend = Backend::new();
        assert!(backend.save_or_ask(&path));
        let plain = std::fs::read_to_string(&path).unwrap();
        let styled = plain.replacen("<voice>", "<voice><FretDiagram><strings>6</strings></FretDiagram>", 1);
        std::fs::write(&path, &styled).unwrap();

        backend.load_score(&path).unwrap();
        backend.append_measure();
        assert!(!backend.save_or_ask(&path));
        let warning = backend.overwrite_warning().unwrap();
        assert_eq!(warning.path, path);
        assert_eq!(warning.losses.len(), 1, "{:?}", warning.losses);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), styled, "nothing written yet");
        assert!(backend.is_dirty());

        // Once the user agrees, it is not asked again.
        backend.save_score(&path).unwrap();
        assert!(backend.overwrite_warning().is_none());
        backend.append_measure();
        assert!(backend.save_or_ask(&path));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn changing_an_instrument_says_what_became_of_it() {
        let preset = |id| ruscore_core::instruments::preset(id).unwrap();
        let mut backend = Backend::new();
        assert!(backend.change_instrument(0, preset("piano")));
        let bass = NoteAddr { part: 0, staff: 1, measure: 0, voice: 0, note: 0 };
        let note = ruscore_core::Note::new(ruscore_core::Pitch::new(ruscore_core::Step::C, 3), Duration::Whole);
        assert!(backend.overwrite_note_at(&bass, note));
        assert!(backend.change_instrument(0, preset("flute")));
        assert_eq!(backend.score().parts[0].staves.len(), 2);
        assert!(backend.status_message().is_some_and(|(text, _)| text.contains("were kept")));
        assert!(!backend.change_instrument(0, preset("drum-kit")));
        assert!(backend.undo() && backend.undo());
        assert!(backend.change_instrument(0, preset("clarinet-bb")));
        assert_eq!(backend.score().parts[0].staves.len(), 1);
    }

    #[test]
    fn mute_solo_and_dragging_reach_the_playback_levels() {
        let mut backend = Backend::new();
        let flute = ruscore_core::instruments::INSTRUMENTS.iter().find(|i| i.id == "flute").unwrap();
        backend.add_instrument(flute, "Flute");
        let ids: Vec<String> = backend.score().parts.iter().map(|p| p.id.clone()).collect();
        let volumes = |b: &Backend| -> Vec<u8> {
            b.mix_levels().parts.iter().map(|m| m.volume).collect()
        };
        assert_eq!(volumes(&backend), [100, 100]);
        backend.toggle_mute(&ids[0]);
        assert_eq!(volumes(&backend), [0, 100]);
        backend.toggle_solo(&ids[0]);
        assert_eq!(volumes(&backend), [0, 0], "mute wins over solo");
        backend.toggle_mute(&ids[0]);
        assert_eq!(volumes(&backend), [100, 0]);
        backend.toggle_solo(&ids[0]);

        // A drag is heard at once, and stored as one step when it ends.
        for volume in [90, 70, 40] {
            backend.preview_mix(1, StripMix { volume, pan: 64 });
        }
        assert_eq!(volumes(&backend), [100, 40]);
        assert_eq!(part_mix(&backend.score().parts[1]).volume, 100);
        backend.set_part_mix(1, StripMix { volume: 40, pan: 64 });
        assert_eq!(part_mix(&backend.score().parts[1]).volume, 40);
        backend.undo();
        assert_eq!(volumes(&backend), [100, 100]);
        assert_eq!(backend.score().parts.len(), 2, "one undo takes back one drag");

        backend.toggle_solo(&ids[1]);
        backend.new_score();
        assert_eq!(volumes(&backend), [100], "a new score starts without solo");
    }
}
