pub use acorde_core::*;

/// Application-level wrapper around the score engine.
///
/// Holds the `ScoreEngine` (command engine with undo/redo) and exposes
/// query and mutation methods used by the UI. All score mutations flow
/// through `Command` -> `CommandStack`.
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
        let score = Score::new("Untitled Score", 120, 4, 4, 0, 8);
        Self::new_with_score(score)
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

    pub fn note_at(&self, addr: &NoteAddr) -> Option<&Note> {
        self.engine
            .score
            .parts
            .get(addr.part)
            .and_then(|p| p.staves.get(addr.staff))
            .and_then(|s| s.measures.get(addr.measure))
            .and_then(|m| m.voices.get(addr.voice))
            .and_then(|v| v.get(addr.note))
    }

    /// Delete a note through the command stack so undo/redo works cleanly.
    pub fn delete_note(
        &mut self,
        part: usize,
        staff: usize,
        measure: usize,
        voice: usize,
        note: usize,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let note_id = self
            .engine
            .score
            .parts
            .get(part)
            .ok_or(acorde_core::Error::PartNotFound(part))?
            .staves
            .get(staff)
            .ok_or(acorde_core::Error::StaffNotFound(staff))?
            .measures
            .get(measure)
            .ok_or(acorde_core::Error::MeasureNotFound(measure))?
            .voices
            .get(voice)
            .ok_or(acorde_core::Error::VoiceOutOfRange(voice))?
            .get(note)
            .ok_or_else(|| acorde_core::Error::InvalidCommand(format!("note {note} not found")))?
            .id
            .clone();

        let cmd = build_delete_note_cmd(note_id, part, staff, measure, voice)?;
        self.engine.apply(cmd)
    }

    /// Delete a measure through the command stack so undo/redo works cleanly.
    pub fn delete_measure(
        &mut self,
        _part: usize,
        _staff: usize,
        measure: usize,
    ) -> Result<ChangeHint, acorde_core::Error> {
        self.engine
            .apply(Command::DeleteMeasure(DeleteMeasureCmd {
                measure_index: measure,
            }))
    }

    /// Set duration and dot count for the note at `addr` with undo/redo.
    pub fn set_note_duration(
        &mut self,
        addr: &NoteAddr,
        duration: Duration,
        dot_count: u8,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let cmd = build_set_duration_cmd(addr, duration, dot_count)?;
        self.engine.apply(cmd)
    }

    /// Toggle tie on the note at `addr` with undo/redo.
    pub fn toggle_tie(&mut self, addr: &NoteAddr) -> Result<ChangeHint, acorde_core::Error> {
        let cmd = build_toggle_tie_cmd(addr)?;
        self.engine.apply(cmd)
    }

    /// Toggle an articulation on the note at `addr` with undo/redo.
    pub fn toggle_articulation(
        &mut self,
        addr: &NoteAddr,
        articulation: Articulation,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let cmd = build_toggle_articulation_cmd(addr, articulation)?;
        self.engine.apply(cmd)
    }

    /// Set or clear dynamic on the note at `addr` with undo/redo.
    pub fn set_dynamic(
        &mut self,
        addr: &NoteAddr,
        dynamic: Option<Dynamic>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let cmd = build_set_dynamic_cmd(addr, dynamic)?;
        self.engine.apply(cmd)
    }
}

fn build_delete_note_cmd(
    note_id: String,
    part_index: usize,
    staff_index: usize,
    measure_index: usize,
    voice: usize,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "note_id": note_id,
        "part_index": part_index,
        "staff_index": staff_index,
        "measure_index": measure_index,
        "voice": voice,
    });
    serde_json::from_value::<DeleteNoteCmd>(val)
        .map(Command::DeleteNote)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

fn build_set_duration_cmd(
    addr: &NoteAddr,
    duration: Duration,
    dot_count: u8,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
        "duration": duration,
        "dot_count": dot_count,
    });
    serde_json::from_value::<SetDurationCmd>(val)
        .map(Command::SetDuration)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

fn build_toggle_tie_cmd(addr: &NoteAddr) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
    });
    serde_json::from_value::<ToggleTieCmd>(val)
        .map(Command::ToggleTie)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

fn build_toggle_articulation_cmd(
    addr: &NoteAddr,
    articulation: Articulation,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
        "articulation": articulation,
    });
    serde_json::from_value::<ToggleArticulationCmd>(val)
        .map(Command::ToggleArticulation)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

