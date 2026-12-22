//! Marks placed from the palettes: lines, accidentals, fingerings, staff text, and brackets.
//!
//! Everything here rewrites whole notes, so an edit keeps whatever else the note carries, and
//! each call is one undo step. Applying a mark that is already there removes it.

use crate::editing::build_paste_voice_cmd;
use crate::AppScore;
use acorde_core::*;
use std::collections::{BTreeMap, BTreeSet};

/// A mark drawn from one note to a later one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineMark {
    Slur,
    Hairpin(HairpinKind),
    Ottava(OttavaKind),
    Pedal,
    TrillLine,
    Glissando,
}

impl LineMark {
    /// Whether a line of this family starts on `note`, whatever its kind (8va or 8vb, say).
    pub(crate) fn starts_on(self, note: &Note) -> bool {
        match self {
            Self::Slur => note.slur_start,
            Self::Hairpin(_) => note.hairpin_start.is_some(),
            Self::Ottava(_) => note.ottava_start.is_some(),
            Self::Pedal => note.pedal_start,
            Self::TrillLine => note.trill_line_start,
            Self::Glissando => note.glissando_start,
        }
    }

    /// Whether exactly this line starts on `note`.
    pub fn is_on(self, note: &Note) -> bool {
        match self {
            Self::Hairpin(kind) => note.hairpin_start == Some(kind),
            Self::Ottava(kind) => note.ottava_start == Some(kind),
            _ => self.starts_on(note),
        }
    }

    pub(crate) fn ends_on(self, note: &Note) -> bool {
        match self {
            Self::Slur => note.slur_end,
            Self::Hairpin(_) => note.hairpin_end,
            Self::Ottava(_) => note.ottava_end,
            Self::Pedal => note.pedal_end,
            Self::TrillLine => note.trill_line_end,
            Self::Glissando => note.glissando_end,
        }
    }

    pub(crate) fn set_start(self, note: &mut Note, on: bool) {
        match self {
            Self::Slur => note.slur_start = on,
            Self::Hairpin(kind) => note.hairpin_start = on.then_some(kind),
            Self::Ottava(kind) => note.ottava_start = on.then_some(kind),
            Self::Pedal => note.pedal_start = on,
            Self::TrillLine => note.trill_line_start = on,
            Self::Glissando => note.glissando_start = on,
        }
    }

    pub(crate) fn set_end(self, note: &mut Note, on: bool) {
        match self {
            Self::Slur => note.slur_end = on,
            Self::Hairpin(_) => note.hairpin_end = on,
            Self::Ottava(_) => note.ottava_end = on,
            Self::Pedal => note.pedal_end = on,
            Self::TrillLine => note.trill_line_end = on,
            Self::Glissando => note.glissando_end = on,
        }
    }
}

fn invalid(message: &str) -> Error {
    Error::InvalidCommand(message.to_string())
}

impl AppScore {
    /// Commands rewriting the notes at `addrs` with `edit`, one per voice and bar touched.
    pub(crate) fn edit_note_commands(
        &self,
        addrs: &[NoteAddr],
        mut edit: impl FnMut(&NoteAddr, &mut Note),
    ) -> Result<Vec<Command>, Error> {
        let mut lanes: BTreeMap<(usize, usize, usize, usize), BTreeSet<usize>> = BTreeMap::new();
        for a in addrs {
            if self.note_at(a).is_some() {
                lanes
                    .entry((a.part, a.staff, a.measure, a.voice))
                    .or_default()
                    .insert(a.note);
            }
        }
        let mut commands = Vec::new();
        for ((part, staff, measure, voice), indices) in lanes {
            let mut notes =
                self.score().parts[part].staves[staff].measures[measure].voices[voice].clone();
            for note in indices {
                let addr = NoteAddr { part, staff, measure, voice, note };
                edit(&addr, &mut notes[note]);
            }
            commands.push(build_paste_voice_cmd(part, staff, measure, voice, notes)?);
        }
        Ok(commands)
    }

    /// Rewrite the notes at `addrs` as one undo step.
    pub fn edit_notes(
        &mut self,
        label: &str,
        addrs: &[NoteAddr],
        edit: impl FnMut(&NoteAddr, &mut Note),
    ) -> Result<ChangeHint, Error> {
        let commands = self.edit_note_commands(addrs, edit)?;
        self.apply_labeled(label, commands)
    }

