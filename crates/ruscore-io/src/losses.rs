//! What a MuseScore file on disk would lose if RuScore wrote over it.
//!
//! The file is read and written back in memory, and whatever is missing afterwards is a loss.
//! Things nobody has thought of are therefore reported too, instead of going unnoticed.

use roxmltree::{Document, Node};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::Path;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Counts = BTreeMap<String, usize>;

const PARTS: &str = "Separate parts for the players";
const STYLE: &str = "Page size, fonts and other style settings";
const SOUNDS: &str = "Mixer and sound choices";
const INSTRUMENTS: &str = "Instrument details, such as long names and ranges";
const IMAGES: &str = "Images";
const INFO: &str = "Score information";
const UNREADABLE: &str = "Everything in it: RuScore could not read this file";

/// What the user calls an element or property, by its name in the file.
const NAMES: &[(&str, &[&str])] = &[
    ("Title and other text printed above the music", &["Text"]),
    ("Hidden instruments", &["Part/Part/show"]),
    ("Figured bass, saved as plain text", &["FiguredBass"]),
    ("Tempo words", &["Tempo", "Tempo/text"]),
    ("Gradual tempo changes, such as rit.", &["GradualTempoChange"]),
    ("Lines with text", &["TextLine"]),
    ("Fretboard diagrams", &["FretDiagram"]),
    ("Instrument changes", &["InstrumentChange"]),
    ("Playing techniques and stickings", &["PlayTechAnnotation", "Sticking"]),
    ("Harp pedal diagrams", &["HarpPedalDiagram"]),
    ("System and expression text, saved as staff text", &["SystemText", "Expression"]),
    ("Tremolos", &["Tremolo", "TremoloSingleChord", "TremoloTwoChord"]),
    ("Repeats played more than twice", &["endRepeat"]),
    ("Text frames and empty frames", &["TBox", "VBox", "HBox", "FBox"]),
    ("Bar widths", &["stretch"]),
    ("Colors", &["color"]),
    ("Positions adjusted by hand", &["offset", "Offset", "pos", "userOff1", "userOff2"]),
    ("Loudness and muting of single notes", &["velocity", "play", "veloType", "veloOffset"]),
    ("Text formatting", &["b", "i", "u", "s", "sub", "sup", "font", "style", "size", "family", "fontStyle", "align"]),
    (IMAGES, &["Image"]),
];

/// Bookkeeping that says nothing about the music or its look, or that RuScore writes another way.
const IGNORED: &[&str] = &[
    "eid", "linkedMain", "linked", "linkedTo", "concertKey", "actualKey", "concertClefType",
    "transposingClefType", "Order", "SystemObjects", "SystemLocks", "Synthesizer", "Beam",
    "LastEID", "track", "ticks", "height", "Division",
];

/// Properties RuScore writes in another form.
const IGNORED_PROPERTIES: &[&str] = &["Harmony/name", "Harmony/root", "Harmony/base", "Marker/subtype"];

/// Things lost as a whole, so what is inside them needs no mention.
const WHOLE: &[&str] = &[
    "TextLine", "FretDiagram", "InstrumentChange", "PlayTechAnnotation",
    "Sticking", "HarpPedalDiagram", "Image", "TBox", "SystemText", "Expression",
    "FiguredBass", "Text",
];

/// Machine-made score information.
const IGNORED_INFO: &[&str] =
    &["creationDate", "platform", "mscVersion", "originalFormat", "audioComUrl", "ruscoreCapo"];

/// Files in an archive that MuseScore makes again by itself.
const IGNORED_FILES: &[&str] = &["Thumbnails/", "viewsettings.json", "META-INF/", "automation.json"];

/// What saving over the MuseScore file at `path` would drop from it, in words for the user.
///
/// Empty when nothing is lost, when there is no such file, and for other formats.
pub fn overwrite_losses(path: &Path) -> Vec<String> {
    let extension = crate::extension(path);
    if !matches!(extension.as_str(), "mscz" | "mscx") || !path.exists() {
        return Vec::new();
    }
    compare(path, &extension).unwrap_or_else(|_| vec![UNREADABLE.to_string()])
}

