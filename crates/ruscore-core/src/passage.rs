//! Copying and pasting notes from several voices or staves, keeping what sounds together
//! together.

use crate::{editing, AppScore, LineMark};
use acorde_core::{AddMeasureCmd, BatchCmd, ChangeHint, Command, Error, HairpinKind, Note, NoteAddr, NotationSpannerKind, OttavaKind, Score};
use std::collections::BTreeMap;

const EPS: f64 = 1e-6;

/// Clipboard text that holds a [`Passage`].
const PREFIX: &str = "RUSCORE_CLIP_V3:";

/// The copied notes of one voice.
#[derive(Debug, Clone)]
pub struct PassageLine {
    /// Staves below the topmost copied one.
    pub staff: usize,
    pub voice: usize,
    /// Beats after the start of the passage.
    pub start: f64,
    /// Notes without gaps between them.
    pub notes: Vec<Note>,
}

/// Notes copied from more than one voice.
#[derive(Debug, Clone)]
pub struct Passage {
    pub lines: Vec<PassageLine>,
}

fn invalid(message: &str) -> Error {
    Error::InvalidCommand(message.into())
}

fn beats(notes: &[Note]) -> f64 {
    notes.iter().map(Note::beats).sum()
}

/// Every staff of the score from top to bottom, as `(part, staff)`.
fn staves(score: &Score) -> Vec<(usize, usize)> {
    let parts = score.parts.iter().enumerate();
    parts.flat_map(|(p, part)| (0..part.staves.len()).map(move |s| (p, s))).collect()
}

fn bar_beats(score: &Score, part: usize, staff: usize, measure: usize) -> f64 {
    score.parts[part].staves[staff].measure_beats(measure, &score.settings.time_signature).max(0.25)
}

/// The notes of a bar, with rests up to its full length.
fn full_bar(score: &Score, part: usize, staff: usize, measure: usize, voice: usize) -> Vec<Note> {
    let bar = score.parts[part].staves[staff].measures.get(measure);
    let mut notes = bar.and_then(|m| m.voices.get(voice)).cloned().unwrap_or_default();
    let missing = bar_beats(score, part, staff, measure) - beats(&notes);
    notes.extend(editing::make_rest_segments(missing));
    notes
}

/// Cut `note` after `room` beats. The two sides are tied together.
fn cut(note: &Note, room: f64) -> Result<(Vec<Note>, Vec<Note>), Error> {
    if note.tuplet.is_some() {
        return Err(invalid("a tuplet would be cut in two"));
    }
    Ok(editing::split_note_at_boundary(note, room))
}

/// What `notes` hold before beat `from` and after beat `to`.
fn around(notes: Vec<Note>, from: f64, to: f64) -> Result<(Vec<Note>, Vec<Note>), Error> {
    let (mut before, mut after) = (Vec::new(), Vec::new());
    let mut at = 0.0;
    for note in notes {
        let end = at + note.beats();
        if at < from - EPS {
            if end > from + EPS {
                let (mut left, _) = cut(&note, from - at)?;
                if let Some(last) = left.last_mut() {
                    last.tie_start = false;
                }
                before.extend(left);
            } else {
                before.push(note.clone());
            }
        }
        if at > to - EPS {
            after.push(note);
        } else if end > to + EPS {
            let (_, mut right) = cut(&note, to - at)?;
            if let Some(first) = right.first_mut() {
                first.tie_end = false;
            }
            after.extend(right);
        }
        at = end;
    }
    Ok((before, after))
}

/// Commands that put `bars` into one voice, starting at `measure`. A bar of nothing but rests
/// is left empty in the lower voices.
fn bar_commands(
    (part, staff, voice): (usize, usize, usize),
    measure: usize,
    bars: Vec<Vec<Note>>,
    drop_rests: bool,
) -> Result<Vec<Command>, Error> {
    let fill = bars.into_iter().enumerate().map(|(offset, mut bar)| {
        if drop_rests && voice > 0 && bar.iter().all(|n| n.is_rest) {
            bar.clear();
        }
        editing::build_paste_voice_cmd(part, staff, measure + offset, voice, bar)
    });
    fill.collect()
}

