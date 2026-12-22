//! Marks in MuseScore files that the engine's reader and writer leave out: brackets joining
//! staves, the note a tempo is counted in, and a few articulations.
//!
//! They are stored the way MuseScore itself stores them. Articulations are matched by counting
//! chords, so nothing is touched when the text and the score disagree on how many there are.

use roxmltree::{Document, Node};
use ruscore_core::{
    Articulation, Duration, Measure, Note, PartGroup, PartGroupSymbol, Score, StaffGroup,
    WrittenTempo,
};

/// MuseScore's symbol for an articulation the engine does not write.
fn symbol(articulation: &Articulation) -> Option<&'static str> {
    match articulation {
        Articulation::Tap => Some("guitarRightHandTapping"),
        Articulation::LeftHandTap => Some("guitarLeftHandTapping"),
        Articulation::Vibrato => Some("wiggleVibratoLargeFaster"),
        Articulation::Shake => Some("ornamentTremblement"),
        _ => None,
    }
}

fn articulation(symbol: &str) -> Option<Articulation> {
    match symbol {
        "guitarRightHandTapping" => Some(Articulation::Tap),
        "guitarLeftHandTapping" => Some(Articulation::LeftHandTap),
        "ornamentTremblement" => Some(Articulation::Shake),
        s if s.starts_with("wiggleVibrato") => Some(Articulation::Vibrato),
        _ => None,
    }
}

/// MuseScore's bracket type numbers.
fn bracket_type(symbol: &PartGroupSymbol) -> Option<i8> {
    match symbol {
        PartGroupSymbol::None => Some(-1),
        PartGroupSymbol::Bracket => Some(0),
        PartGroupSymbol::Brace => Some(1),
        PartGroupSymbol::Square => Some(2),
        PartGroupSymbol::Line => Some(3),
        _ => None,
    }
}

/// Notes in tempo marks: MuseScore's symbol, the same as a character of its text font.
const TEMPO_NOTES: [(&str, char, Duration); 5] = [
    ("metNoteWhole", '\u{ECA2}', Duration::Whole),
    ("metNoteHalfUp", '\u{ECA3}', Duration::Half),
    ("metNoteQuarterUp", '\u{ECA5}', Duration::Quarter),
    ("metNote8thUp", '\u{ECA7}', Duration::Eighth),
    ("metNote16thUp", '\u{ECA9}', Duration::Sixteenth),
];

fn tempo_text(tempo: &WrittenTempo) -> Option<String> {
    let (note, ..) = TEMPO_NOTES.iter().find(|(.., unit)| *unit == tempo.unit)?;
    let dots = "<sym>metAugmentationDot</sym>".repeat(usize::from(tempo.dots));
    Some(format!("<text><sym>{note}</sym>{dots} = {}</text>", tempo.per_minute))
}

/// A tempo in the words of a MuseScore tempo mark, such as "Lively (half note = 60)".
fn tempo_of_text(node: Node) -> Option<WrittenTempo> {
    let words: String = node.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect();
    let (left, right) = words.split_once('=')?;
    let number = right.trim_start();
    let digits = number.find(|c: char| !c.is_ascii_digit()).unwrap_or(number.len());
    let per_minute = number[..digits].parse().ok().filter(|n| *n > 0)?;
    let (.., unit) = TEMPO_NOTES.iter().find(|(name, sign, _)| left.contains(name) || left.contains(*sign))?;
    let dots = left.matches("metAugmentationDot").count() + left.matches('\u{ECB7}').count();
    Some(WrittenTempo { unit: unit.clone(), dots: dots.min(3) as u8, per_minute })
}

fn bars(score: &Score) -> impl Iterator<Item = (usize, usize, &Measure)> {
    let staves = score.parts.iter().flat_map(|p| &p.staves).enumerate();
    staves.flat_map(|(s, staff)| staff.measures.iter().enumerate().map(move |(b, m)| (s, b, m)))
}

