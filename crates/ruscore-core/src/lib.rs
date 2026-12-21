pub use acorde_core::*;

mod commands;
pub mod editing;
pub mod instruments;
pub mod percussion;
pub mod setup;
pub mod tab;
pub mod written;
use commands::*;
pub use editing::SelectionFilter;
pub use written::{
    engraved_score, normalize_loaded_score, page_title, written_key_fifths, written_score,
};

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

    /// Run a command as one undo step.
    ///
    /// In a score with tablature, the step also updates the other staff of a linked pair and
    /// the frets of changed notes.
    pub fn apply(&mut self, command: Command) -> Result<ChangeHint, acorde_core::Error> {
        let before = &self.engine.score;
        if !tab::has_tab(before) {
            return self.engine.apply(command);
        }
        let mut after = before.clone();
        acorde_core::model::commands::apply_command(&command, &mut after)?;
        let extra = tab::follow_up_commands(before, &after)?;
        if extra.is_empty() {
            return self.engine.apply(command);
        }
        let label = Some(command_label(&command));
        let mut commands = vec![command];
        commands.extend(extra);
        self.engine.apply(Command::Batch(BatchCmd { commands, label }))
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

    fn tab_note(&self, addr: &NoteAddr) -> Result<(&Note, tab::Fretboard<'_>), acorde_core::Error> {
        let note = self
            .note_at(addr)
            .ok_or(acorde_core::Error::NoteNotFound(addr.note))?;
        let board = tab::Fretboard::at(&self.score().parts[addr.part].staves[addr.staff], addr.measure)
            .ok_or_else(|| acorde_core::Error::InvalidCommand("not a tablature staff".into()))?;
        Ok((note, board))
    }

    /// Swap one note for another of the same length, as one undo step.
    fn replace_note(
        &mut self,
        addr: &NoteAddr,
        note: Note,
        label: &str,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let measure = &self.score().parts[addr.part].staves[addr.staff].measures[addr.measure];
        let mut voice = measure.voices[addr.voice].clone();
        voice[addr.note] = note;
        let paste =
            editing::build_paste_voice_cmd(addr.part, addr.staff, addr.measure, addr.voice, voice)?;
        self.apply(Command::Batch(BatchCmd {
            commands: vec![paste],
            label: Some(label.to_string()),
        }))
    }

    /// Put `fret` on `string` of a tab note, building a chord with its other strings. A rest
    /// becomes a note of the same length.
    pub fn set_fret(
        &mut self,
        addr: &NoteAddr,
        string: u8,
        fret: u8,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let flat = written_key_fifths(self.score(), addr.part, addr.staff, addr.measure) < 0;
        let (note, board) = self.tab_note(addr)?;
        let note = tab::with_fret(note, board, string, fret, flat)
            .ok_or_else(|| acorde_core::Error::InvalidCommand("no such fret".into()))?;
        self.replace_note(addr, note, "Set Fret")
    }

    /// Write a new tab note played on a chosen string, replacing the beats it covers. `rest`
    /// sets its length.
    pub fn enter_fret(
        &mut self,
        addr: &NoteAddr,
        rest: Note,
        string: u8,
        fret: u8,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let flat = written_key_fifths(self.score(), addr.part, addr.staff, addr.measure) < 0;
        let (_, board) = self.tab_note(addr)?;
        let note = tab::with_fret(&rest, board, string, fret, flat)
            .ok_or_else(|| acorde_core::Error::InvalidCommand("no such fret".into()))?;
        self.overwrite_note_at(addr, note)
    }

    /// Remove what `string` plays from a tab note, leaving a rest when nothing else sounds.
    pub fn remove_string(
        &mut self,
        addr: &NoteAddr,
        string: u8,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let (note, _) = self.tab_note(addr)?;
        if tab::fret_on(note, string).is_none() {
            return Err(acorde_core::Error::InvalidCommand(
                "that string is not played here".into(),
            ));
        }
        match tab::without_string(note, string) {
            Some(rest_of_chord) => self.replace_note(addr, rest_of_chord, "Delete Fret"),
            None => self.delete_note(addr.part, addr.staff, addr.measure, addr.voice, addr.note),
        }
    }

    /// Play the pitch on `string` on the next string up or down instead.
    pub fn move_to_string(
        &mut self,
        addr: &NoteAddr,
        string: u8,
        up: bool,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let (note, board) = self.tab_note(addr)?;
        let note = tab::moved_to_string(note, board, string, up).ok_or_else(|| {
            acorde_core::Error::InvalidCommand("that note cannot be played on the next string".into())
        })?;
        self.replace_note(addr, note, "Change String")
    }

    /// Delete a note through the command stack (MuseScore behavior):
    /// replaces a pitched note with a rest of the same duration in-place so
    /// subsequent notes keep their beat positions. Supports full undo/redo.
    pub fn delete_note(
        &mut self,
        part: usize,
        staff: usize,
        measure: usize,
        voice: usize,
        note: usize,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let addr = NoteAddr {
            part,
            staff,
            measure,
            voice,
            note,
        };
        let existing = self
            .note_at(&addr)
            .ok_or_else(|| acorde_core::Error::InvalidCommand(format!("note {note} not found")))?
            .clone();

        if existing.is_rest {
            // Leave existing rests in place (use `remove_note_ripple` to collapse time).
            return self.apply(Command::Batch(BatchCmd {
                commands: Vec::new(),
                label: Some("Delete".to_string()),
            }));
        }

        let commands = replace_with_rest_commands(&addr, existing)?;
        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Delete Note".to_string()),
        }))
    }

    /// Remove a note and shift subsequent notes left (collapsing time, padding end of bar).
    pub fn remove_note_ripple(
        &mut self,
        part: usize,
        staff: usize,
        measure: usize,
        voice: usize,
        note: usize,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let addr = NoteAddr {
            part,
            staff,
            measure,
            voice,
            note,
        };
        let note_id = self
            .note_at(&addr)
            .ok_or_else(|| acorde_core::Error::InvalidCommand(format!("note {note} not found")))?
            .id
            .clone();

        let cmd = build_delete_note_cmd(note_id, part, staff, measure, voice)?;
        self.apply(cmd)
    }

    /// Remove multiple selected note/rest slots and shift subsequent notes left
    /// (atomic undoable batch; pads the end of each affected bar with rests).
    /// For secondary voices (`V2`–`V4`), collapses a bar to `vec![]` when no pitched notes remain.
    pub fn remove_notes_ripple(
        &mut self,
        addrs: &[NoteAddr],
    ) -> Result<ChangeHint, acorde_core::Error> {
        let sorted = dedup_sorted_desc(addrs);
        let mut commands = Vec::new();
        let mut affected_secondary: Vec<(usize, usize, usize, usize)> = Vec::new();
        for addr in &sorted {
            let Some(note) = self.note_at(addr) else {
                continue;
            };
            commands.push(build_delete_note_cmd(
                note.id.clone(),
                addr.part,
                addr.staff,
                addr.measure,
                addr.voice,
            )?);
            if addr.voice >= 1 {
                let key = (addr.part, addr.staff, addr.measure, addr.voice);
                if !affected_secondary.contains(&key) {
                    affected_secondary.push(key);
                }
            }
        }
        if commands.is_empty() {
            return Err(acorde_core::Error::InvalidCommand("no notes to remove".into()));
        }

        // If removing these slots leaves a secondary voice with only rests, clear it completely.
        for (part, staff, measure, voice) in affected_secondary {
            if let Some(v) = self
                .engine
                .score
                .parts
                .get(part)
                .and_then(|p| p.staves.get(staff))
                .and_then(|s| s.measures.get(measure))
                .and_then(|m| m.voices.get(voice))
            {
                let remaining_pitched = v.iter().enumerate().any(|(idx, n)| {
                    !n.is_rest
                        && !sorted.iter().any(|a| {
                            a.part == part
                                && a.staff == staff
                                && a.measure == measure
                                && a.voice == voice
                                && a.note == idx
                        })
                });
                if !remaining_pitched {
                    commands.push(editing::build_paste_voice_cmd(
                        part,
                        staff,
                        measure,
                        voice,
                        Vec::new(),
                    )?);
                }
            }
        }

        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Remove Time".to_string()),
        }))
    }

    /// Delete a measure through the command stack so undo/redo works cleanly.
    pub fn delete_measure(
        &mut self,
        _part: usize,
        _staff: usize,
        measure: usize,
    ) -> Result<ChangeHint, acorde_core::Error> {
        self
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
        self.apply(cmd)
    }

    /// Toggle tie on the note at `addr` with undo/redo.
    pub fn toggle_tie(&mut self, addr: &NoteAddr) -> Result<ChangeHint, acorde_core::Error> {
        let cmd = build_toggle_tie_cmd(addr)?;
        self.apply(cmd)
    }

    /// Toggle an articulation on the note at `addr` with undo/redo.
    pub fn toggle_articulation(
        &mut self,
        addr: &NoteAddr,
        articulation: Articulation,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let cmd = build_toggle_articulation_cmd(addr, articulation)?;
        self.apply(cmd)
    }

    /// Set or clear dynamic on the note at `addr` with undo/redo.
    pub fn set_dynamic(
        &mut self,
        addr: &NoteAddr,
        dynamic: Option<Dynamic>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let cmd = build_set_dynamic_cmd(addr, dynamic)?;
        self.apply(cmd)
    }

    /// Hide or show a note/rest with undo/redo.
    pub fn set_note_hidden(
        &mut self,
        addr: &NoteAddr,
        hidden: bool,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let cmd = editing::build_set_hidden_cmd(addr, hidden)?;
        self.apply(cmd)
    }

    /// Dorico-style Insert Mode: insert `note` at `addr` and reflow downstream notes
    /// across barlines in one atomic undoable batch (auto-tying notes across barlines
    /// and appending measures if needed).
    pub fn insert_note_reflow(
        &mut self,
        addr: &NoteAddr,
        note: Note,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let score = &self.engine.score;
        let (bars, _) =
            editing::flatten_voice_from(score, addr.part, addr.staff, addr.voice, addr.measure);
        let mut stream = Vec::new();
        for (i, bar) in bars.into_iter().enumerate() {
            if i == 0 {
                let pos = addr.note.min(bar.len());
                stream.extend_from_slice(&bar[..pos]);
                stream.push(note.clone());
                stream.extend_from_slice(&bar[pos..]);
            } else {
                stream.extend(bar);
            }
        }
        let packed =
            editing::pack_stream_across_measures(stream, score, addr.part, addr.staff, addr.measure);
        let cmd = editing::build_reflow_batch(
            score,
            addr.part,
            addr.staff,
            addr.voice,
            addr.measure,
            packed,
            "Insert Note (Reflow)",
        );
        self.apply(cmd)
    }

    /// Dorico-style Insert Mode duration change: change the duration of the note at `addr`
    /// and reflow all downstream notes across barlines with auto-ties instead of overwriting.
    pub fn set_duration_reflow(
        &mut self,
        addr: &NoteAddr,
        duration: Duration,
        dot_count: u8,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let score = &self.engine.score;
        let (bars, _) =
            editing::flatten_voice_from(score, addr.part, addr.staff, addr.voice, addr.measure);
        let mut stream = Vec::new();
        for (i, mut bar) in bars.into_iter().enumerate() {
            if i == 0 {
                let Some(n) = bar.get_mut(addr.note) else {
                    return Err(acorde_core::Error::NoteNotFound(addr.note));
                };
                n.duration = duration.clone();
                n.dot_count = dot_count;
            }
            stream.extend(bar);
        }
        let packed =
            editing::pack_stream_across_measures(stream, score, addr.part, addr.staff, addr.measure);
        let cmd = editing::build_reflow_batch(
            score,
            addr.part,
            addr.staff,
            addr.voice,
            addr.measure,
            packed,
            "Set Duration (Reflow)",
        );
        self.apply(cmd)
    }

    /// Smart Overwrite Mode: write `note` starting at `addr`'s beat offset within the bar,
    /// replacing only the exact beats it covers and auto-tying across the barline if needed.
    pub fn overwrite_note_at(
        &mut self,
        addr: &NoteAddr,
        note: Note,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let score = &self.engine.score;
        let staff = score
            .parts
            .get(addr.part)
            .and_then(|p| p.staves.get(addr.staff))
            .ok_or(acorde_core::Error::StaffNotFound(addr.staff))?;
        let measure = staff
            .measures
            .get(addr.measure)
            .ok_or(acorde_core::Error::MeasureNotFound(addr.measure))?;
        let bar = measure
            .voices
            .get(addr.voice)
            .ok_or(acorde_core::Error::VoiceOutOfRange(addr.voice))?;

        let cap = staff.measure_beats(addr.measure, &score.settings.time_signature);
        let pos = addr.note.min(bar.len());
        let mut note = note;
        if note.tuplet.is_none() {
            if let Some(existing) = bar.get(pos) {
                if existing.tuplet.is_some() && existing.duration == note.duration {
                    note.tuplet = existing.tuplet.clone();
                }
            }
        }
        let start_beat: f64 = bar.iter().take(pos).map(Note::beats).sum();
        let end_beat = start_beat + note.beats();

        // Keep prefix before `start_beat`, place new note, and keep any suffix after `end_beat`
        // (splitting a partially overlapped note into trailing remainder beats).
        let mut stream: Vec<Note> = bar.iter().take(pos).cloned().collect();
        stream.push(note);

        let mut cursor_beat = start_beat;
        let mut rest_tail = Vec::new();
        for existing in bar.iter().skip(pos) {
            let ex_end = cursor_beat + existing.beats();
            if ex_end > end_beat + 1e-6 {
                if cursor_beat < end_beat - 1e-6 {
                    // Partially covered by new note: keep the uncovered tail.
                    let rem = ex_end - end_beat;
                    let (_, tail) = editing::split_note_at_boundary(existing, existing.beats() - rem);
                    rest_tail.extend(tail);
                } else {
                    rest_tail.push(existing.clone());
                }
            }
            cursor_beat = ex_end;
        }
        stream.extend(rest_tail);

        // If new note spilled past the barline, also carry subsequent bars so nothing is lost.
        if end_beat > cap + 1e-6 {
            let (after_bars, _) = editing::flatten_voice_from(
                score,
                addr.part,
                addr.staff,
                addr.voice,
                addr.measure + 1,
            );
            for b in after_bars {
                stream.extend(b);
            }
            let packed = editing::pack_stream_across_measures(
                stream,
                score,
                addr.part,
                addr.staff,
                addr.measure,
            );
            let cmd = editing::build_reflow_batch(
                score,
                addr.part,
                addr.staff,
                addr.voice,
                addr.measure,
                packed,
                "Overwrite Note",
            );
            self.apply(cmd)
        } else {
            // Preserve explicit rests inside the bar (e.g. typing C, 0, D keeps the exact
            // QuarterRest at index 1 so D lands on beat 3 instead of merging into a HalfRest).
            let used: f64 = stream.iter().map(Note::beats).sum();
            if cap - used > 1e-6 {
                for (dur, dots) in editing::decompose_beats(cap - used) {
                    let mut r = Note::rest(dur);
                    r.dot_count = dots;
                    stream.push(r);
                }
            }
            let cmd = editing::build_paste_voice_cmd(
                addr.part,
                addr.staff,
                addr.measure,
                addr.voice,
                stream,
            )?;
            self.apply(cmd)
        }
    }

    /// Cross-bar ripple delete (used by Ctrl+Delete in Insert Mode): removes selected
    /// slot(s) and pulls all downstream bars left across barlines atomically.
    pub fn remove_notes_ripple_cross_bar(
        &mut self,
        addrs: &[NoteAddr],
    ) -> Result<ChangeHint, acorde_core::Error> {
        let sorted = dedup_sorted_desc(addrs);
        let Some(first) = sorted.last() else {
            return Err(acorde_core::Error::InvalidCommand("no notes to remove".into()));
        };
        let (part, staff, voice) = (first.part, first.staff, first.voice);
        let start_measure = first.measure;

        let score = &self.engine.score;
        let (bars, _) = editing::flatten_voice_from(score, part, staff, voice, start_measure);
        let mut stream = Vec::new();
        for (offset, bar) in bars.into_iter().enumerate() {
            let m_idx = start_measure + offset;
            for (n_idx, note) in bar.into_iter().enumerate() {
                let is_removed = sorted.iter().any(|a| {
                    a.part == part
                        && a.staff == staff
                        && a.voice == voice
                        && a.measure == m_idx
                        && a.note == n_idx
                });
                if !is_removed {
                    stream.push(note);
                }
            }
        }
        let packed = editing::pack_stream_across_measures(stream, score, part, staff, start_measure);
        let cmd = editing::build_reflow_batch(
            score,
            part,
            staff,
            voice,
            start_measure,
            packed,
            "Delete Time (Reflow)",
        );
        self.apply(cmd)
    }

    /// Auto-hide rests in `voice` across measures where that voice has no pitched notes.
    pub fn hide_empty_voice_rests(
        &mut self,
        part: usize,
        staff: usize,
        voice: usize,
    ) -> Result<usize, acorde_core::Error> {
        let Some(staff_obj) = self
            .engine
            .score
            .parts
            .get(part)
            .and_then(|p| p.staves.get(staff))
        else {
            return Ok(0);
        };
        let mut commands = Vec::new();
        for (m_idx, measure) in staff_obj.measures.iter().enumerate() {
            let Some(v) = measure.voices.get(voice) else {
                continue;
            };
            let has_pitched = v.iter().any(|n| !n.is_rest);
            if has_pitched {
                continue;
            }
            for (n_idx, n) in v.iter().enumerate() {
                if n.is_rest && !n.hidden {
                    commands.push(editing::build_set_hidden_cmd(
                        &NoteAddr {
                            part,
                            staff,
                            measure: m_idx,
                            voice,
                            note: n_idx,
                        },
                        true,
                    )?);
                }
            }
        }
        let count = commands.len();
        if count > 0 {
            self.apply(Command::Batch(BatchCmd {
                commands,
                label: Some("Hide Empty Voice Rests".to_string()),
            }))?;
        }
        Ok(count)
    }

    /// Clear `voice` in the specified `measures` atomically (undoable).
    ///
    /// For secondary voices (`V2`–`V4`, index >= 1), sets the voice to completely empty
    /// (`vec![]`) so no leftover rests clutter the staff. For `V1` (index 0), fills with
    /// whole-measure rests so measures stay valid.
    pub fn clear_voice_in_measures(
        &mut self,
        part: usize,
        staff: usize,
        voice: usize,
        measures: &[usize],
    ) -> Result<usize, acorde_core::Error> {
        let Some(staff_obj) = self
            .engine
            .score
            .parts
            .get(part)
            .and_then(|p| p.staves.get(staff))
        else {
            return Ok(0);
        };
        let ts = self.engine.score.settings.time_signature.clone();

        let mut unique: Vec<usize> = Vec::with_capacity(measures.len());
        for &m in measures {
            if m < staff_obj.measures.len() && !unique.contains(&m) {
                unique.push(m);
            }
        }
        unique.sort_unstable();

        let mut commands = Vec::new();
        for m_idx in unique {
            let notes = if voice == 0 {
                let cap = staff_obj.measure_beats(m_idx, &ts);
                editing::decompose_beats(cap)
                    .into_iter()
                    .map(|(dur, dots)| {
                        let mut r = Note::rest(dur);
                        r.dot_count = dots;
                        r
                    })
                    .collect()
            } else {
                Vec::new()
            };
            commands.push(editing::build_paste_voice_cmd(part, staff, m_idx, voice, notes)?);
        }

        let count = commands.len();
        if count > 0 {
            self.apply(Command::Batch(BatchCmd {
                commands,
                label: Some(format!("Clear Voice {}", voice + 1)),
            }))?;
        }
        Ok(count)
    }

    /// Join contiguous selected beamable notes in the same measure/voice into one beam group
    /// (`Begin` → `Continue`… → `End`), cleanly overriding auto-beaming (e.g. `CDE CDE` in 4/4).
    pub fn beam_notes_together(
        &mut self,
        addrs: &[NoteAddr],
    ) -> Result<ChangeHint, acorde_core::Error> {
        let mut by_voice: std::collections::BTreeMap<(usize, usize, usize, usize), Vec<usize>> =
            std::collections::BTreeMap::new();
        for a in addrs {
            by_voice
                .entry((a.part, a.staff, a.measure, a.voice))
                .or_default()
                .push(a.note);
        }

        let mut commands = Vec::new();
        for ((part, staff, measure, voice), mut idxs) in by_voice {
            idxs.sort_unstable();
            idxs.dedup();
            let Some(mut bar) = self
                .engine
                .score
                .parts
                .get(part)
                .and_then(|p| p.staves.get(staff))
                .and_then(|s| s.measures.get(measure))
                .and_then(|m| m.voices.get(voice))
                .cloned()
            else {
                continue;
            };

            let beamable: Vec<usize> = idxs
                .into_iter()
                .filter(|&i| bar.get(i).is_some_and(is_beamable_note))
                .collect();
            if beamable.len() < 2 {
                continue;
            }

            let first = beamable[0];
            let last = *beamable.last().unwrap();

            // Cleanly close any prior beam group that ended right before `first`.
            if first > 0 {
                match bar[first - 1].beam {
                    BeamState::Begin => bar[first - 1].beam = BeamState::None,
                    BeamState::Continue => bar[first - 1].beam = BeamState::End,
                    _ => {}
                }
            }
            // Cleanly reopen any following note that belonged to the previous group.
            if last + 1 < bar.len() {
                match bar[last + 1].beam {
                    BeamState::Continue => bar[last + 1].beam = BeamState::Begin,
                    BeamState::End => bar[last + 1].beam = BeamState::None,
                    _ => {}
                }
            }

            for (pos, &idx) in beamable.iter().enumerate() {
                bar[idx].beam = if pos == 0 {
                    BeamState::Begin
                } else if pos + 1 == beamable.len() {
                    BeamState::End
                } else {
                    BeamState::Continue
                };
            }

            commands.push(editing::build_paste_voice_cmd(part, staff, measure, voice, bar)?);
        }

        if commands.is_empty() {
            return Err(acorde_core::Error::InvalidCommand(
                "select at least two 8th or shorter notes in the same bar".into(),
            ));
        }

        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Beam Notes".to_string()),
        }))
    }

    /// Set explicit `BeamState` (`Begin` to break & start new beam, `None` for auto)
    /// on the selected notes, preserving valid neighboring beam boundaries.
    pub fn set_notes_beam(
        &mut self,
        addrs: &[NoteAddr],
        state: BeamState,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let mut by_voice: std::collections::BTreeMap<(usize, usize, usize, usize), Vec<usize>> =
            std::collections::BTreeMap::new();
        for a in addrs {
            by_voice
                .entry((a.part, a.staff, a.measure, a.voice))
                .or_default()
                .push(a.note);
        }

        let mut commands = Vec::new();
        for ((part, staff, measure, voice), mut idxs) in by_voice {
            idxs.sort_unstable();
            idxs.dedup();
            let Some(mut bar) = self
                .engine
                .score
                .parts
                .get(part)
                .and_then(|p| p.staves.get(staff))
                .and_then(|s| s.measures.get(measure))
                .and_then(|m| m.voices.get(voice))
                .cloned()
            else {
                continue;
            };

            let mut changed = false;
            for idx in idxs {
                if let Some(n) = bar.get_mut(idx) {
                    if is_beamable_note(n) {
                        n.beam = state;
                        changed = true;
                    }
                }
            }
            if changed {
                commands.push(editing::build_paste_voice_cmd(part, staff, measure, voice, bar)?);
            }
        }

        if commands.is_empty() {
            return Err(acorde_core::Error::InvalidCommand(
                "no beamable notes selected".into(),
            ));
        }

        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Change Beam".to_string()),
        }))
    }

    /// Stack an additional pitch onto the note at `addr` (building/extending a chord).
    pub fn add_pitch_to_note(
        &mut self,
        addr: &NoteAddr,
        pitch: Pitch,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let cmd = build_add_pitch_cmd(addr, pitch)?;
        self.apply(cmd)
    }

    /// Remove one or more pitches (`pitch_indices`) from a chord at `addr`, preserving all other
    /// pitches, ties, dynamics, articulations, and tuplets in one undoable batch.
    pub fn remove_pitches_from_note(
        &mut self,
        addr: &NoteAddr,
        pitch_indices: &[usize],
    ) -> Result<ChangeHint, acorde_core::Error> {
        let note = self
            .note_at(addr)
            .ok_or(acorde_core::Error::NoteNotFound(addr.note))?
            .clone();
        if note.is_rest || note.pitches.len() <= 1 {
            return Err(acorde_core::Error::InvalidCommand(
                "note has only one pitch; delete note instead".into(),
            ));
        }
        let remaining: Vec<Pitch> = note
            .pitches
            .iter()
            .enumerate()
            .filter(|(i, _)| !pitch_indices.contains(i))
            .map(|(_, p)| p.clone())
            .collect();
        if remaining.is_empty() {
            return Err(acorde_core::Error::InvalidCommand(
                "all pitches selected; delete note instead".into(),
            ));
        }
        if remaining.len() == note.pitches.len() {
            return Err(acorde_core::Error::InvalidCommand(
                "pitch index out of range".into(),
            ));
        }

        let mut commands = Vec::new();
        commands.push(build_delete_note_cmd(
            note.id,
            addr.part,
            addr.staff,
            addr.measure,
            addr.voice,
        )?);

        let mut add_cmd = AddNoteCmd::default();
        add_cmd.part_index = addr.part;
        add_cmd.staff_index = addr.staff;
        add_cmd.measure_index = addr.measure;
        add_cmd.voice = addr.voice;
        add_cmd.position = addr.note;
        add_cmd.pitch = Some(remaining[0].clone());
        add_cmd.duration = note.duration;
        add_cmd.dot_count = note.dot_count;
        add_cmd.is_rest = false;
        add_cmd.tuplet = note.tuplet;
        commands.push(Command::AddNote(add_cmd));

        for extra in remaining.into_iter().skip(1) {
            commands.push(build_add_pitch_cmd(addr, extra)?);
        }
        if note.tie_start {
            commands.push(build_toggle_tie_cmd(addr)?);
        }
        for art in note.articulations {
            commands.push(build_toggle_articulation_cmd(addr, art)?);
        }
        if note.dynamic.is_some() {
            commands.push(build_set_dynamic_cmd(addr, note.dynamic)?);
        }
        commands.extend(build_identity_cmds(addr, note.is_unpitched, note.instrument_id, note.note_head)?);
        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Remove Chord Pitch".to_string()),
        }))
    }

    pub fn remove_pitch_from_note(
        &mut self,
        addr: &NoteAddr,
        pitch_index: usize,
    ) -> Result<ChangeHint, acorde_core::Error> {
        self.remove_pitches_from_note(addr, &[pitch_index])
    }

    /// Stack a diatonic interval (0 = unison, 2 = 3rd, 4 = 5th, 7 = octave) above the
    /// highest pitch of the note at `addr`, respecting the score's key signature.
    pub fn add_diatonic_interval_above(
        &mut self,
        addr: &NoteAddr,
        diatonic_steps: i32,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let note = self
            .note_at(addr)
            .ok_or(acorde_core::Error::NoteNotFound(addr.note))?;
        if note.is_rest || note.pitches.is_empty() {
            return Err(acorde_core::Error::InvalidCommand(
                "cannot add interval to a rest".into(),
            ));
        }
        if note.is_unpitched {
            return Err(acorde_core::Error::InvalidCommand(
                "drum notes have no intervals".into(),
            ));
        }
        let top = note
            .pitches
            .iter()
            .max_by_key(|p| p.to_midi())
            .unwrap()
            .clone();
        let fifths = written_key_fifths(self.score(), addr.part, addr.staff, addr.measure);
        let next = step_diatonic_with_key(&top, diatonic_steps, fifths);
        let cmd = build_add_pitch_cmd(addr, next)?;
        self.apply(cmd)
    }

    /// Cycle enharmonic spelling (`F#` <-> `Gb`, etc.) on selected notes in one undoable batch.
    pub fn cycle_enharmonic_notes(
        &mut self,
        addrs: &[NoteAddr],
    ) -> Result<ChangeHint, acorde_core::Error> {
        let sorted = dedup_sorted_desc(addrs);
        let mut commands = Vec::new();
        for addr in sorted {
            if self.note_at(&addr).is_some_and(|n| !n.is_rest && !n.pitches.is_empty()) {
                commands.push(build_cycle_enharmonic_cmd(&addr)?);
            }
        }
        if commands.is_empty() {
            return Err(acorde_core::Error::InvalidCommand(
                "no pitched notes selected".into(),
            ));
        }
        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Cycle Enharmonic Spelling".to_string()),
        }))
    }

    /// Paste a slice of notes at `addr` in Insert Mode (reflowing downstream notes across bars
    /// with auto-ties) as one atomic undoable batch.
    pub fn paste_notes_reflow(
        &mut self,
        addr: &NoteAddr,
        notes: Vec<Note>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        if notes.is_empty() {
            return Err(acorde_core::Error::InvalidCommand("clipboard empty".into()));
        }
        let score = &self.engine.score;
        let (bars, _) =
            editing::flatten_voice_from(score, addr.part, addr.staff, addr.voice, addr.measure);
        let mut stream = Vec::new();
        for (i, bar) in bars.into_iter().enumerate() {
            if i == 0 {
                let pos = addr.note.min(bar.len());
                stream.extend_from_slice(&bar[..pos]);
                stream.extend(notes.iter().cloned());
                stream.extend_from_slice(&bar[pos..]);
            } else {
                stream.extend(bar);
            }
        }
        let packed =
            editing::pack_stream_across_measures(stream, score, addr.part, addr.staff, addr.measure);
        let cmd = editing::build_reflow_batch(
            score,
            addr.part,
            addr.staff,
            addr.voice,
            addr.measure,
            packed,
            "Paste Notes (Insert)",
        );
        self.apply(cmd)
    }

    /// Paste a slice of notes starting at `addr` in Overwrite Mode (replacing the exact
    /// beat span covered by the pasted notes across barlines if needed) atomically.
    pub fn paste_notes_overwrite(
        &mut self,
        addr: &NoteAddr,
        notes: Vec<Note>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        if notes.is_empty() {
            return Err(acorde_core::Error::InvalidCommand("clipboard empty".into()));
        }
        let score = &self.engine.score;
        let (bars, _) =
            editing::flatten_voice_from(score, addr.part, addr.staff, addr.voice, addr.measure);
        let first_bar = bars.first().cloned().unwrap_or_default();
        let pos = addr.note.min(first_bar.len());
        let paste_beats: f64 = notes.iter().map(Note::beats).sum();

        let mut stream: Vec<Note> = first_bar.iter().take(pos).cloned().collect();
        let start_beat: f64 = stream.iter().map(Note::beats).sum();
        let end_beat = start_beat + paste_beats;
        stream.extend(notes);

        // Append remaining beats from the flattened tail starting past `end_beat`.
        let mut cursor_beat = start_beat;
        let mut tail = Vec::new();
        for (b_idx, bar) in bars.into_iter().enumerate() {
            let skip = if b_idx == 0 { pos } else { 0 };
            for existing in bar.into_iter().skip(skip) {
                let ex_end = cursor_beat + existing.beats();
                if ex_end > end_beat + 1e-6 {
                    if cursor_beat < end_beat - 1e-6 {
                        let rem = ex_end - end_beat;
                        let (_, right) =
                            editing::split_note_at_boundary(&existing, existing.beats() - rem);
                        tail.extend(right);
                    } else {
                        tail.push(existing);
                    }
                }
                cursor_beat = ex_end;
            }
        }
        stream.extend(tail);

        let packed =
            editing::pack_stream_across_measures(stream, score, addr.part, addr.staff, addr.measure);
        let cmd = editing::build_reflow_batch(
            score,
            addr.part,
            addr.staff,
            addr.voice,
            addr.measure,
            packed,
            "Paste Notes (Overwrite)",
        );
        self.apply(cmd)
    }

    /// Clear `voice` across every measure of `(part, staff)` in a single undoable batch.
    pub fn clear_voice_all(
        &mut self,
        part: usize,
        staff: usize,
        voice: usize,
    ) -> Result<usize, acorde_core::Error> {
        let measure_count = self
            .engine
            .score
            .parts
            .get(part)
            .and_then(|p| p.staves.get(staff))
            .map_or(0, |s| s.measures.len());
        let indices: Vec<usize> = (0..measure_count).collect();
        self.clear_voice_in_measures(part, staff, voice, &indices)
    }

    /// Shift the pitch(es) of the note at `addr` by `semitones` as a single undoable batch.
    ///
    /// Exact octave shifts (`semitones % 12 == 0`) preserve enharmonic spelling;
    /// chromatic shifts follow the score's key signature (flats for negative fifths).
    pub fn transpose_note(
        &mut self,
        addr: &NoteAddr,
        semitones: i8,
    ) -> Result<ChangeHint, acorde_core::Error> {
        if semitones == 0 {
            return Err(acorde_core::Error::InvalidCommand("semitones must be non-zero".into()));
        }

        let note = self
            .note_at(addr)
            .ok_or_else(|| acorde_core::Error::InvalidCommand(format!("note {} not found", addr.note)))?
            .clone();
        if note.is_rest || note.pitches.is_empty() {
            return Err(acorde_core::Error::InvalidCommand("cannot transpose a rest".into()));
        }

        if note.is_unpitched {
            return self.transpose_notes(std::slice::from_ref(addr), semitones);
        }
        let prefer_flat =
            written_key_fifths(self.score(), addr.part, addr.staff, addr.measure) < 0;
        let new_pitches: Vec<Pitch> = note
            .pitches
            .iter()
            .map(|p| shift_pitch(p, semitones, prefer_flat))
            .collect();

        if new_pitches == note.pitches {
            return Err(acorde_core::Error::InvalidCommand("pitch already at range limit".into()));
        }

        let mut commands = Vec::new();
        commands.push(build_delete_note_cmd(
            note.id,
            addr.part,
            addr.staff,
            addr.measure,
            addr.voice,
        )?);

        let mut add_cmd = AddNoteCmd::default();
        add_cmd.part_index = addr.part;
        add_cmd.staff_index = addr.staff;
        add_cmd.measure_index = addr.measure;
        add_cmd.voice = addr.voice;
        add_cmd.position = addr.note;
        add_cmd.pitch = Some(new_pitches[0].clone());
        add_cmd.duration = note.duration;
        add_cmd.dot_count = note.dot_count;
        add_cmd.is_rest = false;
        add_cmd.tuplet = note.tuplet;
        commands.push(Command::AddNote(add_cmd));

        for extra_pitch in new_pitches.into_iter().skip(1) {
            commands.push(build_add_pitch_cmd(addr, extra_pitch)?);
        }
        if note.tie_start {
            commands.push(build_toggle_tie_cmd(addr)?);
        }
        for art in note.articulations {
            commands.push(build_toggle_articulation_cmd(addr, art)?);
        }
        if note.dynamic.is_some() {
            commands.push(build_set_dynamic_cmd(addr, note.dynamic)?);
        }
        commands.extend(build_identity_cmds(addr, note.is_unpitched, note.instrument_id, note.note_head)?);

        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Transpose Note".to_string()),
        }))
    }

    /// Shift only `pitch_indices` within a chord at `addr` by `semitones` as one undoable batch.
    pub fn transpose_pitches_in_note(
        &mut self,
        addr: &NoteAddr,
        pitch_indices: &[usize],
        semitones: i8,
    ) -> Result<ChangeHint, acorde_core::Error> {
        if semitones == 0 {
            return Err(acorde_core::Error::InvalidCommand(
                "semitones must be non-zero".into(),
            ));
        }
        let note = self
            .note_at(addr)
            .ok_or(acorde_core::Error::NoteNotFound(addr.note))?
            .clone();
        if note.is_rest || note.pitches.is_empty() {
            return Err(acorde_core::Error::InvalidCommand(
                "cannot transpose a rest".into(),
            ));
        }

        if note.is_unpitched {
            return self.transpose_notes(std::slice::from_ref(addr), semitones);
        }
        let prefer_flat =
            written_key_fifths(self.score(), addr.part, addr.staff, addr.measure) < 0;
        let mut new_pitches = note.pitches.clone();
        let mut changed = false;
        for &pi in pitch_indices {
            if let Some(p) = new_pitches.get_mut(pi) {
                let shifted = shift_pitch(p, semitones, prefer_flat);
                if shifted != *p {
                    *p = shifted;
                    changed = true;
                }
            }
        }
        if !changed {
            return Err(acorde_core::Error::InvalidCommand(
                "pitch already at range limit".into(),
            ));
        }

        let mut commands = Vec::new();
        commands.push(build_delete_note_cmd(
            note.id,
            addr.part,
            addr.staff,
            addr.measure,
            addr.voice,
        )?);

        let mut add_cmd = AddNoteCmd::default();
        add_cmd.part_index = addr.part;
        add_cmd.staff_index = addr.staff;
        add_cmd.measure_index = addr.measure;
        add_cmd.voice = addr.voice;
        add_cmd.position = addr.note;
        add_cmd.pitch = Some(new_pitches[0].clone());
        add_cmd.duration = note.duration;
        add_cmd.dot_count = note.dot_count;
        add_cmd.is_rest = false;
        add_cmd.tuplet = note.tuplet;
        commands.push(Command::AddNote(add_cmd));

        for extra_pitch in new_pitches.into_iter().skip(1) {
            commands.push(build_add_pitch_cmd(addr, extra_pitch)?);
        }
        if note.tie_start {
            commands.push(build_toggle_tie_cmd(addr)?);
        }
        for art in note.articulations {
            commands.push(build_toggle_articulation_cmd(addr, art)?);
        }
        if note.dynamic.is_some() {
            commands.push(build_set_dynamic_cmd(addr, note.dynamic)?);
        }
        commands.extend(build_identity_cmds(addr, note.is_unpitched, note.instrument_id, note.note_head)?);

        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Transpose Chord Notehead".to_string()),
        }))
    }

    pub fn transpose_pitch_in_note(
        &mut self,
        addr: &NoteAddr,
        pitch_index: usize,
        semitones: i8,
    ) -> Result<ChangeHint, acorde_core::Error> {
        self.transpose_pitches_in_note(addr, &[pitch_index], semitones)
    }

    /// Transpose multiple selected notes as a single atomic undoable batch.
    pub fn transpose_notes(
        &mut self,
        addrs: &[NoteAddr],
        semitones: i8,
    ) -> Result<ChangeHint, acorde_core::Error> {
        if semitones == 0 {
            return Err(acorde_core::Error::InvalidCommand("semitones must be non-zero".into()));
        }
        let sorted = dedup_sorted_desc(addrs);
        let mut commands = Vec::new();

        for addr in sorted {
            let Some(note) = self.note_at(&addr).cloned() else {
                continue;
            };
            if note.is_rest || note.pitches.is_empty() {
                continue;
            }
            if note.is_unpitched {
                commands.extend(self.step_kit_note_commands(&addr, &note, semitones > 0)?);
                continue;
            }
            let prefer_flat =
                written_key_fifths(self.score(), addr.part, addr.staff, addr.measure) < 0;
            let new_pitches: Vec<Pitch> = note
                .pitches
                .iter()
                .map(|p| shift_pitch(p, semitones, prefer_flat))
                .collect();
            if new_pitches == note.pitches {
                continue;
            }

            commands.push(build_delete_note_cmd(
                note.id,
                addr.part,
                addr.staff,
                addr.measure,
                addr.voice,
            )?);

            let mut add_cmd = AddNoteCmd::default();
            add_cmd.part_index = addr.part;
            add_cmd.staff_index = addr.staff;
            add_cmd.measure_index = addr.measure;
            add_cmd.voice = addr.voice;
            add_cmd.position = addr.note;
            add_cmd.pitch = Some(new_pitches[0].clone());
            add_cmd.duration = note.duration;
            add_cmd.dot_count = note.dot_count;
            add_cmd.is_rest = false;
            add_cmd.tuplet = note.tuplet;
            commands.push(Command::AddNote(add_cmd));

            for extra_pitch in new_pitches.into_iter().skip(1) {
                commands.push(build_add_pitch_cmd(&addr, extra_pitch)?);
            }
            if note.tie_start {
                commands.push(build_toggle_tie_cmd(&addr)?);
            }
            for art in note.articulations {
                commands.push(build_toggle_articulation_cmd(&addr, art)?);
            }
            if note.dynamic.is_some() {
                commands.push(build_set_dynamic_cmd(&addr, note.dynamic)?);
            }
            commands.extend(build_identity_cmds(&addr, note.is_unpitched, note.instrument_id, note.note_head)?);
        }

        if commands.is_empty() {
            return Err(acorde_core::Error::InvalidCommand("no transposable notes selected".into()));
        }

        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Transpose Notes".to_string()),
        }))
    }

    /// Delete multiple selected notes as a single atomic undoable batch.
    /// Replaces pitched notes with same-duration rests in-place (MuseScore behavior).
    /// Commands moving a drum note to the next kit piece up or down the staff.
    fn step_kit_note_commands(
        &self,
        addr: &NoteAddr,
        note: &Note,
        up: bool,
    ) -> Result<Vec<Command>, acorde_core::Error> {
        let Some(moved) = self
            .score()
            .parts
            .get(addr.part)
            .and_then(|part| percussion::step_kit_note(part, note, up))
        else {
            return Ok(Vec::new());
        };
        let mut commands = vec![build_delete_note_cmd(
            note.id.clone(),
            addr.part,
            addr.staff,
            addr.measure,
            addr.voice,
        )?];
        let mut add_cmd = AddNoteCmd::default();
        add_cmd.part_index = addr.part;
        add_cmd.staff_index = addr.staff;
        add_cmd.measure_index = addr.measure;
        add_cmd.voice = addr.voice;
        add_cmd.position = addr.note;
        add_cmd.pitch = moved.pitches.first().cloned();
        add_cmd.duration = moved.duration;
        add_cmd.dot_count = moved.dot_count;
        add_cmd.tuplet = moved.tuplet;
        commands.push(Command::AddNote(add_cmd));
        for extra in moved.pitches.into_iter().skip(1) {
            commands.push(build_add_pitch_cmd(addr, extra)?);
        }
        if moved.tie_start {
            commands.push(build_toggle_tie_cmd(addr)?);
        }
        for art in moved.articulations {
            commands.push(build_toggle_articulation_cmd(addr, art)?);
        }
        if moved.dynamic.is_some() {
            commands.push(build_set_dynamic_cmd(addr, moved.dynamic)?);
        }
        commands.extend(build_identity_cmds(
            addr,
            true,
            moved.instrument_id,
            moved.note_head,
        )?);
        Ok(commands)
    }

    pub fn delete_notes(&mut self, addrs: &[NoteAddr]) -> Result<ChangeHint, acorde_core::Error> {
        let sorted = dedup_sorted_desc(addrs);
        // Group deleted note indices by (part, staff, measure, voice) in deterministic order.
        type VoiceKey = (usize, usize, usize, usize);
        let mut groups: Vec<(VoiceKey, Vec<usize>)> = Vec::new();
        for addr in &sorted {
            let key = (addr.part, addr.staff, addr.measure, addr.voice);
            if let Some((_, list)) = groups.iter_mut().find(|(k, _)| *k == key) {
                list.push(addr.note);
            } else {
                groups.push((key, vec![addr.note]));
            }
        }

        let mut commands = Vec::new();
        for ((part, staff, measure, voice), indices) in groups {
            let Some(voice_notes) = self
                .score()
                .parts
                .get(part)
                .and_then(|p| p.staves.get(staff))
                .and_then(|s| s.measures.get(measure))
                .and_then(|m| m.voices.get(voice))
                .cloned()
            else {
                continue;
            };

            let had_target = indices.iter().any(|&i| {
                voice_notes
                    .get(i)
                    .is_some_and(|n| !n.is_rest)
            });
            if !had_target {
                continue;
            }

            let any_pitched_left = voice_notes
                .iter()
                .enumerate()
                .any(|(i, n)| !n.is_rest && !indices.contains(&i));

            if !any_pitched_left {
                // Every pitched note in this bar/voice was deleted -> collapse to a single whole rest.
                for n in voice_notes.iter().rev() {
                    commands.push(build_delete_note_cmd(
                        n.id.clone(),
                        part,
                        staff,
                        measure,
                        voice,
                    )?);
                }
                if voice == 0 {
                    let mut whole_rest = AddNoteCmd::default();
                    whole_rest.part_index = part;
                    whole_rest.staff_index = staff;
                    whole_rest.measure_index = measure;
                    whole_rest.voice = voice;
                    whole_rest.position = 0;
                    whole_rest.duration = Duration::Whole;
                    whole_rest.is_rest = true;
                    commands.push(Command::AddNote(whole_rest));
                }
            } else {
                for idx in indices {
                    let Some(note) = voice_notes.get(idx).cloned() else {
                        continue;
                    };
                    if note.is_rest {
                        continue;
                    }
                    let addr = NoteAddr {
                        part,
                        staff,
                        measure,
                        voice,
                        note: idx,
                    };
                    commands.extend(replace_with_rest_commands(&addr, note)?);
                }
            }
        }

        if commands.is_empty() {
            return Err(acorde_core::Error::InvalidCommand("no notes to delete".into()));
        }
        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Delete Notes".to_string()),
        }))
    }

    /// Set duration and dot count on multiple selected notes in one undoable batch.
    pub fn set_notes_duration(
        &mut self,
        addrs: &[NoteAddr],
        duration: Duration,
        dot_count: u8,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let sorted = dedup_sorted_desc(addrs);
        let mut commands = Vec::new();
        for addr in sorted {
            if self.note_at(&addr).is_some() {
                commands.push(build_set_duration_cmd(&addr, duration.clone(), dot_count)?);
            }
        }
        if commands.is_empty() {
            return Err(acorde_core::Error::InvalidCommand("no notes selected".into()));
        }
        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Set Duration".to_string()),
        }))
    }

    /// Toggle tie on multiple selected notes in one undoable batch.
    pub fn toggle_notes_tie(&mut self, addrs: &[NoteAddr]) -> Result<ChangeHint, acorde_core::Error> {
        let sorted = dedup_sorted_desc(addrs);
        let mut commands = Vec::new();
        for addr in sorted {
            if self.note_at(&addr).is_some() {
                commands.push(build_toggle_tie_cmd(&addr)?);
            }
        }
        if commands.is_empty() {
            return Err(acorde_core::Error::InvalidCommand("no notes selected".into()));
        }
        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Toggle Tie".to_string()),
        }))
    }

    /// Toggle an articulation on multiple selected notes in one undoable batch.
    pub fn toggle_notes_articulation(
        &mut self,
        addrs: &[NoteAddr],
        articulation: Articulation,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let sorted = dedup_sorted_desc(addrs);
        let mut commands = Vec::new();
        for addr in sorted {
            if self.note_at(&addr).is_some() {
                commands.push(build_toggle_articulation_cmd(&addr, articulation.clone())?);
            }
        }
        if commands.is_empty() {
            return Err(acorde_core::Error::InvalidCommand("no notes selected".into()));
        }
        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Toggle Articulation".to_string()),
        }))
    }

    /// Set or clear dynamic on multiple selected notes in one undoable batch.
    pub fn set_notes_dynamic(
        &mut self,
        addrs: &[NoteAddr],
        dynamic: Option<Dynamic>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let sorted = dedup_sorted_desc(addrs);
        let mut commands = Vec::new();
        for addr in sorted {
            if self.note_at(&addr).is_some() {
                commands.push(build_set_dynamic_cmd(&addr, dynamic)?);
            }
        }
        if commands.is_empty() {
            return Err(acorde_core::Error::InvalidCommand("no notes selected".into()));
        }
        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Set Dynamic".to_string()),
        }))
    }

    /// Toggle a slur between `start` and `end`.
    pub fn toggle_slur(
        &mut self,
        start: &NoteAddr,
        end: &NoteAddr,
    ) -> Result<ChangeHint, acorde_core::Error> {
        self.apply(Command::ToggleSlur(ToggleSlurCmd {
            start: start.clone(),
            end: end.clone(),
        }))
    }

    /// Set or clear tuplet info on the given notes in one undoable batch.
    pub fn set_tuplet(
        &mut self,
        addrs: &[NoteAddr],
        tuplet: Option<TupletInfo>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let sorted = dedup_sorted_desc(addrs);
        let mut commands = Vec::new();
        for addr in sorted {
            if self.note_at(&addr).is_some() {
                commands.push(build_set_tuplet_cmd(&addr, tuplet.clone())?);
            }
        }
        if commands.is_empty() {
            return Err(acorde_core::Error::InvalidCommand("no notes selected".into()));
        }
        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some(if tuplet.is_some() {
                "Set Tuplet".to_string()
            } else {
                "Clear Tuplet".to_string()
            }),
        }))
    }

    /// Toggle a 3:2 triplet:
    /// - When 1 non-tuplet note/rest is selected, splits it into 3 triplet slots of the
    ///   subdivided duration (e.g. Quarter -> 3 Eighth triplet slots, Whole -> 3 Half triplet slots).
    /// - When an existing 3:2 triplet note/group is selected, unwraps the 3-slot triplet back
    ///   into 1 normal note/rest of the parent duration (preserving the first pitched note, or a rest).
    pub fn toggle_triplet(&mut self, addrs: &[NoteAddr]) -> Result<ChangeHint, acorde_core::Error> {
        if let Some(first) = addrs.first() {
            if let Some(existing) = self.note_at(first).cloned() {
                if existing.tuplet.is_none() && addrs.len() == 1 {
                    return self.split_note_into_triplet(first, &existing);
                }
                if existing.tuplet.is_some() {
                    let all_same_measure_voice = addrs.iter().all(|a| {
                        a.part == first.part
                            && a.staff == first.staff
                            && a.measure == first.measure
                            && a.voice == first.voice
                    });
                    if all_same_measure_voice {
                        if let Some(res) = self.try_unwrap_triplet_at(first) {
                            return res;
                        }
                    }
                }
            }
        }
        let any_tuplet = addrs
            .iter()
            .filter_map(|a| self.note_at(a))
            .any(|n| n.tuplet.is_some());
        let target = if any_tuplet {
            None
        } else {
            Some(TupletInfo {
                actual_notes: 3,
                normal_notes: 2,
            })
        };
        self.set_tuplet(addrs, target)
    }

    fn try_unwrap_triplet_at(
        &mut self,
        addr: &NoteAddr,
    ) -> Option<Result<ChangeHint, acorde_core::Error>> {
        let voice = self
            .score()
            .parts
            .get(addr.part)?
            .staves
            .get(addr.staff)?
            .measures
            .get(addr.measure)?
            .voices
            .get(addr.voice)?
            .clone();
        let target = voice.get(addr.note)?;
        let tuplet = target.tuplet.as_ref()?;
        if tuplet.actual_notes != 3 || tuplet.normal_notes != 2 {
            return None;
        }
        let parent_dur = parent_duration(&target.duration)?;

        // Find the contiguous run of matching 3:2 triplet notes around `addr.note`.
        let mut run_start = addr.note;
        while run_start > 0 {
            let prev = &voice[run_start - 1];
            if prev.tuplet.as_ref() == Some(tuplet) && prev.duration == target.duration {
                run_start -= 1;
            } else {
                break;
            }
        }
        let mut run_end = addr.note + 1;
        while run_end < voice.len() {
            let next = &voice[run_end];
            if next.tuplet.as_ref() == Some(tuplet) && next.duration == target.duration {
                run_end += 1;
            } else {
                break;
            }
        }
        let run_len = run_end - run_start;
        if run_len < 3 {
            return None;
        }
        // Align to the 3-note group containing `addr.note`.
        let group_start = run_start + ((addr.note - run_start) / 3) * 3;
        if group_start + 3 > run_end {
            return None;
        }
        let group = &voice[group_start..group_start + 3];
        let keeper = group.iter().find(|n| !n.is_rest && !n.pitches.is_empty());

        let mut commands = Vec::new();
        for n in group.iter().rev() {
            match build_delete_note_cmd(
                n.id.clone(),
                addr.part,
                addr.staff,
                addr.measure,
                addr.voice,
            ) {
                Ok(cmd) => commands.push(cmd),
                Err(e) => return Some(Err(e)),
            }
        }

        let insert_addr = NoteAddr {
            note: group_start,
            ..addr.clone()
        };
        let mut add_cmd = AddNoteCmd::default();
        add_cmd.part_index = addr.part;
        add_cmd.staff_index = addr.staff;
        add_cmd.measure_index = addr.measure;
        add_cmd.voice = addr.voice;
        add_cmd.position = group_start;
        add_cmd.duration = parent_dur;
        add_cmd.dot_count = keeper.map_or(group[0].dot_count, |k| k.dot_count);
        add_cmd.is_rest = keeper.is_none();
        add_cmd.pitch = keeper.and_then(|k| k.pitches.first().cloned());
        add_cmd.tuplet = None;
        commands.push(Command::AddNote(add_cmd));

        if let Some(k) = keeper {
            for extra in k.pitches.iter().skip(1) {
                match build_add_pitch_cmd(&insert_addr, extra.clone()) {
                    Ok(c) => commands.push(c),
                    Err(e) => return Some(Err(e)),
                }
            }
            if k.tie_start {
                match build_toggle_tie_cmd(&insert_addr) {
                    Ok(c) => commands.push(c),
                    Err(e) => return Some(Err(e)),
                }
            }
            for art in &k.articulations {
                match build_toggle_articulation_cmd(&insert_addr, art.clone()) {
                    Ok(c) => commands.push(c),
                    Err(e) => return Some(Err(e)),
                }
            }
            if k.dynamic.is_some() {
                match build_set_dynamic_cmd(&insert_addr, k.dynamic) {
                    Ok(c) => commands.push(c),
                    Err(e) => return Some(Err(e)),
                }
            }
            match build_identity_cmds(
                &insert_addr,
                k.is_unpitched,
                k.instrument_id.clone(),
                k.note_head.clone(),
            ) {
                Ok(c) => commands.extend(c),
                Err(e) => return Some(Err(e)),
            }
        }

        Some(self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Unwrap Triplet".to_string()),
        })))
    }

    fn split_note_into_triplet(
        &mut self,
        addr: &NoteAddr,
        existing: &Note,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let sub_dur = subdivide_duration(&existing.duration).ok_or_else(|| {
            acorde_core::Error::InvalidCommand("duration too short to split into triplet".into())
        })?;
        let tuplet = Some(TupletInfo {
            actual_notes: 3,
            normal_notes: 2,
        });

        let mut commands = Vec::new();
        commands.push(build_delete_note_cmd(
            existing.id.clone(),
            addr.part,
            addr.staff,
            addr.measure,
            addr.voice,
        )?);

        // Slot 0: keep original pitch(es) if pitched, or rest if rest.
        let mut slot0 = AddNoteCmd::default();
        slot0.part_index = addr.part;
        slot0.staff_index = addr.staff;
        slot0.measure_index = addr.measure;
        slot0.voice = addr.voice;
        slot0.position = addr.note;
        slot0.duration = sub_dur.clone();
        slot0.dot_count = existing.dot_count;
        slot0.is_rest = existing.is_rest || existing.pitches.is_empty();
        slot0.pitch = if slot0.is_rest {
            None
        } else {
            existing.pitches.first().cloned()
        };
        slot0.tuplet = tuplet.clone();
        commands.push(Command::AddNote(slot0));

        if !existing.is_rest {
            for extra in existing.pitches.iter().skip(1) {
                commands.push(build_add_pitch_cmd(addr, extra.clone())?);
            }
            if existing.tie_start {
                commands.push(build_toggle_tie_cmd(addr)?);
            }
            for art in &existing.articulations {
                commands.push(build_toggle_articulation_cmd(addr, art.clone())?);
            }
            if existing.dynamic.is_some() {
                commands.push(build_set_dynamic_cmd(addr, existing.dynamic)?);
            }
            commands.extend(build_identity_cmds(
                addr,
                existing.is_unpitched,
                existing.instrument_id.clone(),
                existing.note_head.clone(),
            )?);
        }

        // Slots 1 & 2: triplet rests of `sub_dur`.
        for offset in 1..=2 {
            let mut rest_cmd = AddNoteCmd::default();
            rest_cmd.part_index = addr.part;
            rest_cmd.staff_index = addr.staff;
            rest_cmd.measure_index = addr.measure;
            rest_cmd.voice = addr.voice;
            rest_cmd.position = addr.note + offset;
            rest_cmd.duration = sub_dur.clone();
            rest_cmd.dot_count = existing.dot_count;
            rest_cmd.is_rest = true;
            rest_cmd.pitch = None;
            rest_cmd.tuplet = tuplet.clone();
            commands.push(Command::AddNote(rest_cmd));
        }

        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Split into Triplet".to_string()),
        }))
    }

    /// Update score metadata fields.
    pub fn set_metadata(
        &mut self,
        title: Option<String>,
        subtitle: Option<String>,
        composer: Option<String>,
        lyricist: Option<String>,
        copyright: Option<String>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let mut cmd = SetMetadataCmd::default();
        cmd.title = title;
        cmd.print_subtitle = subtitle;
        cmd.composer = composer;
        cmd.lyricist = lyricist;
        cmd.copyright = copyright;
        self.apply(Command::SetMetadata(cmd))
    }

    /// Set or clear a rehearsal mark on a measure.
    pub fn set_rehearsal_mark(
        &mut self,
        measure_index: usize,
        text: Option<String>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let cleaned = text.and_then(|s| {
            let trimmed = s.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        });
        self
            .apply(Command::SetRehearsalMark(SetRehearsalMarkCmd {
                measure_index,
                text: cleaned,
            }))
    }

    /// Set or clear a chord symbol on a note.
    pub fn set_chord_symbol(
        &mut self,
        addr: &NoteAddr,
        chord: Option<ChordSymbol>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let mut cmd = SetChordSymbolCmd::default();
        cmd.part_index = addr.part;
        cmd.staff_index = addr.staff;
        cmd.measure_index = addr.measure;
        cmd.voice = addr.voice;
        cmd.note_index = addr.note;
        cmd.chord = chord;
        self.apply(Command::SetChordSymbol(cmd))
    }

    /// Set the left or right barline of a measure.
    pub fn set_barline(
        &mut self,
        measure_index: usize,
        side: &str,
        barline: Barline,
    ) -> Result<ChangeHint, acorde_core::Error> {
        self.apply(Command::SetBarline(SetBarlineCmd {
            measure_index,
            side: side.to_string(),
            barline,
        }))
    }

    /// Set or clear a system break after a measure.
    pub fn set_system_break(
        &mut self,
        measure_index: usize,
        value: bool,
    ) -> Result<ChangeHint, acorde_core::Error> {
        self.apply(Command::SetSystemBreak(SetSystemBreakCmd {
            measure_index,
            value,
        }))
    }

    /// Set or clear a page break after a measure.
    pub fn set_page_break(
        &mut self,
        measure_index: usize,
        value: bool,
    ) -> Result<ChangeHint, acorde_core::Error> {
        self.apply(Command::SetPageBreak(SetPageBreakCmd {
            measure_index,
            value,
        }))
    }

    /// Set or clear verse-1 lyric text on a note.
    pub fn set_lyric(
        &mut self,
        addr: &NoteAddr,
        text: Option<String>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        self.set_lyric_full(addr, text, "single", false, Some(1))
    }

    /// Set or clear a lyric syllable with explicit syllabic position (`single`/`begin`/`middle`/`end`),
    /// melisma extender flag, and verse number.
    pub fn set_lyric_full(
        &mut self,
        addr: &NoteAddr,
        text: Option<String>,
        syllabic: &str,
        extend: bool,
        verse: Option<u8>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let lyric = text.and_then(|s| {
            let trimmed = s.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(Lyric {
                    placement_above: None,
                    text: trimmed,
                    syllabic: syllabic.to_string(),
                    extend,
                })
            }
        });
        let cmd = commands::build_set_lyric_cmd(addr, lyric, verse)?;
        self.apply(cmd)
    }

    /// Add a crescendo or decrescendo hairpin wedge within a measure.
    #[allow(clippy::too_many_arguments)]
    pub fn add_hairpin(
        &mut self,
        part: usize,
        staff: usize,
        measure: usize,
        voice: usize,
        start_note: usize,
        end_note: usize,
        kind: HairpinKind,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let (s, e) = if start_note <= end_note {
            (start_note, end_note)
        } else {
            (end_note, start_note)
        };
        let cmd = commands::build_add_hairpin_cmd(part, staff, measure, voice, s, e, kind)?;
        self.apply(cmd)
    }

    /// Toggle grace note status on a note (`slash = true` for acciaccatura, `false` for appoggiatura).
    pub fn set_grace(
        &mut self,
        addr: &NoteAddr,
        is_grace: bool,
        slash: bool,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let cmd = commands::build_set_grace_cmd(addr, is_grace, slash)?;
        self.apply(cmd)
    }

    /// Set or clear an ottava marking (`8va`, `8vb`, `15ma`, `15mb`) on a note/range.
    pub fn set_ottava(
        &mut self,
        start: &NoteAddr,
        end: Option<&NoteAddr>,
        kind: Option<OttavaKind>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let mut commands = vec![commands::build_set_ottava_cmd(start, kind, false)?];
        if let Some(end_addr) = end {
            if end_addr != start {
                commands.push(commands::build_set_ottava_cmd(
                    end_addr,
                    None,
                    kind.is_some(),
                )?);
            }
        }
        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Set Ottava".to_string()),
        }))
    }

    /// Set or clear a volta bracket (`1`, `2`, ...) on a measure.
    pub fn set_volta(
        &mut self,
        measure_index: usize,
        number: Option<u8>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let volta = number.map(|n| VoltaBracket {
            number: n,
            kind: "begin_end".to_string(),
            numbers: Vec::new(),
        });
        self
            .apply(Command::SetVolta(SetVoltaCmd { measure_index, volta }))
    }

    /// Set or clear a navigation mark (`Segno`, `Coda`, `Fine`, `DalSegno`, `DaCapo`, etc.) on a measure.
    pub fn set_navigation_mark(
        &mut self,
        measure_index: usize,
        mark: Option<String>,
    ) -> Result<ChangeHint, acorde_core::Error> {
        self
            .apply(Command::SetNavigationMark(SetNavigationMarkCmd {
                measure_index,
                mark,
            }))
    }

    /// Serialize all voices of `(part, staff, measure)` for measure copy/paste.
    pub fn copy_measure_json(&self, part: usize, staff: usize, measure: usize) -> Option<String> {
        let m = self
            .score()
            .parts
            .get(part)?
            .staves
            .get(staff)?
            .measures
            .get(measure)?;
        let payload = serde_json::to_string(&m.voices).ok()?;
        Some(format!("RUSCORE_MEASURE_V1:{payload}"))
    }

    /// Paste a copied measure (`RUSCORE_MEASURE_V1:...`) into `(part, staff, measure)` atomically.
    pub fn paste_measure_json(
        &mut self,
        part: usize,
        staff: usize,
        measure: usize,
        data: &str,
    ) -> Result<ChangeHint, acorde_core::Error> {
        let json = data
            .strip_prefix("RUSCORE_MEASURE_V1:")
            .ok_or_else(|| acorde_core::Error::InvalidCommand("not a copied measure".into()))?;
        let voices: Vec<Vec<Note>> = serde_json::from_str(json)
            .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))?;

        let existing_voices = self
            .score()
            .parts
            .get(part)
            .and_then(|p| p.staves.get(staff))
            .and_then(|s| s.measures.get(measure))
            .map(|m| m.voices.clone())
            .ok_or_else(|| acorde_core::Error::InvalidCommand("invalid target measure".into()))?;

        let mut commands = Vec::new();
        for (v_idx, existing) in existing_voices.iter().enumerate() {
            for n in existing.iter().rev() {
                commands.push(build_delete_note_cmd(
                    n.id.clone(),
                    part,
                    staff,
                    measure,
                    v_idx,
                )?);
            }
        }
        for (v_idx, notes) in voices.iter().enumerate() {
            for (n_idx, note) in notes.iter().enumerate() {
                let target_addr = NoteAddr {
                    part,
                    staff,
                    measure,
                    voice: v_idx,
                    note: n_idx,
                };
                let is_rest = note.is_rest || note.pitches.is_empty();
                let mut add_cmd = AddNoteCmd::default();
                add_cmd.part_index = part;
                add_cmd.staff_index = staff;
                add_cmd.measure_index = measure;
                add_cmd.voice = v_idx;
                add_cmd.position = n_idx;
                add_cmd.duration = note.duration.clone();
                add_cmd.dot_count = note.dot_count;
                add_cmd.is_rest = is_rest;
                add_cmd.pitch = if is_rest {
                    None
                } else {
                    note.pitches.first().cloned()
                };
                add_cmd.tuplet = note.tuplet.clone();
                commands.push(Command::AddNote(add_cmd));

                if !is_rest {
                    for extra in note.pitches.iter().skip(1) {
                        commands.push(build_add_pitch_cmd(&target_addr, extra.clone())?);
                    }
                    if note.tie_start {
                        commands.push(build_toggle_tie_cmd(&target_addr)?);
                    }
                    for art in &note.articulations {
                        commands.push(build_toggle_articulation_cmd(&target_addr, art.clone())?);
                    }
                    if note.dynamic.is_some() {
                        commands.push(build_set_dynamic_cmd(&target_addr, note.dynamic)?);
                    }
                    commands.extend(build_identity_cmds(
                        &target_addr,
                        note.is_unpitched,
                        note.instrument_id.clone(),
                        note.note_head.clone(),
                    )?);
                }
            }
        }
        if commands.is_empty() {
            return Err(acorde_core::Error::InvalidCommand("empty measure paste".into()));
        }
        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Paste Measure".to_string()),
        }))
    }
}