/// Remove starts and ends of `mark` that have no counterpart among `notes`.
fn trim(mark: LineMark, mut notes: Vec<&mut Note>) {
    let mut open = Vec::new();
    for (i, note) in notes.iter_mut().enumerate() {
        let starts = mark.starts_on(note);
        if mark.ends_on(note) && open.pop().is_none() {
            if starts {
                // A line over this one note.
                continue;
            }
            mark.set_end(note, false);
        }
        if starts {
            open.push(i);
        }
    }
    for i in open {
        mark.set_start(notes[i], false);
    }
}

/// Mark on the note itself the lines that an imported score keeps beside the notes, if both
/// their ends are copied.
fn flag_lines(score: &Score, copied: &[NoteAddr], addr: &NoteAddr, note: &mut Note) {
    for line in &score.spanners {
        if (line.start != *addr && line.end != *addr)
            || !copied.contains(&line.start)
            || !copied.contains(&line.end)
        {
            continue;
        }
        let mark = match line.kind {
            NotationSpannerKind::Slur => LineMark::Slur,
            NotationSpannerKind::Glissando => LineMark::Glissando,
            NotationSpannerKind::TrillLine => LineMark::TrillLine,
            NotationSpannerKind::Pedal => LineMark::Pedal,
            NotationSpannerKind::HairpinCrescendo => LineMark::Hairpin(HairpinKind::Crescendo),
            NotationSpannerKind::HairpinDecrescendo => LineMark::Hairpin(HairpinKind::Decrescendo),
            _ => continue,
        };
        if line.start == *addr {
            mark.set_start(note, true);
        } else {
            mark.set_end(note, true);
        }
    }
}

impl Passage {
    /// The notes at `addrs` with everything attached to them, or `None` if there are none.
    ///
    /// With more than one voice, beats that were not selected between two notes become rests, so
    /// that the voices stay in step. The notes of a single voice close up.
    pub fn copy(score: &Score, addrs: &[NoteAddr]) -> Option<Self> {
        let all = staves(score);
        let mut by_voice: BTreeMap<(usize, usize), Vec<&NoteAddr>> = BTreeMap::new();
        for addr in addrs {
            let row = all.iter().position(|&at| at == (addr.part, addr.staff))?;
            by_voice.entry((row, addr.voice)).or_default().push(addr);
        }
        let top = by_voice.keys().next()?.0;
        let several = by_voice.len() > 1;
        let mut lines = Vec::new();
        for ((row, voice), mut picked) in by_voice {
            picked.sort_by_key(|a| (a.measure, a.note));
            picked.dedup_by_key(|a| (a.measure, a.note));
            let (part, staff) = all[row];
            let mut line = PassageLine { staff: row - top, voice, start: 0.0, notes: Vec::new() };
            let (mut bar, mut bar_start, mut end) = (0, 0.0, 0.0);
            for addr in picked {
                while bar < addr.measure {
                    bar_start += bar_beats(score, part, staff, bar);
                    bar += 1;
                }
                let notes = score.parts[part].staves[staff].measures.get(bar)?.voices.get(voice)?;
                let note = notes.get(addr.note)?;
                let at = bar_start + beats(&notes[..addr.note]);
                if line.notes.is_empty() {
                    line.start = at;
                } else if several {
                    line.notes.extend(editing::make_rest_segments(at - end));
                }
                end = at + note.beats();
                let mut note = note.clone();
                flag_lines(score, addrs, addr, &mut note);
                line.notes.push(note);
            }
            lines.push(line);
        }
        let first = lines.iter().map(|l| l.start).fold(f64::INFINITY, f64::min);
        for line in &mut lines {
            line.start -= first;
        }
        Some(Self { lines })
    }

