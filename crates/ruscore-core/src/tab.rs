//! Tablature: tunings, fret positions, and keeping a tab staff in step with its notation staff.
//!
//! Strings are numbered from the lowest one (string 1), in the same order as
//! [`TablatureConfig::tuning_midi`]. The page draws the lowest string at the bottom, so
//! [`flip_strings_for_display`] renumbers a copy for the renderer.
//!
//! A notation staff directly above a tab staff in the same instrument is *linked* to it while
//! both hold the same notes. That is worked out from the notes instead of being stored, so it
//! survives saving, loading, and undo. [`follow_up_commands`] keeps linked staves equal after an
//! edit to either one.

use crate::editing::build_paste_voice_cmd;
use acorde_core::*;
use std::collections::HashMap;

pub const MAX_FRET: u8 = 24;
pub const MAX_CAPO: u8 = 12;
/// Searching every chord shape gets slow beyond this many strings.
const MAX_SEARCH_STRINGS: usize = 12;

/// How an instrument with strings is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabLayout {
    #[default]
    Notation,
    Tab,
    Both,
}

/// Open strings of an instrument.
#[derive(Debug, PartialEq, Eq)]
pub struct Tuning {
    pub name: &'static str,
    /// Sounding MIDI pitch of each open string, lowest string first.
    pub strings: &'static [i16],
}

const fn tuning(name: &'static str, strings: &'static [i16]) -> Tuning {
    Tuning { name, strings }
}

pub const GUITAR_TUNINGS: &[Tuning] = &[
    tuning("Standard (E A D G B E)", &[40, 45, 50, 55, 59, 64]),
    tuning("Drop D (D A D G B E)", &[38, 45, 50, 55, 59, 64]),
    tuning("Half step down", &[39, 44, 49, 54, 58, 63]),
    tuning("Whole step down", &[38, 43, 48, 53, 57, 62]),
    tuning("Drop C (C G C F A D)", &[36, 43, 48, 53, 57, 62]),
    tuning("DADGAD", &[38, 45, 50, 55, 57, 62]),
    tuning("Open D (D A D F# A D)", &[38, 45, 50, 54, 57, 62]),
    tuning("Open G (D G D G B D)", &[38, 43, 50, 55, 59, 62]),
    tuning("7-string (B E A D G B E)", &[35, 40, 45, 50, 55, 59, 64]),
];

pub const BASS_TUNINGS: &[Tuning] = &[
    tuning("Standard (E A D G)", &[28, 33, 38, 43]),
    tuning("Drop D (D A D G)", &[26, 33, 38, 43]),
    tuning("5-string (B E A D G)", &[23, 28, 33, 38, 43]),
    tuning("6-string (B E A D G C)", &[23, 28, 33, 38, 43, 48]),
];

pub const UKULELE_TUNINGS: &[Tuning] = &[
    tuning("Standard (G C E A)", &[67, 60, 64, 69]),
    tuning("Low G (G C E A)", &[55, 60, 64, 69]),
    tuning("Baritone (D G B E)", &[50, 55, 59, 64]),
];

/// Tunings offered for a built-in instrument; empty when it has no tablature.
pub fn tunings_for(preset_id: &str) -> &'static [Tuning] {
    match preset_id {
        "classical-guitar" | "acoustic-guitar" | "electric-guitar" => GUITAR_TUNINGS,
        "bass-guitar" => BASS_TUNINGS,
        "ukulele" => UKULELE_TUNINGS,
        _ => &[],
    }
}

/// Tunings that suit an existing part, judged by its sound and the staff's string count.
pub fn tunings_for_part(part: &Part) -> &'static [Tuning] {
    match part.midi_program {
        32..=39 => BASS_TUNINGS,
        24 if part.name.to_lowercase().contains("uku") => UKULELE_TUNINGS,
        _ => GUITAR_TUNINGS,
    }
}

/// Whether a part plays a fretted instrument, judged by its sound and name.
pub fn is_fretted_part(part: &Part) -> bool {
    let name = part.name.to_lowercase();
    matches!(part.midi_program, 24..=39 | 105)
        || ["guitar", "ukulele", "banjo"].iter().any(|n| name.contains(n))
}

/// Tablature settings chosen for an instrument about to be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabOptions {
    pub layout: TabLayout,
    pub tuning: &'static Tuning,
    pub capo: u8,
}

impl TabOptions {
    /// Plain notation in the usual tuning, or `None` for instruments without tablature.
    pub fn for_preset(preset_id: &str) -> Option<Self> {
        tunings_for(preset_id).first().map(|tuning| Self {
            layout: TabLayout::Notation,
            tuning,
            capo: 0,
        })
    }

    pub fn config(&self) -> TablatureConfig {
        tab_config(self.tuning.strings, self.capo)
    }
}

pub fn tab_config(strings: &[i16], capo: u8) -> TablatureConfig {
    TablatureConfig {
        lines: strings.len() as u8,
        tuning_midi: strings.to_vec(),
        capo: capo.min(MAX_CAPO),
    }
}

pub fn is_tab_staff(staff: &Staff) -> bool {
    staff.tablature.is_some()
}

pub(crate) fn has_tab(score: &Score) -> bool {
    score.parts.iter().flat_map(|p| &p.staves).any(is_tab_staff)
}

