//! Tablature in MuseScore files.
//!
//! MuseScore keeps a tab staff's type under `Part/Staff`, the tuning under `Instrument`, and
//! numbers strings from 0 at the top line. The engine's reader and writer know neither place and
//! copy string numbers as they are, so this module translates between the two.

use ruscore_core::tab::{config_at, is_tab_staff, tab_config, tunings_for_part, MAX_CAPO};
use ruscore_core::{Note, Part, Score, Staff};
use roxmltree::{Document, Node};
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Where the capo is kept, as `staff:fret` pairs: MuseScore's tuning has no room for it, so the
/// open strings are written with the capo already on.
const CAPO_TAG: &str = "ruscoreCapo";
const MAX_MSCX_BYTES: u64 = 64 << 20;
const CONTAINER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="score.mscx" media-type="application/x-musescore"/>
  </rootfiles>
</container>
"#;

pub fn has_tab(score: &Score) -> bool {
    score.parts.iter().flat_map(|p| &p.staves).any(is_tab_staff)
}

const AUDIO_SETTINGS: &str = "audiosettings.json";

/// The mixer settings MuseScore 4 puts in an `.mscz` archive.
pub fn audio_settings(archive: &[u8]) -> Option<String> {
    member(archive, AUDIO_SETTINGS)
}

const STYLE_FILE: &str = "score_style.mss";

/// The style file in an `.mscz` archive.
pub fn style(archive: &[u8]) -> Option<String> {
    member(archive, STYLE_FILE)
}

fn member(archive: &[u8], name: &str) -> Option<String> {
    let mut archive = ZipArchive::new(Cursor::new(archive)).ok()?;
    let mut text = String::new();
    let file = archive.by_name(name).ok()?;
    file.take(MAX_MSCX_BYTES).read_to_string(&mut text).ok()?;
    Some(text)
}

/// Main score text of an `.mscz` archive.
pub fn mscx_text(archive: &[u8]) -> Result<String> {
    let mut archive = ZipArchive::new(Cursor::new(archive))?;
    for i in 0..archive.len() {
        let file = archive.by_index(i)?;
        if file.name()?.ends_with(".mscx") {
            let mut text = String::new();
            file.take(MAX_MSCX_BYTES).read_to_string(&mut text)?;
            return Ok(text);
        }
    }
    Err("no score in the MuseScore file".into())
}

pub fn pack_mscz(text: &str, audio_settings: Option<&str>, style: Option<&str>) -> Result<Vec<u8>> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let settings = audio_settings.map(|settings| (AUDIO_SETTINGS, settings));
    let files = [("score.mscx", text), ("META-INF/container.xml", CONTAINER)];
    let style = style.map(|style| (STYLE_FILE, style));
    for (name, content) in files.into_iter().chain(settings).chain(style) {
        archive.start_file(name, SimpleFileOptions::default())?;
        archive.write_all(content.as_bytes())?;
    }
    Ok(archive.finish()?.into_inner())
}

/// Turn string numbers from the lowest string (1) into MuseScore's from the top (0), or back:
/// both are `lines - string`.
fn renumber_strings(staff: &mut Staff) {
    for m in 0..staff.measures.len() {
        let Some(lines) = config_at(staff, m).map(|c| c.lines) else {
            return;
        };
        let renumber = |note: &mut Note| {
            for position in note.tab_positions.iter_mut().chain(&mut note.tab_position) {
                position.string = lines.saturating_sub(position.string);
            }
        };
        staff.measures[m].voices.iter_mut().flatten().for_each(renumber);
    }
}

