//! Mixer settings in MuseScore files.
//!
//! MuseScore 3 keeps an instrument's volume and pan as controllers of its first `Channel`.
//! MuseScore 4 has a separate `audiosettings.json`, whose tracks name the part and instrument
//! they belong to, and no longer looks at the controllers it still copies along.

use ruscore_core::mixer::{
    decibels, part_mix, set_part_mix, StripMix, DEFAULT_PAN, DEFAULT_VOLUME, MAX_LEVEL,
};
use ruscore_core::percussion::DRUM_CHANNEL;
use ruscore_core::{Part, Score};
use roxmltree::{Document, Node};
use serde_json::{json, Value};

/// The bottom of MuseScore 4's faders, which is silence.
const SILENT_DB: f64 = -60.0;

/// The instrument MuseScore 4 takes for each General MIDI program when a file names none. A
/// track is ignored unless its instrument is named, and naming the same one keeps the sound.
#[rustfmt::skip]
const INSTRUMENT_IDS: [&str; 128] = [
    "grand-piano", "piano", "piano", "honky-tonk-piano", "electric-piano", "piano", "harpsichord",
    "clavichord", "celesta", "glockenspiel", "crotales", "vibraphone", "xylomarimba", "xylophone",
    "tubular-bells", "dulcimer", "hammond-organ", "percussive-organ", "rotary-organ", "organ",
    "sho", "accordion", "harmonica", "bandoneon", "cavaquinho", "cavaquinho", "electric-guitar",
    "electric-guitar", "cavaquinho", "electric-guitar", "electric-guitar", "electric-guitar",
    "acoustic-bass", "electric-bass", "bass-guitar", "fretless-electric-bass", "electric-bass",
    "electric-bass", "bass-synthesizer", "bass-synthesizer", "violin", "viola", "violoncello",
    "acoustic-bass", "acoustic-bass", "harp", "harp", "timpani", "strings", "piano",
    "string-synthesizer", "string-synthesizer", "boy-soprano", "piano", "piano", "piano",
    "wagner-tuba", "trombone", "bugle", "a-horn", "a-horn", "brass", "brass-synthesizer",
    "brass-synthesizer", "sopranissimo-saxophone", "mezzo-soprano-saxophone", "melody-saxophone",
    "quena", "hichiriki", "oboe", "bassoon", "duduk", "piccolo", "winds", "garklein-recorder",
    "pan-flute", "danso", "shakuhachi", "d-tin-whistle", "slide-whistle", "mallet-synthesizer",
    "saw-synth", "piano", "piano", "piano", "kazoo", "piano", "piano", "pad-synth", "pad-synth",
    "pad-synth", "choir-synth", "musical-saw", "musical-glasses", "halo-synth", "pad-synth",
    "effect-synth", "effect-synth", "crystal-synth", "atmosphere-synth", "brightness-synth",
    "effect-synth", "echoes-synth", "effect-synth", "sitar", "banjo", "shamisen",
    "balalaika-piccolo", "almglocken", "bagpipe", "erhu", "shenai", "hand-bells", "piano",
    "steel-drums", "piano", "piano", "roto-toms", "piano", "piano", "piano", "piano", "piano",
    "piano", "piano", "piano", "piano", "piano",
];

fn instrument_id(part: &Part) -> &'static str {
    if part.midi_channel == DRUM_CHANNEL {
        "drumset"
    } else {
        INSTRUMENT_IDS[usize::from(part.midi_program.min(MAX_LEVEL))]
    }
}

fn fader_db(volume: u8) -> f64 {
    (decibels(volume).max(SILENT_DB) * 100.0).round() / 100.0
}

fn volume(decibels: f64) -> u8 {
    if decibels <= SILENT_DB {
        return 0;
    }
    let volume = f64::from(DEFAULT_VOLUME) * 10_f64.powf(decibels / 40.0);
    volume.round().clamp(0.0, f64::from(MAX_LEVEL)) as u8
}

/// Whether any instrument of `score` has a mix to write.
pub fn needed(score: &Score) -> bool {
    score.parts.iter().any(|p| part_mix(p) != StripMix::default())
}