/// Tuning in force at `measure`, allowing for a change of tuning on the way.
pub fn config_at(staff: &Staff, measure: usize) -> Option<&TablatureConfig> {
    let base = staff.tablature.as_ref()?;
    staff
        .measures
        .iter()
        .take(measure.saturating_add(1))
        .rev()
        .find_map(|m| m.tablature_change.as_ref())
        .or(Some(base))
}

/// Note name of an open string, such as "E2".
pub fn string_name(midi: i16) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
    ];
    let class = usize::from(midi.rem_euclid(12).unsigned_abs());
    format!("{}{}", NAMES[class], midi.div_euclid(12) - 1)
}

/// A tab staff's tuning and transposition: converts between frets and written pitches.
#[derive(Debug, Clone, Copy)]
pub struct Fretboard<'a> {
    config: &'a TablatureConfig,
    transpose: i16,
}

impl<'a> Fretboard<'a> {
    pub fn at(staff: &'a Staff, measure: usize) -> Option<Self> {
        Some(Self {
            config: config_at(staff, measure)?,
            transpose: i16::from(staff.transpose_semitones),
        })
    }

    pub fn strings(&self) -> u8 {
        self.config.lines
    }

    /// Written MIDI pitch at the nut (or capo) of `string`.
    fn open(&self, string: u8) -> Option<i16> {
        let index = usize::from(string.checked_sub(1)?);
        let open = *self.config.tuning_midi.get(index)?;
        Some(open + i16::from(self.config.capo) - self.transpose)
    }

    fn fret_of(&self, pitch: &Pitch, string: u8) -> Option<u8> {
        let fret = u8::try_from(pitch.to_midi() - self.open(string)?).ok()?;
        (fret <= MAX_FRET).then_some(fret)
    }

    fn sounds(&self, position: &TabPosition, pitch: &Pitch) -> bool {
        self.fret_of(pitch, position.string) == Some(position.fret)
    }

    /// Written pitch at a string and fret.
    pub fn pitch(&self, string: u8, fret: u8, prefer_flat: bool) -> Option<Pitch> {
        if fret > MAX_FRET {
            return None;
        }
        let midi = u8::try_from(self.open(string)? + i16::from(fret)).ok()?;
        (midi <= 127).then(|| Pitch::from_midi(midi, prefer_flat))
    }

    fn is_fretted(&self, note: &Note) -> bool {
        let positions = positions(note);
        positions.len() == note.pitches.len()
            && note.tab_position.as_ref() == positions.first()
            && positions
                .iter()
                .enumerate()
                .zip(&note.pitches)
                .all(|((i, pos), pitch)| {
                    self.sounds(pos, pitch)
                        && positions[..i].iter().all(|p| p.string != pos.string)
                })
    }

    /// Choose a string and fret for every pitch, or `None` when they cannot be played together.
    ///
    /// Positions in `hints` that still sound the right pitch are kept, and their strings are
    /// preferred otherwise. Apart from that, low frets near `hand` win.
    fn arrange(
        &self,
        pitches: &[Pitch],
        hints: &[TabPosition],
        hand: Option<u8>,
    ) -> Option<Vec<TabPosition>> {
        let strings = usize::from(self.config.lines).min(self.config.tuning_midi.len());
        if pitches.is_empty() || pitches.len() > strings || strings > MAX_SEARCH_STRINGS {
            return None;
        }
        let playable: Vec<Vec<TabPosition>> = pitches
            .iter()
            .map(|pitch| {
                (1..=strings as u8)
                    .filter_map(|string| {
                        let fret = self.fret_of(pitch, string)?;
                        Some(TabPosition { string, fret })
                    })
                    .collect()
            })
            .collect();
        let kept: Vec<Vec<TabPosition>> = playable
            .iter()
            .map(|options| {
                let same: Vec<_> = options.iter().filter(|o| hints.contains(o)).cloned().collect();
                if same.is_empty() {
                    options.clone()
                } else {
                    same
                }
            })
            .collect();
        let cost = |shape: &[TabPosition]| -> i32 {
            let mut total = 0;
            let fretted: Vec<i32> = shape
                .iter()
                .filter(|p| p.fret > 0)
                .map(|p| i32::from(p.fret))
                .collect();
            for p in shape {
                total += 2 * i32::from(p.fret);
                if !hints.is_empty() && hints.iter().all(|h| h.string != p.string) {
                    total += 12;
                }
            }
            if let Some(hand) = hand {
                total += fretted.iter().map(|f| (f - i32::from(hand)).abs()).sum::<i32>();
            }
            if let (Some(low), Some(high)) = (fretted.iter().min(), fretted.iter().max()) {
                total += 10 * (high - low - 3).max(0);
            }
            total
        };
        search(&kept, &cost).or_else(|| search(&playable, &cost))
    }
}

/// Cheapest way to take one option from every list without using a string twice.
fn search(
    options: &[Vec<TabPosition>],
    cost: &dyn Fn(&[TabPosition]) -> i32,
) -> Option<Vec<TabPosition>> {
    fn step(
        options: &[Vec<TabPosition>],
        cost: &dyn Fn(&[TabPosition]) -> i32,
        shape: &mut Vec<TabPosition>,
        best: &mut Option<(i32, Vec<TabPosition>)>,
    ) {
        // Adding a string never makes a shape cheaper, so a costlier start can be dropped.
        let so_far = cost(shape);
        if best.as_ref().is_some_and(|(c, _)| so_far >= *c) {
            return;
        }
        let Some(choices) = options.get(shape.len()) else {
            *best = Some((so_far, shape.clone()));
            return;
        };
        for choice in choices {
            if shape.iter().all(|p| p.string != choice.string) {
                shape.push(choice.clone());
                step(options, cost, shape, best);
                shape.pop();
            }
        }
    }
    let mut best = None;
    step(options, cost, &mut Vec::new(), &mut best);
    best.map(|(_, shape)| shape)
}

