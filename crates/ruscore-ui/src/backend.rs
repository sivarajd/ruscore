use ruscore_core::{AppScore, Score};
use ruscore_audio::AudioEngine;
use ruscore_io::{load_app_score, save_app_score};
use ruscore_lilypond::to_ly;
use std::path::Path;

/// Backend owning the score state and dispatching commands.
///
/// Called synchronously from the egui update loop.
pub struct Backend {
    app: AppScore,
    audio: AudioEngine,
    dirty: bool,
}

impl Backend {
    pub fn new() -> Self {
        Self {
            app: AppScore::default(),
            audio: AudioEngine::new().expect("failed to initialize audio engine"),
            dirty: false,
        }
    }

    pub fn app(&self) -> &AppScore {
        &self.app
    }

    pub fn app_mut(&mut self) -> &mut AppScore {
        self.dirty = true;
        &mut self.app
    }

    pub fn score(&self) -> &Score {
        self.app.score()
    }

    pub fn audio(&self) -> &AudioEngine {
        &self.audio
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }

    pub fn undo(&mut self) {
        if self.app.can_undo() {
            let _ = self.app.undo();
            self.dirty = true;
        }
    }

    pub fn redo(&mut self) {
        if self.app.can_redo() {
            let _ = self.app.redo();
            self.dirty = true;
        }
    }

    pub fn new_score(&mut self) {
        self.app = AppScore::default_score();
        // Seed a new score with one part (Treble clef staff) and an empty measure
        // so the score sheet has something to render.
        let mut part_cmd = ruscore_core::AddPartCmd::default();
        part_cmd.name = "Part 1".to_string();
        part_cmd.short_name = "P1".to_string();
        part_cmd.clefs = vec!["Treble".to_string()];
        let _ = self.app_mut().apply(ruscore_core::Command::AddPart(part_cmd));
        let _ = self.app_mut().apply(ruscore_core::Command::AddStaff(ruscore_core::AddStaffCmd {
            part_index: 0,
            clef: ruscore_core::Clef::Treble,
        }));
        let _ = self.app_mut().apply(ruscore_core::Command::AddMeasure(
            ruscore_core::AddMeasureCmd { after_index: 0 },
        ));
        self.dirty = true;
    }

    pub fn delete_note(&mut self, part: usize, staff: usize, measure: usize, voice: usize, note: usize) {
        self.app.delete_note(part, staff, measure, voice, note);
        self.dirty = true;
    }

    pub fn delete_measure(&mut self, part: usize, staff: usize, measure: usize) {
        self.app.delete_measure(part, staff, measure);
        self.dirty = true;
    }

    pub fn play_score(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.audio.play_score(self.app.score())
    }

    pub fn stop_audio(&self) {
        self.audio.stop();
    }

    pub fn is_playing(&self) -> bool {
        self.audio.is_playing()
    }

    /// Returns the estimated playback position in seconds.
    pub fn get_position_secs(&self) -> f64 {
        self.audio.get_position_secs()
    }

    /// Load a score from a file path (MSCX/MSCZ/MusicXML/MIDI).
    pub fn load_score(&mut self, path: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.app = load_app_score(path)?;
        self.dirty = false;
        Ok(())
    }

    /// Save the current score to a file path (MSCX/MSCZ/MusicXML/MIDI).
    pub fn save_score(&self, path: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        save_app_score(&self.app, path)
    }

    /// Export the current score as LilyPond `.ly` text to a file path.
    pub fn export_lilypond(&self, path: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let ly = to_ly(self.app.score());
        std::fs::write(path, ly)?;
        Ok(())
    }

    /// Export the current score and compile it with GNU LilyPond to produce PDF/PS/SVG/MIDI.
    ///
    /// Exports to a temporary `.ly` file in the same directory as `output_path`, runs
    /// `lilypond` on it, and returns the path to the compiled output (e.g. `.pdf`).
    /// Returns an error if `lilypond` is not installed or fails.
    pub fn compile_lilypond(
        &self,
        output_path: &Path,
        format: LilyPondFormat,
    ) -> Result<std::path::PathBuf, Box<dyn std::error::Error + Send + Sync>> {
        // Export to a temporary .ly file next to the output path.
        let ly_path = output_path.with_extension("ly");
        self.export_lilypond(&ly_path)?;

        // Determine output format flag.
        let format_flag = match format {
            LilyPondFormat::Pdf => "--pdf",
            LilyPondFormat::Ps => "--ps",
            LilyPondFormat::Svg => "--svg",
            LilyPondFormat::Midi => "--midi",
        };

        // Run lilypond.
        let output_dir = output_path.parent().unwrap_or(std::path::Path::new("."));
        let status = std::process::Command::new("lilypond")
            .arg(format_flag)
            .arg("--output=")
            .arg(output_dir.to_string_lossy().as_ref())
            .arg(&ly_path)
            .status()?;

        if !status.success() {
            return Err(format!("lilypond failed with status: {status}").into());
        }

        // Determine the output file extension.
        let out_ext = match format {
            LilyPondFormat::Pdf => "pdf",
            LilyPondFormat::Ps => "ps",
            LilyPondFormat::Svg => "svg",
            LilyPondFormat::Midi => "midi",
        };

        let stem = output_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("out");
        let compiled_path = output_dir.join(format!("{stem}.{out_ext}"));

        Ok(compiled_path)
    }