/// Add the mix of `score` to the MuseScore text written from it: controllers for MuseScore 3,
/// and the part and instrument names that [`audio_settings`] refers to.
pub fn write(text: &mut String, score: &Score) {
    if !needed(score) {
        return;
    }
    let mut at = 0;
    for (index, part) in score.parts.iter().enumerate() {
        let mix = part_mix(part);
        let mut controllers = String::from("<Channel>");
        for (ctrl, value, default) in [(7, mix.volume, DEFAULT_VOLUME), (10, mix.pan, DEFAULT_PAN)] {
            if value != default {
                controllers += &format!("<controller ctrl=\"{ctrl}\" value=\"{value}\"/>");
            }
        }
        let tags = [
            ("<Part>", format!("<Part id=\"{}\">", index + 1)),
            ("<Instrument>", format!("<Instrument id=\"{}\">", instrument_id(part))),
            ("<Channel>", controllers),
        ];
        for (tag, new) in tags {
            let Some(found) = text[at..].find(tag) else {
                return;
            };
            text.replace_range(at + found..at + found + tag.len(), &new);
            at += found + new.len();
        }
    }
}

/// MuseScore 4's `audiosettings.json` for `score`.
pub fn audio_settings(score: &Score) -> String {
    let tracks: Vec<Value> = score
        .parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            let mix = part_mix(part);
            let side = f64::from(mix.pan) - f64::from(DEFAULT_PAN);
            let balance = side / if side < 0.0 { 64.0 } else { 63.0 };
            json!({
                "partId": (index + 1).to_string(),
                "instrumentId": instrument_id(part),
                "out": {
                    "balance": (balance * 1000.0).round() / 1000.0,
                    "fxChain": {},
                    "volumeDb": fader_db(mix.volume),
                },
            })
        })
        .collect();
    json!({ "tracks": tracks }).to_string()
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

/// The mix MuseScore 4 stored for one part, whose instrument may change during the piece.
fn track_mix(tracks: &[Value], part: Node) -> StripMix {
    let part_id = part.attribute("id");
    let instrument = child(part, "Instrument").and_then(|i| i.attribute("id"));
    let mut own = tracks.iter().filter(|t| part_id.is_some() && t["partId"].as_str() == part_id);
    let first = own.clone().next();
    let track = own.find(|t| t["instrumentId"].as_str() == instrument).or(first);
    let level = |name: &str| track.and_then(|t| t["out"][name].as_f64());
    let balance = level("balance").unwrap_or(0.0).clamp(-1.0, 1.0);
    let side = balance * if balance < 0.0 { 64.0 } else { 63.0 };
    StripMix {
        volume: level("volumeDb").map_or(DEFAULT_VOLUME, volume),
        pan: (f64::from(DEFAULT_PAN) + side).round() as u8,
    }
}

/// The mix MuseScore 3 stored for one part.
fn channel_mix(part: Node) -> StripMix {
    let channel = child(part, "Instrument").and_then(|i| child(i, "Channel"));
    let level = |ctrl: &str| {
        channel?
            .children()
            .filter(|c| c.has_tag_name("controller") && c.attribute("ctrl") == Some(ctrl))
            .find_map(|c| c.attribute("value")?.trim().parse::<u8>().ok())
            .map(|value| value.min(MAX_LEVEL))
    };
    StripMix {
        volume: level("7").unwrap_or(DEFAULT_VOLUME),
        pan: level("10").unwrap_or(DEFAULT_PAN),
    }
}