/// Fret positions of a note, one per pitch.
pub fn positions(note: &Note) -> &[TabPosition] {
    if note.tab_positions.is_empty() {
        note.tab_position.as_slice()
    } else {
        &note.tab_positions
    }
}

fn set_positions(note: &mut Note, positions: Vec<TabPosition>) {
    note.tab_position = positions.first().cloned();
    note.tab_positions = positions;
}

/// Give every note of a tab voice playable positions. Returns `None` when nothing changed.
///
/// `before` is the same voice before the edit; its strings are kept where possible.
fn fret_voice(voice: &[Note], board: Fretboard, before: Option<&[Note]>) -> Option<Vec<Note>> {
    let mut out: Option<Vec<Note>> = None;
    let mut hand = None;
    for (i, note) in voice.iter().enumerate() {
        let needs = !note.is_rest && !note.is_unpitched && !note.pitches.is_empty();
        let mut current = positions(note).to_vec();
        if needs && !board.is_fretted(note) {
            let mut hints = current.clone();
            if hints.is_empty() {
                let earlier = before.and_then(|b| b.get(i));
                hints = earlier.map(|n| positions(n).to_vec()).unwrap_or_default();
            }
            if note.tie_end {
                if let Some(held) = i.checked_sub(1) {
                    let held = out.as_deref().unwrap_or(voice).get(held);
                    hints.extend(held.map(|n| positions(n).to_vec()).unwrap_or_default());
                }
            }
            current = board
                .arrange(&note.pitches, &hints, hand)
                .unwrap_or_default();
        } else if !needs {
            current.clear();
        }
        if current != positions(note) || note.tab_position.as_ref() != current.first() {
            set_positions(&mut out.get_or_insert_with(|| voice.to_vec())[i], current.clone());
        }
        hand = current.iter().map(|p| p.fret).filter(|f| *f > 0).min().or(hand);
    }
    out
}

/// Whether two notes sound the same, whatever markings they carry.
fn same_music(a: &Note, b: &Note) -> bool {
    a.is_rest == b.is_rest
        && a.duration == b.duration
        && a.dot_count == b.dot_count
        && a.tuplet == b.tuplet
        && a.is_grace == b.is_grace
        && (a.is_rest
            || (a.pitches == b.pitches && a.tie_start == b.tie_start && a.tie_end == b.tie_end))
}

fn same_voice(a: &[Note], b: &[Note]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_music(a, b))
}

fn same_notes(a: &Staff, b: &Staff) -> bool {
    a.measures.len() == b.measures.len()
        && a.measures.iter().zip(&b.measures).all(|(a, b)| {
            a.voices.len() == b.voices.len()
                && a.voices.iter().zip(&b.voices).all(|(a, b)| same_voice(a, b))
        })
}

fn is_linked_pair(part: &Part, notation: usize) -> bool {
    let (Some(upper), Some(lower)) = (part.staves.get(notation), part.staves.get(notation + 1))
    else {
        return false;
    };
    !is_tab_staff(upper)
        && is_tab_staff(lower)
        && upper.transpose_semitones == lower.transpose_semitones
        && same_notes(upper, lower)
}

/// Staff index of each notation staff that is linked to the tab staff below it.
pub fn linked_pairs(part: &Part) -> Vec<usize> {
    (0..part.staves.len())
        .filter(|s| is_linked_pair(part, *s))
        .collect()
}

/// The staff showing the same notes as `staff`, if it is half of a linked pair.
pub fn linked_partner(part: &Part, staff: usize) -> Option<usize> {
    if is_linked_pair(part, staff) {
        return Some(staff + 1);
    }
    staff.checked_sub(1).filter(|above| is_linked_pair(part, *above))
}

/// Whether playing this staff would only double the notation staff above it.
pub fn is_doubled_tab(part: &Part, staff: usize) -> bool {
    staff.checked_sub(1).is_some_and(|above| is_linked_pair(part, above))
}

/// A tab staff shows rhythm unless the notation above it already does.
pub(crate) fn rhythm_display(part: &Part, staff: usize) -> TablatureRhythmDisplay {
    if is_doubled_tab(part, staff) {
        TablatureRhythmDisplay::FretOnly
    } else {
        TablatureRhythmDisplay::Stems
    }
}

/// Copy of `score` in which linked tab staves are silent, for playback and MIDI.
pub fn without_doubled_tabs(score: &Score) -> std::borrow::Cow<'_, Score> {
    let mut out = std::borrow::Cow::Borrowed(score);
    for (p, part) in score.parts.iter().enumerate() {
        for notation in linked_pairs(part) {
            for measure in &mut out.to_mut().parts[p].staves[notation + 1].measures {
                for note in measure.voices.iter_mut().flatten() {
                    let mut rest = Note::rest(note.duration.clone());
                    rest.dot_count = note.dot_count;
                    rest.tuplet = note.tuplet.clone();
                    rest.is_grace = note.is_grace;
                    *note = rest;
                }
            }
        }
    }
    out
}