/// Deduplicate note addresses and sort descending so mutations preserve earlier indices.
fn dedup_sorted_desc(addrs: &[NoteAddr]) -> Vec<NoteAddr> {
    let mut out = Vec::with_capacity(addrs.len());
    for a in addrs {
        if !out.iter().any(|b: &NoteAddr| {
            b.part == a.part
                && b.staff == a.staff
                && b.measure == a.measure
                && b.voice == a.voice
                && b.note == a.note
        }) {
            out.push(a.clone());
        }
    }
    out.sort_by(|a, b| {
        (b.part, b.staff, b.measure, b.voice, b.note)
            .cmp(&(a.part, a.staff, a.measure, a.voice, a.note))
    });
    out
}

fn step_diatonic_with_key(pitch: &Pitch, diatonic_steps: i32, fifths: i8) -> Pitch {
    const STEPS: [Step; 7] = [
        Step::C,
        Step::D,
        Step::E,
        Step::F,
        Step::G,
        Step::A,
        Step::B,
    ];
    let cur_idx = match pitch.step {
        Step::C => 0,
        Step::D => 1,
        Step::E => 2,
        Step::F => 3,
        Step::G => 4,
        Step::A => 5,
        Step::B => 6,
    };
    let total = cur_idx + diatonic_steps;
    let next_idx = total.rem_euclid(7) as usize;
    let oct_delta = total.div_euclid(7);
    let next_step = STEPS[next_idx].clone();
    let next_oct = (pitch.octave as i32 + oct_delta).clamp(0, 8) as i8;

    // Default accidental for the target step in the active major key signature.
    let sharps: &[Step] = &[Step::F, Step::C, Step::G, Step::D, Step::A, Step::E, Step::B];
    let flats: &[Step] = &[Step::B, Step::E, Step::A, Step::D, Step::G, Step::C, Step::F];
    let alter = if fifths > 0 && sharps.iter().take(fifths.min(7) as usize).any(|s| s == &next_step)
    {
        1
    } else if fifths < 0 && flats.iter().take((-fifths).min(7) as usize).any(|s| s == &next_step) {
        -1
    } else {
        0
    };

    Pitch {
        step: next_step,
        octave: next_oct,
        alter,
        microtone_cents: pitch.microtone_cents,
    }
}

