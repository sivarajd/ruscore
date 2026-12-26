//! Built-in instrument list: clefs, transposition, and sound for each instrument.

use crate::percussion::{standard_drum_kit, DRUM_CHANNEL};
use crate::tab::{tab_staff_commands, TabLayout, TabOptions};
use acorde_core::*;

/// One entry of the instrument picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstrumentPreset {
    /// Stable identifier, safe to store in settings or templates.
    pub id: &'static str,
    pub name: &'static str,
    pub short_name: &'static str,
    pub family: &'static str,
    /// Clef names understood by `Clef::from_name`, one per staff.
    pub clefs: &'static [&'static str],
    /// Semitones from written to sounding pitch (-2 for a B♭ clarinet).
    pub transpose: i8,
    /// General MIDI program (zero-based).
    pub program: u8,
    pub drum_kit: bool,
}

const fn inst(
    id: &'static str,
    name: &'static str,
    short_name: &'static str,
    family: &'static str,
    clefs: &'static [&'static str],
    transpose: i8,
    program: u8,
) -> InstrumentPreset {
    InstrumentPreset {
        id,
        name,
        short_name,
        family,
        clefs,
        transpose,
        program,
        drum_kit: false,
    }
}

const TREBLE: &[&str] = &["Treble"];
const BASS: &[&str] = &["Bass"];
const GRAND: &[&str] = &["Treble", "Bass"];

/// Every built-in instrument, grouped by family in score order.
pub const INSTRUMENTS: &[InstrumentPreset] = &[
    inst("piccolo", "Piccolo", "Picc.", "Woodwinds", TREBLE, 12, 72),
    inst("flute", "Flute", "Fl.", "Woodwinds", TREBLE, 0, 73),
    inst("recorder", "Recorder", "Rec.", "Woodwinds", TREBLE, 0, 74),
    inst("oboe", "Oboe", "Ob.", "Woodwinds", TREBLE, 0, 68),
    inst("english-horn", "English Horn", "E. Hn.", "Woodwinds", TREBLE, -7, 69),
    inst("clarinet-bb", "Clarinet in B♭", "Cl.", "Woodwinds", TREBLE, -2, 71),
    inst("bass-clarinet", "Bass Clarinet", "B. Cl.", "Woodwinds", TREBLE, -14, 71),
    inst("bassoon", "Bassoon", "Bsn.", "Woodwinds", BASS, 0, 70),
    inst("soprano-sax", "Soprano Saxophone", "S. Sax.", "Woodwinds", TREBLE, -2, 64),
    inst("alto-sax", "Alto Saxophone", "A. Sax.", "Woodwinds", TREBLE, -9, 65),
    inst("tenor-sax", "Tenor Saxophone", "T. Sax.", "Woodwinds", TREBLE, -14, 66),
    inst("baritone-sax", "Baritone Saxophone", "B. Sax.", "Woodwinds", TREBLE, -21, 67),
    inst("horn-f", "Horn in F", "Hn.", "Brass", TREBLE, -7, 60),
    inst("trumpet-bb", "Trumpet in B♭", "Tpt.", "Brass", TREBLE, -2, 56),
    inst("trumpet-c", "Trumpet in C", "C Tpt.", "Brass", TREBLE, 0, 56),
    inst("trombone", "Trombone", "Tbn.", "Brass", BASS, 0, 57),
    inst("tuba", "Tuba", "Tba.", "Brass", BASS, 0, 58),
    inst("timpani", "Timpani", "Timp.", "Percussion", BASS, 0, 47),
    inst("glockenspiel", "Glockenspiel", "Glock.", "Percussion", TREBLE, 24, 9),
    inst("xylophone", "Xylophone", "Xyl.", "Percussion", TREBLE, 12, 13),
    inst("vibraphone", "Vibraphone", "Vib.", "Percussion", TREBLE, 0, 11),
    inst("marimba", "Marimba", "Mar.", "Percussion", GRAND, 0, 12),
    InstrumentPreset {
        id: "drum-kit",
        name: "Drum Kit",
        short_name: "D. Kit",
        family: "Percussion",
        clefs: &["Percussion"],
        transpose: 0,
        program: 0,
        drum_kit: true,
    },
    inst("piano", "Piano", "Pno.", "Keyboards", GRAND, 0, 0),
    inst("electric-piano", "Electric Piano", "E. Pno.", "Keyboards", GRAND, 0, 4),
    inst("harpsichord", "Harpsichord", "Hpsd.", "Keyboards", GRAND, 0, 6),
    inst("organ", "Organ", "Org.", "Keyboards", &["Treble", "Bass", "Bass"], 0, 19),
    inst("harp", "Harp", "Hrp.", "Keyboards", GRAND, 0, 46),
    inst("classical-guitar", "Classical Guitar", "Guit.", "Guitars", &["Treble8vb"], 0, 24),
    inst("acoustic-guitar", "Acoustic Guitar", "Guit.", "Guitars", &["Treble8vb"], 0, 25),
    inst("electric-guitar", "Electric Guitar", "E. Guit.", "Guitars", &["Treble8vb"], 0, 27),
    inst("bass-guitar", "Bass Guitar", "B. Guit.", "Guitars", BASS, -12, 33),
    inst("ukulele", "Ukulele", "Uke.", "Guitars", TREBLE, 0, 24),
    inst("soprano", "Soprano", "S.", "Voices", TREBLE, 0, 52),
    inst("alto", "Alto", "A.", "Voices", TREBLE, 0, 52),
    inst("tenor", "Tenor", "T.", "Voices", &["Treble8vb"], 0, 52),
    inst("bass", "Bass", "B.", "Voices", BASS, 0, 52),
    inst("voice", "Voice", "Vo.", "Voices", TREBLE, 0, 52),
    inst("violin", "Violin", "Vln.", "Strings", TREBLE, 0, 40),
    inst("viola", "Viola", "Vla.", "Strings", &["Alto"], 0, 41),
    inst("cello", "Violoncello", "Vc.", "Strings", BASS, 0, 42),
    inst("contrabass", "Contrabass", "Cb.", "Strings", BASS, -12, 43),
];