/// `source` rewritten for the other staff of a pair.
///
/// `own` is the note already there: it keeps its identity, markings, and fret positions and only
/// takes over the music.
fn mirrored_note(source: &Note, own: Option<&Note>) -> Note {
    let mut note = own
        .filter(|own| own.is_rest == source.is_rest)
        .cloned()
        .unwrap_or_else(|| {
            let mut fresh = Note::rest(source.duration.clone());
            fresh.is_rest = source.is_rest;
            fresh.hidden = source.hidden;
            fresh.slur_start = source.slur_start;
            fresh.slur_end = source.slur_end;
            fresh
        });
    if note.pitches != source.pitches {
        note.pitches = source.pitches.clone();
        note.pitch_accidentals = source.pitch_accidentals.clone();
        note.pitch_parentheses = source.pitch_parentheses.clone();
        note.pitch_fingerings = source.pitch_fingerings.clone();
    }
    note.duration = source.duration.clone();
    note.dot_count = source.dot_count;
    note.tie_start = source.tie_start;
    note.tie_end = source.tie_end;
    note.pitch_tie_starts = source.pitch_tie_starts.clone();
    note.pitch_tie_ends = source.pitch_tie_ends.clone();
    note.beam = source.beam;
    note.explicit_unbeamed = source.explicit_unbeamed;
    note.tuplet = source.tuplet.clone();
    note.tuplet_boundary = source.tuplet_boundary;
    note.is_grace = source.is_grace;
    note.grace_slash = source.grace_slash;
    note
}

fn starts(voice: &[Note]) -> impl Iterator<Item = (f64, &Note)> {
    voice.iter().scan(0.0, |beat, note| {
        let start = *beat;
        *beat += note.beats();
        Some((start, note))
    })
}

/// Voices (by bar and voice number) that make `target` play what `source` plays.
///
/// `before` holds both staves as they were before the edit.
fn mirror_staff(
    source: &Staff,
    target: &Staff,
    before: (&Staff, &Staff),
) -> Vec<(usize, usize, Vec<Note>)> {
    // Which target note stood for each source note before the edit.
    let mut partners: HashMap<&str, &Note> = HashMap::new();
    for (a, b) in before.0.measures.iter().zip(&before.1.measures) {
        for (a, b) in a.voices.iter().zip(&b.voices) {
            partners.extend(a.iter().map(|n| n.id.as_str()).zip(b));
        }
    }
    let mut changed = Vec::new();
    for (m, (from, to)) in source.measures.iter().zip(&target.measures).enumerate() {
        for (v, (from, to)) in from.voices.iter().zip(&to.voices).enumerate() {
            if same_voice(from, to) {
                continue;
            }
            let claimed: Vec<&str> = from
                .iter()
                .filter_map(|n| partners.get(n.id.as_str()))
                .map(|n| n.id.as_str())
                .collect();
            let notes = starts(from)
                .map(|(beat, note)| {
                    let own = partners.get(note.id.as_str()).copied().or_else(|| {
                        starts(to)
                            .find(|(b, n)| {
                                (b - beat).abs() < 1e-6 && !claimed.contains(&n.id.as_str())
                            })
                            .map(|(_, n)| n)
                    });
                    mirrored_note(note, own)
                })
                .collect();
            changed.push((m, v, notes));
        }
    }
    changed
}

/// Extra commands an edit needs so that linked staves stay equal and every tab note has a fret.
///
/// `after` is the score with the edit already applied. Both staves of a pair changing in
/// different ways is settled in favour of the notation.
pub(crate) fn follow_up_commands(before: &Score, after: &Score) -> Result<Vec<Command>, Error> {
    let mut commands = Vec::new();
    if !has_tab(after) {
        return Ok(commands);
    }
    let same_shape = before.parts.len() == after.parts.len()
        && before
            .parts
            .iter()
            .zip(&after.parts)
            .all(|(a, b)| a.staves.len() == b.staves.len());
    for (p, part) in after.parts.iter().enumerate() {
        let old_part = same_shape.then(|| &before.parts[p]);
        // Rewritten voices, by staff, bar, and voice.
        let mut changes: HashMap<(usize, usize, usize), Vec<Note>> = HashMap::new();
        let old_pairs = old_part.map(|old| (old, linked_pairs(old)));
        for (old, notation) in old_pairs
            .into_iter()
            .flat_map(|(old, pairs)| pairs.into_iter().map(move |s| (old, s)))
        {
            let tab = notation + 1;
            let (upper, lower) = (&part.staves[notation], &part.staves[tab]);
            if !is_tab_staff(lower) || is_tab_staff(upper) || same_notes(upper, lower) {
                continue;
            }
            let (old_upper, old_lower) = (&old.staves[notation], &old.staves[tab]);
            let from_notation = !same_notes(old_upper, upper);
            let (target, rewritten) = if from_notation {
                (tab, mirror_staff(upper, lower, (old_upper, old_lower)))
            } else {
                (notation, mirror_staff(lower, upper, (old_lower, old_upper)))
            };
            for (m, v, notes) in rewritten {
                changes.insert((target, m, v), notes);
            }
        }
        for (s, staff) in part.staves.iter().enumerate() {
            for (m, measure) in staff.measures.iter().enumerate() {
                let board = Fretboard::at(staff, m);
                for (v, voice) in measure.voices.iter().enumerate() {
                    let change = changes.remove(&(s, m, v));
                    let current = change.as_deref().unwrap_or(voice);
                    let old_voice = old_part
                        .and_then(|o| o.staves[s].measures.get(m))
                        .map(|old| old.voices[v].as_slice());
                    let fretted = board.and_then(|board| fret_voice(current, board, old_voice));
                    if let Some(notes) = fretted.or(change) {
                        commands.push(build_paste_voice_cmd(p, s, m, v, notes)?);
                    }
                }
            }
        }
    }
    Ok(commands)
}

