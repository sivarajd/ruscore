//! Measures what a MuseScore file loses when RuScore opens and saves it.
//!
//! `cargo run -p ruscore-io --example loss_audit` probes one notation feature at a time.
//! `cargo run -p ruscore-io --example loss_audit -- a.mscz b.mscz` compares whole files.
//!
//! The files given are only read; saving goes to the system's temporary folder.

use roxmltree::{Document, Node};
use std::collections::BTreeMap;
use std::error::Error;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

/// Where a probe goes in the base score.
#[derive(Clone, Copy)]
enum Slot {
    Style,
    Meta,
    Part,
    /// Before the first chord of bar 1.
    Voice,
    /// Inside the first chord.
    Chord,
    /// Inside the note of the first chord.
    Note,
    /// Directly inside bar 1.
    Measure,
    /// Ahead of the bars, where frames go.
    Frame,
    /// After the staves.
    End,
}

/// Name, place, what to insert, and text that shows it survived.
type Probe = (&'static str, Slot, &'static str, &'static str);

const PROBES: &[Probe] = &[
    ("Staccato", Slot::Chord, "<Articulation><subtype>articStaccatoAbove</subtype></Articulation>", "taccato"),
    ("Fermata", Slot::Voice, "<Fermata><subtype>fermataAbove</subtype></Fermata>", "ermata"),
    ("Dynamic mf", Slot::Voice, "<Dynamic><subtype>mf</subtype></Dynamic>", "<subtype>mf<"),
    ("Dynamic sfz", Slot::Voice, "<Dynamic><subtype>sfz</subtype></Dynamic>", "<subtype>sfz<"),
    ("Hairpin", Slot::Voice, "<Spanner type=\"HairPin\"><HairPin><subtype>0</subtype></HairPin><next><location><fractions>1/2</fractions></location></next></Spanner>@@<Spanner type=\"HairPin\"><prev><location><fractions>-1/2</fractions></location></prev></Spanner>", "HairPin"),
    ("Pedal line", Slot::Voice, "<Spanner type=\"Pedal\"><Pedal/><next><location><fractions>1/2</fractions></location></next></Spanner>@@<Spanner type=\"Pedal\"><prev><location><fractions>-1/2</fractions></location></prev></Spanner>", "Pedal"),
    ("Ottava 8va", Slot::Voice, "<Spanner type=\"Ottava\"><Ottava><subtype>8va</subtype></Ottava><next><location><fractions>1/2</fractions></location></next></Spanner>@@<Spanner type=\"Ottava\"><prev><location><fractions>-1/2</fractions></location></prev></Spanner>", "Ottava"),
    ("Text line", Slot::Voice, "<Spanner type=\"TextLine\"><TextLine><beginText>rit. line</beginText></TextLine><next><location><fractions>1/2</fractions></location></next></Spanner>@@<Spanner type=\"TextLine\"><prev><location><fractions>-1/2</fractions></location></prev></Spanner>", "rit. line"),
    ("Rit. line (tempo change)", Slot::Voice, "<Spanner type=\"GradualTempoChange\"><GradualTempoChange><tempoChangeType>ritardando</tempoChangeType></GradualTempoChange><next><location><fractions>1/2</fractions></location></next></Spanner>@@<Spanner type=\"GradualTempoChange\"><prev><location><fractions>-1/2</fractions></location></prev></Spanner>", "ritardando"),
    ("Tempo words", Slot::Voice, "<Tempo><tempo>1.5</tempo><text>Allegro probe</text></Tempo>", "Allegro probe"),
    ("Staff text", Slot::Voice, "<StaffText><text>staff probe</text></StaffText>", "staff probe"),
    ("System text", Slot::Voice, "<SystemText><text>system probe</text></SystemText>", "system probe"),
    ("Expression text", Slot::Voice, "<Expression><text>dolce probe</text></Expression>", "dolce probe"),
    ("Italic in text", Slot::Voice, "<StaffText><text><i>slanted</i> plain</text></StaffText>", "<i>slanted</i>"),
    ("Rehearsal mark", Slot::Voice, "<RehearsalMark><text>Q7</text></RehearsalMark>", "Q7"),
    ("Chord symbol", Slot::Voice, "<Harmony><root>14</root><name>maj7</name></Harmony>", "<Harmony>"),
    ("Fretboard diagram", Slot::Voice, "<FretDiagram><strings>6</strings><fretDiagram><string no=\"0\"><dot fret=\"3\">normal</dot></string></fretDiagram></FretDiagram>", "FretDiagram"),
    ("Figured bass", Slot::Voice, "<FiguredBass><FiguredBassItem><digit>6</digit></FiguredBassItem></FiguredBass>", "FiguredBass"),
    ("Breath mark", Slot::Voice, "@@<Breath><symbol>breathMarkComma</symbol></Breath>", "breathMark"),
    ("Sticking", Slot::Voice, "<Sticking><text>RLRR</text></Sticking>", "RLRR"),
    ("Playing technique", Slot::Voice, "<PlayTechAnnotation><text>pizz. probe</text></PlayTechAnnotation>", "pizz. probe"),
    ("Mid-score instrument change", Slot::Voice, "<InstrumentChange><text>To Oboe</text><Instrument id=\"oboe\"><longName>Oboe</longName></Instrument></InstrumentChange>", "To Oboe"),
    ("Harp pedal diagram", Slot::Voice, "<HarpPedalDiagram><isDiagram>1</isDiagram></HarpPedalDiagram>", "HarpPedalDiagram"),
    ("Image on staff", Slot::Voice, "<Image><path>pic.png</path><linkPath>pic.png</linkPath></Image>", "<Image>"),
    ("Lyric", Slot::Chord, "<Lyrics><text>lyricprobe</text></Lyrics>", "lyricprobe"),
    ("Lyric verse 2", Slot::Chord, "<Lyrics><no>1</no><text>versetwo</text></Lyrics>", "versetwo"),
    ("Lyric in Tamil", Slot::Chord, "<Lyrics><text>\u{0BAA}\u{0BBE}\u{0B9F}\u{0BB2}\u{0BCD}</text></Lyrics>", "\u{0BAA}\u{0BBE}\u{0B9F}\u{0BB2}\u{0BCD}"),
    ("Arpeggio", Slot::Chord, "<Arpeggio><subtype>0</subtype></Arpeggio>", "Arpeggio"),
    ("Single-note tremolo", Slot::Chord, "<TremoloSingleChord><subtype>r16</subtype></TremoloSingleChord>", "remolo"),
    ("Single-note tremolo (4.0-4.3)", Slot::Chord, "<Tremolo><subtype>r16</subtype></Tremolo>", "remolo"),
    ("Slur", Slot::Chord, "<Spanner type=\"Slur\"><Slur/><next><location><fractions>1/2</fractions></location></next></Spanner>@@<Spanner type=\"Slur\"><prev><location><fractions>-1/2</fractions></location></prev></Spanner>", "Slur"),
    ("Glissando", Slot::Note, "<Spanner type=\"Glissando\"><Glissando><subtype>0</subtype></Glissando><next><location><fractions>1/2</fractions></location></next></Spanner>@@<Spanner type=\"Glissando\"><prev><location><fractions>-1/2</fractions></location></prev></Spanner>", "Glissando"),
    ("Trill line", Slot::Voice, "<Spanner type=\"Trill\"><Trill><subtype>trill</subtype></Trill><next><location><fractions>1/2</fractions></location></next></Spanner>@@<Spanner type=\"Trill\"><prev><location><fractions>-1/2</fractions></location></prev></Spanner>", "Trill"),
    ("Grace note", Slot::Voice, "<Chord><acciaccatura/><durationType>eighth</durationType><Note><pitch>62</pitch><tpc>16</tpc></Note></Chord>", "acciaccatura"),
    ("Trill ornament", Slot::Chord, "<Ornament><subtype>ornamentTrill</subtype></Ornament>", "ornamentTrill"),
    ("Turn ornament", Slot::Chord, "<Ornament><subtype>ornamentTurn</subtype></Ornament>", "ornamentTurn"),
    ("Fall (jazz)", Slot::Chord, "<ChordLine><subtype>1</subtype></ChordLine>", "ChordLine"),
    ("Fingering", Slot::Note, "<Fingering><text>3</text></Fingering>", "Fingering"),
    ("Notehead shape", Slot::Note, "<head>cross</head>", "<head>"),
    ("Courtesy accidental brackets", Slot::Note, "<Accidental><subtype>accidentalNatural</subtype><bracket>1</bracket></Accidental>", "<bracket>1<"),
    ("Note color", Slot::Note, "<color r=\"200\" g=\"0\" b=\"0\" a=\"255\"/>", "r=\"200\""),
    ("Hidden note", Slot::Note, "<visible>0</visible>", "<visible>0</visible>"),
    ("Silent note (play off)", Slot::Note, "<play>0</play>", "<play>0<"),
    ("Note velocity", Slot::Note, "<velocity>33</velocity>", "33"),
    ("Moved by hand", Slot::Chord, "<offset x=\"1.25\" y=\"-3.5\"/>", "-3.5"),
    ("System break", Slot::Measure, "<LayoutBreak><subtype>line</subtype></LayoutBreak>", "LayoutBreak"),
    ("Page break", Slot::Measure, "<LayoutBreak><subtype>page</subtype></LayoutBreak>", "LayoutBreak"),
    ("Section break", Slot::Measure, "<LayoutBreak><subtype>section</subtype></LayoutBreak>", "LayoutBreak"),
    ("Bar stretch", Slot::Measure, "<stretch>1.7</stretch>", "stretch"),
    ("Repeat start", Slot::Measure, "<startRepeat/>", "startRepeat"),
    ("Repeat end, 3 times", Slot::Measure, "<endRepeat>3</endRepeat>", "<endRepeat>3<"),
    ("Segno", Slot::Measure, "<Marker><subtype>segno</subtype><text><sym>segno</sym></text><label>segno</label></Marker>", "segno"),
    ("D.C. al Fine", Slot::Measure, "<Jump><text>D.C. al Fine</text><jumpTo>start</jumpTo><playUntil>fine</playUntil></Jump>", "Jump"),
    ("Frame: title", Slot::Frame, "<VBox><height>10</height><Text><style>title</style><text>Title probe</text></Text></VBox>", "Title probe"),
    ("Frame: subtitle", Slot::Frame, "<VBox><height>10</height><Text><style>subtitle</style><text>Subtitle probe</text></Text></VBox>", "Subtitle probe"),
    ("Frame: free text", Slot::Frame, "<TBox><height>5</height><Text><style>frame</style><text>Notes probe</text></Text></TBox>", "Notes probe"),
    ("Page size", Slot::Style, "<pageWidth>5.83</pageWidth>", "5.83"),
    ("Staff size", Slot::Style, "<spatium>1.37</spatium>", "1.37"),
    ("Music font", Slot::Style, "<musicalSymbolFont>Bravura</musicalSymbolFont>", "Bravura"),
    ("Page footer", Slot::Style, "<oddFooterC>Footer probe</oddFooterC>", "Footer probe"),
    ("Swing playback", Slot::Style, "<swingRatio>66</swingRatio><swingUnit>eighth</swingUnit>", "swingRatio"),
    ("Composer", Slot::Meta, "<metaTag name=\"composer\">Composer probe</metaTag>", "Composer probe"),
    ("Lyricist", Slot::Meta, "<metaTag name=\"lyricist\">Lyricist probe</metaTag>", "Lyricist probe"),
    ("Arranger", Slot::Meta, "<metaTag name=\"arranger\">Arranger probe</metaTag>", "Arranger probe"),
    ("Copyright", Slot::Meta, "<metaTag name=\"copyright\">Copyright probe</metaTag>", "Copyright probe"),
    ("Source web address", Slot::Meta, "<metaTag name=\"source\">Source probe</metaTag>", "Source probe"),
    ("Hidden instrument", Slot::Part, "<show>0</show>", "<show>0<"),
    ("Parts (excerpts)", Slot::End, "<Score><name>Part probe</name><Staff id=\"1\"><Measure/></Staff></Score>", "Part probe"),
];

/// Four quarters and a whole rest, in the shape MuseScore 4 writes.
///
/// What follows `@@` in the snippet goes to the same place on the third chord.
fn base_with(slot: Option<Slot>, snippet: &str) -> String {
    let (snippet, later) = snippet.split_once("@@").unwrap_or((snippet, ""));
    let late = |s: Slot| match slot {
        Some(found) if found as u8 == s as u8 => later,
        _ => "",
    };
    let at = |s: Slot| match slot {
        Some(found) if found as u8 == s as u8 => snippet,
        _ => "",
    };
    let plain = "<Chord><durationType>quarter</durationType><Note><pitch>64</pitch><tpc>18</tpc></Note></Chord>";
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<museScore version=\"4.50\"><Score><Division>480</Division>\
<Style>{style}</Style><metaTag name=\"workTitle\">Base</metaTag>{meta}\
<Part id=\"1\"><Staff id=\"1\"><StaffType group=\"pitched\"><name>stdNormal</name></StaffType></Staff>\
<trackName>Flute</trackName>{part}<Instrument id=\"flute\"><longName>Flute</longName><trackName>Flute</trackName>\
<Channel><program value=\"73\"/></Channel></Instrument></Part>\
<Staff id=\"1\">{frame}<Measure>{measure}<voice><TimeSig><sigN>4</sigN><sigD>4</sigD></TimeSig>{voice}\
<Chord><durationType>quarter</durationType>{chord}<Note>{note}<pitch>60</pitch><tpc>14</tpc></Note></Chord>\
{plain}{voice3}<Chord><durationType>quarter</durationType>{chord3}<Note>{note3}<pitch>65</pitch><tpc>13</tpc></Note></Chord>{plain}</voice></Measure>\
<Measure><voice><Rest><durationType>measure</durationType><duration>4/4</duration></Rest></voice></Measure></Staff>\
{end}</Score></museScore>",
        style = at(Slot::Style),
        meta = at(Slot::Meta),
        part = at(Slot::Part),
        frame = at(Slot::Frame),
        measure = at(Slot::Measure),
        voice = at(Slot::Voice),
        chord = at(Slot::Chord),
        note = at(Slot::Note),
        end = at(Slot::End),
        voice3 = late(Slot::Voice),
        chord3 = late(Slot::Chord),
        note3 = late(Slot::Note),
    )
}

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("ruscore-audit-{}-{name}", std::process::id()))
}