    /// Take off lines and ties that lead to a note which was not copied, so that they do not run
    /// on into whatever is at the place of the paste.
    pub fn trim_lines(&mut self) {
        // Slurs and the like belong to a voice; the others to all voices of a staff.
        for mark in [LineMark::Slur, LineMark::TrillLine, LineMark::Glissando] {
            for line in &mut self.lines {
                trim(mark, line.notes.iter_mut().collect());
            }
        }
        let whole_staff = [
            LineMark::Hairpin(HairpinKind::Crescendo),
            LineMark::Ottava(OttavaKind::Va8),
            LineMark::Pedal,
        ];
        let below = self.lines.iter().map(|l| l.staff).max().unwrap_or(0);
        for staff in 0..=below {
            for mark in whole_staff {
                let mut timed: Vec<(f64, &mut Note)> = Vec::new();
                for line in self.lines.iter_mut().filter(|l| l.staff == staff) {
                    let mut at = line.start;
                    for note in &mut line.notes {
                        let length = note.beats();
                        timed.push((at, note));
                        at += length;
                    }
                }
                timed.sort_by(|a, b| a.0.total_cmp(&b.0));
                trim(mark, timed.into_iter().map(|(_, note)| note).collect());
            }
        }
        for line in &mut self.lines {
            for i in 0..line.notes.len() {
                if i == 0 || line.notes[i - 1].is_rest {
                    line.notes[i].tie_end = false;
                    line.notes[i].pitch_tie_ends.clear();
                }
                if line.notes.get(i + 1).is_none_or(|n| n.is_rest) {
                    line.notes[i].tie_start = false;
                    line.notes[i].pitch_tie_starts.clear();
                }
            }
        }
    }

    /// Clipboard text for this passage.
    pub fn to_text(&self) -> Option<String> {
        let lines: Vec<_> =
            self.lines.iter().map(|l| (l.staff, l.voice, l.start, &l.notes)).collect();
        serde_json::to_string(&lines).ok().map(|json| format!("{PREFIX}{json}"))
    }

    /// Read clipboard text. The notes get new ids, so that they never collide with their source.
    pub fn from_text(text: &str) -> Option<Self> {
        let lines: Vec<(usize, usize, f64, Vec<Note>)> =
            serde_json::from_str(text.strip_prefix(PREFIX)?).ok()?;
        let lines = lines.into_iter().map(|(staff, voice, start, mut notes)| {
            for note in &mut notes {
                note.id = Note::rest(note.duration.clone()).id;
            }
            PassageLine { staff, voice, start, notes }
        });
        Some(Self { lines: lines.collect() })
    }

    /// Beats from the start of the passage to its end.
    fn length(&self) -> f64 {
        self.lines.iter().map(|l| l.start + beats(&l.notes)).fold(0.0, f64::max)
    }
}

impl AppScore {
    /// Paste at `addr` over what is there, or push it along if `insert` is set. Every line goes
    /// to its own voice, on the staff as far below `addr` as it was copied from.
    pub fn paste_passage(
        &mut self,
        addr: &NoteAddr,
        passage: &Passage,
        insert: bool,
    ) -> Result<ChangeHint, Error> {
        let score = self.score();
        if passage.lines.iter().all(|l| l.notes.is_empty()) {
            return Err(invalid("clipboard empty"));
        }
        let all = staves(score);
        let top = all.iter().position(|&at| at == (addr.part, addr.staff));
        let top = top.ok_or(Error::StaffNotFound(addr.staff))?;
        let bar = full_bar(score, addr.part, addr.staff, addr.measure, addr.voice);
        // An empty lower voice has no notes to count, so the cursor there is at the bar's start.
        let held = score.parts[addr.part].staves[addr.staff]
            .measures
            .get(addr.measure)
            .and_then(|m| m.voices.get(addr.voice))
            .map_or(0, Vec::len);
        let cursor = beats(&bar[..addr.note.min(held)]);

        let count = score.measure_count();
        let mut needed = count;
        let mut commands = Vec::new();
        for line in passage.lines.iter().filter(|l| !l.notes.is_empty()) {
            let &(part, staff) = all.get(top + line.staff).ok_or_else(|| {
                invalid("there are not enough staves below for everything that was copied")
            })?;
            let target = (part, staff, line.voice);
            let (first, bars) = if insert {
                let mut stream = Vec::new();
                for measure in addr.measure..count {
                    stream.extend(full_bar(score, part, staff, measure, line.voice));
                }
                let (mut new, after) = around(stream, cursor, cursor)?;
                new.extend(editing::make_rest_segments(line.start));
                new.extend(line.notes.iter().cloned());
                let tail = passage.length() - line.start - beats(&line.notes);
                new.extend(editing::make_rest_segments(tail));
                new.extend(after);
                let packed =
                    editing::pack_stream_across_measures(new, score, part, staff, addr.measure);
                (addr.measure, packed)
            } else {
                let mut measure = addr.measure;
                let mut at = cursor + line.start;
                while at > bar_beats(score, part, staff, measure) - EPS {
                    at -= bar_beats(score, part, staff, measure);
                    measure += 1;
                }
                (measure, overwritten(score, target, measure, at, &line.notes)?)
            };
            needed = needed.max(first + bars.len());
            commands.extend(bar_commands(target, first, bars, insert)?);
        }
        let added = (count..needed).map(|bar| {
            Command::AddMeasure(AddMeasureCmd { after_index: bar.saturating_sub(1) })
        });
        self.apply(Command::Batch(BatchCmd {
            commands: added.chain(commands).collect(),
            label: Some(if insert { "Paste Notes (Insert)" } else { "Paste Notes (Overwrite)" }.into()),
        }))
    }