/// Presentation of a tab staff. Rhythm is only drawn when no notation staff shows it.
pub fn tab_presentation(lines: u8, show_rhythm: bool) -> StaffPresentation {
    let mut presentation = StaffPresentation::default();
    presentation.kind = StaffKind::Tablature;
    presentation.lines = lines;
    presentation.tablature_rhythm_display = if show_rhythm {
        TablatureRhythmDisplay::Stems
    } else {
        TablatureRhythmDisplay::FretOnly
    };
    presentation
}

/// Commands turning a staff into tablature.
pub(crate) fn tab_staff_commands(
    part_index: usize,
    staff_index: usize,
    config: TablatureConfig,
    show_rhythm: bool,
) -> Vec<Command> {
    let presentation = tab_presentation(config.lines, show_rhythm);
    vec![
        Command::SetTablatureConfig(SetTablatureConfigCmd {
            part_index,
            staff_index,
            config: Some(config),
        }),
        Command::SetStaffPresentation(SetStaffPresentationCmd {
            part_index,
            staff_index,
            presentation,
        }),
    ]
}

/// Whether [`add_tab_staff_command`] can give this part a linked tab staff.
///
/// The engine only appends staves, and a pair must be neighbours, so the notation staff has to
/// be the last one.
pub fn can_add_tab_staff(part: &Part) -> bool {
    !crate::percussion::is_kit_part(part)
        && part
            .staves
            .last()
            .is_some_and(|s| !is_tab_staff(s) && s.clef != Clef::Percussion)
}

/// Undoable command adding a tab staff below an instrument's notation, showing the same notes.
pub fn add_tab_staff_command(
    score: &Score,
    part_index: usize,
    config: TablatureConfig,
) -> Result<Command, Error> {
    let part = score
        .parts
        .get(part_index)
        .ok_or(Error::PartNotFound(part_index))?;
    if !can_add_tab_staff(part) {
        return Err(Error::InvalidCommand(
            "this instrument cannot have another tablature staff".into(),
        ));
    }
    let staff_index = part.staves.len();
    let notation = &part.staves[staff_index - 1];
    let mut commands = vec![Command::AddStaff(AddStaffCmd {
        part_index,
        clef: notation.clef.clone(),
    })];
    if notation.transpose_semitones != 0 {
        commands.push(Command::SetTranspose(SetTransposeCmd {
            part_index,
            staff_index,
            semitones: notation.transpose_semitones,
        }));
    }
    let board = Fretboard {
        config: &config,
        transpose: i16::from(notation.transpose_semitones),
    };
    let mut pastes = Vec::new();
    for (m, measure) in notation.measures.iter().enumerate() {
        for (v, voice) in measure.voices.iter().enumerate() {
            let copy: Vec<Note> = voice.iter().map(|n| mirrored_note(n, None)).collect();
            let copy = fret_voice(&copy, board, None).unwrap_or(copy);
            pastes.push(build_paste_voice_cmd(part_index, staff_index, m, v, copy)?);
        }
    }
    commands.extend(tab_staff_commands(part_index, staff_index, config.clone(), false));
    commands.extend(pastes);
    Ok(Command::Batch(BatchCmd {
        commands,
        label: Some("Add Tablature Staff".to_string()),
    }))
}

/// Undoable command changing the tuning or capo of a tab staff.
///
/// Notes keep their pitch; their frets are worked out again when the command is applied.
pub fn set_tuning_command(
    score: &Score,
    part_index: usize,
    staff_index: usize,
    config: TablatureConfig,
) -> Option<Command> {
    let staff = score.parts.get(part_index)?.staves.get(staff_index)?;
    staff.tablature.as_ref()?;
    let mut presentation = staff.presentation.clone();
    presentation.lines = config.lines;
    Some(Command::Batch(BatchCmd {
        commands: vec![
            Command::SetTablatureConfig(SetTablatureConfigCmd {
                part_index,
                staff_index,
                config: Some(config),
            }),
            Command::SetStaffPresentation(SetStaffPresentationCmd {
                part_index,
                staff_index,
                presentation,
            }),
        ],
        label: Some("Set Tuning".to_string()),
    }))
}

/// Rebuild a chord from pitches and positions, in ascending pitch order.
fn with_frets(note: &Note, mut frets: Vec<(Pitch, TabPosition)>) -> Note {
    frets.sort_by_key(|(pitch, pos)| (pitch.to_midi(), pos.string));
    let (pitches, positions): (Vec<_>, Vec<_>) = frets.into_iter().unzip();
    let mut out = note.clone();
    if out.pitches.len() != pitches.len() {
        // These lists hold one entry per pitch and no longer line up.
        out.pitch_tie_starts.clear();
        out.pitch_tie_ends.clear();
        out.pitch_incoming_partial_ties.clear();
        out.pitch_tie_sources.clear();
        out.pitch_fingerings.clear();
    }
    out.pitch_accidentals.clear();
    out.pitch_parentheses.clear();
    out.pitches = pitches;
    set_positions(&mut out, positions);
    out
}