/// Put the mix found in MuseScore `text`, or in MuseScore 4's `settings`, on the score.
pub fn restore(score: &mut Score, text: &str, settings: Option<&str>) {
    let settings: Option<Value> = settings.and_then(|s| serde_json::from_str(s).ok());
    let tracks = settings.as_ref().and_then(|s| s["tracks"].as_array());
    if tracks.is_none() && !text.contains("<controller ") {
        return;
    }
    let Ok(document) = Document::parse(text) else {
        return;
    };
    // The first versions had no `Score` around the parts.
    let top = document.root_element();
    let root = child(top, "Score").unwrap_or(top);
    let nodes: Vec<Node> = root.children().filter(|c| c.has_tag_name("Part")).collect();
    if nodes.len() != score.parts.len() {
        return;
    }
    for (part, node) in score.parts.iter_mut().zip(nodes) {
        let mix = tracks.map_or_else(|| channel_mix(node), |tracks| track_mix(tracks, node));
        set_part_mix(part, mix);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mscx_tab::pack_mscz;
    use ruscore_core::{Duration, Note, Pitch, Step};

    fn read(bytes: &[u8], extension: &str) -> Score {
        let id = std::thread::current().id();
        let name = format!("ruscore-mix-{}-{id:?}.{extension}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, bytes).unwrap();
        let score = crate::import_score(&path).unwrap();
        std::fs::remove_file(&path).ok();
        score
    }

    fn mixes(score: &Score) -> Vec<(u8, u8)> {
        score.parts.iter().map(part_mix).map(|m| (m.volume, m.pan)).collect()
    }

    fn band() -> Score {
        let mut score = Score::new("Test", 120, 4, 4, 0, 1);
        score.parts[0].staves[0].measures[0].voices[0] =
            vec![Note::new(Pitch::new(Step::C, 4), Duration::Whole)];
        for (program, channel) in [(73, 0), (0, DRUM_CHANNEL)] {
            let mut part = score.parts[0].clone();
            (part.midi_program, part.midi_channel) = (program, channel);
            part.id = format!("part-{program}-{channel}");
            score.parts.push(part);
        }
        score
    }

    #[test]
    fn a_mix_survives_every_file_format() {
        let mut score = band();
        let wanted = [(63, 64), (100, 20), (0, 127)];
        for (part, (volume, pan)) in score.parts.iter_mut().zip(wanted) {
            set_part_mix(part, StripMix { volume, pan });
        }
        for extension in ["mscz", "mscx", "musicxml", "mid"] {
            let name = format!("ruscore-mixes-{}.{extension}", std::process::id());
            let path = std::env::temp_dir().join(name);
            crate::export_score(&score, &path).unwrap();
            let got = mixes(&crate::import_score(&path).unwrap());
            std::fs::remove_file(&path).ok();
            assert_eq!(got.len(), wanted.len(), "{extension}");
            for (got, wanted) in got.iter().zip(&wanted) {
                // MusicXML counts in percent and degrees.
                let near = got.0.abs_diff(wanted.0) <= 1 && got.1.abs_diff(wanted.1) <= 1;
                assert!(near, "{extension}: {got:?} for {wanted:?}");
            }
        }
    }

    #[test]
    fn a_musescore_4_mixer_wins_over_old_controllers() {
        let part = |id: u8, instrument: &str, volume: u8| {
            format!(
                "<Part id=\"{id}\"><Staff id=\"{id}\"/><Instrument id=\"{instrument}\"><Channel>\
                 <controller ctrl=\"7\" value=\"{volume}\"/><program value=\"56\"/></Channel>\
                 </Instrument></Part>"
            )
        };
        let staff = |id: u8| {
            format!(
                "<Staff id=\"{id}\"><Measure><voice><Rest><durationType>measure</durationType>\
                 <duration>4/4</duration></Rest></voice></Measure></Staff>"
            )
        };
        let text = format!(
            "<museScore version=\"4.70\"><Score>{}{}{}{}</Score></museScore>",
            part(1, "voice", 50),
            part(2, "wagner-tuba", 42),
            staff(1),
            staff(2)
        );
        // Tracks come in any order, with the metronome among them.
        let settings = r#"{"tracks":[
            {"instrumentId":"metronome","partId":"999","out":{"balance":0,"volumeDb":-30}},
            {"instrumentId":"wagner-tuba","partId":"2","out":{"balance":-1,"volumeDb":-12}},
            {"instrumentId":"voice","partId":"1","out":{"balance":0,"volumeDb":0}}]}"#;
        let new = read(&pack_mscz(&text, Some(settings), None).unwrap(), "mscz");
        assert_eq!(mixes(&new), [(100, 64), (50, 0)]);
        let old = read(&pack_mscz(&text, None, None).unwrap(), "mscz");
        assert_eq!(mixes(&old), [(50, 64), (42, 64)]);
        // Broken settings leave the older ones standing.
        let broken = read(&pack_mscz(&text, Some("{"), None).unwrap(), "mscz");
        assert_eq!(mixes(&broken), [(50, 64), (42, 64)]);
    }

    #[test]
    fn decibels_and_volumes_agree() {
        assert_eq!((fader_db(100), fader_db(0)), (0.0, SILENT_DB));
        assert_eq!((volume(-12.0), volume(12.0), volume(-80.0)), (50, 127, 0));
        // Below 4 MuseScore's fader is at the bottom already.
        assert!((4..=127).all(|v| volume(fader_db(v)) == v));
    }
}