fn build_set_dynamic_cmd(
    addr: &NoteAddr,
    dynamic: Option<Dynamic>,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
        "dynamic": dynamic,
    });
    serde_json::from_value::<SetDynamicCmd>(val)
        .map(Command::SetDynamic)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

impl Default for AppScore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_pitch(step: Step, octave: i8) -> Pitch {
        Pitch {
            step,
            octave,
            alter: 0,
            microtone_cents: 0,
        }
    }

    fn make_add_note(step: Step, octave: i8, duration: Duration) -> Command {
        let mut cmd = AddNoteCmd::default();
        cmd.part_index = 0;
        cmd.staff_index = 0;
        cmd.measure_index = 0;
        cmd.voice = 0;
        cmd.position = 0;
        cmd.pitch = Some(make_pitch(step, octave));
        cmd.duration = duration;
        cmd.dot_count = 0;
        cmd.is_rest = false;
        Command::AddNote(cmd)
    }

    fn pitched_notes_count(app: &AppScore) -> usize {
        app.score().parts[0].staves[0].measures[0].voices[0]
            .iter()
            .filter(|n| !n.is_rest)
            .count()
    }

    #[test]
    fn add_note_and_undo_redo() {
        let mut app = AppScore::default();
        assert_eq!(pitched_notes_count(&app), 0);

        assert!(app.apply(make_add_note(Step::C, 4, Duration::Quarter)).is_ok());
        assert_eq!(pitched_notes_count(&app), 1);
        assert!(app.can_undo());
        assert!(!app.can_redo());

        assert!(app.undo().is_ok());
        assert_eq!(pitched_notes_count(&app), 0);
        assert!(!app.can_undo());
        assert!(app.can_redo());

        assert!(app.redo().is_ok());
        assert_eq!(pitched_notes_count(&app), 1);
        assert!(app.can_undo());
        assert!(!app.can_redo());
    }

    #[test]
    fn delete_note_and_undo_redo() {
        let mut app = AppScore::default();
        app.apply(make_add_note(Step::C, 4, Duration::Quarter)).unwrap();
        assert_eq!(pitched_notes_count(&app), 1);

        let note_idx = app.score().parts[0].staves[0].measures[0].voices[0]
            .iter()
            .position(|n| !n.is_rest)
            .unwrap();
        app.delete_note(0, 0, 0, 0, note_idx).unwrap();
        assert_eq!(pitched_notes_count(&app), 0);

        // Undo the delete restores the note.
        app.undo().unwrap();
        assert_eq!(pitched_notes_count(&app), 1);

        // Redo deletes it again.
        app.redo().unwrap();
        assert_eq!(pitched_notes_count(&app), 0);
    }

    #[test]
    fn can_undo_and_can_redo_track_state() {
        let mut app = AppScore::default();
        assert!(!app.can_undo());
        assert!(!app.can_redo());

        app.apply(make_add_note(Step::D, 5, Duration::Half)).unwrap();
        assert!(app.can_undo());
        assert!(!app.can_redo());

        app.undo().unwrap();
        assert!(!app.can_undo());
        assert!(app.can_redo());

        app.redo().unwrap();
        assert!(app.can_undo());
        assert!(!app.can_redo());
    }

    #[test]
    fn new_score_resets_state() {
        let mut app = AppScore::default();
        app.apply(make_add_note(Step::E, 3, Duration::Whole)).unwrap();
        assert!(app.can_undo());

        let new_score = Score::new("Reset", 120, 4, 4, 0, 8);
        app.engine_mut().replace_score(new_score);
        assert!(!app.can_undo());
        assert!(!app.can_redo());
        assert_eq!(app.score().measure_count(), 8);
    }

    #[test]
    fn command_builders_for_duration_tie_and_articulation() {
        let mut app = AppScore::default();
        app.apply(make_add_note(Step::G, 4, Duration::Quarter)).unwrap();
        let addr = NoteAddr {
            part: 0,
            staff: 0,
            measure: 0,
            voice: 0,
            note: 0,
        };
        app.set_note_duration(&addr, Duration::Eighth, 1).unwrap();
        let note = app.note_at(&addr).unwrap();
        assert_eq!(note.duration, Duration::Eighth);
        assert_eq!(note.dot_count, 1);

        app.toggle_tie(&addr).unwrap();
        assert!(app.note_at(&addr).unwrap().tie_start);

        app.toggle_articulation(&addr, Articulation::Staccato).unwrap();
        assert!(app.note_at(&addr).unwrap().articulations.contains(&Articulation::Staccato));
    }
}