fn frets_except(note: &Note, string: u8) -> Vec<(Pitch, TabPosition)> {
    note.pitches
        .iter()
        .cloned()
        .zip(positions(note).iter().cloned())
        .filter(|(_, pos)| pos.string != string)
        .collect()
}

/// The note with `fret` on `string`, replacing what that string played and keeping the others.
pub fn with_fret(
    note: &Note,
    board: Fretboard,
    string: u8,
    fret: u8,
    prefer_flat: bool,
) -> Option<Note> {
    let pitch = board.pitch(string, fret, prefer_flat)?;
    let mut frets = if note.is_rest {
        Vec::new()
    } else {
        frets_except(note, string)
    };
    frets.push((pitch, TabPosition { string, fret }));
    let mut base = note.clone();
    if note.is_rest {
        base = Note::new(frets[0].0.clone(), note.duration.clone());
        base.dot_count = note.dot_count;
        base.tuplet = note.tuplet.clone();
    }
    Some(with_frets(&base, frets))
}

/// The chord without the note on `string`; `None` when it does not sound, or sounds alone.
pub fn without_string(note: &Note, string: u8) -> Option<Note> {
    let frets = frets_except(note, string);
    (!frets.is_empty() && frets.len() < note.pitches.len()).then(|| with_frets(note, frets))
}

/// The same pitches with the one on `string` played on the next string up or down instead.
pub fn moved_to_string(note: &Note, board: Fretboard, string: u8, up: bool) -> Option<Note> {
    let target = if up { string + 1 } else { string.checked_sub(1)? };
    let mut moved = positions(note).to_vec();
    if moved.iter().any(|p| p.string == target) {
        return None;
    }
    let index = moved.iter().position(|p| p.string == string)?;
    let fret = board.fret_of(note.pitches.get(index)?, target)?;
    moved[index] = TabPosition {
        string: target,
        fret,
    };
    let mut out = note.clone();
    set_positions(&mut out, moved);
    Some(out)
}

/// Fret played on `string`, if any.
pub fn fret_on(note: &Note, string: u8) -> Option<u8> {
    positions(note)
        .iter()
        .find(|p| p.string == string)
        .map(|p| p.fret)
}

/// Renumber strings from the top line down, the order the page renderer expects.
pub(crate) fn flip_strings_for_display(score: &mut Score) {
    for staff in score.parts.iter_mut().flat_map(|p| &mut p.staves) {
        if let Some(config) = &mut staff.tablature {
            let lines = config.lines;
            config.tuning_midi.reverse();
            flip_strings(staff, lines);
        }
    }
}

fn flip_strings(staff: &mut Staff, lines: u8) {
    for measure in &mut staff.measures {
        if let Some(change) = &mut measure.tablature_change {
            change.tuning_midi.reverse();
        }
        for note in measure.voices.iter_mut().flatten() {
            let flipped = positions(note)
                .iter()
                .map(|p| TabPosition {
                    string: (lines + 1).saturating_sub(p.string),
                    fret: p.fret,
                })
                .collect();
            set_positions(note, flipped);
        }
    }
}

fn fallback_tuning(lines: u8) -> Option<&'static [i16]> {
    let count = usize::from(lines);
    let known = match lines {
        4 | 5 => BASS_TUNINGS,
        _ => GUITAR_TUNINGS,
    };
    known.iter().map(|t| t.strings).find(|s| s.len() == count)
}

/// Turn a tab staff back into plain notation.
pub(crate) fn to_notation(staff: &mut Staff) {
    staff.tablature = None;
    staff.presentation = Staff::new(staff.clef.clone()).presentation;
    for measure in &mut staff.measures {
        measure.tablature_change = None;
        for note in measure.voices.iter_mut().flatten() {
            set_positions(note, Vec::new());
        }
    }
}