    /// Take the notes at `addrs` out of their voices and pull what follows back, across
    /// barlines.
    pub fn remove_notes_ripple_cross_bar(&mut self, addrs: &[NoteAddr]) -> Result<ChangeHint, Error> {
        let mut by_voice: BTreeMap<(usize, usize, usize), Vec<(usize, usize)>> = BTreeMap::new();
        for a in addrs {
            by_voice.entry((a.part, a.staff, a.voice)).or_default().push((a.measure, a.note));
        }
        let score = self.score();
        let mut commands = Vec::new();
        for ((part, staff, voice), gone) in by_voice {
            let first = gone.iter().map(|&(measure, _)| measure).min().unwrap_or(0);
            let count = score.parts.get(part).and_then(|p| p.staves.get(staff));
            let count = count.ok_or(Error::StaffNotFound(staff))?.measures.len();
            let mut stream = Vec::new();
            for measure in first..count {
                let bar = full_bar(score, part, staff, measure, voice).into_iter().enumerate();
                stream.extend(bar.filter(|(i, _)| !gone.contains(&(measure, *i))).map(|(_, n)| n));
            }
            let mut bars = editing::pack_stream_across_measures(stream, score, part, staff, first);
            // Bars that ran empty at the end hold rests, not what was in them before.
            for measure in first + bars.len()..count {
                bars.push(editing::make_rest_segments(bar_beats(score, part, staff, measure)));
            }
            commands.extend(bar_commands((part, staff, voice), first, bars, true)?);
        }
        if commands.is_empty() {
            return Err(invalid("no notes to remove"));
        }
        self.apply(Command::Batch(BatchCmd {
            commands,
            label: Some("Delete Time (Reflow)".into()),
        }))
    }
}

/// The bars of one voice from `measure` on, with `notes` laid over them from beat `at`. Notes
/// that cross a barline are split and tied.
fn overwritten(
    score: &Score,
    (part, staff, voice): (usize, usize, usize),
    mut measure: usize,
    mut at: f64,
    notes: &[Note],
) -> Result<Vec<Vec<Note>>, Error> {
    let mut queue: std::collections::VecDeque<Note> = notes.iter().cloned().collect();
    let mut bars = Vec::new();
    while !queue.is_empty() {
        let room = bar_beats(score, part, staff, measure) - at;
        let mut fresh = Vec::new();
        let mut used = 0.0;
        while let Some(note) = queue.pop_front() {
            if room - used < EPS {
                queue.push_front(note);
                break;
            }
            if note.beats() <= room - used + EPS {
                used += note.beats();
                fresh.push(note);
                continue;
            }
            let (fit, rest) = cut(&note, room - used)?;
            fresh.extend(fit);
            rest.into_iter().rev().for_each(|n| queue.push_front(n));
            used = room;
        }
        let (mut bar, after) =
            around(full_bar(score, part, staff, measure, voice), at, at + used)?;
        bar.extend(fresh);
        bar.extend(after);
        bars.push(bar);
        measure += 1;
        at = 0.0;
    }
    Ok(bars)
}