    /// Set the global time signature (numerator/denominator).
    pub fn set_time_signature(&mut self, numerator: u8, denominator: u8) {
        let cmd = ruscore_core::Command::SetTimeSignature(ruscore_core::SetTimeSignatureCmd {
            numerator,
            denominator,
        });
        let _ = self.app_mut().apply(cmd);
    }

    /// Set the global key signature (fifths: -7..=7).
    pub fn set_key_signature(&mut self, fifths: i8) {
        let cmd = ruscore_core::Command::SetKeySignature(ruscore_core::SetKeySignatureCmd {
            fifths,
        });
        let _ = self.app_mut().apply(cmd);
    }

    /// Set the global tempo (BPM).
    pub fn set_tempo(&mut self, bpm: u16) {
        let cmd = ruscore_core::Command::SetTempo(ruscore_core::SetTempoCmd { bpm });
        let _ = self.app_mut().apply(cmd);
    }

    /// Add a new part with the given name and clefs.
    pub fn add_part(&mut self, name: &str, short_name: &str, clefs: Vec<String>) {
        let mut cmd = ruscore_core::AddPartCmd::default();
        cmd.name = name.to_string();
        cmd.short_name = short_name.to_string();
        cmd.clefs = clefs;
        let cmd = ruscore_core::Command::AddPart(cmd);
        let _ = self.app_mut().apply(cmd);
    }

    /// Delete a part by index.
    pub fn delete_part(&mut self, part_index: usize) {
        let cmd = ruscore_core::Command::DeletePart(ruscore_core::DeletePartCmd { part_index });
        let _ = self.app_mut().apply(cmd);
    }

    /// Add a staff to a part with the given clef.
    pub fn add_staff(&mut self, part_index: usize, clef: ruscore_core::Clef) {
        let cmd = ruscore_core::Command::AddStaff(ruscore_core::AddStaffCmd {
            part_index,
            clef,
        });
        let _ = self.app_mut().apply(cmd);
    }

    /// Delete a staff from a part.
    pub fn delete_staff(&mut self, part_index: usize, staff_index: usize) {
        let cmd = ruscore_core::Command::DeleteStaff(ruscore_core::DeleteStaffCmd {
            part_index,
            staff_index,
        });
        let _ = self.app_mut().apply(cmd);
    }

    /// Add a measure after the given index.
    pub fn add_measure(&mut self, after_index: usize) {
        let cmd = ruscore_core::Command::AddMeasure(ruscore_core::AddMeasureCmd {
            after_index,
        });
        let _ = self.app_mut().apply(cmd);
    }

    /// Delete a measure by index.
    pub fn delete_measure_by_index(&mut self, measure_index: usize) {
        let cmd = ruscore_core::Command::DeleteMeasure(ruscore_core::DeleteMeasureCmd {
            measure_index,
        });
        let _ = self.app_mut().apply(cmd);
    }

    /// Set the clef for a staff.
    pub fn set_clef(&mut self, part_index: usize, staff_index: usize, clef: ruscore_core::Clef) {
        let cmd = ruscore_core::Command::SetClef(ruscore_core::SetClefCmd {
            part_index,
            staff_index,
            clef,
        });
        let _ = self.app_mut().apply(cmd);
    }

    /// Set transposition in semitones for a staff.
    pub fn set_transpose(
        &mut self,
        part_index: usize,
        staff_index: usize,
        semitones: i8,
    ) {
        let cmd = ruscore_core::Command::SetTranspose(ruscore_core::SetTransposeCmd {
            part_index,
            staff_index,
            semitones,
        });
        let _ = self.app_mut().apply(cmd);
    }
}

impl Default for Backend {
    fn default() -> Self {
        Self::new()
    }
}

/// Output format for LilyPond compilation.
pub enum LilyPondFormat {
    Pdf,
    Ps,
    Svg,
    Midi,
}