/// [`acorde_io::serialize_mscx`] with tab staves the way MuseScore stores them.
pub fn serialize(score: &Score) -> Result<String> {
    let mut score = score.clone();
    let staves = score.parts.iter_mut().flat_map(|p| &mut p.staves);
    staves.for_each(renumber_strings);
    let mut text = acorde_io::serialize_mscx(&score)?;

    // The engine's own note of the staff type, which MuseScore does not read.
    while let Some(start) = text.find("<StaffType group=\"tab\">") {
        const END: &str = "</StaffType>";
        let end = text[start..].find(END).ok_or("unfinished staff type")?;
        text.replace_range(start..start + end + END.len(), "");
    }

    let mut capos = Vec::new();
    let mut staff_id = 0;
    let mut at = 0;
    for part in &score.parts {
        for staff in &part.staves {
            staff_id += 1;
            let Some(config) = &staff.tablature else {
                continue;
            };
            let staff_type = format!(
                "<StaffType group=\"tablature\"><name>tab{0}StrCommon</name><lines>{0}</lines>\
                 <lineDistance>1.5</lineDistance></StaffType>",
                config.lines
            );
            at = insert_after(&mut text, at, &format!("<Staff id=\"{staff_id}\">"), &staff_type)?;
            if config.capo > 0 {
                capos.push(format!("{staff_id}:{}", config.capo));
            }
        }
        if let Some(config) = part.staves.iter().find_map(|s| s.tablature.as_ref()) {
            let mut strings = String::from("<StringData><frets>24</frets>");
            for open in &config.tuning_midi {
                strings += &format!("<string>{}</string>", open + i16::from(config.capo));
            }
            strings += "</StringData>";
            at = insert_after(&mut text, at, "<Instrument>", &strings)?;
        } else {
            at = insert_after(&mut text, at, "<Instrument>", "")?;
        }
    }
    if !capos.is_empty() {
        let tag = format!("<metaTag name=\"{CAPO_TAG}\">{}</metaTag>", capos.join(" "));
        insert_after(&mut text, 0, "<Score>", &tag)?;
    }
    Ok(text)
}

/// Insert `extra` behind the first `marker` found from `at`; returns the position after it.
fn insert_after(text: &mut String, at: usize, marker: &str, extra: &str) -> Result<usize> {
    let found = text[at..]
        .find(marker)
        .ok_or_else(|| format!("{marker} is missing from the MuseScore text"))?;
    let end = at + found + marker.len();
    text.insert_str(end, extra);
    Ok(end + extra.len())
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

/// Mark the staves of a score read from `text` that MuseScore shows as tablature.
pub fn restore(score: &mut Score, text: &str) {
    if !text.contains("\"tablature\"") {
        return;
    }
    let Ok(document) = Document::parse(text) else {
        return;
    };
    let Some(root) = child(document.root_element(), "Score") else {
        return;
    };
    let capos: HashMap<usize, u8> = root
        .children()
        .find(|c| c.has_tag_name("metaTag") && c.attribute("name") == Some(CAPO_TAG))
        .and_then(|c| c.text())
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|pair| {
            let (staff, capo) = pair.split_once(':')?;
            Some((staff.parse().ok()?, capo.parse().ok()?))
        })
        .filter(|(_, capo)| *capo <= MAX_CAPO)
        .collect();

    let parts = root.children().filter(|c| c.has_tag_name("Part"));
    let mut staff_id = 0;
    for (node, part) in parts.zip(&mut score.parts) {
        let strings: Vec<i16> = child(node, "Instrument")
            .and_then(|i| child(i, "StringData"))
            .into_iter()
            .flat_map(|data| data.children().filter(|c| c.has_tag_name("string")))
            .filter_map(|c| c.text()?.trim().parse().ok())
            .collect();
        let staves = node.children().filter(|c| c.has_tag_name("Staff"));
        for (s, staff_node) in staves.enumerate() {
            staff_id += 1;
            let tab_type = child(staff_node, "StaffType")
                .filter(|t| t.attribute("group") == Some("tablature"));
            if let Some(tab_type) = tab_type {
                let lines = child(tab_type, "lines")
                    .and_then(|l| l.text()?.trim().parse().ok())
                    .unwrap_or(6);
                let capo = capos.get(&staff_id).copied().unwrap_or(0);
                restore_staff(part, s, lines, &strings, capo);
            }
        }
    }
}

