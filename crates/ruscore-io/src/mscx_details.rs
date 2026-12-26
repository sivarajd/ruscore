//! Small details of MuseScore files that the score has no notation for: loudness, muting and
//! color of single notes, the style of the pages, and what is known about the piece.
//!
//! Notes are matched by counting them, so nothing is touched when the text and the score
//! disagree on how many there are.

use crate::mscx_marks::chords;
use roxmltree::{Document, Node};
use ruscore_core::moves::{as_text, read_text};
use ruscore_core::details::{file_detail, file_details, set_file_detail, NoteDetails, STYLE};
use ruscore_core::{Note, Score};

/// Newer names of things that the engine knows by an older or plainer one.
const RENAMED: [(&str, &str); 4] = [
    ("TremoloSingleChord", "Tremolo"),
    ("TremoloTwoChord", "Tremolo"),
    ("PlayTechAnnotation", "StaffText"),
    ("Sticking", "StaffText"),
];

/// `text` in words that the engine reads.
pub fn readable(text: &str) -> String {
    let mut out = text.to_string();
    for (new, old) in RENAMED {
        if out.contains(new) {
            for end in [">", " ", "/>"] {
                out = out.replace(&format!("<{new}{end}"), &format!("<{old}{end}"));
            }
            out = out.replace(&format!("</{new}>"), &format!("</{old}>"));
        }
    }
    out
}

/// Names the details about the piece, such as `meta:arranger`.
const META: &str = "meta:";
/// Names an instrument that is not shown, by the id of its part.
const HIDDEN: &str = "hidden:";
/// Names the volume changes and bends of an instrument, by its number.
const MOVES: &str = "ruscoreMoves";
/// What a program finds out for itself, or that would be wrong after a change.
const OWN_META: [&str; 6] =
    ["creationDate", "platform", "mscVersion", "originalFormat", "audioComUrl", "ruscoreCapo"];

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

fn words<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(node, name)?.text().map(str::trim)
}

/// Details of the note heads in a chord. MuseScore 3 gives loudness as a change in percent
/// unless it says that the user set it.
fn details_of(heads: &[Node], percent: bool) -> NoteDetails {
    let mut details = NoteDetails::default();
    let loudness = |head: &Node| {
        let value: f64 = words(*head, "velocity")?.parse().ok()?;
        let relative = percent && words(*head, "veloType") != Some("user");
        let value = if relative { 64.0 * (1.0 + value / 100.0) } else { value };
        (value != 0.0).then(|| value.round().clamp(1.0, 127.0) as u8)
    };
    let given: Vec<Option<u8>> = heads.iter().map(loudness).collect();
    if given.iter().any(Option::is_some) {
        details.loudness = given.into_iter().map(|l| l.unwrap_or(64)).collect();
    }
    let silent = |head: &Node| words(*head, "play") == Some("0");
    details.silent = (0..heads.len()).filter(|i| silent(&heads[*i])).collect();
    details.color = heads.iter().find_map(|head| {
        let color = child(*head, "color")?;
        let part = |name: &str| color.attribute(name)?.parse::<u8>().ok();
        Some([part("r")?, part("g")?, part("b")?])
    });
    details
}

fn notes_mut(score: &mut Score) -> impl Iterator<Item = &mut Note> {
    let measures = score.parts.iter_mut().flat_map(|p| &mut p.staves).flat_map(|s| &mut s.measures);
    measures.flat_map(|m| &mut m.voices).flatten().filter(|n| !n.is_rest)
}

/// The settings in the text of a style file.
fn style_part(file: &str) -> Option<&str> {
    file.get(file.find("<Style>")?..file.rfind("</Style>")? + "</Style>".len())
}