/// Name the counted note in every tempo the engine wrote as a bare number.
fn write_tempos(text: &mut String, score: &Score) {
    const TEMPO: &str = "<Tempo>";
    // The engine writes one for each bar with a tempo, and always one to open the score.
    let written = || bars(score).filter(|(s, b, m)| m.tempo.is_some() || (*s, *b) == (0, 0));
    if text.matches(TEMPO).count() != written().count() {
        return;
    }
    let mut pieces = text.split(TEMPO);
    let mut out = pieces.next().unwrap_or_default().to_string();
    for ((.., bar), piece) in written().zip(pieces) {
        out += TEMPO;
        let mark = bar.metronome_mark.as_ref().and_then(WrittenTempo::of);
        match mark.as_ref().and_then(tempo_text) {
            Some(words) => {
                let (body, rest) = piece.split_at(piece.find("</Tempo>").unwrap_or(piece.len()));
                out += &body.replace("<visible>0</visible>", "");
                out += &words;
                out += rest;
            }
            None => out += piece,
        }
    }
    *text = out;
}

fn restore_tempos(score: &mut Score, root: Node) {
    let staves = score.parts.iter_mut().flat_map(|p| &mut p.staves);
    let nodes = root.children().filter(|c| c.has_tag_name("Staff"));
    let mut opening = None;
    for (index, (staff, node)) in staves.zip(nodes).enumerate() {
        let measures: Vec<Node> = node.children().filter(|c| c.has_tag_name("Measure")).collect();
        if measures.len() != staff.measures.len() {
            continue;
        }
        for (b, (bar, node)) in staff.measures.iter_mut().zip(measures).enumerate() {
            let words = node.descendants().find(|n| n.has_tag_name("Tempo"));
            let Some(tempo) = words.and_then(|n| tempo_of_text(child(n, "text")?)) else {
                continue;
            };
            if tempo.unit == Duration::Quarter && tempo.dots == 0 {
                continue; // The number alone says it.
            }
            bar.metronome_mark = Some(tempo.mark());
            if (index, b) == (0, 0) {
                opening = bar.tempo.take();
            }
        }
    }
    if let Some(bpm) = opening {
        score.settings.tempo_bpm = bpm;
    }
}

fn chords(score: &Score) -> impl Iterator<Item = &Note> {
    let measures = score.parts.iter().flat_map(|p| &p.staves).flat_map(|s| &s.measures);
    measures.flat_map(|m| &m.voices).flatten().filter(|n| !n.is_rest)
}

/// Whether `score` has marks only this module can write.
pub fn needed(score: &Score) -> bool {
    !score.part_groups.is_empty()
        || score.parts.iter().any(|p| !p.staff_groups.is_empty())
        || bars(score).any(|(.., m)| m.metronome_mark.is_some())
        || chords(score).any(|n| n.articulations.iter().any(|a| symbol(a).is_some()))
}

/// Add the marks of `score` to the MuseScore text written from it.
pub fn write(text: &mut String, score: &Score) {
    write_tempos(text, score);
    const CHORD: &str = "<Chord>";
    if text.matches(CHORD).count() == chords(score).count() {
        let mut out = String::with_capacity(text.len());
        let mut pieces = text.split(CHORD);
        out += pieces.next().unwrap_or_default();
        for (note, piece) in chords(score).zip(pieces) {
            out += CHORD;
            let (body, rest) = piece.split_at(piece.find("</Chord>").unwrap_or(piece.len()));
            out += body;
            for name in note.articulations.iter().filter_map(symbol) {
                out += &format!("<Articulation><subtype>{name}</subtype></Articulation>");
            }
            out += rest;
        }
        *text = out;
    }

    write_brackets(text, score);
}