fn restore_staff(part: &mut Part, s: usize, lines: u8, strings: &[i16], capo: u8) {
    let usual = tunings_for_part(part)
        .iter()
        .map(|t| t.strings)
        .find(|t| t.len() == usize::from(lines));
    let Some(staff) = part.staves.get_mut(s) else {
        return;
    };
    let config = if strings.len() == usize::from(lines) {
        let open: Vec<i16> = strings.iter().map(|p| p - i16::from(capo)).collect();
        tab_config(&open, capo)
    } else if let Some(usual) = usual {
        tab_config(usual, 0)
    } else {
        return;
    };
    staff.tablature = Some(config);
    renumber_strings(staff);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{export_score, import_score};
    use ruscore_core::instruments::preset;
    use ruscore_core::setup::{InstrumentChoice, ScoreSetup};
    use ruscore_core::tab::{linked_pairs, positions, TabLayout};
    use ruscore_core::{AppScore, NoteAddr};

    fn guitar_and_bass() -> Score {
        let choice = |id, layout, capo| {
            let mut choice = InstrumentChoice::new(preset(id).unwrap());
            let tab = choice.tab.as_mut().unwrap();
            (tab.layout, tab.capo) = (layout, capo);
            choice
        };
        let setup = ScoreSetup {
            instruments: vec![
                InstrumentChoice::new(preset("flute").unwrap()),
                choice("acoustic-guitar", TabLayout::Both, 2),
                choice("bass-guitar", TabLayout::Tab, 0),
            ],
            bars: 2,
            ..Default::default()
        };
        let mut app = AppScore::new_with_score(setup.build().unwrap());
        for (part, staff, string, fret) in [(1, 1, 5, 3), (1, 1, 2, 5), (2, 0, 1, 12)] {
            let addr = NoteAddr {
                part,
                staff,
                measure: 0,
                voice: 0,
                note: 0,
            };
            app.set_fret(&addr, string, fret).unwrap();
        }
        app.score().clone()
    }

    fn frets(score: &Score, part: usize, staff: usize) -> Vec<(u8, u8)> {
        let note = &score.parts[part].staves[staff].measures[0].voices[0][0];
        positions(note).iter().map(|p| (p.string, p.fret)).collect()
    }

    #[test]
    fn tab_staves_survive_saving() {
        let score = guitar_and_bass();
        assert_eq!(frets(&score, 1, 1), [(2, 5), (5, 3)]);
        for ext in ["musicxml", "mscx", "mscz"] {
            let name = format!("ruscore_tab_{}.{ext}", std::process::id());
            let path = std::env::temp_dir().join(name);
            export_score(&score, &path).unwrap();
            let loaded = import_score(&path).unwrap();
            let _ = std::fs::remove_file(&path);
            for (p, part) in score.parts.iter().enumerate() {
                assert_eq!(linked_pairs(&loaded.parts[p]), linked_pairs(part), "{ext}");
                for (s, staff) in part.staves.iter().enumerate() {
                    let read = &loaded.parts[p].staves[s];
                    assert_eq!(read.tablature, staff.tablature, "{ext} part {p} staff {s}");
                    if is_tab_staff(staff) {
                        assert_eq!(frets(&loaded, p, s), frets(&score, p, s), "{ext}");
                    }
                }
            }
        }
    }

    #[test]
    fn musescore_numbers_strings_from_the_top() {
        let text = serialize(&guitar_and_bass()).unwrap();
        assert!(!text.contains("group=\"tab\""));
        // The capo is part of the tuning, and string 5 of 6 from below is 1 from the top.
        assert!(text.contains("<string>42</string><string>47</string>"), "{text}");
        assert!(text.contains("<string>1</string><fret>3</fret>"), "{text}");

        let edited = text.replace(CAPO_TAG, "other");
        let mut score = acorde_io::parse_mscx(&edited).unwrap();
        restore(&mut score, &edited);
        let tab = score.parts[1].staves[1].tablature.as_ref().unwrap();
        assert_eq!((tab.tuning_midi[0], tab.capo), (42, 0));
        assert_eq!(frets(&score, 1, 1), [(2, 5), (5, 3)]);
    }

    #[test]
    fn midi_files_play_linked_staves_once() {
        let path = std::env::temp_dir().join(format!("ruscore_tab_{}.mid", std::process::id()));
        export_score(&guitar_and_bass(), &path).unwrap();
        let loaded = import_score(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let sounding = |note: &&Note| !note.is_rest && !note.tie_end;
        let staves = loaded.parts.iter().flat_map(|p| &p.staves);
        let notes: usize = staves
            .flat_map(|s| &s.measures)
            .flat_map(|m| m.voices.iter().flatten())
            .filter(sounding)
            .map(|n| n.pitches.len())
            .sum();
        assert_eq!(notes, 3);
    }
}
