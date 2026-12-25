//! Instrument names in MuseScore files: a long one for the first line and a short one for the
//! others. The engine keeps only the one that MuseScore shows in its lists.

use roxmltree::{Document, Node};
use ruscore_core::Score;

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

/// The words of a name, which may have tags for its font.
fn words(node: Node) -> String {
    node.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect::<String>().trim().to_string()
}

pub fn restore(score: &mut Score, text: &str) {
    let Ok(document) = Document::parse(text) else { return };
    let Some(root) = child(document.root_element(), "Score") else { return };
    let parts: Vec<Node> = root.children().filter(|c| c.has_tag_name("Part")).collect();
    if parts.len() != score.parts.len() {
        return;
    }
    for (part, node) in score.parts.iter_mut().zip(parts) {
        let Some(instrument) = child(node, "Instrument") else { continue };
        let name = |tag| child(instrument, tag).map(words);
        if let Some(long) = name("longName").filter(|name| !name.is_empty()) {
            part.name = long;
        }
        if let Some(short) = name("shortName") {
            part.short_name = short;
        }
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Add the names of `score` to the MuseScore text written from it.
pub fn write(text: &mut String, score: &Score) {
    let mut at = 0;
    for part in &score.parts {
        let Some(found) = text[at..].find("<Instrument") else { return };
        let Some(end) = text[at + found..].find('>') else { return };
        at += found + end + 1;
        let (long, short) = (escaped(&part.name), escaped(&part.short_name));
        let names = format!("<longName>{long}</longName><shortName>{short}</shortName><trackName>{long}</trackName>");
        text.insert_str(at, &names);
        at += names.len();
    }
}

#[cfg(test)]
mod tests {
    use crate::{export_bytes, import_bytes};
    use ruscore_core::Score;

    #[test]
    fn both_names_survive_saving() {
        let mut score = Score::new("Names", 120, 4, 4, 0, 2);
        score.parts.push(score.parts[0].clone());
        score.parts[1].id = "second".into();
        for (part, (long, short)) in score.parts.iter_mut().zip([("Lead & Solo", "L. & S."), ("Violin 2", "")]) {
            (part.name, part.short_name) = (long.into(), short.into());
        }
        for kind in ["mscx", "mscz", "musicxml"] {
            let loaded = import_bytes(&export_bytes(&score, kind).unwrap(), kind).unwrap();
            let names: Vec<_> = loaded.parts.iter().map(|p| (p.name.as_str(), p.short_name.as_str())).collect();
            assert_eq!(names, [("Lead & Solo", "L. & S."), ("Violin 2", "")], "{kind}");
        }
        let text = String::from_utf8(export_bytes(&score, "mscx").unwrap()).unwrap();
        assert!(text.contains("<Instrument><longName>Lead &amp; Solo</longName><shortName>L. &amp; S.</shortName>"));
    }

    #[test]
    fn the_long_name_of_a_musescore_file_is_used() {
        let text = "<museScore version=\"4.50\"><Score><Part id=\"1\"><Staff id=\"1\"/><trackName></trackName>\
            <Instrument id=\"cello\"><longName><font size=\"12\"/>Tenor &amp; Bass</longName>\
            <shortName><font size=\"12\"/>T. B.</shortName><trackName></trackName></Instrument></Part>\
            <Staff id=\"1\"><Measure><voice><Rest><durationType>measure</durationType><duration>4/4</duration></Rest>\
            </voice></Measure></Staff></Score></museScore>";
        let score = import_bytes(text.as_bytes(), "mscx").unwrap();
        assert_eq!((score.parts[0].name.as_str(), score.parts[0].short_name.as_str()), ("Tenor & Bass", "T. B."));
    }
}
