//! Tempo marks and gradual tempo changes in MuseScore files, with their words and their place
//! in the bar. The engine knows only one speed for a whole bar.
//!
//! The engine's text is changed bar by bar. Nothing is touched when the text and the score
//! disagree on how many bars there are.

use roxmltree::{Document, Node};
use ruscore_core::tempo::{
    beats_between, gradual_kind, gradual_word, is_tempo_text, place_after, retime, tempo_words, without_notes, written_changes,
    Gradual, Place,
};
use ruscore_core::{
    Duration, Measure, MeasureLength, MetronomeMark, MetronomeText, Note, NotationSpanner, NotationSpannerKind,
    NoteAddr, Score, Staff, StyledText, TempoChange, TextStyle, WrittenTempo,
};

const EPS: f64 = 1e-6;
const GRADUAL: &str = "GradualTempoChange";

/// Notes in tempo marks: MuseScore's symbol, the same as a character of its text font, and the
/// usual character for it.
const NOTES: [(&str, char, char, Duration); 5] = [
    ("metNoteWhole", '\u{ECA2}', '\u{1D15D}', Duration::Whole),
    ("metNoteHalfUp", '\u{ECA3}', '\u{1D15E}', Duration::Half),
    ("metNoteQuarterUp", '\u{ECA5}', '\u{2669}', Duration::Quarter),
    ("metNote8thUp", '\u{ECA7}', '\u{266A}', Duration::Eighth),
    ("metNote16thUp", '\u{ECA9}', '\u{1D161}', Duration::Sixteenth),
];
const DOT: (&str, char, char) = ("metAugmentationDot", '\u{ECB7}', '\u{1D16D}');

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

fn child_text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    Some(child(node, name)?.text()?.trim())
}

fn staves(score: &Score) -> impl Iterator<Item = &Staff> {
    score.parts.iter().flat_map(|p| &p.staves)
}

fn staves_mut(score: &mut Score) -> impl Iterator<Item = &mut Staff> {
    score.parts.iter_mut().flat_map(|p| &mut p.staves)
}

// ── words ──────────────────────────────────────────────────────────────────────────────

/// The words in a text element, with its notes as characters of MuseScore's font.
fn plain_text(node: Node) -> String {
    let mut out = String::new();
    for piece in node.descendants().filter(|n| n.is_text()) {
        let text = piece.text().unwrap_or("");
        if !piece.parent().is_some_and(|p| p.has_tag_name("sym")) {
            out.extend(text.chars().map(|c| {
                let known = NOTES.iter().map(|(_, own, usual, _)| (*own, *usual)).chain([(DOT.1, DOT.2)]);
                known.into_iter().find(|(_, usual)| *usual == c).map_or(c, |(own, _)| own)
            }));
        } else if text.trim() == "space" {
            out.push(' ');
        } else {
            let known = NOTES.iter().map(|(name, own, ..)| (*name, *own)).chain([(DOT.0, DOT.1)]);
            out.extend(known.into_iter().find(|(name, _)| *name == text.trim()).map(|(_, own)| own));
        }
    }
    out
}

/// What a tempo mark says: its words, and its metronome mark.
#[derive(Default)]
struct Says {
    words: Option<String>,
    mark: Option<MetronomeMark>,
}

/// Words with a metronome mark in them, such as "Lively (half note = 60)".
fn equation(text: &str) -> Option<Says> {
    let (left, right) = text.split_once('=')?;
    let left = left.trim_end();
    let bare = left.trim_end_matches([DOT.1, ' ', '\u{2009}', '\u{A0}']);
    let dots = left[bare.len()..].matches(DOT.1).count().min(3) as u8;
    let sign = bare.chars().last()?;
    let (.., unit) = NOTES.iter().find(|(_, own, ..)| *own == sign)?;
    let mut before = bare[..bare.len() - sign.len_utf8()].trim();
    // "60", "72.5", "60-66", or "ca. 120" up to a closing bracket.
    let right = right.trim();
    let end = if right.starts_with(|c: char| c.is_ascii_digit()) {
        right.find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ',' | '-' | '\u{2013}')).unwrap_or(right.len())
    } else {
        right.find(')').unwrap_or(right.len())
    };
    let number = right[..end].trim_end_matches(|c: char| !c.is_ascii_digit());
    let digits = number.trim_start_matches(|c: char| !c.is_ascii_digit());
    if digits.is_empty() || number.contains(|c| NOTES.iter().any(|(_, own, ..)| *own == c)) {
        return None;
    }
    let mut after = right[number.len()..].trim();
    let digits = &digits[..digits.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(digits.len())];
    let per_minute = digits.parse::<f64>().ok().filter(|n| (0.5..60000.0).contains(n))?.round() as u16;
    let mut mark = MetronomeMark::new(unit.clone(), per_minute);
    mark.beat_unit_dots = dots;
    if let (Some(words), ")") = (before.strip_suffix('('), after) {
        (before, after) = (words.trim_end(), "");
        mark.parentheses = true;
    }
    if !after.is_empty() || number != per_minute.to_string() {
        let (per_minute, before, after) = (number.to_string(), before.to_string(), after.to_string());
        mark.written = Some(MetronomeText { per_minute, before, after });
    }
    let words = format!("{before} {after}").trim().to_string();
    Some(Says { words: Some(words).filter(|w| !w.is_empty()), mark: Some(mark) })
}

fn says(node: Node) -> Says {
    let text = plain_text(node);
    equation(text.trim()).unwrap_or_else(|| {
        // Such as "quarter note = dotted quarter note", which stays as it is.
        let usual = |c: char| NOTES.iter().find(|(_, own, ..)| *own == c).map_or(c, |(_, _, usual, _)| *usual);
        let words: String = text.trim().chars().map(usual).map(|c| if c == DOT.1 { DOT.2 } else { c }).collect();
        Says { words: Some(words).filter(|w| !w.is_empty()), mark: None }
    })
}

fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let note = NOTES.iter().find(|(_, own, usual, _)| *own == c || *usual == c).map(|(name, ..)| *name);
        match (c, note.or((c == DOT.1 || c == DOT.2).then_some(DOT.0))) {
            (_, Some(name)) => out += &format!("<sym>{name}</sym>"),
            ('&', _) => out += "&amp;",
            ('<', _) => out += "&lt;",
            ('>', _) => out += "&gt;",
            _ => out.push(c),
        }
    }
    out
}

/// A `<Tempo>` with these words and mark. One that says nothing is hidden.
fn tempo_xml(bpm: f64, words: &str, mark: Option<&MetronomeMark>) -> String {
    let mark = mark.and_then(|m| Some((m, NOTES.iter().find(|(.., unit)| *unit == m.beat_unit)?.0)));
    let mut text = escape(words.trim());
    let mut follows = false;
    if let Some((mark, note)) = mark {
        if !text.is_empty() && !text.ends_with('(') {
            text.push(' ');
        }
        let dots = format!("<sym>{}</sym>", DOT.0).repeat(usize::from(mark.beat_unit_dots));
        let number = mark.written.as_ref().map_or(mark.per_minute.to_string(), |w| w.per_minute.clone());
        let (open, close) = if mark.parentheses { ("(", ")") } else { ("", "") };
        text += &format!("{open}<sym>{note}</sym>{dots} = {}{close}", escape(&number));
        if let Some(after) = mark.written.as_ref().map(|w| w.after.trim()).filter(|a| !a.is_empty()) {
            let space = if after.starts_with([')', ',', '.', ';']) { "" } else { " " };
            text += &format!("{space}{}", escape(after));
        }
        let speed = WrittenTempo::of(mark).map(|t| f64::from(t.per_minute) * t.unit.beats(t.dots));
        follows = speed.is_some_and(|s| (s - bpm).abs() <= 0.5);
    }
    let speed = bpm / 60.0;
    if text.is_empty() {
        return format!("<Tempo><tempo>{speed:.6}</tempo><visible>0</visible></Tempo>");
    }
    // Lets MuseScore change the speed when the number is edited there.
    let follow = if follows { "<followText>1</followText>" } else { "" };
    format!("<Tempo><tempo>{speed:.6}</tempo>{follow}<text>{text}</text></Tempo>")
}

// ── reading ────────────────────────────────────────────────────────────────────────────

/// Quarter notes in a MuseScore fraction of a whole note, such as "-1/4".
fn fraction(text: &str) -> Option<f64> {
    let (n, d) = text.trim().split_once('/')?;
    let (n, d): (f64, f64) = (n.trim().parse().ok()?, d.trim().parse().ok()?);
    (d != 0.0).then(|| 4.0 * n / d)
}

fn length(name: &str) -> Option<f64> {
    let quarters = match name {
        "long" => 16.0,
        "breve" => 8.0,
        "whole" => 4.0,
        "half" => 2.0,
        "quarter" => 1.0,
        "eighth" => 0.5,
        shorter => 4.0 / shorter.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<f64>().ok()?,
    };
    Some(quarters)
}

