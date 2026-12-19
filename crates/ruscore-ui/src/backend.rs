use ruscore_audio::AudioEngine;
use ruscore_core::{
    AddMeasureCmd, AddPartCmd, AddStaffCmd, AppScore, Articulation, Clef, Command, DeleteMeasureCmd,
    DeletePartCmd, DeleteStaffCmd, Duration, Dynamic, NoteAddr, Score, SetClefCmd,
    SetKeySignatureCmd, SetTempoCmd, SetTimeSignatureCmd, SetTransposeCmd,
};
use ruscore_io::{load_app_score, save_app_score};
use ruscore_lilypond::{render_with_lilypond, to_ly};
use std::path::{Path, PathBuf};

pub use ruscore_lilypond::LilypondFormat as LilyPondFormat;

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
    tempo_multiplier: f32,
    status_message: Option<(String, bool)>,
}

impl Backend {
    pub fn new() -> Self {
        let (audio, status_message) = match AudioEngine::new() {
            Ok(engine) => (Some(engine), None),
            Err(e) => (
                None,
                Some((format!("Audio unavailable: {e}"), true)),
            ),
        };
        Self {
            app: AppScore::default_score(),
            audio,
            dirty: false,
            score_revision: 1,
            current_path: None,
            tempo_multiplier: 1.0,
            status_message,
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

    pub fn new_score(&mut self) {
        self.stop_audio();
        self.app = AppScore::default_score();
        self.current_path = None;
        self.dirty = false;
        self.score_revision = self.score_revision.wrapping_add(1);
        self.set_status("Created new score (Piano, 4/4, 8 measures)", false);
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
                self.set_status(format!("Deleted measure {}", measure + 1), false);
                true
            }
            Err(e) => {
                self.set_status(format!("Delete measure failed: {e}"), true);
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

    pub fn play_score(&mut self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let Some(audio) = &self.audio else {
            let err = "No audio output device available";
            self.set_status(err, true);
            return Err(err.into());
        };
        if let Err(e) = audio.play_score_with_tempo(self.app.score(), self.tempo_multiplier as f64) {
            self.set_status(format!("Playback failed: {e}"), true);
            return Err(e);
        }
        self.clear_status();
        Ok(())
    }

    pub fn pause_audio(&self) {
        if let Some(audio) = &self.audio {
            audio.pause();
        }
    }

    pub fn stop_audio(&self) {
        if let Some(audio) = &self.audio {
            audio.stop();
        }
    }

    pub fn is_playing(&self) -> bool {
        self.audio.as_ref().is_some_and(AudioEngine::is_playing)
    }

    pub fn get_position_secs(&self) -> f64 {
        self.audio
            .as_ref()
            .map_or(0.0, AudioEngine::get_position_secs)
    }

    pub fn total_duration_secs(&self) -> f64 {
        self.audio
            .as_ref()
            .map_or(0.0, AudioEngine::total_duration_secs)
    }

    pub fn load_score(&mut self, path: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.stop_audio();
        match load_app_score(path) {
            Ok(app) => {
                self.app = app;
                self.current_path = Some(path.to_path_buf());
                self.dirty = false;
                self.score_revision = self.score_revision.wrapping_add(1);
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

    pub fn save_score(&mut self, path: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        match save_app_score(&self.app, path) {
            Ok(()) => {
                self.current_path = Some(path.to_path_buf());
                self.dirty = false;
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
        match render_with_lilypond(&ly, output_path, format) {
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

    pub fn set_time_signature(&mut self, numerator: u8, denominator: u8) -> bool {
        self.apply_command(Command::SetTimeSignature(SetTimeSignatureCmd {
            numerator,
            denominator,
        }))
    }

    pub fn set_key_signature(&mut self, fifths: i8) -> bool {
        self.apply_command(Command::SetKeySignature(SetKeySignatureCmd { fifths }))
    }

    pub fn set_tempo(&mut self, bpm: u16) -> bool {
        self.apply_command(Command::SetTempo(SetTempoCmd { bpm }))
    }

    pub fn add_part(&mut self, name: &str, short_name: &str, clefs: Vec<String>) -> bool {
        let mut cmd = AddPartCmd::default();
        cmd.name = name.to_string();
        cmd.short_name = short_name.to_string();
        cmd.clefs = clefs;
        self.apply_command(Command::AddPart(cmd))
    }

    pub fn delete_part(&mut self, part_index: usize) -> bool {
        self.apply_command(Command::DeletePart(DeletePartCmd { part_index }))
    }

    pub fn add_staff(&mut self, part_index: usize, clef: Clef) -> bool {
        self.apply_command(Command::AddStaff(AddStaffCmd { part_index, clef }))
    }

    pub fn delete_staff(&mut self, part_index: usize, staff_index: usize) -> bool {
        self.apply_command(Command::DeleteStaff(DeleteStaffCmd {
            part_index,
            staff_index,
        }))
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

    pub fn set_clef(&mut self, part_index: usize, staff_index: usize, clef: Clef) -> bool {
        self.apply_command(Command::SetClef(SetClefCmd {
            part_index,
            staff_index,
            clef,
        }))
    }

    pub fn set_transpose(&mut self, part_index: usize, staff_index: usize, semitones: i8) -> bool {
        self.apply_command(Command::SetTranspose(SetTransposeCmd {
            part_index,
            staff_index,
            semitones,
        }))
    }
}

impl Default for Backend {
    fn default() -> Self {
        Self::new()
    }
}