/// Look up a built-in instrument by its identifier.
pub fn preset(id: &str) -> Option<&'static InstrumentPreset> {
    INSTRUMENTS.iter().find(|i| i.id == id)
}

/// The abbreviation of an instrument of kind `preset` that the user calls `name`: the usual one
/// if the name has the instrument in it ("Violin 3": "Vln. 3"), or else one made from its words.
pub fn abbreviation(preset: &InstrumentPreset, name: &str) -> String {
    let name = name.trim();
    if let Some(known) = INSTRUMENTS.iter().find(|i| i.name.eq_ignore_ascii_case(name)) {
        return known.short_name.to_string();
    }
    let kind: Vec<&str> = preset.name.split(' ').collect();
    let words: Vec<&str> = name.split_whitespace().collect();
    let same = |some: &[&str]| some.iter().zip(&kind).all(|(a, b)| a.eq_ignore_ascii_case(b));
    let known = words.windows(kind.len()).position(same);
    let known = known.map_or(words.len()..words.len(), |start| start..start + kind.len());
    let mut short: Vec<String> = words[..known.start].iter().map(|word| shortened(word)).collect();
    if !known.is_empty() {
        short.push(preset.short_name.to_string());
        short.extend(words[known.end..].iter().map(|word| shortened(word)));
    }
    short.join(" ")
}