#[cfg(test)]
mod tests {
    use super::*;
    use acorde_core::{Articulation, Duration, Lyric, Pitch, Step};

    fn note(step: Step, duration: Duration) -> Note {
        Note::new(Pitch { step, octave: 4, alter: 0, microtone_cents: 0 }, duration)
    }

    fn at(staff: usize, measure: usize, voice: usize, note: usize) -> NoteAddr {
        NoteAddr { part: 0, staff, measure, voice, note }
    }

    /// Four bars; the first has quarters C D E F in voice 1 and, in voice 2, halves A B.
    fn two_voices() -> AppScore {
        let mut score = Score::new("t", 120, 4, 4, 0, 4);
        let voices = &mut score.parts[0].staves[0].measures[0].voices;
        voices[0] =
            [Step::C, Step::D, Step::E, Step::F].map(|s| note(s, Duration::Quarter)).to_vec();
        voices[1] = [Step::A, Step::B].map(|s| note(s, Duration::Half)).to_vec();
        AppScore::new_with_score(score)
    }

    fn whole_bar() -> Vec<NoteAddr> {
        let first = (0..4).map(|n| at(0, 0, 0, n));
        first.chain((0..2).map(|n| at(0, 0, 1, n))).collect()
    }

    /// A voice's bar as letters and beats, with `-` for rests.
    fn read(app: &AppScore, measure: usize, voice: usize) -> String {
        let notes = &app.score().parts[0].staves[0].measures[measure].voices[voice];
        let name = |n: &Note| match n.pitches.first() {
            Some(p) if !n.is_rest => format!("{:?}{}", p.step, n.beats()),
            _ => format!("-{}", n.beats()),
        };
        notes.iter().map(name).collect::<Vec<_>>().join(" ")
    }

    fn copy(app: &AppScore, addrs: &[NoteAddr]) -> Passage {
        let text = Passage::copy(app.score(), addrs).unwrap().to_text().unwrap();
        Passage::from_text(&text).unwrap()
    }

    #[test]
    fn a_bar_with_two_voices_pastes_as_one_bar() {
        for insert in [false, true] {
            let mut app = two_voices();
            let passage = copy(&app, &whole_bar());
            app.paste_passage(&at(0, 2, 0, 0), &passage, insert).unwrap();
            assert_eq!(read(&app, 2, 0), "C1 D1 E1 F1");
            assert_eq!(read(&app, 2, 1), "A2 B2");
            assert!(!read(&app, 3, 0).contains(|c: char| c.is_alphabetic()));
            assert!(!read(&app, 1, 1).contains(|c: char| c.is_alphabetic()));
            app.undo().unwrap();
            assert!(!read(&app, 2, 0).contains('C'));
            assert_eq!(read(&app, 2, 1), "");
        }
    }

    #[test]
    fn voices_keep_their_beats_when_pasted_mid_bar_over_a_barline() {
        let mut app = two_voices();
        // D E F, and B which starts a beat after D.
        let picked = [at(0, 0, 0, 1), at(0, 0, 0, 2), at(0, 0, 0, 3), at(0, 0, 1, 1)];
        let passage = copy(&app, &picked);
        app.paste_passage(&at(0, 0, 0, 2), &passage, false).unwrap();
        assert_eq!(read(&app, 0, 0), "C1 D1 D1 E1");
        assert_eq!(read(&app, 1, 0), "F1 -3");
        assert_eq!(read(&app, 0, 1), "A2 B1 B1");
        assert_eq!(read(&app, 1, 1), "B1 -3");
        let bars = &app.score().parts[0].staves[0].measures;
        assert!(!bars[0].voices[1][1].tie_start, "what was cut off is not tied to the paste");
        assert!(bars[0].voices[1][2].tie_start && bars[1].voices[1][0].tie_end);
    }