/// The tempo marks and starts of gradual changes in a bar, each with its place.
fn marks_in<'a, 'i>(measure: Node<'a, 'i>, bar_beats: f64) -> Vec<(f64, Node<'a, 'i>)> {
    const GRACE: [&str; 8] = [
        "acciaccatura", "appoggiatura", "grace4", "grace16", "grace32", "grace8after", "grace16after", "grace32after",
    ];
    let mut out = Vec::new();
    let voices: Vec<Node> = measure.children().filter(|c| c.has_tag_name("voice")).collect();
    // MuseScore 2 has no voices around the notes.
    for voice in if voices.is_empty() { vec![measure] } else { voices } {
        let mut at = 0.0;
        let mut tuplets: Vec<f64> = Vec::new();
        for node in voice.children().filter(Node::is_element) {
            match node.tag_name().name() {
                "Chord" | "Rest" | "MeasureRepeat" | "RepeatMeasure" if !GRACE.iter().any(|g| child(node, g).is_some()) => {
                    let name = child_text(node, "durationType").unwrap_or("measure");
                    let given = child_text(node, "duration").and_then(fraction);
                    if name == "measure" {
                        at += given.unwrap_or(bar_beats);
                        continue;
                    }
                    let dots: i32 = child_text(node, "dots").and_then(|d| d.parse().ok()).unwrap_or(0);
                    let whole = length(name).unwrap_or(0.0) * (2.0 - 0.5_f64.powi(dots));
                    at += given.unwrap_or(whole) * tuplets.iter().product::<f64>();
                }
                "Tuplet" => {
                    let number = |name| child_text(node, name).and_then(|n| n.parse::<f64>().ok());
                    tuplets.push(number("normalNotes").unwrap_or(1.0) / number("actualNotes").unwrap_or(1.0).max(1.0));
                }
                "endTuplet" => drop(tuplets.pop()),
                "location" => at += child_text(node, "fractions").and_then(fraction).unwrap_or(0.0),
                "Tempo" => out.push((at.max(0.0), node)),
                "Spanner" if child(node, GRADUAL).is_some() => out.push((at.max(0.0), node)),
                _ => {}
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Put the tempo marks found in MuseScore `text` on the score read from it. The engine has
/// already set the speed of each bar, but takes a tempo inside a bar for one at its start.
pub fn restore(score: &mut Score, text: &str) {
    if !text.contains("<Tempo>") && !text.contains(GRADUAL) {
        return;
    }
    let Ok(document) = Document::parse(text) else {
        return;
    };
    let Some(root) = child(document.root_element(), "Score") else {
        return;
    };
    let lengths: Vec<f64> = (0..score.measure_count()).map(|b| score.playback_measure_beats(b)).collect();
    // A change that starts at the place and lasts for these bars and quarter notes.
    let mut graduals: Vec<(usize, Place, Place, Node)> = Vec::new();
    let mut opening: Vec<(usize, f64)> = Vec::new();
    let mut read_first = false;
    let nodes = root.children().filter(|c| c.has_tag_name("Staff"));
    for (s, (staff, node)) in staves_mut(score).zip(nodes).enumerate() {
        let measures: Vec<Node> = node.children().filter(|c| c.has_tag_name("Measure")).collect();
        if measures.len() != staff.measures.len() {
            continue;
        }
        read_first |= s == 0;
        for (b, (bar, node)) in staff.measures.iter_mut().zip(measures).enumerate() {
            let marks = marks_in(node, lengths.get(b).copied().unwrap_or(4.0));
            if marks.iter().any(|(_, n)| n.has_tag_name("Tempo")) {
                bar.tempo = None;
                bar.metronome_mark = None;
            }
            for (beat, node) in marks {
                if node.has_tag_name("Tempo") {
                    let speed = child_text(node, "tempo").and_then(|t| t.parse::<f64>().ok());
                    let bpm = 60.0 * speed.filter(|q| q.is_finite() && *q > 0.0).unwrap_or(2.0);
                    let shown = child_text(node, "visible") != Some("0");
                    let says = child(node, "text").filter(|_| shown).map(says).unwrap_or_default();
                    if beat < EPS && bar.tempo.is_none() && (s, b) == (0, 0) {
                        opening.insert(0, (s, bpm));
                    } else if beat < EPS && b == 0 {
                        opening.push((s, bpm));
                    }
                    put_mark(bar, beat, bpm, says);
                } else if let Some(end) = child(node, "next").and_then(|n| child(n, "location")) {
                    let bars = child_text(end, "measures").and_then(|n| n.parse().ok()).unwrap_or(0);
                    let beats = child_text(end, "fractions").and_then(fraction).unwrap_or(0.0);
                    graduals.push((s, (b, beat), (bars, beats), node));
                }
            }
        }
    }
    if read_first {
        // The engine opens a score that has no tempo at its start with the first it finds.
        // MuseScore starts at 120. Without any tempo in the file nothing was found.
        score.settings.tempo_bpm = opening.first().map_or(120, |(_, bpm)| bpm.round().clamp(1.0, 65535.0) as u16);
        if let Some(first) = staves_mut(score).next().and_then(|s| s.measures.first_mut()) {
            first.tempo = None;
            first.tempo_changes.retain(|c| c.position_beats > EPS);
        }
    }
    for (s, start, (bars, beats), node) in graduals {
        let Some(line) = child(node, GRADUAL) else { continue };
        let kind = child_text(line, "tempoChangeType").unwrap_or("undefined");
        let mut gradual = Gradual::new(kind, beats_between(score, start, (start.0 + bars, start.1 + beats)));
        gradual.factor = child_text(line, "tempoChangeFactor").and_then(|f| f.parse().ok());
        gradual.line = child_text(line, "lineVisible") != Some("0");
        let words = child(line, "beginText").map(plain_text).unwrap_or_default();
        let words = if words.trim().is_empty() { gradual_word(kind) } else { words.trim() };
        if let Some(bar) = staves_mut(score).nth(s).and_then(|s| s.measures.get_mut(start.0)) {
            bar.texts.push(gradual.text(words, start.1));
        }
    }
    retime(score);
}

fn put_mark(bar: &mut Measure, beat: f64, bpm: f64, says: Says) {
    if beat < EPS {
        bar.tempo = Some(bpm.round().clamp(1.0, 65535.0) as u16);
        if (bpm - bpm.round()).abs() > 1e-3 {
            bar.tempo_changes.insert(0, TempoChange::new(0.0, bpm));
        }
        bar.tempo_text = says.words;
        bar.metronome_mark = says.mark;
        return;
    }
    bar.tempo_changes.retain(|c| (c.position_beats - beat).abs() > EPS);
    bar.tempo_changes.push(TempoChange::new(beat, bpm));
    if says.words.is_some() || says.mark.is_some() {
        let mut text = StyledText::new(TextStyle::Generic, says.words.unwrap_or_default());
        text.metronome = says.mark;
        text.position_beats = Some(beat);
        text.placement = Some("above".to_string());
        bar.texts.push(text);
    }
}

// ── writing ────────────────────────────────────────────────────────────────────────────

/// Whether `score` has marks only this module can write.
pub fn needed(score: &Score) -> bool {
    staves(score).flat_map(|s| &s.measures).any(|m| {
        m.metronome_mark.is_some()
            || m.tempo_text.is_some()
            || !m.tempo_changes.is_empty()
            || m.texts.iter().any(|t| Gradual::of(t).is_some() || t.metronome.is_some())
    })
}

/// `score` without the texts that [`write`] adds, which the engine would write as staff text.
pub fn without_marks(score: &Score) -> Score {
    let mut out = score.clone();
    for (bar, whole) in staves_mut(&mut out).flat_map(|s| &mut s.measures).zip(staves(score).flat_map(|s| &s.measures)) {
        bar.texts.retain(|t| Gradual::of(t).is_none() && !is_tempo_text(whole, t));
    }
    out
}

/// What goes at each place of a staff: its tempo marks, and both ends of its gradual changes.
fn items(score: &Score, index: usize, staff: &Staff) -> Vec<(Place, String)> {
    let mut out = Vec::new();
    let opens = |m: &Measure| m.tempo.is_some() || m.metronome_mark.is_some() || m.tempo_text.is_some();
    // An opening tempo on another staff must not be spoiled by a hidden one on the first.
    let elsewhere = staves(score).skip(1).any(|s| s.measures.first().is_some_and(opens));
    for (b, bar) in staff.measures.iter().enumerate() {
        let mark = bar.metronome_mark.as_ref();
        let first = (index, b) == (0, 0);
        if opens(bar) || (first && !elsewhere) {
            let marked = mark.and_then(WrittenTempo::of).map(|t| f64::from(t.quarters_per_minute()));
            let exact = bar.tempo_changes.iter().find(|c| c.position_beats.abs() < EPS).map(|c| c.bpm);
            let bpm = bar.tempo.map(|bpm| exact.filter(|e| (e - f64::from(bpm)).abs() <= 0.5).unwrap_or(f64::from(bpm)));
            let opening = first.then_some(f64::from(score.settings.tempo_bpm));
            let bpm = bpm.or(opening).or(marked).unwrap_or(120.0);
            out.push(((b, 0.0), tempo_xml(bpm, tempo_words(bar), mark)));
        }
        let text_at = |at: f64| bar.texts.iter().find(|t| is_tempo_text(bar, t) && (at_of(t) - at).abs() < EPS);
        let mut places: Vec<(f64, f64)> = written_changes(bar).map(|c| (c.position_beats, c.bpm)).collect();
        for text in bar.texts.iter().filter(|t| at_of(t) > EPS) {
            let speed = text.metronome.as_ref().and_then(WrittenTempo::of);
            if let Some(speed) = speed.filter(|_| !places.iter().any(|p| (p.0 - at_of(text)).abs() < EPS)) {
                places.push((at_of(text), f64::from(speed.quarters_per_minute())));
            }
        }
        for (at, bpm) in places {
            let text = text_at(at);
            let mark = text.and_then(|t| t.metronome.as_ref());
            let before = mark.and_then(|m| m.written.as_ref()).map(|w| w.before.as_str());
            let words = before.unwrap_or(text.map_or("", |t| &t.text));
            out.push(((b, at), tempo_xml(bpm, words, mark)));
        }
        for text in &bar.texts {
            let Some(gradual) = Gradual::of(text) else { continue };
            let start = (b, at_of(text));
            let end = place_after(score, start, gradual.beats);
            let far = |from: Place, to: Place| {
                let bars = to.0 as i64 - from.0 as i64;
                let bars = if bars == 0 { String::new() } else { format!("<measures>{bars}</measures>") };
                format!("<location>{bars}{}</location>", fractions(to.1 - from.1))
            };
            let factor = gradual.factor.map(|f| format!("<tempoChangeFactor>{f}</tempoChangeFactor>"));
            let line = if gradual.line { "" } else { "<lineVisible>0</lineVisible>" };
            let xml = format!(
                "<Spanner type=\"{GRADUAL}\"><{GRADUAL}><tempoChangeType>{}</tempoChangeType>{}{line}\
                 <beginText>{}</beginText></{GRADUAL}><next>{}</next></Spanner>",
                escape(&gradual.kind),
                factor.unwrap_or_default(),
                escape(&text.text),
                far(start, end),
            );
            out.push((start, xml));
            let back = far(end, start);
            out.push((end, format!("<Spanner type=\"{GRADUAL}\"><prev>{back}</prev></Spanner>")));
        }
    }
    out
}

fn at_of(text: &StyledText) -> f64 {
    text.position_beats.unwrap_or(0.0)
}

/// A move of the place in a bar, in MuseScore's fractions of a whole note.
fn fractions(beats: f64) -> String {
    let sign = if beats < 0.0 { "-" } else { "" };
    let length = MeasureLength::from_beats(beats.abs());
    length.map_or(String::new(), |l| format!("<fractions>{sign}{}/{}</fractions>", l.numerator, l.denominator))
}

/// Add the tempo marks of `score` to the MuseScore text written from it [`without_marks`].
pub fn write(text: &mut String, score: &Score) {
    const BAR: &str = "<Measure number=";
    const END: &str = "</Measure>";
    let count: usize = staves(score).map(|s| s.measures.len()).sum();
    if text.matches(BAR).count() != count || text.matches(END).count() != count {
        return;
    }
    let mut rest = text.as_str();
    let mut out = String::with_capacity(text.len());
    for (s, staff) in staves(score).enumerate() {
        let items = items(score, s, staff);
        for (b, bar) in staff.measures.iter().enumerate() {
            let (Some(start), Some(end)) = (rest.find(BAR), rest.find(END)) else {
                return;
            };
            out += &rest[..start];
            let mut xml = rest[start..end].to_string();
            if let Some(old) = xml.find("<Tempo>") {
                let until = xml[old..].find("</Tempo>").map_or(xml.len(), |i| old + i + "</Tempo>".len());
                xml.replace_range(old..until, "");
            }
            // Ends come before starts.
            let mut here: Vec<_> = items.iter().filter(|(at, _)| at.0 == b).collect();
            here.sort_by(|(a, x), (b, y)| a.1.total_cmp(&b.1).then(y.contains("<prev>").cmp(&x.contains("<prev>"))));
            let mut groups: Vec<(f64, String)> = Vec::new();
            for ((_, beat), item) in here {
                match groups.last_mut().filter(|g| (g.0 - beat).abs() < EPS) {
                    Some(group) => group.1 += item,
                    None => groups.push((*beat, item.clone())),
                }
            }
            for (beat, items) in groups {
                insert(&mut xml, bar, beat, &items);
            }
            out += &xml;
            rest = &rest[end..];
            // The end tag stays with what follows, where the next search must not find it again.
            out += END;
            rest = &rest[END.len()..];
        }
    }
    *text = out + rest;
}

/// Put `item` into the bar `xml` before the note at `beat`.
fn insert(xml: &mut String, bar: &Measure, beat: f64, item: &str) {
    const VOICE: &str = "<voice>";
    let voices: Vec<usize> = xml.match_indices(VOICE).map(|(at, _)| at + VOICE.len()).collect();
    let Some(&first) = voices.first() else {
        return;
    };
    let head = after_signatures(xml, first);
    if beat < EPS {
        xml.insert_str(head, item);
        return;
    }
    let moved = |beats: f64| format!("<location>{}</location>", fractions(beats));
    // Behind a note that is still sounding there, from where MuseScore moves back.
    let mut behind: Option<(usize, f64)> = None;
    for (voice, start) in bar.voices.iter().zip(voices) {
        let stop = start + xml[start..].find("</voice>").unwrap_or(xml.len() - start);
        let part = &xml[start..stop];
        let mut heads: Vec<usize> = ["<Chord>", "<Rest>"].iter().flat_map(|t| part.match_indices(t)).map(|f| f.0).collect();
        heads.sort_unstable();
        if heads.len() != voice.len() || heads.is_empty() {
            continue;
        }
        heads.push(part.rfind("<BarLine>").unwrap_or(part.len()));
        // The first grace note before a note stands at the same place as the note.
        let mut at = 0.0;
        let lengths = voice.iter().map(|n| if n.is_grace { 0.0 } else { Note::beats(n) });
        for (length, head) in [0.0].into_iter().chain(lengths).zip(heads) {
            at += length;
            if (at - beat).abs() < EPS {
                xml.insert_str(start + head, item);
                return;
            }
            if at > beat {
                behind = behind.or(Some((start + head, at - beat)));
                break;
            }
        }
    }
    let (place, back) = behind.unwrap_or((head, -beat));
    xml.insert_str(place, &format!("{}{item}{}", moved(-back), moved(back)));
}

/// The place behind the key, meter, clef and endings that open a bar.
fn after_signatures(xml: &str, mut at: usize) -> usize {
    loop {
        let opening = ["KeySig", "TimeSig", "Clef", "Spanner"].into_iter().find(|name| {
            let tag = xml[at..].strip_prefix('<').and_then(|rest| rest.strip_prefix(name));
            tag.is_some_and(|rest| rest.starts_with(['>', ' ']))
        });
        let volta = |name: &str| name != "Spanner" || xml[at..].starts_with("<Spanner type=\"Volta\"");
        let Some(name) = opening.filter(|name| volta(name)) else {
            return at;
        };
        let end = format!("</{name}>");
        let Some(found) = xml[at..].find(&end) else {
            return at;
        };
        at += found + end.len();
    }
}

// ── MusicXML ───────────────────────────────────────────────────────────────────────────

/// `score` with every gradual change as words and a dashed line, which MusicXML has.
pub fn for_musicxml(score: &Score) -> Score {
    let mut out = without_notes(score).into_owned();
    // The writer gives a mark without a speed of its own no sound.
    let opening = score.settings.tempo_bpm;
    let silent = !staves(score).any(|s| s.measures.first().is_some_and(|m| m.tempo.is_some()));
    if let Some(first) = staves_mut(&mut out).next().and_then(|s| s.measures.first_mut()).filter(|_| silent) {
        if first.metronome_mark.is_some() || first.tempo_text.is_some() {
            first.tempo = Some(opening);
        }
    }
    let mut count = 0;
    for (p, part) in score.parts.iter().enumerate() {
        for (s, staff) in part.staves.iter().enumerate() {
            for (b, bar) in staff.measures.iter().enumerate() {
                for text in &bar.texts {
                    let Some(gradual) = Gradual::of(text).filter(|g| g.line) else { continue };
                    let (mut bar_at_end, mut beat) = place_after(score, (b, at_of(text)), gradual.beats);
                    if beat < EPS && bar_at_end > b {
                        bar_at_end -= 1;
                        beat = score.playback_measure_beats(bar_at_end);
                    }
                    let note = |bar: usize, beat: f64, last: bool| {
                        let voice = staff.measures.get(bar)?.voices.first()?;
                        let mut onset = 0.0;
                        let mut found = None;
                        for (n, note) in voice.iter().enumerate().filter(|(_, n)| !n.is_grace) {
                            // The note that sounds at a start, or that sounds up to an end.
                            if onset < beat + if last { -EPS } else { EPS } {
                                found = Some(n);
                            }
                            onset += Note::beats(note);
                        }
                        Some(NoteAddr { part: p, staff: s, measure: bar, voice: 0, note: found? })
                    };
                    let ends = note(b, at_of(text), false).zip(note(bar_at_end, beat, true));
                    let Some((start, end)) = ends.filter(|(a, z)| (a.measure, a.note) <= (z.measure, z.note)) else {
                        continue;
                    };
                    let id = format!("tempo-line-{count}");
                    let mut line = NotationSpanner::new(id, NotationSpannerKind::Dashes, start, end);
                    line.placement = Some("above".to_string());
                    // Numbers only have to differ among lines that overlap.
                    line.number = Some(6 - (count % 2) as u16);
                    count += 1;
                    out.spanners.push(line);
                }
            }
        }
    }
    out
}

/// Take the first tempo of a score from MusicXML as its opening one if it stands at the start.
pub fn open_with_first_tempo(score: &mut Score) {
    let first = staves(score).find_map(|s| s.measures.first()?.tempo);
    if let Some(bpm) = first {
        score.settings.tempo_bpm = bpm;
    }
}

/// Let "rit. - - -" and the like in a score from MusicXML change the tempo. The steps in the
/// file, if it has any, say how much.
pub fn adopt_from_musicxml(score: &mut Score) {
    for line in std::mem::take(&mut score.spanners) {
        let adopted = line.kind == NotationSpannerKind::Dashes && adopt(score, &line);
        if !adopted {
            score.spanners.push(line);
        }
    }
    retime(score);
}

fn adopt(score: &mut Score, line: &NotationSpanner) -> bool {
    let staff = |a: &NoteAddr| score.parts.get(a.part).and_then(|p| p.staves.get(a.staff));
    let onset = |a: &NoteAddr, after: usize| {
        let voice = staff(a)?.measures.get(a.measure)?.voices.get(a.voice)?;
        Some((a.measure, voice.iter().take(a.note + after).map(Note::beats).sum::<f64>()))
    };
    let (Some(start), Some(end)) = (onset(&line.start, 0), onset(&line.end, 1)) else {
        return false;
    };
    let Some(bar) = staff(&line.start).and_then(|s| s.measures.get(start.0)) else {
        return false;
    };
    // The words stand at the first note or between it and the one before.
    let near = |t: &&(usize, &StyledText)| (at_of(t.1) - start.1).abs() < 4.0 && Gradual::of(t.1).is_none();
    let texts: Vec<_> = bar.texts.iter().enumerate().filter(|(_, t)| gradual_kind(&t.text).is_some()).collect();
    let away = |t: &(usize, &StyledText)| (at_of(t.1) - start.1).abs();
    let Some((index, text)) = texts.iter().filter(near).min_by(|a, b| away(a).total_cmp(&away(b))).copied() else {
        return false;
    };
    let Some(kind) = gradual_kind(&text.text) else {
        return false;
    };
    let from = (start.0, at_of(text));
    // A speed given with the words is already the slower one.
    let given = |m: &Measure| {
        (from.1 < EPS && m.tempo.is_some())
            || m.tempo_changes.iter().any(|c| (c.position_beats - from.1).abs() < EPS)
    };
    if staves(score).filter_map(|s| s.measures.get(from.0)).any(given) {
        return false;
    }
    let mut gradual = Gradual::new(kind, beats_between(score, from, end));
    if gradual.beats < EPS {
        return false;
    }
    let mut last = None;
    for (b, m) in staves(score).flat_map(|s| s.measures.iter().enumerate()) {
        for c in &m.tempo_changes {
            let after = beats_between(score, from, (b, c.position_beats));
            let inside = after > EPS && after < gradual.beats - EPS;
            if inside && last.is_none_or(|(at, _)| after > at) {
                last = Some((after, c.bpm));
            }
        }
    }
    if let Some((_, bpm)) = last {
        let now = speed_before(score, from);
        let factor = (bpm / now * 1000.0).round() / 1000.0;
        gradual.factor = Some(factor).filter(|f| (f - gradual.reached()).abs() > 0.005);
    }
    let words = text.text.clone();
    let staff = score.parts.get_mut(line.start.part).and_then(|p| p.staves.get_mut(line.start.staff));
    if let Some(bar) = staff.and_then(|s| s.measures.get_mut(start.0)) {
        bar.texts[index] = gradual.text(&words, from.1);
        if bar.expression_text.as_deref() == Some(words.as_str()) {
            bar.expression_text = None;
        }
    }
    true
}

/// The speed just before a place.
fn speed_before(score: &Score, at: Place) -> f64 {
    let mut now = f64::from(score.settings.tempo_bpm);
    for b in 0..=at.0 {
        let bars = || staves(score).filter_map(move |s| s.measures.get(b));
        now = bars().find_map(|m| m.tempo).map_or(now, f64::from);
        let changes = bars().find(|m| !m.tempo_changes.is_empty());
        let before = changes.iter().flat_map(|m| &m.tempo_changes).filter(|c| b < at.0 || c.position_beats < at.1 + EPS);
        now = before.max_by(|a, b| a.position_beats.total_cmp(&b.position_beats)).map_or(now, |c| c.bpm);
    }
    now
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::tempo::tempo_words_at;
    use ruscore_core::{to_playback_events, AppScore, PlaybackOptions};

    const QUARTER: &str = "<Chord><durationType>quarter</durationType><Note><pitch>60</pitch><tpc>14</tpc></Note></Chord>";

    /// A MuseScore file with this in the first voice of each bar, on each staff.
    fn file(staves: &[&[&str]]) -> String {
        let mut parts = String::new();
        let mut music = String::new();
        for (i, bars) in staves.iter().enumerate() {
            let id = i + 1;
            parts += &format!(
                "<Part><Staff id=\"{id}\"/><trackName>Flute</trackName><Instrument><Channel>\
                 <program value=\"73\"/></Channel></Instrument></Part>"
            );
            let bars: String = bars
                .iter()
                .enumerate()
                .map(|(b, bar)| {
                    let time = if b == 0 { "<TimeSig><sigN>4</sigN><sigD>4</sigD></TimeSig>" } else { "" };
                    format!("<Measure><voice>{time}{}</voice></Measure>", bar.replace('*', QUARTER))
                })
                .collect();
            music += &format!("<Staff id=\"{id}\">{bars}</Staff>");
        }
        format!("<museScore version=\"4.50\"><Score>{parts}{music}</Score></museScore>")
    }

    fn read(text: &str) -> Score {
        crate::import_bytes(text.as_bytes(), "mscx").unwrap()
    }

    fn saved(score: &Score) -> String {
        String::from_utf8(crate::export_bytes(score, "mscx").unwrap()).unwrap()
    }

    fn mark(speed: f64, text: &str) -> String {
        format!("<Tempo><tempo>{speed}</tempo><text>{text}</text></Tempo>")
    }

    /// Every tempo mark and gradual change of a file: staff, bar, place and what it is.
    fn marks(text: &str) -> Vec<String> {
        let document = Document::parse(text).unwrap();
        let root = child(document.root_element(), "Score").unwrap();
        let mut out = Vec::new();
        for (s, staff) in root.children().filter(|c| c.has_tag_name("Staff")).enumerate() {
            for (b, bar) in staff.children().filter(|c| c.has_tag_name("Measure")).enumerate() {
                for (at, node) in marks_in(bar, 4.0) {
                    let speed = child_text(node, "tempo").and_then(|t| t.parse::<f64>().ok());
                    let words = child(node, "text").map(plain_text).unwrap_or_default();
                    let hidden = if child_text(node, "visible") == Some("0") { " hidden" } else { "" };
                    let what = match speed {
                        Some(speed) => format!("{:.0} {words}", speed * 60.0).trim_end().to_string() + hidden,
                        None => child_text(child(node, GRADUAL).unwrap(), "tempoChangeType").unwrap().to_string(),
                    };
                    out.push(format!("{s}/{b}/{at}: {}", what));
                }
            }
        }
        out
    }

    #[test]
    fn words_and_number_survive_together_and_apart() {
        let note = "<sym>metNoteQuarterUp</sym>";
        let dotted = "<sym>metNoteQuarterUp</sym><sym>metAugmentationDot</sym>";
        for (speed, text, words) in [
            (2.2, format!("Allegro {note} = 132"), "Allegro"),
            (2.2, "Allegro".to_string(), "Allegro"),
            (2.2, format!("{note} = 132"), ""),
            (1.5, format!("Lively ({dotted} = 60)"), "Lively"),
            (2.0, format!("Con moto, {note} = ca. 120"), "Con moto,"),
            (2.0, format!("Swing ({note} = 120), freely"), "Swing ("),
            (1.2, format!("{note} = 72.5"), ""),
            (2.0, format!("{note} = {dotted}"), "\u{2669} = \u{2669}\u{1D16D}"),
            (2.0, "Fast &amp; loud".to_string(), "Fast & loud"),
        ] {
            let original = file(&[&["****", &(mark(speed, &text) + "****")]]);
            let opening = file(&[&[&(mark(speed, &text) + "****"), "****"]]);
            for (bar, original) in [(1, original), (0, opening)] {
                let score = read(&original);
                assert_eq!(tempo_words_at(&score, bar), words, "{text}");
                let copy = saved(&score);
                let left = |t: &str| marks(t).into_iter().find(|m| m.starts_with(&format!("0/{bar}/")));
                assert_eq!(left(&copy), left(&original), "{text}");
                assert_eq!(saved(&read(&copy)), copy, "{text}");
            }
        }
    }

    #[test]
    fn marks_stay_on_their_staff_and_beat() {
        let first = [mark(1.5, "Slow") + "****", "**".to_string() + &mark(3.0, "Fast") + "**", "****".into()];
        let second = ["****".to_string(), "****".into(), mark(1.0, "Lento") + "****"];
        let bars = |b: &'static [String; 3]| b.each_ref().map(|s| s.as_str());
        let (first, second): (&'static _, &'static _) = (Box::leak(Box::new(first)), Box::leak(Box::new(second)));
        let original = file(&[&bars(first), &bars(second)]);
        let score = read(&original);
        let expected = ["0/0/0: 90 Slow", "0/1/2: 180 Fast", "1/2/0: 60 Lento"];
        assert_eq!(marks(&original), expected);
        assert_eq!(marks(&saved(&score)), expected);
        let events = to_playback_events(&score, &PlaybackOptions::default());
        let times: Vec<f64> = events.iter().filter(|e| e.part_index == 0).map(|e| e.time_secs).collect();
        let gap = |i: usize| times[i + 1] - times[i];
        assert!((gap(5) - 60.0 / 90.0).abs() < 1e-6 && (gap(6) - 60.0 / 180.0).abs() < 1e-6, "{times:?}");
        assert!((gap(8) - 1.0).abs() < 1e-6, "{times:?}");
    }

    #[test]
    fn hidden_and_missing_tempos_do_not_appear_on_the_page() {
        let hidden = "**<Tempo><tempo>3</tempo><visible>0</visible><text>Fast</text></Tempo>**";
        let score = read(&file(&[&["****", hidden]]));
        assert_eq!(score.settings.tempo_bpm, 120);
        assert!(score.parts[0].staves[0].measures[1].texts.is_empty());
        assert_eq!(marks(&saved(&score)), ["0/0/0: 120 hidden", "0/1/2: 180 hidden"]);
        // A tempo that opens the second staff rules, without another over the first.
        let other = mark(1.0, "Lento") + "****";
        let score = read(&file(&[&["****"], &[&other]]));
        assert_eq!(marks(&saved(&score)), ["1/0/0: 60 Lento"]);
        assert_eq!(score.settings.tempo_bpm, 60);
    }

    fn gradual(kind: &str, more: &str, bars: usize, fractions: &str) -> String {
        format!(
            "<Spanner type=\"GradualTempoChange\"><GradualTempoChange><tempoChangeType>{kind}</tempoChangeType>{more}\
             </GradualTempoChange><next><location><measures>{bars}</measures><fractions>{fractions}</fractions>\
             </location></next></Spanner>"
        )
    }

    #[test]
    fn gradual_changes_play_and_survive_saving() {
        let start = "*".to_string() + &gradual("ritardando", "<beginText>poco rit.</beginText>", 1, "1/4") + "***";
        let accel = gradual("accelerando", "<tempoChangeFactor>2</tempoChangeFactor><lineVisible>0</lineVisible>", 0, "3/8");
        let accel = "**".to_string() + &accel + "**";
        let original = file(&[&[&start, "****", &accel, "****"]]);
        let score = read(&original);
        let gradual = |score: &Score, bar: usize| {
            let text = &score.parts[0].staves[0].measures[bar].texts[0];
            (text.text.clone(), text.position_beats, Gradual::of(text).unwrap())
        };
        let (words, at, rit) = gradual(&score, 0);
        assert_eq!((words.as_str(), at, rit.beats, rit.reached()), ("poco rit.", Some(1.0), 5.0, 0.75));
        let (words, at, accel) = gradual(&score, 2);
        assert_eq!((words.as_str(), at, accel.beats, accel.reached()), ("accel.", Some(2.0), 1.5, 2.0));
        assert!(rit.line && !accel.line);
        let events = to_playback_events(&score, &PlaybackOptions::default());
        let last = |n: usize| events[events.len() - n].time_secs;
        let speed = 60.0 / (last(1) - last(2));
        assert!((speed - 120.0 * 0.75 * 2.0).abs() < 0.1, "{speed}");

        let copy = saved(&score);
        assert_eq!(marks(&copy), ["0/0/0: 120 hidden", "0/0/1: ritardando", "0/2/2: accelerando"]);
        let again = read(&copy);
        for bar in [0, 2] {
            assert_eq!(gradual(&again, bar), gradual(&score, bar));
        }
        assert_eq!(saved(&again), copy);
        // Both ends say how far the other is.
        assert_eq!(copy.matches("<location><measures>1</measures><fractions>1/4</fractions>").count(), 1);
        assert_eq!(copy.matches("<location><measures>-1</measures><fractions>-1/4</fractions>").count(), 1);
    }

    #[test]
    fn marks_inside_long_notes_and_tuplets_keep_their_place() {
        let whole = "<Chord><durationType>whole</durationType><Note><pitch>60</pitch><tpc>14</tpc></Note></Chord>";
        let inside = format!(
            "{whole}<location><fractions>-1/2</fractions></location>{}{}<location><fractions>1/2</fractions></location>",
            mark(3.0, "Fast"),
            gradual("rallentando", "", 1, "-1/2"),
        );
        let eighth = QUARTER.replace("quarter", "eighth");
        let triplet = format!(
            "*<Tuplet><normalNotes>2</normalNotes><actualNotes>3</actualNotes><baseNote>eighth</baseNote></Tuplet>\
             {eighth}{eighth}{}{eighth}<endTuplet/>**",
            mark(1.0, "Slow"),
        );
        let score = read(&file(&[&[&inside, &triplet]]));
        let bars = &score.parts[0].staves[0].measures;
        assert_eq!(bars[0].voices[0].len(), 1);
        assert_eq!(bars[0].texts.iter().map(|t| t.position_beats).collect::<Vec<_>>(), [Some(2.0); 2]);
        assert_eq!(Gradual::of(&bars[0].texts[1]).unwrap().beats, 2.0);
        assert!((bars[1].texts[0].position_beats.unwrap() - 5.0 / 3.0).abs() < 1e-6);
        let copy = saved(&score);
        let again = read(&copy);
        assert_eq!(again.parts[0].staves[0].measures[0].voices[0].len(), 1);
        assert_eq!(saved(&again), copy);
        assert_eq!(marks(&copy)[1..3], ["0/0/2: 180 Fast", "0/0/2: rallentando"]);
    }

    #[test]
    fn edits_survive_both_formats() {
        let mut app = AppScore::new_with_score(read(&file(&[&["****", "****", "****", "****", "****"]])));
        app.set_tempo_mark(0, "Allegro", WrittenTempo::quarter(132)).unwrap();
        app.toggle_gradual((1, 1.0), 5.0, "rallentando").unwrap();
        app.toggle_a_tempo((3, 2.0)).unwrap();
        let events = |score: &Score| -> Vec<i64> {
            let events = to_playback_events(score, &PlaybackOptions::default());
            events.iter().map(|e| (e.time_secs * 1000.0).round() as i64).collect()
        };
        for extension in ["mscx", "mscz", "musicxml"] {
            let bytes = crate::export_bytes(app.score(), extension).unwrap();
            let read = crate::import_bytes(&bytes, extension).unwrap();
            assert_eq!(tempo_words_at(&read, 0), "Allegro", "{extension}");
            let read = AppScore::new_with_score(read);
            assert!(read.has_gradual_at((1, 1.0), "rallentando"), "{extension}");
            assert!(read.has_a_tempo_at((3, 2.0)), "{extension}");
            for (a, b) in events(read.score()).iter().zip(events(app.score())) {
                assert!((a - b).abs() <= 2, "{extension}: {a} {b}");
            }
        }
        let midi = crate::export_bytes(app.score(), "mid").unwrap();
        let read = crate::import_bytes(&midi, "mid").unwrap();
        let speeds: Vec<Option<u16>> = read.parts[0].staves[0].measures.iter().map(|m| m.tempo).collect();
        assert_eq!(speeds[3], Some(99), "{speeds:?}");
    }

    #[test]
    fn musicxml_lines_of_other_kinds_are_left_alone() {
        let mut score = read(&file(&[&["****", "****"]]));
        let mut text = StyledText::new(TextStyle::Expression, "cresc.");
        text.position_beats = Some(0.0);
        score.parts[0].staves[0].measures[0].texts.push(text);
        let at = |note| NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note };
        score.spanners.push(NotationSpanner::new("x", NotationSpannerKind::Dashes, at(0), at(3)));
        adopt_from_musicxml(&mut score);
        assert_eq!(score.spanners.len(), 1);
        assert!(Gradual::of(&score.parts[0].staves[0].measures[0].texts[0]).is_none());
    }
}