/// Brackets go on their first staff, counted over all instruments. Every staff says for itself
/// whether its barlines reach the next one.
fn write_brackets(text: &mut String, score: &Score) {
    let mut starts = vec![0];
    for part in &score.parts {
        starts.push(starts[starts.len() - 1] + part.staves.len());
    }
    // First staff, staff after the last, symbol, and whether barlines connect; the outermost
    // brackets come last, as their column counts away from the staff.
    let mut spans: Vec<(usize, usize, &PartGroupSymbol, bool)> = Vec::new();
    for (part, start) in score.parts.iter().zip(&starts) {
        for g in part.staff_groups.iter().filter(|g| g.last_staff < part.staves.len()) {
            spans.push((start + g.first_staff, start + g.last_staff + 1, &g.symbol, g.barlines_connect));
        }
    }
    for g in score.part_groups.iter().filter(|g| g.last_part < score.parts.len()) {
        spans.push((starts[g.first_part], starts[g.last_part + 1], &g.symbol, g.barlines_connect));
    }
    // Staff ids start at 1, and the part list comes before the music.
    for staff in 0..starts[score.parts.len()] {
        let mut extra = String::new();
        for (column, (first, end, symbol, _)) in spans.iter().enumerate() {
            if let Some(kind) = bracket_type(symbol).filter(|_| *first == staff) {
                let span = end - first;
                extra += &format!("<bracket type=\"{kind}\" span=\"{span}\" col=\"{column}\"/>");
            }
        }
        if spans.iter().any(|(first, end, _, connect)| *connect && (*first..end - 1).contains(&staff)) {
            extra += "<barLineSpan>1</barLineSpan>";
        }
        let marker = format!("<Staff id=\"{}\">", staff + 1);
        if let Some(found) = text.find(&marker).filter(|_| !extra.is_empty()) {
            text.insert_str(found + marker.len(), &extra);
        }
    }
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

/// Put the marks found in MuseScore `text` on the score read from it.
pub fn restore(score: &mut Score, text: &str) {
    let marked = ["HandTapping", "wiggleVibrato", "ornamentTremblement"];
    let articulated = marked.iter().any(|m| text.contains(m));
    let counted = text.contains("<Tempo>");
    if !articulated && !counted && !text.contains("<bracket") {
        return;
    }
    let Ok(document) = Document::parse(text) else {
        return;
    };
    let Some(root) = child(document.root_element(), "Score") else {
        return;
    };
    if articulated {
        let nodes: Vec<Node> = root
            .children()
            .filter(|c| c.has_tag_name("Staff"))
            .flat_map(|s| s.descendants().filter(|c| c.has_tag_name("Chord")))
            .collect();
        if nodes.len() == chords(score).count() {
            let measures = score.parts.iter_mut().flat_map(|p| &mut p.staves).flat_map(|s| &mut s.measures);
            let notes = measures.flat_map(|m| &mut m.voices).flatten().filter(|n| !n.is_rest);
            for (note, node) in notes.zip(nodes) {
                let marks = node
                    .children()
                    .filter(|c| c.has_tag_name("Articulation") || c.has_tag_name("Ornament"))
                    .filter_map(|c| articulation(child(c, "subtype")?.text()?.trim()));
                for mark in marks {
                    if !note.articulations.contains(&mark) {
                        note.articulations.push(mark);
                    }
                }
            }
        }
    }
    if counted {
        restore_tempos(score, root);
    }
    restore_brackets(score, root);
}

/// The engine numbers bracket types differently and knows only those of whole instruments, so all
/// are read here.
fn restore_brackets(score: &mut Score, root: Node) {
    let parts = root.children().filter(|c| c.has_tag_name("Part")).take(score.parts.len());
    let nodes: Vec<Vec<Node>> =
        parts.map(|p| p.children().filter(|c| c.has_tag_name("Staff")).collect()).collect();
    let agree = |(nodes, part): (&Vec<Node>, &ruscore_core::Part)| nodes.len() == part.staves.len();
    if nodes.len() != score.parts.len() || !nodes.iter().zip(&score.parts).all(agree) {
        return;
    }
    let reach: Vec<usize> = nodes
        .iter()
        .flatten()
        .map(|s| child(*s, "barLineSpan").and_then(|b| b.text()?.trim().parse().ok()).unwrap_or(0))
        .collect();
    for part in &mut score.parts {
        part.staff_groups.clear();
    }
    let mut start = 0;
    for (first_part, staves) in nodes.iter().enumerate() {
        for (first_staff, staff) in staves.iter().enumerate() {
            for bracket in staff.children().filter(|c| c.has_tag_name("bracket")) {
                let symbol = match bracket.attribute("type") {
                    Some("-1") => PartGroupSymbol::None,
                    Some("0") => PartGroupSymbol::Bracket,
                    Some("1") => PartGroupSymbol::Brace,
                    Some("2") => PartGroupSymbol::Square,
                    Some("3") => PartGroupSymbol::Line,
                    _ => continue,
                };
                let span = bracket.attribute("span").and_then(|s| s.parse().ok()).unwrap_or(0_usize);
                let begin = start + first_staff;
                if span < 2 || begin + span > reach.len() {
                    continue;
                }
                // Early versions wrote the number of staves on the first, later ones a yes on
                // every staff connected to the next.
                let barlines_connect = reach[begin] >= span
                    || reach[begin..begin + span - 1].iter().all(|r| *r > 0);
                let last_staff = first_staff + span - 1;
                if last_staff < staves.len() {
                    let groups = &mut score.parts[first_part].staff_groups;
                    let known = |g: &StaffGroup| (g.first_staff, g.last_staff) == (first_staff, last_staff);
                    if !groups.iter().any(known) {
                        groups.push(StaffGroup { first_staff, last_staff, symbol, barlines_connect });
                    }
                    continue;
                }
                // Several instruments are joined whole.
                let mut end = start;
                let last = nodes[first_part..].iter().position(|staves| {
                    end += staves.len();
                    end >= begin + span
                });
                let Some(last) = last.filter(|_| first_staff == 0 && end == begin + span) else {
                    continue;
                };
                let last_part = first_part + last;
                let known = |g: &PartGroup| (g.first_part, g.last_part) == (first_part, last_part);
                if symbol != PartGroupSymbol::None && !score.part_groups.iter().any(known) {
                    score.part_groups.push(PartGroup { first_part, last_part, symbol, barlines_connect });
                }
            }
        }
        start += staves.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::{Duration, Pitch, Step};

    #[test]
    fn brackets_inside_instruments_come_back_with_those_around_them() {
        use ruscore_core::instruments::preset;
        use ruscore_core::setup::{InstrumentChoice, ScoreSetup};
        let ids = ["piano", "organ", "flute"];
        let instruments = ids.map(|id| InstrumentChoice::new(preset(id).unwrap())).to_vec();
        let mut score = ScoreSetup { instruments, bars: 2, ..Default::default() }.build().unwrap();
        let group = |last_staff, symbol, barlines_connect| StaffGroup {
            first_staff: 0,
            last_staff,
            symbol,
            barlines_connect,
        };
        score.parts[0].staff_groups = vec![group(1, PartGroupSymbol::None, true)];
        score.parts[1].staff_groups =
            vec![group(1, PartGroupSymbol::Brace, true), group(2, PartGroupSymbol::Square, false)];
        score.part_groups = vec![PartGroup {
            first_part: 1,
            last_part: 2,
            symbol: PartGroupSymbol::Line,
            barlines_connect: false,
        }];
        let groups = |s: &Score| {
            let own: Vec<_> = s.parts.iter().map(|p| &p.staff_groups).collect();
            format!("{own:?} {:?}", s.part_groups)
        };
        for extension in ["mscz", "mscx"] {
            let name = format!("ruscore-brackets-{}.{extension}", std::process::id());
            let path = std::env::temp_dir().join(name);
            crate::export_score(&score, &path).unwrap();
            let read = crate::import_score(&path).unwrap();
            std::fs::remove_file(&path).ok();
            assert_eq!(groups(&read), groups(&score), "{extension}");
        }
    }

    #[test]
    fn marks_and_brackets_come_back_from_a_musescore_file() {
        let mut score = Score::new("Test", 120, 4, 4, 0, 1);
        score.parts[0].staves[0].measures[0].voices[0] = (0..4)
            .map(|_| Note::new(Pitch::new(Step::C, 4), Duration::Quarter))
            .collect();
        for _ in 0..2 {
            let part = score.parts[0].clone();
            score.parts.push(part);
        }
        let marks = [Articulation::Tap, Articulation::LeftHandTap, Articulation::Vibrato, Articulation::Shake];
        for (note, mark) in score.parts[1].staves[0].measures[0].voices[0].iter_mut().zip(&marks) {
            note.articulations = vec![Articulation::Staccato, mark.clone()];
        }
        score.part_groups = vec![
            PartGroup {
                first_part: 0,
                last_part: 2,
                symbol: PartGroupSymbol::Bracket,
                barlines_connect: false,
            },
            PartGroup {
                first_part: 1,
                last_part: 2,
                symbol: PartGroupSymbol::Brace,
                barlines_connect: true,
            },
        ];
        for extension in ["mscz", "mscx"] {
            let name = format!("ruscore-marks-{}.{extension}", std::process::id());
            let path = std::env::temp_dir().join(name);
            crate::export_score(&score, &path).unwrap();
            let read = crate::import_score(&path).unwrap();
            std::fs::remove_file(&path).ok();
            let groups = |s: &Score| format!("{:?}", s.part_groups);
            assert_eq!(groups(&read), groups(&score), "{extension}");
            assert!(read.parts.iter().all(|p| p.staff_groups.is_empty()), "{extension}");
            for (note, mark) in read.parts[1].staves[0].measures[0].voices[0].iter().zip(&marks) {
                assert_eq!(note.articulations, [Articulation::Staccato, mark.clone()], "{extension}");
            }
        }
    }
}
