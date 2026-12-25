//! Details from files that the score engine has no place for.
//!
//! What belongs to a note is kept at the end of its id, so it moves, copies and undoes with the
//! note. What belongs to the whole file is kept in a view of the score that is never shown.

use acorde_core::*;

/// Separates a note's own id from its details. Ids may end up in XML, so only plain letters,
/// digits and `.`, `-` and `_` are used.
const MARK: &str = "_rs.";

/// Loudness of a note that says nothing, as a MIDI velocity.
pub const PLAIN_LOUDNESS: u8 = 64;

/// What a note carries besides its notation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NoteDetails {
    /// MIDI velocity of each pitch; empty if none was given.
    pub loudness: Vec<u8>,
    /// Pitches that are not played, by position in the chord.
    pub silent: Vec<usize>,
    /// Red, green and blue of the noteheads, when they are not black.
    pub color: Option<[u8; 3]>,
}

impl NoteDetails {
    pub fn of(note: &Note) -> Self {
        let mut details = Self::default();
        let Some((_, text)) = note.id.split_once(MARK) else {
            return details;
        };
        for item in text.split('_') {
            let Some(kind) = item.get(..1) else { continue };
            let value = &item[1..];
            match kind {
                "l" => details.loudness = value.split('.').filter_map(|v| v.parse().ok()).collect(),
                "s" => details.silent = value.split('.').filter_map(|v| v.parse().ok()).collect(),
                "c" => {
                    let part = |i: usize| u8::from_str_radix(value.get(i..i + 2)?, 16).ok();
                    details.color = (|| Some([part(0)?, part(2)?, part(4)?]))();
                }
                _ => {}
            }
        }
        details
    }

    /// Keep these details with `note` instead of those it has.
    pub fn put(&self, note: &mut Note) {
        if let Some(at) = note.id.find(MARK) {
            note.id.truncate(at);
        }
        note.id += &self.text();
    }

    fn text(&self) -> String {
        fn list<T: ToString>(items: &[T]) -> String {
            items.iter().map(T::to_string).collect::<Vec<_>>().join(".")
        }
        let mut items = Vec::new();
        if !self.loudness.is_empty() {
            items.push(format!("l{}", list(&self.loudness)));
        }
        if !self.silent.is_empty() {
            items.push(format!("s{}", list(&self.silent)));
        }
        if let Some([r, g, b]) = self.color {
            items.push(format!("c{r:02x}{g:02x}{b:02x}"));
        }
        if items.is_empty() {
            String::new()
        } else {
            format!("{MARK}{}", items.join("_"))
        }
    }

    /// Loudness of the pitch at `index`. Pitches added later are as loud as the first.
    fn loudness_of(&self, index: usize) -> Option<u8> {
        self.loudness.get(index).or(self.loudness.first()).copied()
    }
}

/// Give a copied note an id of its own.
pub fn renew_id(note: &mut Note) {
    let details = NoteDetails::of(note);
    note.id = Note::rest(note.duration.clone()).id;
    details.put(note);
}

/// Make `events` as loud as the notes of `score` say, and leave out the silent ones.
///
/// Loudness from a file and dynamics written in the score work together: a marking makes loud
/// and soft notes louder or softer alike.
pub fn play_details(score: &Score, events: &mut Vec<PlaybackEvent>) {
    let has_details = |n: &Note| n.id.contains(MARK);
    let mut notes = score.parts.iter().flat_map(|p| &p.staves).flat_map(|s| &s.measures);
    if !notes.any(|m| m.voices.iter().flatten().any(has_details)) {
        return;
    }
    events.retain_mut(|event| {
        let Some(factor) = note_factor(score, event) else {
            return false;
        };
        if factor != 1.0 {
            event.velocity = (f32::from(event.velocity) * factor).round().clamp(1.0, 127.0) as u8;
        }
        true
    });
}

/// How much louder than plain the note behind `event` is played, or `None` if it is silent.
pub fn note_factor(score: &Score, event: &PlaybackEvent) -> Option<f32> {
    const PLAIN: Option<f32> = Some(1.0);
    let Some(at) = event.source.as_ref().filter(|_| !event.is_metronome) else {
        return PLAIN;
    };
    let part = &score.parts[at.part];
    let staff = &part.staves[at.staff];
    let note = staff.measures[at.measure].voices[at.voice].get(at.note);
    let Some(note) = note.filter(|n| n.id.contains(MARK)) else {
        return PLAIN;
    };
    let sounds = |i: usize| match note.is_unpitched {
        true => part.percussion_key(note, i).map(i16::from),
        false => Some(note.pitches[i].to_midi() + i16::from(staff.transpose_semitones)),
    };
    // Ornaments play notes beside the written one, which are as loud as the nearest.
    let away = |i: &usize| sounds(*i).map_or(i16::MAX, |key| (key - i16::from(event.pitch_midi)).abs());
    let index = (0..note.pitches.len()).min_by_key(away).unwrap_or(0);
    let details = NoteDetails::of(note);
    let factor = details.loudness_of(index).map_or(1.0, |l| f32::from(l) / f32::from(PLAIN_LOUDNESS));
    (!details.silent.contains(&index)).then_some(factor)
}