/// Prefix for RuScore's versioned multi-note JSON clipboard payload.
pub const CLIPBOARD_PREFIX: &str = "RUSCORE_CLIP_V2:";

/// Serialize a list of notes (preserving chords, ties, dynamics, articulations, beams) to clipboard text.
pub fn serialize_clipboard_notes(notes: &[Note]) -> Result<String, serde_json::Error> {
    let json = serde_json::to_string(notes)?;
    Ok(format!("{CLIPBOARD_PREFIX}{json}"))
}

/// Parse a RuScore v2 JSON clipboard payload into freshly cloned notes.
pub fn deserialize_clipboard_notes(text: &str) -> Option<Vec<Note>> {
    let body = text.strip_prefix(CLIPBOARD_PREFIX)?;
    let mut notes: Vec<Note> = serde_json::from_str(body).ok()?;
    for n in &mut notes {
        // Assign a fresh unique ID so pasting never collides with the source note.
        n.id = Note::rest(n.duration.clone()).id;
    }
    Some(notes)
}

fn is_beamable_note(note: &Note) -> bool {
    !note.is_rest
        && matches!(
            note.duration,
            Duration::Eighth
                | Duration::Sixteenth
                | Duration::ThirtySecond
                | Duration::SixtyFourth
                | Duration::HundredTwentyEighth
        )
}