/// Autosave `text` as the crash-recovery snapshot, recover it, and save it as MuseScore.
fn recover(text: &str) -> Result<String> {
    let (score, snapshot) = (temp("recover.mscx"), temp(&format!("recovery.{}", ruscore_io::SNAPSHOT)));
    std::fs::write(&score, text)?;
    let saved = ruscore_io::load_app_score(&score)
        .and_then(|app| ruscore_io::save_app_score(&app, &snapshot))
        .and_then(|()| ruscore_io::load_app_score(&snapshot))
        .and_then(|app| ruscore_io::save_app_score(&app, &score))
        .and_then(|()| Ok(std::fs::read_to_string(&score)?));
    let _ = std::fs::remove_file(&score);
    let _ = std::fs::remove_file(&snapshot);
    saved
}

/// Open `text` and save it again, both the way the app does.
fn resave(text: &str) -> Result<String> {
    let path = temp("probe.mscx");
    std::fs::write(&path, text)?;
    let saved = ruscore_io::load_app_score(&path)
        .and_then(|app| ruscore_io::save_app_score(&app, &path))
        .and_then(|()| Ok(std::fs::read_to_string(&path)?));
    let _ = std::fs::remove_file(&path);
    saved
}

/// What the user is told before `text` is overwritten.
fn warnings_for(text: &str) -> Result<Vec<String>> {
    let path = temp("warning.mscx");
    std::fs::write(&path, text)?;
    let warnings = ruscore_io::overwrite_losses(&path);
    let _ = std::fs::remove_file(&path);
    Ok(warnings)
}

