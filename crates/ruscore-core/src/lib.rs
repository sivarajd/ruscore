pub use acorde_core::*;

/// Application-level wrapper around the score engine.
///
/// Holds the `ScoreEngine` (command engine with undo/redo) and exposes
/// query methods used by the UI. All score mutations flow through
/// `Command` -> `CommandStack`.
pub struct AppScore {
    engine: ScoreEngine,
}

impl AppScore {
    pub fn new() -> Self {
        Self {
            engine: ScoreEngine::new(),
        }
    }

    pub fn new_with_score(score: Score) -> Self {
        let mut engine = ScoreEngine::new();
        engine.replace_score(score);
        Self { engine }
    }

    pub fn default_score() -> Self {
        Self {
            engine: ScoreEngine::new(),
        }
    }

    pub fn engine(&self) -> &ScoreEngine {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut ScoreEngine {
        &mut self.engine
    }

    pub fn score(&self) -> &Score {
        &self.engine.score
    }

    pub fn apply(&mut self, command: Command) -> Result<ChangeHint, acorde_core::Error> {
        self.engine.apply(command)
    }

    pub fn undo(&mut self) -> Result<ChangeHint, acorde_core::Error> {
        self.engine.undo()
    }

    pub fn redo(&mut self) -> Result<ChangeHint, acorde_core::Error> {
        self.engine.redo()
    }

    pub fn can_undo(&self) -> bool {
        self.engine.commands.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.engine.commands.can_redo()
    }

    /// Delete a note at the given address by directly manipulating the score.
    /// Note: bypasses the command system — no undo/redo support yet.
    pub fn delete_note(&mut self, part: usize, staff: usize, measure: usize, voice: usize, note: usize) {
        let score = &mut self.engine.score;
        if let Some(voice_vec) = score.parts.get_mut(part)
            .and_then(|p| p.staves.get_mut(staff))
            .and_then(|s| s.measures.get_mut(measure))
            .and_then(|m| m.voices.get_mut(voice))
        {
            if note < voice_vec.len() {
                voice_vec.remove(note);
            }
        }
    }

    /// Delete a measure at the given address by directly manipulating the score.
    /// Note: bypasses the command system — no undo/redo support yet.
    pub fn delete_measure(&mut self, part: usize, staff: usize, measure: usize) {
        let score = &mut self.engine.score;
        if let Some(measures) = score.parts.get_mut(part)
            .and_then(|p| p.staves.get_mut(staff))
        {
            if measure < measures.measures.len() {
                measures.measures.remove(measure);
            }
        }
    }
}

impl Default for AppScore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use acorde_core::{Command, Pitch, Step, Duration};

    fn make_pitch(step: Step, octave: i8) -> Pitch {
        Pitch { step, octave, alter: 0, microtone_cents: 0 }
    }

    #[test]
    fn add_note_and_undo_redo() {
        let mut app = AppScore::default();

        // Add a note
        let mut cmd = AddNoteCmd::default();
        cmd.part_index = 0;
        cmd.staff_index = 0;
        cmd.measure_index = 0;
        cmd.voice = 0;
        cmd.position = 0;
        cmd.pitch = Some(make_pitch(Step::C, 4));
        cmd.duration = Duration::Quarter;
        cmd.dot_count = 0;
        cmd.is_rest = false;

        let result = app.apply(Command::AddNote(cmd));
        assert!(result.is_ok());
        assert!(app.can_undo());
        assert!(!app.can_redo());

        // Undo
        let result = app.undo();
        assert!(result.is_ok());
        assert!(!app.can_undo());
        assert!(app.can_redo());

        // Redo
        let result = app.redo();
        assert!(result.is_ok());
        assert!(app.can_undo());
        assert!(!app.can_redo());
    }

    #[test]
    fn delete_note_and_undo() {
        let mut app = AppScore::default();

        // Add a note first
        let mut cmd = AddNoteCmd::default();
        cmd.part_index = 0;
        cmd.staff_index = 0;
        cmd.measure_index = 0;
        cmd.voice = 0;
        cmd.position = 0;
        cmd.pitch = Some(make_pitch(Step::C, 4));
        cmd.duration = Duration::Quarter;
        cmd.dot_count = 0;
        cmd.is_rest = false;

        let _ = app.apply(Command::AddNote(cmd));
        assert!(app.can_undo());

        // Delete the note directly (bypasses command system)
        app.delete_note(0, 0, 0, 0, 0);

        // Undo should still work on the add command
        let result = app.undo();
        assert!(result.is_ok());
    }

    #[test]
    fn can_undo_and_can_redo_track_state() {
        let mut app = AppScore::default();
        assert!(!app.can_undo());
        assert!(!app.can_redo());

        let mut cmd = AddNoteCmd::default();
        cmd.part_index = 0;
        cmd.staff_index = 0;
        cmd.measure_index = 0;
        cmd.voice = 0;
        cmd.position = 0;
        cmd.pitch = Some(make_pitch(Step::D, 5));
        cmd.duration = Duration::Half;
        cmd.dot_count = 0;
        cmd.is_rest = false;

        let _ = app.apply(Command::AddNote(cmd));
        assert!(app.can_undo());
        assert!(!app.can_redo());

        let _ = app.undo();
        assert!(!app.can_undo());
        assert!(app.can_redo());

        let _ = app.redo();
        assert!(app.can_undo());
        assert!(!app.can_redo());
    }

    #[test]
    fn new_score_resets_state() {
        let mut app = AppScore::default();

        let mut cmd = AddNoteCmd::default();
        cmd.part_index = 0;
        cmd.staff_index = 0;
        cmd.measure_index = 0;
        cmd.voice = 0;
        cmd.position = 0;
        cmd.pitch = Some(make_pitch(Step::E, 3));
        cmd.duration = Duration::Whole;
        cmd.dot_count = 0;
        cmd.is_rest = false;

        let _ = app.apply(Command::AddNote(cmd));
        assert!(app.can_undo());

        // Replace score to reset state
        let new_score = Score::default();
        app.engine_mut().replace_score(new_score);
        assert!(!app.can_undo());
        assert!(!app.can_redo());
    }
}