    #[test]
    fn unselected_beats_become_rests_and_bars_are_added_at_the_end() {
        let mut app = two_voices();
        let passage = copy(&app, &[at(0, 0, 0, 0), at(0, 0, 0, 2), at(0, 0, 1, 1)]);
        app.paste_passage(&at(0, 3, 0, 1), &passage, false).unwrap();
        assert_eq!(app.score().measure_count(), 5);
        assert_eq!(read(&app, 4, 0).chars().next(), Some('C'));
        assert_eq!(read(&app, 4, 0), "C1 -1 E1 -1");
        assert_eq!(read(&app, 4, 1), "-2 B2");
    }

    #[test]
    fn staves_stay_apart_and_missing_staves_are_refused() {
        let mut app = two_voices();
        app.add_staff_below(0, acorde_core::Clef::Bass).unwrap();
        app.engine_mut().score.parts[0].staves[1].measures[0].voices[0] =
            vec![note(Step::G, Duration::Whole)];
        let passage = copy(&app, &[at(0, 0, 0, 0), at(1, 0, 0, 0)]);
        app.paste_passage(&at(0, 1, 0, 0), &passage, false).unwrap();
        assert!(read(&app, 1, 0).starts_with("C1"));
        let below = &app.score().parts[0].staves[1].measures[1].voices[0];
        assert_eq!(below[0].pitches[0].step, Step::G);
        assert!(app.paste_passage(&at(1, 1, 0, 0), &passage, false).is_err());
    }

    /// Notes with everything the filter can take off, over two voices.
    fn marked() -> AppScore {
        let mut app = two_voices();
        for voice in 0..2 {
            let notes = &mut app.engine_mut().score.parts[0].staves[0].measures[0].voices[voice];
            notes[0].dynamic = Some(acorde_core::Dynamic::F);
            notes[0].articulations = vec![Articulation::Staccato, Articulation::Trill];
            notes[0].lyric = serde_json::from_value::<Lyric>(
                serde_json::json!({ "text": "la", "syllabic": "single" }),
            )
            .ok();
            notes[0].chord_symbol = serde_json::from_value(
                serde_json::json!({ "root": "C", "kind": "major", "bass": null }),
            )
            .ok();
            notes[0].fingering = Some(3);
            notes[0].technique_text = Some("pizz.".into());
            notes[0].tie_start = true;
            notes[1].tie_end = true;
            for mark in LINES {
                mark.set_start(&mut notes[0], true);
                mark.set_end(&mut notes[1], true);
            }
        }
        app
    }

    const LINES: [LineMark; 6] = [
        LineMark::Slur,
        LineMark::Hairpin(HairpinKind::Crescendo),
        LineMark::Ottava(OttavaKind::Va8),
        LineMark::Pedal,
        LineMark::TrillLine,
        LineMark::Glissando,
    ];

    /// The notes of a bar without what a paste is meant to change.
    fn plain(app: &AppScore, measure: usize, voice: usize) -> String {
        let mut notes = app.score().parts[0].staves[0].measures[measure].voices[voice].clone();
        notes.iter_mut().for_each(|n| n.id.clear());
        format!("{notes:?}")
    }

    #[test]
    fn everything_on_the_notes_comes_along() {
        for insert in [false, true] {
            let mut app = marked();
            let mut passage = copy(&app, &whole_bar());
            passage.trim_lines();
            app.paste_passage(&at(0, 2, 0, 0), &passage, insert).unwrap();
            for voice in 0..2 {
                assert_eq!(plain(&app, 2, voice), plain(&app, 0, voice));
            }
        }
        // Copy Bar and Paste Bar.
        let mut app = marked();
        let bar = app.copy_measure_json(0, 0, 0).unwrap();
        app.paste_measure_json(0, 0, 3, &bar).unwrap();
        for voice in 0..2 {
            assert_eq!(plain(&app, 3, voice), plain(&app, 0, voice));
        }
    }