fn probe_features() -> Result<()> {
    let base = base_with(None, "");
    let base_saved = resave(&base)?;
    let base_recovered = recover(&base)?;
    println!("plain score as saved:\n{base_saved}\n");
    let base_warnings = warnings_for(&base)?;
    println!("warnings for it, left out below: {base_warnings:?}\n");
    let mut counts = [0; 4];
    for (name, slot, snippet, sign) in PROBES {
        let text = base_with(Some(*slot), snippet);
        Document::parse(&text)?;
        let mut warnings = warnings_for(&text)?;
        warnings.retain(|w| !base_warnings.contains(w));
        let warned = !warnings.is_empty();
        let verdict = match resave(&text) {
            Err(error) => {
                counts[3] += 1;
                format!("CANNOT OPEN OR SAVE: {error}")
            }
            Ok(saved) if saved.matches(sign).count() > base_saved.matches(sign).count() => {
                counts[0] += 1;
                if warned { format!("kept, but warns: {}", warnings.join("; ")) } else { "kept".into() }
            }
            Ok(_) if warned => {
                counts[1] += 1;
                format!("LOST, WARNS: {}", warnings.join("; "))
            }
            Ok(_) => {
                counts[2] += 1;
                "LOST SILENTLY".to_string()
            }
        };
        let recovery = match recover(&text) {
            Ok(saved) if saved.matches(sign).count() > base_recovered.matches(sign).count() => "",
            Ok(_) if verdict.starts_with("kept") => "; LOST BY CRASH RECOVERY",
            Ok(_) => "",
            Err(_) => "; RECOVERY FAILS",
        };
        println!("{name:32} {verdict}{recovery}");
    }
    println!(
        "\n{} probes: {} kept, {} lost with a warning, {} lost silently, {} failed",
        PROBES.len(),
        counts[0],
        counts[1],
        counts[2],
        counts[3]
    );
    Ok(())
}

