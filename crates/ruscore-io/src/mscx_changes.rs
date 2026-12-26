//! Instrument changes and repeat counts in MuseScore files, which the engine leaves out.

use roxmltree::{Document, Node};
use ruscore_core::instruments::preset;
use ruscore_core::mid_changes::{put_repeat_times, repeat_times, MAX_TIMES};
use ruscore_core::{InstrumentDefinition, Measure, Score};

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

fn words(node: Node) -> String {
    node.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect::<String>().trim().to_string()
}

/// The instrument a bar starts with. One that comes after the first notes is left out, as the
/// score can only change instruments between bars.
fn change(bar: Node, channel: u8) -> Option<InstrumentDefinition> {
    let node = bar.descendants().find(|n| n.has_tag_name("InstrumentChange"))?;
    let music = |n: &Node| n.has_tag_name("Chord") || n.has_tag_name("Rest") || n.has_tag_name("location");
    if node.prev_siblings().skip(1).any(|n| music(&n)) {
        return None;
    }
    let instrument = child(node, "Instrument")?;
    let program = instrument.descendants().find(|n| n.has_tag_name("program"));
    let program = program.and_then(|p| p.attribute("value")?.parse().ok());
    let named = ["trackName", "longName"].iter().find_map(|n| child(instrument, n).map(words).filter(|w| !w.is_empty()));
    let said = child(node, "text").map(words).unwrap_or_default();
    let said = said.strip_prefix("To ").unwrap_or(&said).to_string();
    let name = named.filter(|_| said.is_empty()).unwrap_or(said);
    let id = instrument.attribute("id").filter(|id| !id.is_empty()).unwrap_or("instrument");
    let mut change = InstrumentDefinition::new(id, if name.is_empty() { "instrument".into() } else { name });
    change.midi_program = program.or_else(|| Some(preset(id)?.program)).filter(|p| *p < 128)?;
    change.midi_channel = channel;
    let transpose = child(instrument, "transposeChromatic").and_then(|t| t.text()?.trim().parse().ok());
    change.transpose_semitones = transpose.unwrap_or(0);
    Some(change)
}

pub fn restore(score: &mut Score, text: &str) {
    let repeats = text.contains("<endRepeat>");
    if !repeats && !text.contains("<InstrumentChange") {
        return;
    }
    let Ok(document) = Document::parse(text) else { return };
    let Some(root) = child(document.root_element(), "Score") else { return };
    let mut nodes = root.children().filter(|c| c.has_tag_name("Staff"));
    let mut counts: Vec<(usize, u8)> = Vec::new();
    for part in &mut score.parts {
        let channel = part.midi_channel;
        for (s, staff) in part.staves.iter_mut().enumerate() {
            let Some(node) = nodes.next() else { return };
            let bars: Vec<Node> = node.children().filter(|c| c.has_tag_name("Measure")).collect();
            if bars.len() != staff.measures.len() {
                continue;
            }
            for (m, (measure, bar)) in staff.measures.iter_mut().zip(bars).enumerate() {
                if s == 0 {
                    measure.instrument_change = change(bar, channel);
                }
                let times = child(bar, "endRepeat").and_then(|t| t.text()?.trim().parse::<u8>().ok());
                if let Some(times) = times.filter(|t| (3..=MAX_TIMES).contains(t)) {
                    counts.push((m, times));
                }
            }
        }
    }
    // A repeat holds for all staves, even when only the first says so.
    for staff in score.parts.iter_mut().flat_map(|p| &mut p.staves) {
        for (m, times) in &counts {
            if let Some(measure) = staff.measures.get_mut(*m) {
                put_repeat_times(measure, *times);
            }
        }
    }
}

/// Whether `score` has changes only this module can write.
pub fn needed(score: &Score) -> bool {
    let mut measures = score.parts.iter().flat_map(|p| &p.staves).flat_map(|s| &s.measures);
    measures.any(|m| m.instrument_change.is_some() || is_counted(m))
}

fn is_counted(measure: &Measure) -> bool {
    repeat_times(measure).is_some_and(|times| times > 2)
}