/// Id and name of the view that keeps the details of the file.
const FILE_VIEW: &str = "ruscore-file";

/// MuseScore's style settings, as the text of its style file.
pub const STYLE: &str = "style";

/// A detail of the file that `score` came from.
pub fn file_detail<'a>(score: &'a Score, name: &str) -> Option<&'a str> {
    let view = score.views.iter().find(|v| v.id == FILE_VIEW)?;
    view.layout.style_overrides.iter().find(|(n, _)| n == name).map(|(_, value)| value.as_str())
}

/// All details of the file whose names start with `prefix`, without it.
pub fn file_details<'a>(score: &'a Score, prefix: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
    let views = score.views.iter().filter(|v| v.id == FILE_VIEW);
    views.flat_map(|v| &v.layout.style_overrides).filter_map(move |(n, v)| Some((n.strip_prefix(prefix)?, v.as_str())))
}

pub fn set_file_detail(score: &mut Score, name: &str, value: String) {
    if score.parts.is_empty() {
        return;
    }
    let at = score.views.iter().position(|v| v.id == FILE_VIEW).unwrap_or_else(|| {
        score.views.push(ScoreView::linked_part(FILE_VIEW, FILE_VIEW, 0));
        score.views.len() - 1
    });
    let details = &mut score.views[at].layout.style_overrides;
    details.retain(|(n, _)| n != name);
    details.push((name.to_string(), value));
}

/// A setting from the style of the file, such as `spatium`.
pub fn style_setting<'a>(score: &'a Score, name: &str) -> Option<&'a str> {
    let style = file_detail(score, STYLE)?;
    let start = style.find(&format!("<{name}>"))? + name.len() + 2;
    Some(style[start..].split_once('<')?.0.trim())
}

/// How the file wants off-beat notes to swing: the share of the first note of each pair, and
/// the note value that swings.
pub fn swing(score: &Score) -> Option<(f64, Duration)> {
    let unit = match style_setting(score, "swingUnit")? {
        "eighth" => Duration::Eighth,
        "16th" => Duration::Sixteenth,
        _ => return None,
    };
    let ratio = style_setting(score, "swingRatio")?.parse::<f64>().ok()? / 100.0;
    (ratio > 0.5 && ratio < 1.0).then_some((ratio, unit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppScore;

    fn chord() -> Note {
        let mut note = Note::new(Pitch::new(Step::C, 4), Duration::Quarter);
        note.pitches.push(Pitch::new(Step::E, 4));
        note
    }

    fn score(notes: Vec<Note>) -> Score {
        let mut score = Score::new("Test", 120, 4, 4, 0, 2);
        score.parts[0].staves[0].measures[0].voices[0] = notes;
        score
    }

    fn velocities(score: &Score) -> Vec<u8> {
        let mut events = to_playback_events(score, &PlaybackOptions::default());
        play_details(score, &mut events);
        events.iter().map(|e| e.velocity).collect()
    }

    #[test]
    fn details_stay_with_the_note() {
        let mut note = chord();
        let own = note.id.clone();
        let details = NoteDetails { loudness: vec![30, 100], silent: vec![1], color: Some([200, 0, 15]) };
        details.put(&mut note);
        assert_eq!(NoteDetails::of(&note), details);
        let mut copy = note.clone();
        renew_id(&mut copy);
        assert_ne!(copy.id, note.id);
        assert_eq!(NoteDetails::of(&copy), details);
        NoteDetails::default().put(&mut note);
        assert_eq!(note.id, own);
    }

    #[test]
    fn notes_are_as_loud_as_they_say() {
        let mut loud = chord();
        NoteDetails { loudness: vec![32, 127], ..Default::default() }.put(&mut loud);
        assert_eq!(velocities(&score(vec![loud.clone(), chord()])), [32, 127, 64, 64]);
        // A marking still counts.
        loud.dynamic = Some(Dynamic::Pp);
        let soft = velocities(&score(vec![loud.clone()]));
        assert!(soft[0] < 32 && soft[1] < 127 && soft[0] < soft[1], "{soft:?}");
        loud.dynamic = None;
        NoteDetails { silent: vec![0], ..Default::default() }.put(&mut loud);
        assert_eq!(velocities(&score(vec![loud])), [64]);
    }

    #[test]
    fn file_details_survive_edits() {
        let mut score = score(vec![chord()]);
        set_file_detail(&mut score, STYLE, "<Style><swingUnit>eighth</swingUnit><swingRatio>66</swingRatio></Style>".into());
        let mut extra = Part::new("Flute", "Fl.");
        extra.staves = score.parts[0].staves.clone();
        score.parts.insert(0, extra);
        assert!(validate(&score).errors.is_empty(), "{:?}", validate(&score));
        let mut app = AppScore::new_with_score(score);
        for _ in 0..2 {
            assert_eq!(swing(app.score()), Some((0.66, Duration::Eighth)));
            app.apply(crate::setup::delete_part_command(app.score(), 0)).unwrap();
            assert_eq!(app.score().parts.len(), 1);
            app.undo().unwrap();
        }
    }
}