    #[test]
    fn a_note_split_by_a_barline_keeps_its_marks() {
        let mut app = marked();
        let mut passage = copy(&app, &whole_bar());
        passage.trim_lines();
        app.paste_passage(&at(0, 1, 0, 0), &passage, false).unwrap();
        // Voice 2 (A2 B2) from beat 4, so A crosses the barline.
        app.paste_passage(&at(0, 1, 0, 3), &passage, false).unwrap();
        let bars = &app.score().parts[0].staves[0].measures;
        let (left, right) = (bars[1].voices[1].last().unwrap(), &bars[2].voices[1][0]);
        assert_eq!(left.lyric.as_ref().unwrap().text, "la");
        assert!(left.chord_symbol.is_some() && left.fingering == Some(3));
        assert!(left.slur_start && left.hairpin_start.is_some() && left.tie_start);
        assert!(right.tie_end && right.lyric.is_none() && right.dynamic.is_none());
        assert!(bars[2].voices[1][1].slur_end);
    }

    #[test]
    fn lines_to_notes_left_behind_are_not_copied() {
        let app = marked();
        for picked in [at(0, 0, 0, 0), at(0, 0, 0, 1)] {
            let mut passage = copy(&app, &[picked]);
            passage.trim_lines();
            let note = &passage.lines[0].notes[0];
            assert!(LINES.iter().all(|m| !m.starts_on(note) && !m.ends_on(note)));
            assert!(!note.tie_start && !note.tie_end);
        }
        // A hairpin may end in the other voice.
        let mut passage = copy(&app, &[at(0, 0, 0, 0), at(0, 0, 1, 1)]);
        passage.trim_lines();
        assert!(passage.lines[0].notes[0].hairpin_start.is_some());
        assert!(passage.lines[1].notes[0].hairpin_end);
        assert!(!passage.lines[0].notes[0].slur_start);
    }

    #[test]
    fn a_tuplet_is_never_cut() {
        let mut app = two_voices();
        app.paste_passage(&at(0, 1, 0, 0), &copy(&app, &whole_bar()), false).unwrap();
        app.set_tuplet_for_test(1);
        let passage = copy(&app, &whole_bar());
        let before = read(&app, 1, 0);
        // The passage ends inside the triplet of bar 2.
        let result = app.paste_passage(&at(0, 0, 0, 1), &passage, false);
        assert!(result.is_err());
        assert_eq!(read(&app, 1, 0), before);
    }

    impl AppScore {
        /// Make the bar three half notes in the time of two.
        fn set_tuplet_for_test(&mut self, measure: usize) {
            let mut half = note(Step::G, Duration::Half);
            half.tuplet = serde_json::from_value(
                serde_json::json!({ "actual_notes": 3, "normal_notes": 2 }),
            )
            .unwrap();
            self.engine_mut().score.parts[0].staves[0].measures[measure].voices[0] =
                vec![half.clone(), half.clone(), half];
        }
    }

    #[test]
    fn ripple_delete_covers_every_voice_and_leaves_nothing_behind() {
        let mut app = two_voices();
        let passage = copy(&app, &whole_bar());
        app.paste_passage(&at(0, 1, 0, 0), &passage, false).unwrap();
        app.remove_notes_ripple_cross_bar(&whole_bar()).unwrap();
        assert_eq!(read(&app, 0, 0), "C1 D1 E1 F1");
        assert_eq!(read(&app, 0, 1), "A2 B2");
        assert_eq!(read(&app, 1, 0), "-4");
        assert_eq!(read(&app, 1, 1), "");
        app.undo().unwrap();
        assert_eq!(read(&app, 1, 1), "A2 B2");
    }

    #[test]
    fn a_lower_voice_paste_leaves_later_bars_where_they_are() {
        let mut app = two_voices();
        app.engine_mut().score.parts[0].staves[0].measures[3].voices[1] =
            vec![note(Step::G, Duration::Whole)];
        app.paste_notes_overwrite(&at(0, 1, 1, 0), vec![note(Step::E, Duration::Half)]).unwrap();
        assert_eq!(read(&app, 1, 1), "E2 -2");
        assert_eq!(read(&app, 2, 1), "");
        assert_eq!(read(&app, 3, 1), "G4");
    }
}