fn compare(path: &Path, extension: &str) -> Result<Vec<String>> {
    let before = std::fs::read(path)?;
    let score = ruscore_core::AppScore::new_with_score(crate::import_bytes(&before, extension)?);
    let after = crate::export_bytes(score.score(), extension)?;

    let mut lost = BTreeSet::new();
    let mut unnamed = BTreeSet::new();
    let (old_text, new_text);
    if extension == "mscz" {
        compare_archives(&before, &after, &mut lost, &mut unnamed)?;
        old_text = crate::mscx_tab::mscx_text(&before)?;
        new_text = crate::mscx_tab::mscx_text(&after)?;
    } else {
        old_text = acorde_io::decode_xml_text(&before)?.to_string();
        new_text = acorde_io::decode_xml_text(&after)?.to_string();
    }

    let old = inventory(&old_text)?;
    let mut new = inventory(&new_text)?;
    // MuseScore 4 has the style in a file of its own.
    if let Some(style) = crate::mscx_tab::style(&after).filter(|_| extension == "mscz") {
        for setting in Document::parse(&style)?.descendants().filter(|n| n.parent().is_some_and(|p| p.has_tag_name("Style"))) {
            *new.entry(format!("Style/{}", setting.tag_name().name())).or_default() += 1;
        }
    }
    let mut info = Vec::new();
    for (key, count) in old {
        if new.get(&key).is_some_and(|left| *left >= count) {
            continue;
        }
        if let Some(field) = key.strip_prefix("metaTag:") {
            info.push(field.to_string());
            continue;
        }
        match name_of(&key) {
            Some(name) => drop(lost.insert(name)),
            None => drop(unnamed.insert(key)),
        }
    }

    // In a fixed order, the most noticeable first.
    let order = [PARTS, STYLE].into_iter().chain(NAMES.iter().map(|(name, _)| *name));
    let mut out: Vec<String> = order
        .chain([SOUNDS, INSTRUMENTS])
        .filter(|name| lost.contains(name))
        .map(str::to_string)
        .collect();
    if !info.is_empty() {
        out.push(format!("{INFO}: {}", info.join(", ")));
    }
    // The name of a thing is enough without its properties.
    let whole: Vec<String> = unnamed.iter().filter(|key| !key.contains('/')).cloned().collect();
    unnamed.retain(|key| !key.split_once('/').is_some_and(|(thing, _)| whole.iter().any(|w| w == thing)));
    if !unnamed.is_empty() {
        let shown: Vec<_> = unnamed.iter().take(6).cloned().collect();
        let more = if unnamed.len() > 6 { " and more" } else { "" };
        out.push(format!("Other details: {}{more}", shown.join(", ")));
    }
    Ok(out)
}

fn compare_archives(
    before: &[u8],
    after: &[u8],
    lost: &mut BTreeSet<&'static str>,
    unnamed: &mut BTreeSet<String>,
) -> Result<()> {
    let names = |bytes| -> Result<BTreeSet<String>> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
        (0..archive.len()).map(|i| Ok(archive.by_index(i)?.name()?.into_owned())).collect()
    };
    let kept = names(after)?;
    for name in names(before)?.difference(&kept) {
        if name.starts_with("Excerpts/") {
            lost.insert(PARTS);
        } else if name.starts_with("Pictures/") {
            lost.insert(IMAGES);
        } else if name.ends_with(".mss") {
            lost.insert(STYLE);
        } else if name != "audiosettings.json"
            && !name.ends_with(".mscx")
            && !name.ends_with('/')
            && !IGNORED_FILES.iter().any(|i| name.starts_with(i))
        {
            unnamed.insert(name.clone());
        }
    }
    let sounds = crate::mscx_tab::audio_settings(before);
    if sounds.is_some() && sounds != crate::mscx_tab::audio_settings(after) {
        lost.insert(SOUNDS);
    }
    Ok(())
}

/// How often each thing occurs. Elements go by name; their properties, which start in lower
/// case, by element and name, as `Note/color`.
fn inventory(text: &str) -> Result<Counts> {
    let document = Document::parse(text)?;
    let mut counts = Counts::new();
    let score = document.root_element().children().find(|c| c.has_tag_name("Score"));
    for node in score.ok_or("no score in the MuseScore file")?.children().filter(Node::is_element) {
        let name = node.tag_name().name();
        if name == "metaTag" {
            let field = node.attribute("name").unwrap_or_default();
            let filled = node.text().is_some_and(|t| !t.trim().is_empty());
            if filled && !IGNORED_INFO.contains(&field) {
                *counts.entry(format!("metaTag:{field}")).or_default() += 1;
            }
        } else if name.starts_with(char::is_uppercase) {
            // The other settings of the score say what MuseScore's window shows.
            count(node, "Score", false, &mut counts);
        }
    }
    Ok(counts)
}