/// Put the details found in MuseScore `text`, and in the `style` file beside it, on the score
/// read from it.
pub fn restore(score: &mut Score, text: &str, style: Option<String>) {
    let Ok(document) = Document::parse(text) else {
        return;
    };
    let top = document.root_element();
    let Some(root) = child(top, "Score") else {
        return;
    };
    if ["<velocity>", "<play>0", "<color "].iter().any(|t| text.contains(t)) {
        let version = top.attribute("version").and_then(|v| v.split('.').next()?.parse::<u32>().ok());
        let percent = version.is_some_and(|v| v < 4);
        let staves = root.children().filter(|c| c.has_tag_name("Staff"));
        let nodes: Vec<Node> =
            staves.flat_map(|s| s.descendants().filter(|c| c.has_tag_name("Chord"))).collect();
        if nodes.len() == chords(score).count() {
            for (note, node) in notes_mut(score).zip(nodes) {
                let heads: Vec<Node> = node.children().filter(|c| c.has_tag_name("Note")).collect();
                let details = details_of(&heads, percent);
                if heads.len() == note.pitches.len() && details != NoteDetails::default() {
                    details.put(note);
                }
            }
        }
    }

    let inside = child(root, "Style").map(|s| text[s.range()].to_string());
    let version = top.attribute("version").unwrap_or("3.02");
    let inside = inside.map(|s| {
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<museScore version=\"{version}\">{s}</museScore>")
    });
    if let Some(style) = style.filter(|s| style_part(s).is_some()).or(inside) {
        set_file_detail(score, STYLE, style);
    }
    for tag in root.children().filter(|c| c.has_tag_name("metaTag")) {
        let (name, value) = (tag.attribute("name").unwrap_or_default(), tag.text().unwrap_or_default().trim());
        if let Some(part) = name.strip_prefix(MOVES).and_then(|n| score.parts.get_mut(n.parse::<usize>().ok()?)) {
            read_text(part, value);
            continue;
        }
        if !name.is_empty() && !value.is_empty() && !OWN_META.contains(&name) {
            set_file_detail(score, &format!("{META}{name}"), value.to_string());
        }
    }
    let parts: Vec<Node> = root.children().filter(|c| c.has_tag_name("Part")).collect();
    if parts.len() == score.parts.len() {
        for (index, _) in parts.iter().enumerate().filter(|(_, p)| words(**p, "show") == Some("0")) {
            let name = format!("{HIDDEN}{}", score.parts[index].id);
            set_file_detail(score, &name, String::new());
        }
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Add the details of `score` to the MuseScore text written from it. The style is left out of
/// archives, which have a file for it.
pub fn write(text: &mut String, score: &Score, with_style: bool) {
    write_notes(text, score);
    let hidden: Vec<&str> = file_details(score, HIDDEN).map(|(id, _)| id).collect();
    let mut at = 0;
    for part in &score.parts {
        let Some(found) = text[at..].find("<Part").and_then(|f| Some(at + f + text[at + f..].find('>')? + 1)) else {
            break;
        };
        at = found;
        if hidden.contains(&part.id.as_str()) {
            text.insert_str(at, "<show>0</show>");
        }
    }
    let mut extra = String::new();
    if let Some(style) = file_detail(score, STYLE).filter(|_| with_style).and_then(style_part) {
        extra += style;
    }
    for (name, value) in file_details(score, META) {
        // The engine writes what the user can change in RuScore.
        let changeable = ["workTitle", "composer", "lyricist", "copyright", "workNumber", "movementTitle"];
        if !changeable.contains(&name) && !text.contains(&format!("<metaTag name=\"{name}\">")) {
            extra += &format!("<metaTag name=\"{name}\">{}</metaTag>", escaped(value));
        }
    }
    for (i, moves) in score.parts.iter().enumerate().filter_map(|(i, p)| Some((i, as_text(p)?))) {
        extra += &format!("<metaTag name=\"{MOVES}{i}\">{moves}</metaTag>");
    }
    if let Some(start) = text.find("<Score>") {
        text.insert_str(start + "<Score>".len(), &extra);
    }
}

fn write_notes(text: &mut String, score: &Score) {
    const CHORD: &str = "<Chord>";
    const NOTE: &str = "<Note>";
    let details: Vec<(usize, NoteDetails)> =
        chords(score).map(|n| (n.pitches.len(), NoteDetails::of(n))).collect();
    let is_plain = |(_, d): &(usize, NoteDetails)| *d == NoteDetails::default();
    if details.iter().all(is_plain) || text.matches(CHORD).count() != details.len() {
        return;
    }
    let mut pieces = text.split(CHORD);
    let mut out = pieces.next().unwrap_or_default().to_string();
    for ((count, details), piece) in details.iter().zip(pieces) {
        out += CHORD;
        let (body, rest) = piece.split_at(piece.find("</Chord>").unwrap_or(piece.len()));
        if body.matches(NOTE).count() != *count {
            out += piece;
            continue;
        }
        let mut heads = body.split(NOTE);
        out += heads.next().unwrap_or_default();
        for (i, head) in heads.enumerate() {
            out += NOTE;
            if let Some([r, g, b]) = details.color {
                out += &format!("<color r=\"{r}\" g=\"{g}\" b=\"{b}\" a=\"255\"/>");
            }
            if details.silent.contains(&i) {
                out += "<play>0</play>";
            }
            if let Some(loudness) = details.loudness.get(i).or(details.loudness.first()) {
                out += &format!("<veloType>user</veloType><velocity>{loudness}</velocity>");
            }
            out += head;
        }
        out += rest;
    }
    *text = out;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{export_bytes, import_bytes};
    use ruscore_core::details::style_setting;

    const FILE: &str = "<museScore version=\"4.50\"><Score><Style><pageWidth>5.83</pageWidth></Style>\
        <metaTag name=\"arranger\">Me &amp; you</metaTag><metaTag name=\"platform\">Any</metaTag>\
        <metaTag name=\"composer\">Bach</metaTag>\
        <Part><show>0</show><Staff id=\"1\"/><trackName>Flute</trackName><Instrument><Channel>\
        <program value=\"73\"/></Channel></Instrument></Part><Staff id=\"1\"><Measure><voice>\
        <PlayTechAnnotation><text>pizz.</text></PlayTechAnnotation>\
        <Chord><durationType>half</durationType><Note><color r=\"200\" g=\"0\" b=\"1\" a=\"255\"/>\
        <pitch>60</pitch><tpc>14</tpc><velocity>33</velocity></Note>\
        <Note><pitch>64</pitch><tpc>18</tpc><play>0</play></Note>\
        <TremoloSingleChord><subtype>r16</subtype></TremoloSingleChord></Chord>\
        <Chord><durationType>half</durationType><Note><pitch>62</pitch><tpc>16</tpc></Note></Chord>\
        </voice></Measure></Staff></Score></museScore>";

    #[test]
    fn a_chosen_lyrics_font_is_saved_for_musescore() {
        use ruscore_core::lyrics::lyrics_font;
        // One score from a file with a style, and a new one without.
        for score in [import_bytes(FILE.as_bytes(), "mscx").unwrap(), Score::new("T", 120, 4, 4, 0, 1)] {
            let mut app = ruscore_core::AppScore::new_with_score(score);
            app.set_lyrics_font(Some("Comic Sans MS")).unwrap();
            for extension in ["mscx", "mscz"] {
                let back = import_bytes(&export_bytes(app.score(), extension).unwrap(), extension).unwrap();
                assert_eq!(lyrics_font(&back).as_deref(), Some("Comic Sans MS"), "{extension}");
                assert_eq!(style_setting(&back, "lyricsEvenFontFace"), Some("Comic Sans MS"));
            }
        }
    }

    #[test]
    fn details_come_back_from_both_kinds_of_file() {
        let mut score = import_bytes(FILE.as_bytes(), "mscx").unwrap();
        for extension in ["mscx", "mscz", "mscz"] {
            let notes = &score.parts[0].staves[0].measures[0].voices[0];
            let expected = NoteDetails { loudness: vec![33, 64], silent: vec![1], color: Some([200, 0, 1]) };
            assert_eq!(NoteDetails::of(&notes[0]), expected, "{extension}");
            assert_eq!(NoteDetails::of(&notes[1]), NoteDetails::default());
            assert_eq!(notes[0].articulations, [ruscore_core::Articulation::Tremolo(2)]);
            assert_eq!(style_setting(&score, "pageWidth"), Some("5.83"));
            assert_eq!(file_detail(&score, "meta:arranger"), Some("Me & you"));
            assert_eq!(file_details(&score, HIDDEN).count(), 1);
            assert_eq!(score.metadata.composer, "Bach");
            assert_eq!(score.parts[0].staves[0].measures[0].texts[0].text, "pizz.");
            score.metadata.composer = "Bach".into();
            score = import_bytes(&export_bytes(&score, extension).unwrap(), extension).unwrap();
        }
    }

    #[test]
    fn what_was_played_in_a_midi_file_is_kept() {
        let mut score = ruscore_core::Score::new("Test", 120, 4, 4, 0, 1);
        read_text(&mut score.parts[0], "480:11=64 500:64=127 960:b=-4096");
        let text = as_text(&score.parts[0]);
        for extension in ["mscx", "mscz"] {
            score = import_bytes(&export_bytes(&score, extension).unwrap(), extension).unwrap();
            assert_eq!(as_text(&score.parts[0]), text, "{extension}");
        }
    }

    #[test]
    fn older_files_give_loudness_in_percent() {
        let text = FILE.replace("version=\"4.50\"", "version=\"3.02\"").replace(">33<", ">-50<");
        let score = import_bytes(text.as_bytes(), "mscx").unwrap();
        let note = &score.parts[0].staves[0].measures[0].voices[0][0];
        assert_eq!(NoteDetails::of(note).loudness, [32, 64]);
    }
}