/// The names and sizes in an archive, and the score text.
fn unpack(bytes: &[u8]) -> Result<(BTreeMap<String, u64>, String)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    let (mut names, mut text) = (BTreeMap::new(), String::new());
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let name = entry.name()?.into_owned();
        names.insert(name.clone(), entry.size());
        if name.ends_with(".mscx") && !name.contains('/') {
            entry.read_to_string(&mut text)?;
        }
    }
    Ok((names, text))
}

fn child_text<'a>(node: Node<'a, '_>, name: &str) -> &'a str {
    node.children().find(|c| c.has_tag_name(name)).and_then(|c| c.text()).unwrap_or("").trim()
}

/// Every element of the score by parent and name.
fn inventory(document: &Document) -> BTreeMap<String, usize> {
    let mut found = BTreeMap::new();
    for node in document.descendants().filter(Node::is_element) {
        let parent = node.parent_element().map_or("", |p| p.tag_name().name());
        *found.entry(format!("{parent}/{}", node.tag_name().name())).or_default() += 1;
    }
    found
}

/// Pitches and lengths of each bar, by staff and bar, whatever the voice order.
fn music(document: &Document) -> BTreeMap<(usize, usize), Vec<String>> {
    let mut out = BTreeMap::new();
    let score = document.root_element().children().find(|c| c.has_tag_name("Score"));
    let staves = score.into_iter().flat_map(|s| s.children()).filter(|c| c.has_tag_name("Staff"));
    for (s, staff) in staves.enumerate() {
        for (b, bar) in staff.children().filter(|c| c.has_tag_name("Measure")).enumerate() {
            let mut events: Vec<String> = bar
                .descendants()
                .filter(|n| n.has_tag_name("Chord"))
                .map(|chord| {
                    let mut pitches: Vec<String> = chord
                        .children()
                        .filter(|n| n.has_tag_name("Note"))
                        .map(|n| format!("{}:{}", child_text(n, "pitch"), child_text(n, "tpc")))
                        .collect();
                    pitches.sort();
                    let dots = child_text(chord, "dots");
                    let dots = if dots == "0" { "" } else { dots };
                    format!("{}.{dots} {}", child_text(chord, "durationType"), pitches.join("+"))
                })
                .collect();
            events.sort();
            out.insert((s + 1, b + 1), events);
        }
    }
    out
}