/// Repair tablature read from a file: missing tunings, impossible positions, and frets that
/// disagree with the note. Such positions would stop the whole page from being drawn.
pub(crate) fn normalize_tablature(score: &mut Score) {
    for part in &mut score.parts {
        for s in 0..part.staves.len() {
            let staff = &mut part.staves[s];
            let Some(config) = &mut staff.tablature else {
                if staff.presentation.kind == StaffKind::Tablature {
                    staff.presentation.kind = StaffKind::Standard;
                }
                continue;
            };
            config.lines = config.lines.clamp(1, 64);
            let lines = config.lines;
            if config.tuning_midi.len() != usize::from(lines) {
                if let Some(strings) = fallback_tuning(lines) {
                    let numbered_from_top = config.tuning_midi.is_empty();
                    config.tuning_midi = strings.to_vec();
                    if numbered_from_top {
                        flip_strings(staff, lines);
                    }
                }
            }
            staff.presentation.kind = StaffKind::Tablature;
            staff.presentation.lines = lines;
            staff.presentation.line_distance = 1.0;
            for m in 0..staff.measures.len() {
                for v in 0..staff.measures[m].voices.len() {
                    let voice = &staff.measures[m].voices[v];
                    let fretted = Fretboard::at(staff, m)
                        .and_then(|board| fret_voice(voice, board, None));
                    if let Some(notes) = fretted {
                        staff.measures[m].voices[v] = notes;
                    }
                }
            }
        }
        for s in 0..part.staves.len() {
            if is_tab_staff(&part.staves[s]) {
                part.staves[s].presentation.tablature_rhythm_display = rhythm_display(part, s);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruments::{add_instrument_with_tab_command, preset};
    use crate::{engraved_score, normalize_loaded_score, AppScore};

    fn app(id: &str, layout: TabLayout) -> AppScore {
        let mut app = AppScore::new_with_score(Score::new("Tab", 100, 4, 4, 0, 3));
        let mut options = TabOptions::for_preset(id).unwrap();
        options.layout = layout;
        let cmd = add_instrument_with_tab_command(app.score(), preset(id).unwrap(), Some(options));
        app.apply(cmd).unwrap();
        app.apply(Command::DeletePart(DeletePartCmd { part_index: 0 }))
            .unwrap();
        app
    }

    fn quarter(midi: u8) -> Note {
        Note::new(Pitch::from_midi(midi, false), Duration::Quarter)
    }

    fn at(staff: usize, measure: usize, note: usize) -> NoteAddr {
        NoteAddr {
            part: 0,
            staff,
            measure,
            voice: 0,
            note,
        }
    }

    fn write(app: &mut AppScore, staff: usize, midi: &[u8]) {
        for (i, midi) in midi.iter().enumerate() {
            app.overwrite_note_at(&at(staff, i / 4, i % 4), quarter(*midi))
                .unwrap();
        }
    }

    fn frets(app: &AppScore, staff: usize, measure: usize) -> Vec<Vec<(u8, u8)>> {
        app.score().parts[0].staves[staff].measures[measure].voices[0]
            .iter()
            .map(|n| positions(n).iter().map(|p| (p.string, p.fret)).collect())
            .collect()
    }

    fn midi(app: &AppScore, staff: usize, measure: usize) -> Vec<Vec<i16>> {
        app.score().parts[0].staves[staff].measures[measure].voices[0]
            .iter()
            .map(|n| n.pitches.iter().map(Pitch::to_midi).collect())
            .collect()
    }

    fn assert_linked(app: &AppScore) {
        assert_eq!(linked_pairs(&app.score().parts[0]), [0]);
        assert!(validate(app.score()).errors.is_empty());
    }

    #[test]
    fn notes_written_as_notation_appear_as_frets() {
        let mut app = app("acoustic-guitar", TabLayout::Both);
        assert_linked(&app);
        write(&mut app, 0, &[40, 48, 64, 67]);
        assert_linked(&app);
        // Low E open, C on the A string, high E open and third fret.
        assert_eq!(
            frets(&app, 1, 0),
            [vec![(1, 0)], vec![(2, 3)], vec![(6, 0)], vec![(6, 3)]]
        );
        assert!(app.score().parts[0].staves[0].measures[0].voices[0][0]
            .tab_position
            .is_none());
        app.undo().unwrap();
        assert_eq!(frets(&app, 1, 0)[3], []);
        assert_linked(&app);
        app.redo().unwrap();
        assert_eq!(frets(&app, 1, 0)[3], [(6, 3)]);
    }

    #[test]
    fn chords_use_one_string_per_note() {
        let mut app = app("electric-guitar", TabLayout::Tab);
        // Open C major, then a chord no guitar can play.
        let mut chord = quarter(48);
        chord.pitches = [48, 52, 55, 60, 64].map(|m| Pitch::from_midi(m, false)).to_vec();
        app.overwrite_note_at(&at(0, 0, 0), chord.clone()).unwrap();
        assert_eq!(
            frets(&app, 0, 0)[0],
            [(2, 3), (3, 2), (4, 0), (5, 1), (6, 0)]
        );
        chord.pitches = [40, 41, 42].map(|m| Pitch::from_midi(m, false)).to_vec();
        app.overwrite_note_at(&at(0, 1, 0), chord).unwrap();
        assert_eq!(frets(&app, 0, 1)[0], []);
        assert!(validate(app.score()).errors.is_empty());
    }

    #[test]
    fn bass_frets_follow_the_octave_transposition() {
        let mut app = app("bass-guitar", TabLayout::Both);
        // Written E2 sounds as the bass's open low string.
        write(&mut app, 0, &[40, 43]);
        assert_eq!(frets(&app, 1, 0)[..2], [vec![(1, 0)], vec![(1, 3)]]);
    }

    #[test]
    fn editing_the_tab_staff_updates_the_notation() {
        let mut app = app("acoustic-guitar", TabLayout::Both);
        write(&mut app, 0, &[60, 62, 64, 65, 67]);
        app.set_dynamic(&at(0, 0, 1), Some(Dynamic::F)).unwrap();
        app.set_fret(&at(1, 0, 1), 6, 5).unwrap();
        assert_eq!(midi(&app, 0, 0)[1], [62, 69]);
        assert_linked(&app);
        let notation = &app.score().parts[0].staves[0].measures[0].voices[0][1];
        assert_eq!(notation.dynamic, Some(Dynamic::F));

        app.remove_string(&at(1, 0, 1), 6).unwrap();
        assert_eq!(midi(&app, 0, 0)[1], [62]);
        let string = frets(&app, 1, 0)[1][0].0;
        app.remove_string(&at(1, 0, 1), string).unwrap();
        assert!(app.score().parts[0].staves[0].measures[0].voices[0][1].is_rest);
        assert_linked(&app);
    }

    #[test]
    fn chosen_strings_survive_other_edits() {
        let mut app = app("acoustic-guitar", TabLayout::Both);
        write(&mut app, 0, &[64, 64, 67, 60]);
        // Play the first E on the B string instead.
        app.move_to_string(&at(1, 0, 0), 6, false).unwrap();
        assert_eq!(frets(&app, 1, 0)[0], [(5, 5)]);
        assert_eq!(midi(&app, 0, 0)[0], [64]);
        // Inserting a note pushes everything along; a semitone up stays on the same string.
        app.insert_note_reflow(&at(0, 0, 0), quarter(55)).unwrap();
        assert_eq!(frets(&app, 1, 0)[1], [(5, 5)]);
        app.transpose_note(&at(0, 0, 1), 1).unwrap();
        assert_eq!(frets(&app, 1, 0)[1], [(5, 6)]);
        app.transpose_note(&at(1, 0, 1), 1).unwrap();
        assert_eq!(frets(&app, 1, 0)[1], [(5, 7)]);
        assert_eq!(midi(&app, 0, 0)[1], [66]);
        assert_linked(&app);
    }

    #[test]
    fn retuning_keeps_the_pitches() {
        let mut app = app("acoustic-guitar", TabLayout::Both);
        write(&mut app, 0, &[40, 43]);
        let config = tab_config(GUITAR_TUNINGS[1].strings, 0);
        let cmd = set_tuning_command(app.score(), 0, 1, config).unwrap();
        app.apply(cmd).unwrap();
        assert_eq!(frets(&app, 1, 0)[..2], [vec![(1, 2)], vec![(1, 5)]]);
        assert_eq!(midi(&app, 1, 0)[0], [40]);
        app.undo().unwrap();
        assert_eq!(frets(&app, 1, 0)[..2], [vec![(1, 0)], vec![(1, 3)]]);

        // Below the lowest string there is no fret to show.
        let config = tab_config(GUITAR_TUNINGS[0].strings, 2);
        let cmd = set_tuning_command(app.score(), 0, 1, config).unwrap();
        app.apply(cmd).unwrap();
        assert_eq!(frets(&app, 1, 0)[..2], [vec![], vec![(1, 1)]]);
    }

    #[test]
    fn tab_staff_can_be_added_later() {
        let mut app = app("acoustic-guitar", TabLayout::Notation);
        write(&mut app, 0, &[40, 41, 42, 43, 44]);
        let config = tab_config(GUITAR_TUNINGS[0].strings, 0);
        let cmd = add_tab_staff_command(app.score(), 0, config).unwrap();
        app.apply(cmd).unwrap();
        assert_linked(&app);
        assert_eq!(frets(&app, 1, 0)[3], [(1, 3)]);
        assert!(!can_add_tab_staff(&app.score().parts[0]));
        app.undo().unwrap();
        assert_eq!(app.score().parts[0].staves.len(), 1);
    }

    #[test]
    fn page_copy_puts_the_lowest_string_last_and_playback_is_not_doubled() {
        let mut app = app("acoustic-guitar", TabLayout::Both);
        write(&mut app, 0, &[40, 64]);
        let page = engraved_score(app.score());
        let strings: Vec<u8> = page.parts[0].staves[1].measures[0].voices[0]
            .iter()
            .filter_map(|n| n.tab_position.as_ref().map(|p| p.string))
            .collect();
        assert_eq!(strings, [6, 1]);
        assert_eq!(page.parts[0].staff_groups.len(), 1);
        assert!(validate(&page).errors.is_empty());

        // Files read back with a brace still show a bracket.
        let mut braced = app.score().clone();
        braced.parts[0].staff_groups = page.parts[0].staff_groups.clone();
        braced.parts[0].staff_groups[0].symbol = PartGroupSymbol::Brace;
        let groups = engraved_score(&braced).parts[0].staff_groups.clone();
        assert_eq!(groups, page.parts[0].staff_groups);

        let played = without_doubled_tabs(app.score());
        assert!(played.parts[0].staves[1].measures[0].voices[0].iter().all(|n| n.is_rest));
        assert!(!played.parts[0].staves[0].measures[0].voices[0][0].is_rest);
    }

    #[test]
    fn broken_tablature_is_repaired_on_load() {
        let mut app = app("acoustic-guitar", TabLayout::Tab);
        write(&mut app, 0, &[40, 64]);
        let mut score = app.score().clone();
        let voice = &mut score.parts[0].staves[0].measures[0].voices[0];
        set_positions(&mut voice[0], vec![TabPosition { string: 0, fret: 0 }]);
        set_positions(&mut voice[1], vec![TabPosition { string: 9, fret: 30 }]);
        assert!(!validate(&score).errors.is_empty());
        normalize_loaded_score(&mut score);
        assert!(validate(&score).errors.is_empty());
        let loaded = AppScore::new_with_score(score);
        assert_eq!(frets(&loaded, 0, 0)[..2], [vec![(1, 0)], vec![(6, 0)]]);
    }
}