fn count(node: Node, parent: &str, in_part: bool, counts: &mut Counts) {
    let name = node.tag_name().name();
    if IGNORED.contains(&name) {
        return;
    }
    let mut add = |key: String| *counts.entry(key).or_default() += 1;
    match name {
        // Only says where the line inside starts and ends.
        "Spanner" => {}
        "next" | "prev" if parent == "Spanner" => return,
        _ if WHOLE.contains(&name) => return add(name.to_string()),
        "Ornament" => add("Articulation".to_string()),
        "TremoloSingleChord" | "TremoloTwoChord" => add("Tremolo".to_string()),
        "color" => add(format!("{parent}/color")),
        "Clef" if opens_staff(node) => return, // Kept as the clef of the instrument.
        // Whole blocks that go or stay together.
        "Score" => return add(PARTS.to_string()),
        "Style" => {
            for setting in node.children().filter(Node::is_element) {
                add(format!("Style/{}", setting.tag_name().name()));
            }
            return;
        }
        "endRepeat" => {
            // Twice is what every repeat does.
            let times = node.text().and_then(|t| t.trim().parse::<u32>().ok()).unwrap_or(2);
            return add(if times > 2 { format!("endRepeat={times}") } else { "endRepeat".into() });
        }
        _ if in_part => add(format!("Part/{parent}/{name}")),
        _ if name.starts_with(char::is_uppercase) => add(name.to_string()),
        _ => {
            let key = format!("{parent}/{name}");
            if !IGNORED_PROPERTIES.contains(&key.as_str()) {
                add(key);
            }
        }
    }
    let name = match name {
        "Ornament" => "Articulation",
        "TremoloSingleChord" | "TremoloTwoChord" => "Tremolo",
        name => name,
    };
    for child in node.children().filter(Node::is_element) {
        count(child, name, in_part || name == "Part", counts);
    }
}

/// Whether nothing but signatures comes before `clef` on its staff.
fn opens_staff(clef: Node) -> bool {
    let measure = clef.ancestors().find(|a| a.has_tag_name("Measure"));
    let first_bar = measure
        .is_some_and(|m| !m.prev_siblings().skip(1).any(|earlier| earlier.has_tag_name("Measure")));
    let music = |n: Node| n.has_tag_name("Chord") || n.has_tag_name("Rest") || n.has_tag_name("location");
    first_bar && !clef.prev_siblings().skip(1).any(music)
}