fn compare_file(path: &Path) -> Result<()> {
    println!("\n=== {}", path.file_name().unwrap_or_default().to_string_lossy());
    let original = std::fs::read(path)?;
    let copy = temp("file.mscz");
    let result = ruscore_io::load_app_score(path).and_then(|app| {
        for d in ruscore_io::mscz::export_loss_diagnostics(app.score()).iter().take(8) {
            println!("  engine export warning: {:?} {:?}", d.source_location, d.loss_reason);
        }
        ruscore_io::save_app_score(&app, &copy)
    });
    let saved = result.and_then(|()| Ok(std::fs::read(&copy)?));
    let _ = std::fs::remove_file(&copy);
    let saved = saved?;

    let (names, before) = unpack(&original)?;
    let (new_names, after) = unpack(&saved)?;
    println!("  size {} -> {} bytes", original.len(), saved.len());
    for (name, size) in names.iter().filter(|(n, _)| !new_names.contains_key(*n) && !n.ends_with(".mscx")) {
        println!("  archive member lost: {name} ({size} bytes)");
    }
    let (before_xml, after_xml) = (Document::parse(&before)?, Document::parse(&after)?);
    let (old, new) = (music(&before_xml), music(&after_xml));
    let changed: Vec<_> = old.iter().filter(|(at, bar)| new.get(*at) != Some(*bar)).collect();
    println!("  bars whose notes changed: {} of {}", changed.len(), old.len());
    for (at, bar) in changed.iter().take(5) {
        println!("    staff {} bar {}: {bar:?}\n      -> {:?}", at.0, at.1, new.get(*at));
    }
    let (old, new) = (inventory(&before_xml), inventory(&after_xml));
    let mut lost: Vec<(usize, usize, &String)> = old
        .iter()
        .map(|(name, count)| (*count, new.get(name).copied().unwrap_or(0), name))
        .filter(|(count, left, _)| left < count)
        .collect();
    lost.sort_by_key(|(count, left, _)| std::cmp::Reverse(count - left));
    println!("  elements lost: {} kinds", lost.len());
    for (count, left, name) in lost.iter().filter(|l| !l.2.ends_with("/eid") && !l.2.starts_with("Style/")).take(70) {
        println!("    {name}: {count} -> {left}");
    }
    println!("  the user is told: {:#?}", ruscore_io::overwrite_losses(path));
    let mut warnings: BTreeMap<String, usize> = BTreeMap::new();
    for d in ruscore_io::mscz::loss_diagnostics(&before) {
        *warnings.entry(d.code).or_default() += 1;
    }
    println!("  engine import warnings: {warnings:?}");
    Ok(())
}

fn main() -> Result<()> {
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if files.is_empty() {
        return probe_features();
    }
    for file in &files {
        if let Err(error) = compare_file(file) {
            println!("  FAILED: {error}");
        }
    }
    Ok(())
}