/// A long word up to the consonant after its first vowels: "Fretless" becomes "Fret.".
fn shortened(word: &str) -> String {
    let vowel = |c: &char| "aeiouyAEIOUY".contains(*c);
    let letters: Vec<char> = word.chars().collect();
    let start = letters.iter().skip(1).position(vowel).map(|i| i + 1);
    let end = start.and_then(|start| Some(start + letters[start..].iter().position(|c| !vowel(c))? + 1));
    match end {
        Some(end) if letters.len() > 5 && end + 1 < letters.len() && word.is_ascii() => {
            format!("{}.", letters[..end].iter().collect::<String>())
        }
        _ => word.to_string(),
    }
}

/// Lowest MIDI channel no part uses yet, skipping the drum channel.
///
/// Channels only matter for MIDI export; they wrap once all fifteen are taken.
pub(crate) fn free_channel(score: &Score) -> u8 {
    let mut channels = (0..16u8).filter(|c| *c != DRUM_CHANNEL);
    channels
        .find(|c| score.parts.iter().all(|p| p.midi_channel != *c))
        .unwrap_or((score.parts.len() % 9) as u8)
}

/// Undoable command appending `preset` as a new part of `score`.
pub fn add_instrument_command(score: &Score, preset: &InstrumentPreset) -> Command {
    add_instrument_with_tab_command(score, preset, None)
}

/// [`add_instrument_command`] for an instrument that may be written in tablature.
pub fn add_instrument_with_tab_command(
    score: &Score,
    preset: &InstrumentPreset,
    tab: Option<TabOptions>,
) -> Command {
    let layout = tab.map_or(TabLayout::Notation, |t| t.layout);
    let part_index = score.parts.len();
    let mut add = AddPartCmd::default();
    add.name = preset.name.to_string();
    add.short_name = preset.short_name.to_string();
    add.clefs = preset.clefs.iter().map(|c| (*c).to_string()).collect();
    if layout == TabLayout::Both {
        add.clefs.extend(add.clefs.last().cloned());
    }
    let staves = add.clefs.len();
    add.midi_program = preset.program;
    add.midi_channel = if preset.drum_kit {
        DRUM_CHANNEL
    } else {
        free_channel(score)
    };
    let mut commands = vec![Command::AddPart(add)];
    if preset.transpose != 0 {
        for staff_index in 0..staves {
            commands.push(Command::SetTranspose(SetTransposeCmd {
                part_index,
                staff_index,
                semitones: preset.transpose,
            }));
        }
    }
    if let Some(tab) = tab.filter(|t| t.layout != TabLayout::Notation) {
        let show_rhythm = tab.layout == TabLayout::Tab;
        commands.extend(tab_staff_commands(part_index, staves - 1, tab.config(), show_rhythm));
    }
    if preset.drum_kit {
        commands.push(Command::SetPercussionKit(SetPercussionKitCmd {
            part_index,
            instruments: standard_drum_kit(score),
        }));
    }
    Command::Batch(BatchCmd {
        commands,
        label: Some(format!("Add {}", preset.name)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppScore;

    #[test]
    fn catalog_is_consistent() {
        for (i, a) in INSTRUMENTS.iter().enumerate() {
            assert!(INSTRUMENTS[i + 1..].iter().all(|b| b.id != a.id), "{}", a.id);
            assert!(a.program < 128);
            assert!(a.clefs.iter().all(|c| Clef::from_name(c).is_some()));
        }
    }

    #[test]
    fn every_instrument_can_be_added_and_undone_in_one_step() {
        for item in INSTRUMENTS {
            let mut app = AppScore::default_score();
            let cmd = add_instrument_command(app.score(), item);
            app.apply(cmd).unwrap();
            let part = &app.score().parts[1];
            assert_eq!(part.name, item.name);
            assert_eq!(part.midi_channel == DRUM_CHANNEL, item.drum_kit);
            assert_eq!(part.staves.len(), item.clefs.len());
            assert!(part.staves.iter().all(|s| s.transpose_semitones == item.transpose));
            assert!(validate(app.score()).errors.is_empty(), "{}", item.id);
            app.undo().unwrap();
            assert_eq!(app.score().parts.len(), 1);
        }
    }
}