fn shift_pitch(pitch: &Pitch, semitones: i8, prefer_flat: bool) -> Pitch {
    if semitones % 12 == 0 {
        let delta_oct = (semitones / 12) as i16;
        let next_oct = (pitch.octave as i16 + delta_oct).clamp(0, 8) as i8;
        Pitch {
            octave: next_oct,
            ..pitch.clone()
        }
    } else {
        let midi = (pitch.to_midi() + semitones as i16).clamp(0, 127) as u8;
        let mut shifted = Pitch::from_midi(midi, prefer_flat);
        shifted.microtone_cents = pitch.microtone_cents;
        shifted
    }
}

fn subdivide_duration(dur: &Duration) -> Option<Duration> {
    match dur {
        Duration::Longa => Some(Duration::Breve),
        Duration::Breve => Some(Duration::Whole),
        Duration::Whole => Some(Duration::Half),
        Duration::Half => Some(Duration::Quarter),
        Duration::Quarter => Some(Duration::Eighth),
        Duration::Eighth => Some(Duration::Sixteenth),
        Duration::Sixteenth => Some(Duration::ThirtySecond),
        Duration::ThirtySecond => Some(Duration::SixtyFourth),
        Duration::SixtyFourth => Some(Duration::HundredTwentyEighth),
        _ => None,
    }
}