/// What to call a lost thing, if there is a name for it.
fn name_of(key: &str) -> Option<&'static str> {
    let find = |wanted: &str| {
        NAMES.iter().find(|(_, keys)| keys.contains(&wanted)).map(|(name, _)| *name)
    };
    if key == PARTS {
        return Some(PARTS);
    }
    if key.starts_with("Style/") {
        return Some(STYLE);
    }
    if key.starts_with("Part/") {
        return find(key).or(Some(INSTRUMENTS));
    }
    let last = key.rsplit('/').next().unwrap_or(key);
    let last = last.split('=').next().unwrap_or(last);
    // A property of a named thing goes by the name of that thing.
    find(key).or_else(|| find(last)).or_else(|| find(key.split('/').next()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("ruscore-losses-{}-{name}", std::process::id()))
    }

    fn losses_with(extra: &str, in_note: &str) -> Vec<String> {
        // One name per call, as tests run side by side.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = temp(&format!("{number}.mscx"));
        let text = format!(
            "<museScore version=\"4.50\"><Score><Part><Staff id=\"1\"/><trackName>Flute</trackName>\
             <Instrument><Channel><program value=\"73\"/></Channel></Instrument></Part><Staff id=\"1\">\
             <Measure><voice><TimeSig><sigN>4</sigN><sigD>4</sigD></TimeSig>{extra}<Chord>\
             <durationType>whole</durationType><Note>{in_note}<pitch>60</pitch><tpc>14</tpc></Note>\
             </Chord></voice></Measure></Staff></Score></museScore>"
        );
        std::fs::write(&path, text).unwrap();
        let losses = overwrite_losses(&path);
        std::fs::remove_file(&path).ok();
        losses
    }

    #[test]
    fn a_plain_score_loses_nothing() {
        assert_eq!(losses_with("", ""), [""; 0]);
    }

    #[test]
    fn known_losses_are_named() {
        let diagram = "<FretDiagram><strings>6</strings></FretDiagram>";
        assert_eq!(losses_with(diagram, ""), ["Fretboard diagrams"]);
        let moved = "<offset x=\"1\" y=\"2\"/>";
        assert_eq!(losses_with("", moved), ["Positions adjusted by hand"]);
    }

    #[test]
    fn tempo_words_and_gradual_changes_are_kept_but_not_their_looks() {
        let tempo = |inside: &str| format!("<Tempo><tempo>2.2</tempo>{inside}</Tempo>");
        assert_eq!(losses_with(&tempo("<text>Allegro</text>"), ""), [""; 0]);
        assert_eq!(losses_with(&tempo("<text>Allegro</text><placement>below</placement>"), ""), ["Tempo words"]);
        assert_eq!(losses_with(&tempo("<text><i>Allegro</i></text>"), ""), ["Text formatting"]);
        assert_eq!(losses_with(&tempo("<text>Allegro</text><visible>0</visible>"), ""), ["Tempo words"]);
        let rit = |inside: &str| {
            format!(
                "<Spanner type=\"GradualTempoChange\"><GradualTempoChange><tempoChangeType>ritardando\
                 </tempoChangeType>{inside}</GradualTempoChange><next><location><fractions>1/2</fractions>\
                 </location></next></Spanner>"
            )
        };
        assert_eq!(losses_with(&rit("<tempoChangeFactor>0.6</tempoChangeFactor>"), ""), [""; 0]);
        let easing = rit("<tempoEasingMethod>ease-in</tempoEasingMethod>");
        assert_eq!(losses_with(&easing, ""), ["Gradual tempo changes, such as rit."]);
    }

    #[test]
    fn unheard_of_things_are_reported_too() {
        let losses = losses_with("<Hologram><depth>3</depth></Hologram>", "");
        assert_eq!(losses, ["Other details: Hologram"]);
    }

    #[test]
    fn unreadable_files_are_not_called_safe() {
        let path = temp("broken.mscz");
        std::fs::write(&path, "not an archive").unwrap();
        assert_eq!(overwrite_losses(&path), [UNREADABLE]);
        std::fs::remove_file(&path).ok();
        assert!(overwrite_losses(&path).is_empty(), "nothing there to lose");
    }

    #[test]
    fn files_ruscore_wrote_lose_nothing() {
        use ruscore_core::setup::{ScoreSetup, TEMPLATES};
        use ruscore_core::mixer::StripMix;
        use ruscore_core::{Duration, TimeSignature, WrittenTempo};
        for (i, template) in TEMPLATES.iter().enumerate() {
            let setup = ScoreSetup {
                instruments: template.choices(),
                fifths: 2,
                bars: 5,
                title: "Song".into(),
                composer: "Somebody".into(),
                ..Default::default()
            };
            let mut app = ruscore_core::AppScore::new_with_score(setup.build().unwrap());
            app.set_time_from(2, TimeSignature { numerator: 3, denominator: 4 }, None).unwrap();
            for (bar, unit) in [(0, Duration::Quarter), (1, Duration::Half), (3, Duration::Quarter)] {
                app.set_tempo_from(bar, WrittenTempo { unit, dots: 0, per_minute: 90 }).unwrap();
            }
            app.set_part_mix(0, StripMix { volume: 71, pan: 30 }).unwrap();
            for extension in ["mscz", "mscx"] {
                let path = temp(&format!("own-{i}.{extension}"));
                crate::export_score(app.score(), &path).unwrap();
                let losses = overwrite_losses(&path);
                std::fs::remove_file(&path).ok();
                assert!(losses.is_empty(), "{} {extension}: {losses:?}", template.name);
            }
        }
    }
}