/// `score` without the endings that only stand for a repeat count, which the engine would write.
pub fn without_counts(score: &Score) -> Score {
    let mut out = score.clone();
    let measures = out.parts.iter_mut().flat_map(|p| &mut p.staves).flat_map(|s| &mut s.measures);
    measures.filter(|m| is_counted(m)).for_each(|m| put_repeat_times(m, 2));
    out
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Add the changes of `score` to the MuseScore text written from it.
pub fn write(text: &mut String, score: &Score) {
    const BAR: &str = "<Measure ";
    let measures = || score.parts.iter().flat_map(|p| &p.staves).flat_map(|s| &s.measures);
    if !needed(score) || text.matches(BAR).count() != measures().count() {
        return;
    }
    let mut pieces = text.split(BAR);
    let mut out = pieces.next().unwrap_or_default().to_string();
    for (measure, piece) in measures().zip(pieces) {
        out += BAR;
        let mut piece = piece.to_string();
        if let Some(times) = repeat_times(measure).filter(|t| *t > 2) {
            piece = piece.replace("<endRepeat>2</endRepeat>", &format!("<endRepeat>{times}</endRepeat>"));
        }
        if let Some(change) = &measure.instrument_change {
            let name = escaped(&change.name);
            let words = format!(
                "<InstrumentChange><init>1</init><text>To {name}</text><Instrument id=\"{}\">\
                 <longName>{name}</longName><shortName>{}</shortName><trackName>{name}</trackName>\
                 <transposeDiatonic>{}</transposeDiatonic><transposeChromatic>{}</transposeChromatic>\
                 <Channel><program value=\"{}\"/></Channel></Instrument></InstrumentChange>",
                escaped(&change.id).replace('"', "&quot;"),
                escaped(&change.short_name),
                diatonic(change.transpose_semitones),
                change.transpose_semitones,
                change.midi_program,
            );
            let first = ["<Chord>", "<Rest>"].iter().filter_map(|t| piece.find(t)).min();
            if let Some(at) = first {
                piece.insert_str(at, &words);
            }
        }
        out += &piece;
    }
    *text = out;
}

/// Steps of the scale in a transposition of so many semitones.
fn diatonic(semitones: i8) -> i8 {
    const STEPS: [i8; 12] = [0, 1, 1, 2, 2, 3, 3, 4, 5, 5, 6, 6];
    let steps = STEPS[usize::from(semitones.unsigned_abs() % 12)] + 7 * (semitones.unsigned_abs() / 12) as i8;
    steps * semitones.signum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{export_bytes, import_bytes};
    use ruscore_core::setup::{InstrumentChoice, ScoreSetup};
    use ruscore_core::{AppScore, Barline, Duration, Note, Pitch, Step};

    #[test]
    fn instrument_changes_and_repeat_counts_come_back() {
        let instruments = ["piano", "flute"].map(|id| InstrumentChoice::new(preset(id).unwrap())).to_vec();
        let score = ScoreSetup { instruments, bars: 4, ..Default::default() }.build().unwrap();
        let mut app = AppScore::new_with_score(score);
        app.change_instrument_from(0, 2, preset("oboe")).unwrap();
        app.set_barline(2, "right", Barline::RepeatEnd).unwrap();
        app.set_repeat_times(2, 4).unwrap();
        let mut score = app.score().clone();
        let mut clarinet = InstrumentDefinition::new("clarinet-bb", "Clarinet in B♭");
        (clarinet.midi_program, clarinet.transpose_semitones) = (71, -2);
        score.parts[1].staves[0].measures[1].instrument_change = Some(clarinet);
        score.parts[1].staves[0].measures[1].voices[0] = vec![Note::new(Pitch::new(Step::A, 4), Duration::Whole)];
        for extension in ["mscx", "mscz"] {
            let back = import_bytes(&export_bytes(&score, extension).unwrap(), extension).unwrap();
            let change = |part: usize, bar: usize| back.parts[part].staves[0].measures[bar].instrument_change.clone();
            let clarinet = change(1, 1).unwrap();
            assert_eq!((clarinet.name.as_str(), clarinet.midi_program, clarinet.transpose_semitones), ("Clarinet in B♭", 71, -2));
            assert_eq!(change(0, 2).unwrap().midi_program, 68);
            assert!(change(0, 1).is_none());
            assert_eq!(back.parts[1].staves[0].measures[1].voices[0][0].pitches[0].to_midi(), 69);
            for staff in back.parts.iter().flat_map(|p| &p.staves) {
                assert_eq!(repeat_times(&staff.measures[2]), Some(4));
            }
        }
    }
}