fn parent_duration(dur: &Duration) -> Option<Duration> {
    match dur {
        Duration::HundredTwentyEighth => Some(Duration::SixtyFourth),
        Duration::SixtyFourth => Some(Duration::ThirtySecond),
        Duration::ThirtySecond => Some(Duration::Sixteenth),
        Duration::Sixteenth => Some(Duration::Eighth),
        Duration::Eighth => Some(Duration::Quarter),
        Duration::Quarter => Some(Duration::Half),
        Duration::Half => Some(Duration::Whole),
        Duration::Whole => Some(Duration::Breve),
        Duration::Breve => Some(Duration::Longa),
        _ => None,
    }
}

/// Parse a user-entered chord symbol string (e.g. `"Cmaj7"`, `"F#m7/A"`, `"G7"`).
/// Empty/whitespace input returns `None` (to clear).
pub fn parse_chord_symbol(input: &str) -> Option<ChordSymbol> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (main_part, bass) = match trimmed.split_once('/') {
        Some((l, r)) => (
            l.trim(),
            Some(r.trim().to_string()).filter(|s| !s.is_empty()),
        ),
        None => (trimmed, None),
    };
    let mut chars = main_part.chars();
    let first = chars.next()?.to_ascii_uppercase();
    if !matches!(first, 'A'..='G') {
        return None;
    }
    let rest: String = chars.collect();
    let (root, suffix) = if let Some(after) = rest.strip_prefix('#') {
        (format!("{first}#"), after)
    } else if let Some(after) = rest.strip_prefix('b') {
        (format!("{first}b"), after)
    } else {
        (first.to_string(), rest.as_str())
    };
    let kind = match suffix.trim() {
        "" | "maj" => "major",
        "m" | "min" => "minor",
        "7" => "dominant",
        "maj7" | "M7" => "major-seventh",
        "m7" | "min7" => "minor-seventh",
        "dim" => "diminished",
        "dim7" => "diminished-seventh",
        "aug" | "+" => "augmented",
        "sus4" => "suspended-fourth",
        "sus2" => "suspended-second",
        "m7b5" => "half-diminished",
        "6" => "major-sixth",
        "m6" => "minor-sixth",
        "9" => "dominant-ninth",
        other => other,
    };
    let mut cs = ChordSymbol::default();
    cs.root = root;
    cs.kind = kind.to_string();
    cs.bass = bass;
    Some(cs)
}