    fn apply_labeled(&mut self, label: &str, commands: Vec<Command>) -> Result<ChangeHint, Error> {
        if commands.is_empty() {
            return Err(invalid("no notes selected"));
        }
        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some(label.to_string()),
        }))
    }

    /// The sounding notes among `addrs`.
    fn sounding(&self, addrs: &[NoteAddr]) -> Vec<NoteAddr> {
        let sounds = |a: &&NoteAddr| self.note_at(a).is_some_and(|n| !n.is_rest);
        addrs.iter().filter(sounds).cloned().collect()
    }

    /// Whether every sounding note among `addrs` satisfies `test` (false when there are none).
    pub fn all_notes(&self, addrs: &[NoteAddr], test: impl Fn(&Note) -> bool) -> bool {
        let notes = self.sounding(addrs);
        !notes.is_empty() && notes.iter().all(|a| self.note_at(a).is_some_and(&test))
    }

    /// Draw `line` from `start` to `end`, which may lie in different bars of one voice.
    ///
    /// If that line already starts on `start` it is removed instead. A line of the same family
    /// starting in between is replaced.
    pub fn toggle_line(
        &mut self,
        start: &NoteAddr,
        end: &NoteAddr,
        line: LineMark,
    ) -> Result<ChangeHint, Error> {
        self.toggle_lines(&[(start.clone(), end.clone())], line)
    }

    /// [`Self::toggle_line`] for several staves or voices at once, as one undo step.
    pub fn toggle_lines(
        &mut self,
        spans: &[(NoteAddr, NoteAddr)],
        line: LineMark,
    ) -> Result<ChangeHint, Error> {
        let mut commands = Vec::new();
        for (start, end) in spans {
            commands.extend(self.line_commands(start, end, line)?);
        }
        self.apply_labeled("Change Line", commands)
    }

    fn line_commands(
        &self,
        start: &NoteAddr,
        end: &NoteAddr,
        line: LineMark,
    ) -> Result<Vec<Command>, Error> {
        if (start.part, start.staff, start.voice) != (end.part, end.staff, end.voice) {
            return Err(invalid("a line must stay within one staff and voice"));
        }
        let lane: Vec<NoteAddr> = self
            .score()
            .parts
            .get(start.part)
            .and_then(|p| p.staves.get(start.staff))
            .map(|s| s.measures.iter().enumerate())
            .into_iter()
            .flatten()
            .flat_map(|(measure, m)| {
                let len = m.voices.get(start.voice).map_or(0, Vec::len);
                (0..len).map(move |note| NoteAddr { measure, note, ..start.clone() })
            })
            .collect();
        let find = |a: &NoteAddr| lane.iter().position(|b| b == a).ok_or(Error::NoteNotFound(a.note));
        let (first, last) = (find(start)?, find(end)?);
        let note = |i: usize| self.note_at(&lane[i]);
        let removing = note(first).is_some_and(|n| line.is_on(n));
        if !removing && first >= last {
            return Err(invalid("select the first and last note of the line"));
        }

        // Lines to drop: the one being toggled off, or those the new line would run over.
        let dropped = if removing { first..first + 1 } else { first..last };
        // New state of the line's start and end, by position in the lane.
        type Ends = (Option<bool>, Option<bool>);
        let mut edits: BTreeMap<usize, Ends> = BTreeMap::new();
        for i in dropped {
            if note(i).is_some_and(|n| line.starts_on(n)) {
                edits.entry(i).or_default().0 = Some(false);
                let stop = (i + 1..lane.len()).find(|&j| note(j).is_some_and(|n| line.ends_on(n)));
                if let Some(stop) = stop {
                    edits.entry(stop).or_default().1 = Some(false);
                }
            }
        }
        if !removing {
            edits.entry(first).or_default().0 = Some(true);
            edits.entry(last).or_default().1 = Some(true);
        }

        let by_addr: Vec<(NoteAddr, Ends)> =
            edits.into_iter().map(|(i, e)| (lane[i].clone(), e)).collect();
        let addrs: Vec<NoteAddr> = by_addr.iter().map(|(a, _)| a.clone()).collect();
        self.edit_note_commands(&addrs, |addr, note| {
            for (_, (start, end)) in by_addr.iter().filter(|(a, _)| a == addr) {
                if let Some(on) = start {
                    line.set_start(note, *on);
                }
                if let Some(on) = end {
                    line.set_end(note, *on);
                }
            }
        })
    }

    /// Give noteheads an accidental, keeping their letter name: `alter` runs from -2 (double
    /// flat) through 0 (natural) to 2 (double sharp).
    ///
    /// `heads` lists notes with the chord heads to change; `None` means every head. When all of
    /// them already have that alteration, the accidental's sign is shown or hidden instead, which
    /// is how a cautionary natural is added.
    pub fn set_accidentals(
        &mut self,
        heads: &[(NoteAddr, Option<Vec<usize>>)],
        alter: i8,
    ) -> Result<ChangeHint, Error> {
        let picked = |addr: &NoteAddr, i: usize| {
            heads
                .iter()
                .any(|(a, only)| a == addr && only.as_ref().is_none_or(|o| o.contains(&i)))
        };
        let addrs: Vec<NoteAddr> = heads.iter().map(|(a, _)| a.clone()).collect();
        let addrs: Vec<NoteAddr> = self
            .sounding(&addrs)
            .into_iter()
            .filter(|a| self.note_at(a).is_some_and(|n| !n.is_unpitched))
            .collect();
        let mut same = true;
        let mut shown = true;
        for a in &addrs {
            let note = self.note_at(a).ok_or(Error::NoteNotFound(a.note))?;
            for (i, pitch) in note.pitches.iter().enumerate().filter(|(i, _)| picked(a, *i)) {
                same &= pitch.alter == alter;
                shown &= note.pitch_accidentals.get(i).is_some_and(|d| *d != AccidentalDisplay::Auto);
            }
        }
        self.edit_notes("Set Accidental", &addrs, |addr, note| {
            note.pitch_accidentals.resize(note.pitches.len(), AccidentalDisplay::Auto);
            for i in (0..note.pitches.len()).filter(|i| picked(addr, *i)) {
                note.pitches[i].alter = alter;
                note.pitch_accidentals[i] = if same && !shown {
                    AccidentalDisplay::Cautionary
                } else {
                    AccidentalDisplay::Auto
                };
            }
        })
    }

    /// Finger the notes, or clear them when they all have that finger already.
    pub fn toggle_fingering(&mut self, addrs: &[NoteAddr], finger: u8) -> Result<ChangeHint, Error> {
        let clear = self.all_notes(addrs, |n| n.fingering == Some(finger));
        let addrs = self.sounding(addrs);
        self.edit_notes("Set Fingering", &addrs, |_, note| {
            note.fingering = (!clear).then_some(finger);
            note.fingerings = note.fingering.into_iter().collect();
        })
    }

    /// Roll the chords upwards or downwards, or stop when they all roll that way already.
    pub fn toggle_arpeggio(&mut self, addrs: &[NoteAddr], up: bool) -> Result<ChangeHint, Error> {
        let clear = self.all_notes(addrs, |n| n.arpeggiate == Some(up));
        let addrs = self.sounding(addrs);
        self.edit_notes("Set Arpeggio", &addrs, |_, note| {
            note.arpeggiate = (!clear).then_some(up);
        })
    }

    /// Change the notehead shape, or go back to normal when the notes all have it already.
    pub fn toggle_note_head(&mut self, addrs: &[NoteAddr], head: NoteHead) -> Result<ChangeHint, Error> {
        let clear = self.all_notes(addrs, |n| n.note_head == head);
        let addrs = self.sounding(addrs);
        self.edit_notes("Set Notehead", &addrs, |_, note| {
            note.note_head = if clear { NoteHead::Normal } else { head.clone() };
        })
    }

    /// Turn the notes into grace notes (`slash` for an acciaccatura), or back.
    pub fn toggle_grace(&mut self, addrs: &[NoteAddr], slash: bool) -> Result<ChangeHint, Error> {
        let clear = self.all_notes(addrs, |n| n.is_grace && n.grace_slash == slash);
        let addrs = self.sounding(addrs);
        self.edit_notes("Set Grace Note", &addrs, |_, note| {
            note.is_grace = !clear;
            note.grace_slash = !clear && slash;
        })
    }

    /// Write text at a note (expressions below the staff, the rest above), or remove that same text if it is there.
    pub fn toggle_staff_text(
        &mut self,
        addr: &NoteAddr,
        style: TextStyle,
        text: &str,
    ) -> Result<ChangeHint, Error> {
        let text = text.trim();
        if text.is_empty() {
            return Err(invalid("type some text first"));
        }
        let measure = self
            .score()
            .parts
            .get(addr.part)
            .and_then(|p| p.staves.get(addr.staff))
            .and_then(|s| s.measures.get(addr.measure))
            .ok_or(Error::MeasureNotFound(addr.measure))?;
        let beat: f64 = measure
            .voices
            .get(addr.voice)
            .map_or(0.0, |v| v.iter().take(addr.note).map(Note::beats).sum());
        let existing = measure.texts.iter().position(|t| {
            t.text == text && (t.position_beats.unwrap_or(0.0) - beat).abs() < 1e-6
        });
        let side = if matches!(style, TextStyle::Expression) { "below" } else { "above" };
        let mut cmd = SetMeasureTextCmd::default();
        cmd.part_index = addr.part;
        cmd.staff_index = addr.staff;
        cmd.measure_index = addr.measure;
        cmd.text_index = existing.unwrap_or(measure.texts.len());
        cmd.text = existing.is_none().then(|| {
            let mut styled = StyledText::new(style, text);
            styled.position_beats = Some(beat);
            styled.placement = Some(side.to_string());
            styled
        });
        self.apply(Command::SetMeasureText(cmd))
    }

    /// Join parts `first..=last` with a bracket or brace, or remove that same bracket.
    pub fn toggle_bracket(
        &mut self,
        first: usize,
        last: usize,
        symbol: PartGroupSymbol,
    ) -> Result<ChangeHint, Error> {
        if last >= self.score().parts.len() || first >= last {
            return Err(invalid("select notes in two or more instruments"));
        }
        let covers = |g: &PartGroup| g.first_part == first && g.last_part == last;
        let groups = &self.score().part_groups;
        let set = |group| Command::SetPartGroup(SetPartGroupCmd { group });
        let commands = if groups.iter().any(|g| covers(g) && g.symbol == symbol) {
            // The engine can only clear every group, so the others are put back.
            let keep = groups.iter().filter(|g| !covers(g)).cloned();
            std::iter::once(set(None)).chain(keep.map(|g| set(Some(g)))).collect()
        } else {
            vec![set(Some(PartGroup {
                first_part: first,
                last_part: last,
                symbol,
                barlines_connect: true,
            }))]
        };
        self.apply_labeled("Set Bracket", commands)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(measure: usize, note: usize) -> NoteAddr {
        NoteAddr { part: 0, staff: 0, measure, voice: 0, note }
    }

    /// Two bars of quarter notes, C4 D4 E4 F4 in each.
    fn app() -> AppScore {
        let mut score = Score::new("Test", 120, 4, 4, 0, 2);
        for measure in &mut score.parts[0].staves[0].measures {
            measure.voices[0] = [Step::C, Step::D, Step::E, Step::F]
                .into_iter()
                .map(|step| Note::new(Pitch::new(step, 4), Duration::Quarter))
                .collect();
        }
        AppScore::new_with_score(score)
    }

    #[test]
    fn lines_cross_bars_toggle_off_and_undo_in_one_step() {
        for line in [
            LineMark::Slur,
            LineMark::Hairpin(HairpinKind::Crescendo),
            LineMark::Ottava(OttavaKind::Va8),
            LineMark::Pedal,
            LineMark::TrillLine,
            LineMark::Glissando,
        ] {
            let mut app = app();
            let (a, b) = (at(0, 1), at(1, 2));
            app.toggle_line(&a, &b, line).unwrap();
            assert!(line.is_on(app.note_at(&a).unwrap()), "{line:?}");
            assert!(line.ends_on(app.note_at(&b).unwrap()), "{line:?}");
            app.undo().unwrap();
            assert!(!line.is_on(app.note_at(&a).unwrap()), "{line:?}");
            app.redo().unwrap();
            // Toggling off finds the line's own end, whatever is selected.
            app.toggle_line(&a, &a, line).unwrap();
            assert!(!line.is_on(app.note_at(&a).unwrap()), "{line:?}");
            assert!(!line.ends_on(app.note_at(&b).unwrap()), "{line:?}");
        }
    }

    #[test]
    fn a_new_line_replaces_one_it_runs_over() {
        let mut app = app();
        let cresc = LineMark::Hairpin(HairpinKind::Crescendo);
        let dim = LineMark::Hairpin(HairpinKind::Decrescendo);
        app.toggle_line(&at(0, 1), &at(0, 2), cresc).unwrap();
        app.toggle_line(&at(0, 0), &at(0, 3), dim).unwrap();
        let bar = &app.score().parts[0].staves[0].measures[0].voices[0];
        assert_eq!(bar.iter().filter(|n| n.hairpin_start.is_some()).count(), 1);
        assert_eq!(bar.iter().filter(|n| n.hairpin_end).count(), 1);
        assert!(dim.is_on(&bar[0]) && bar[3].hairpin_end);
    }

    #[test]
    fn accidentals_keep_the_letter_and_can_target_one_chord_head() {
        let mut app = app();
        let pitch = |app: &AppScore, i: usize| {
            let p = &app.note_at(&at(0, 0)).unwrap().pitches[i];
            (p.step.clone(), p.alter)
        };
        for alter in [-2, -1, 1, 2] {
            app.set_accidentals(&[(at(0, 0), None)], alter).unwrap();
            assert_eq!(pitch(&app, 0), (Step::C, alter));
        }
        app.add_pitch_to_note(&at(0, 0), Pitch::new(Step::G, 4)).unwrap();
        let top = app.note_at(&at(0, 0)).unwrap().pitches.iter().position(|p| p.step == Step::G);
        app.set_accidentals(&[(at(0, 0), top.map(|i| vec![i]))], -1).unwrap();
        assert_eq!(pitch(&app, 0), (Step::C, 2));
        assert_eq!(pitch(&app, 1), (Step::G, -1));

        // A natural on a plain D has nothing to change, so its sign is shown, then hidden.
        let shown = |app: &AppScore| app.note_at(&at(0, 1)).unwrap().pitch_accidentals[0];
        app.set_accidentals(&[(at(0, 1), None)], 0).unwrap();
        assert_eq!(shown(&app), AccidentalDisplay::Cautionary);
        app.set_accidentals(&[(at(0, 1), None)], 0).unwrap();
        assert_eq!(shown(&app), AccidentalDisplay::Auto);
    }

    #[test]
    fn changing_pitch_keeps_every_mark_on_the_note() {
        let mut app = app();
        let a = at(0, 0);
        let one = std::slice::from_ref(&a);
        app.toggle_fingering(one, 3).unwrap();
        app.toggle_arpeggio(one, true).unwrap();
        app.toggle_note_head(one, NoteHead::Diamond).unwrap();
        app.toggle_line(&a, &at(0, 2), LineMark::Slur).unwrap();
        app.toggle_line(&a, &at(0, 2), LineMark::Pedal).unwrap();
        app.set_lyric(&a, Some("la".into())).unwrap();

        app.transpose_note(&a, 1).unwrap();
        app.transpose_notes(&[a.clone(), at(0, 1)], 2).unwrap();
        app.transpose_pitches_in_note(&a, &[0], -1).unwrap();

        let note = app.note_at(&a).unwrap();
        assert_eq!(note.pitches[0].to_midi(), 62);
        assert_eq!(note.fingering, Some(3));
        assert_eq!(note.arpeggiate, Some(true));
        assert_eq!(note.note_head, NoteHead::Diamond);
        assert!(note.slur_start && note.pedal_start);
        assert_eq!(note.lyric.as_ref().map(|l| l.text.as_str()), Some("la"));
    }

    #[test]
    fn note_toggles_go_on_and_off() {
        let mut app = app();
        let two = [at(0, 0), at(0, 1)];
        app.toggle_grace(&two[..1], true).unwrap();
        assert!(app.note_at(&two[0]).unwrap().grace_slash);
        app.toggle_grace(&two[..1], true).unwrap();
        assert!(!app.note_at(&two[0]).unwrap().is_grace);
        app.toggle_fingering(&two[..1], 2).unwrap();
        app.toggle_fingering(&two, 2).unwrap(); // mixed: both get it
        assert!(app.all_notes(&two, |n| n.fingering == Some(2)));
        app.toggle_fingering(&two, 2).unwrap();
        assert!(app.all_notes(&two, |n| n.fingering.is_none() && n.fingerings.is_empty()));
    }

    #[test]
    fn staff_text_sits_on_its_beat_and_toggles_off() {
        let mut app = app();
        app.toggle_staff_text(&at(0, 2), TextStyle::Technique, " pizz. ").unwrap();
        let texts = |app: &AppScore| app.score().parts[0].staves[0].measures[0].texts.clone();
        assert_eq!(texts(&app)[0].text, "pizz.");
        assert_eq!(texts(&app)[0].position_beats, Some(2.0));
        app.toggle_staff_text(&at(0, 2), TextStyle::Technique, "pizz.").unwrap();
        assert!(texts(&app).is_empty());
        assert!(app.toggle_staff_text(&at(0, 0), TextStyle::Generic, "  ").is_err());
    }
}