/// Format a `ChordSymbol` back into concise lead-sheet text for UI inputs.
pub fn format_chord_symbol(cs: &ChordSymbol) -> String {
    let suffix = match cs.kind.as_str() {
        "major" | "" => "",
        "minor" => "m",
        "dominant" => "7",
        "major-seventh" => "maj7",
        "minor-seventh" => "m7",
        "diminished" => "dim",
        "diminished-seventh" => "dim7",
        "augmented" => "aug",
        "suspended-fourth" => "sus4",
        "suspended-second" => "sus2",
        "half-diminished" => "m7b5",
        "major-sixth" => "6",
        "minor-sixth" => "m6",
        "dominant-ninth" => "9",
        other => other,
    };
    match &cs.bass {
        Some(b) if !b.is_empty() => format!("{}{}/{}", cs.root, suffix, b),
        _ => format!("{}{}", cs.root, suffix),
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

    #[test]
    fn transpose_note_semitone_octave_and_undo_redo() {
        let mut app = AppScore::default();
        app.apply(make_add_note(Step::C, 4, Duration::Quarter)).unwrap();
        let addr = NoteAddr {
            part: 0,
            staff: 0,
            measure: 0,
            voice: 0,
            note: 0,
        };
        app.toggle_articulation(&addr, Articulation::Staccato).unwrap();

        // Up one semitone: C4 -> C#4 (sharp key default) and keep staccato.
        app.transpose_note(&addr, 1).unwrap();
        let p = &app.note_at(&addr).unwrap().pitches[0];
        assert_eq!((p.step.clone(), p.octave, p.alter), (Step::C, 4, 1));
        assert!(app.note_at(&addr).unwrap().articulations.contains(&Articulation::Staccato));

        // Up one octave: C#4 -> C#5 preserving enharmonic spelling.
        app.transpose_note(&addr, 12).unwrap();
        let p = &app.note_at(&addr).unwrap().pitches[0];
        assert_eq!((p.step.clone(), p.octave, p.alter), (Step::C, 5, 1));

        // Single undo reverts octave shift cleanly.
        app.undo().unwrap();
        let p = &app.note_at(&addr).unwrap().pitches[0];
        assert_eq!((p.step.clone(), p.octave, p.alter), (Step::C, 4, 1));

        // Down one semitone: C#4 -> C4.
        app.transpose_note(&addr, -1).unwrap();
        let p = &app.note_at(&addr).unwrap().pitches[0];
        assert_eq!((p.step.clone(), p.octave, p.alter), (Step::C, 4, 0));

        // Redo after down stays well-defined; flat key uses Db spelling.
        app.apply(Command::SetKeySignature(SetKeySignatureCmd { fifths: -2 })).unwrap();
        app.transpose_note(&addr, 1).unwrap();
        let p = &app.note_at(&addr).unwrap().pitches[0];
        assert_eq!((p.step.clone(), p.octave, p.alter), (Step::D, 4, -1));
    }

    #[test]
    fn delete_note_replaces_in_place_with_same_duration_rest() {
        let mut app = AppScore::default();
        let mk = |step: Step, pos: usize, dur: Duration| {
            let mut cmd = AddNoteCmd::default();
            cmd.part_index = 0;
            cmd.staff_index = 0;
            cmd.measure_index = 0;
            cmd.voice = 0;
            cmd.position = pos;
            cmd.pitch = Some(make_pitch(step, 4));
            cmd.duration = dur;
            Command::AddNote(cmd)
        };
        app.apply(mk(Step::C, 0, Duration::Quarter)).unwrap();
        app.apply(mk(Step::C, 1, Duration::Eighth)).unwrap();
        app.apply(mk(Step::C, 2, Duration::Eighth)).unwrap();
        app.apply(mk(Step::E, 3, Duration::Quarter)).unwrap();
        app.apply(mk(Step::D, 4, Duration::Quarter)).unwrap();

        // Delete the 3rd note (1/8 C) -> becomes 1/8 rest; E and D stay at indices 3 and 4.
        app.delete_note(0, 0, 0, 0, 2).unwrap();
        let voice = &app.score().parts[0].staves[0].measures[0].voices[0];
        assert!(voice[2].is_rest);
        assert_eq!(voice[2].duration, Duration::Eighth);
        assert_eq!(voice[3].pitches[0].step, Step::E);
        assert_eq!(voice[4].pitches[0].step, Step::D);

        // Undo restores 1/8 C in place.
        app.undo().unwrap();
        let voice = &app.score().parts[0].staves[0].measures[0].voices[0];
        assert!(!voice[2].is_rest);
        assert_eq!(voice[2].pitches[0].step, Step::C);
        assert_eq!(voice[2].duration, Duration::Eighth);

        // Ripple remove collapses slot 2 so E and D shift left to indices 2 and 3.
        app.remove_note_ripple(0, 0, 0, 0, 2).unwrap();
        let voice = &app.score().parts[0].staves[0].measures[0].voices[0];
        assert_eq!(voice[2].pitches[0].step, Step::E);
        assert_eq!(voice[3].pitches[0].step, Step::D);
        assert!(voice[4].is_rest);
    }

    #[test]
    fn batch_transpose_and_delete_multiple_notes_undo_atomically() {
        let mut app = AppScore::default();
        app.apply(make_add_note(Step::C, 4, Duration::Quarter)).unwrap();
        app.apply(make_add_note(Step::D, 4, Duration::Quarter)).unwrap();
        let a0 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        let a1 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 1 };

        // Transpose both notes up 1 octave in a single undo step.
        app.transpose_notes(&[a0.clone(), a1.clone()], 12).unwrap();
        assert_eq!(app.note_at(&a0).unwrap().pitches[0].octave, 5);
        assert_eq!(app.note_at(&a1).unwrap().pitches[0].octave, 5);

        app.undo().unwrap();
        assert_eq!(app.note_at(&a0).unwrap().pitches[0].octave, 4);
        assert_eq!(app.note_at(&a1).unwrap().pitches[0].octave, 4);

        // Delete both notes in a single undo step.
        app.delete_notes(&[a0.clone(), a1.clone()]).unwrap();
        assert_eq!(pitched_notes_count(&app), 0);

        app.undo().unwrap();
        assert_eq!(pitched_notes_count(&app), 2);
    }

    #[test]
    fn phase_b_slurs_tuplets_metadata_text_barlines_breaks_and_measure_copy() {
        let mut app = AppScore::default();
        app.apply(make_add_note(Step::C, 4, Duration::Eighth)).unwrap();
        app.apply(make_add_note(Step::D, 4, Duration::Eighth)).unwrap();
        app.apply(make_add_note(Step::E, 4, Duration::Eighth)).unwrap();
        let a0 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        let a1 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 1 };
        let a2 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 2 };

        // Slur
        app.toggle_slur(&a0, &a2).unwrap();
        assert!(app.note_at(&a0).unwrap().slur_start);
        assert!(app.note_at(&a2).unwrap().slur_end);

        // Triplet
        app.toggle_triplet(&[a0.clone(), a1.clone(), a2.clone()]).unwrap();
        assert_eq!(
            app.note_at(&a0).unwrap().tuplet,
            Some(TupletInfo { actual_notes: 3, normal_notes: 2 })
        );
        app.set_tuplet(&[a0.clone(), a1.clone(), a2.clone()], None).unwrap();
        assert_eq!(app.note_at(&a0).unwrap().tuplet, None);

        // Metadata
        app.set_metadata(
            Some("Sonata".to_string()),
            Some("Op. 1".to_string()),
            Some("RuScore".to_string()),
            None,
            None,
        )
        .unwrap();
        assert_eq!(app.score().metadata.title, "Sonata");
        assert_eq!(app.score().metadata.print_subtitle, "Op. 1");
        assert_eq!(app.score().metadata.composer, "RuScore");

        // Chord symbol & rehearsal mark
        let cs = parse_chord_symbol("F#m7/A").unwrap();
        assert_eq!(format_chord_symbol(&cs), "F#m7/A");
        app.set_chord_symbol(&a0, Some(cs)).unwrap();
        assert!(app.note_at(&a0).unwrap().chord_symbol.is_some());
        app.set_rehearsal_mark(0, Some("A".to_string())).unwrap();
        assert_eq!(
            app.score().parts[0].staves[0].measures[0].rehearsal.as_deref(),
            Some("A")
        );

        // Barline & breaks
        app.set_barline(0, "right", Barline::RepeatEnd).unwrap();
        assert_eq!(app.score().parts[0].staves[0].measures[0].barline_right, Barline::RepeatEnd);
        app.set_system_break(0, true).unwrap();
        assert!(app.score().parts[0].staves[0].measures[0].system_break);
        app.set_page_break(1, true).unwrap();
        assert!(app.score().parts[0].staves[0].measures[1].page_break);

        // Measure copy/paste
        let copied = app.copy_measure_json(0, 0, 0).unwrap();
        app.paste_measure_json(0, 0, 1, &copied).unwrap();
        let m0_v0 = &app.score().parts[0].staves[0].measures[0].voices[0];
        let m1_v0 = &app.score().parts[0].staves[0].measures[1].voices[0];
        assert_eq!(m1_v0.len(), m0_v0.len());
        assert_eq!(m1_v0[0].pitches[0].step, m0_v0[0].pitches[0].step);
        assert_eq!(m1_v0[1].pitches[0].step, m0_v0[1].pitches[0].step);
        assert_eq!(m1_v0[2].pitches[0].step, m0_v0[2].pitches[0].step);
    }

    #[test]
    fn remove_specific_pitch_from_chord_preserves_others_and_undoes() {
        let mut app = AppScore::default();
        app.apply(make_add_note(Step::C, 4, Duration::Quarter)).unwrap();
        let a0 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        app.add_pitch_to_note(&a0, Pitch::new(Step::E, 4)).unwrap();
        app.add_pitch_to_note(&a0, Pitch::new(Step::G, 4)).unwrap();
        assert_eq!(app.note_at(&a0).unwrap().pitches.len(), 3);

        // Remove middle pitch E4 (index 1) -> C4 and G4 remain.
        app.remove_pitch_from_note(&a0, 1).unwrap();
        let chord = app.note_at(&a0).unwrap();
        assert_eq!(chord.pitches.len(), 2);
        assert_eq!(chord.pitches[0].step, Step::C);
        assert_eq!(chord.pitches[1].step, Step::G);

        app.undo().unwrap();
        assert_eq!(app.note_at(&a0).unwrap().pitches.len(), 3);
    }

    #[test]
    fn ctrl3_splits_quarter_whole_and_rest_into_triplets() {
        // 1. Quarter note -> 1 Eighth note + 2 Eighth rests (all 3:2)
        let mut app = AppScore::default();
        app.apply(make_add_note(Step::C, 4, Duration::Quarter)).unwrap();
        let a0 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        app.toggle_triplet(std::slice::from_ref(&a0)).unwrap();
        let v = &app.score().parts[0].staves[0].measures[0].voices[0];
        assert_eq!(v[0].duration, Duration::Eighth);
        assert!(!v[0].is_rest);
        assert_eq!(v[0].tuplet, Some(TupletInfo { actual_notes: 3, normal_notes: 2 }));
        assert_eq!(v[1].duration, Duration::Eighth);
        assert!(v[1].is_rest);
        assert_eq!(v[1].tuplet, Some(TupletInfo { actual_notes: 3, normal_notes: 2 }));
        assert_eq!(v[2].duration, Duration::Eighth);
        assert!(v[2].is_rest);
        assert_eq!(v[2].tuplet, Some(TupletInfo { actual_notes: 3, normal_notes: 2 }));

        // 2. Whole rest in bar 1 -> 3 Half rests (all 3:2)
        let m1_a0 = NoteAddr { part: 0, staff: 0, measure: 1, voice: 0, note: 0 };
        app.toggle_triplet(std::slice::from_ref(&m1_a0)).unwrap();
        let v1 = &app.score().parts[0].staves[0].measures[1].voices[0];
        assert_eq!(v1.len(), 3);
        assert!(v1.iter().all(|n| n.is_rest
            && n.duration == Duration::Half
            && n.tuplet == Some(TupletInfo { actual_notes: 3, normal_notes: 2 })));

        // 3. Pressing Ctrl+3 again on any slot of the triplet unwraps back to parent duration!
        let a2 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 2 };
        app.toggle_triplet(std::slice::from_ref(&a2)).unwrap();
        let v0_unwrapped = &app.score().parts[0].staves[0].measures[0].voices[0];
        assert_eq!(v0_unwrapped[0].duration, Duration::Quarter);
        assert!(!v0_unwrapped[0].is_rest);
        assert_eq!(v0_unwrapped[0].pitches[0].step, Step::C);
        assert_eq!(v0_unwrapped[0].tuplet, None);
    }

    #[test]
    fn deleting_all_notes_in_bar_collapses_to_single_whole_rest() {
        let mut app = AppScore::default();
        app.apply(make_add_note(Step::C, 4, Duration::Eighth)).unwrap();
        app.apply(make_add_note(Step::D, 4, Duration::Eighth)).unwrap();
        let a0 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        let a1 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 1 };

        // Delete only 1 note -> leaves same-duration rest in bar.
        app.delete_notes(std::slice::from_ref(&a0)).unwrap();
        assert_eq!(app.score().parts[0].staves[0].measures[0].voices[0][0].duration, Duration::Eighth);
        assert!(app.score().parts[0].staves[0].measures[0].voices[0][0].is_rest);

        // Delete remaining note -> entire bar collapses to 1 Whole rest.
        app.delete_notes(std::slice::from_ref(&a1)).unwrap();
        let v = &app.score().parts[0].staves[0].measures[0].voices[0];
        assert_eq!(v.len(), 1);
        assert!(v[0].is_rest);
        assert_eq!(v[0].duration, Duration::Whole);

        // Undo restores the previous state cleanly.
        app.undo().unwrap();
        assert!(app.score().parts[0].staves[0].measures[0].voices[0].len() >= 2);
    }

    #[test]
    fn lyrics_hairpins_grace_ottava_volta_and_navigation_marks() {
        let mut app = AppScore::default();
        app.apply(make_add_note(Step::C, 4, Duration::Quarter)).unwrap();
        app.apply(make_add_note(Step::D, 4, Duration::Quarter)).unwrap();
        let a0 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        let a1 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 1 };

        // Lyric
        app.set_lyric(&a0, Some("la".to_string())).unwrap();
        assert_eq!(
            app.note_at(&a0).unwrap().lyric.as_ref().map(|l| l.text.as_str()),
            Some("la")
        );
        app.set_lyric(&a0, None).unwrap();
        assert!(app.note_at(&a0).unwrap().lyric.is_none());

        // Hairpin
        app.add_hairpin(0, 0, 0, 0, 0, 1, HairpinKind::Crescendo).unwrap();
        assert_eq!(
            app.note_at(&a0).unwrap().hairpin_start,
            Some(HairpinKind::Crescendo)
        );
        assert!(app.note_at(&a1).unwrap().hairpin_end);

        // Grace note
        app.set_grace(&a0, true, true).unwrap();
        assert!(app.note_at(&a0).unwrap().is_grace);
        assert!(app.note_at(&a0).unwrap().grace_slash);
        app.set_grace(&a0, false, false).unwrap();
        assert!(!app.note_at(&a0).unwrap().is_grace);

        // Ottava
        app.set_ottava(&a0, Some(&a1), Some(OttavaKind::Va8)).unwrap();
        assert_eq!(
            app.note_at(&a0).unwrap().ottava_start,
            Some(OttavaKind::Va8)
        );
        assert!(app.note_at(&a1).unwrap().ottava_end);

        // Volta & Navigation mark
        app.set_volta(0, Some(1)).unwrap();
        assert_eq!(
            app.score().parts[0].staves[0].measures[0]
                .volta
                .as_ref()
                .map(|v| v.number),
            Some(1)
        );
        app.set_navigation_mark(0, Some("Segno".to_string())).unwrap();
        assert_eq!(
            app.score().parts[0].staves[0].measures[0].navigation.as_deref(),
            Some("Segno")
        );
    }
}
