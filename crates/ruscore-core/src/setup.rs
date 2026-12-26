//! Everything needed to create a new score in one go: instruments, key, meter, tempo, length,
//! pickup bar, and credits.
//!
//! The score is built directly rather than through undoable commands, because no command can
//! create a pickup bar or bracket several instruments at once.

use crate::editing::decompose_beats;
use crate::instruments::{abbreviation, add_instrument_with_tab_command, preset, InstrumentPreset};
use crate::tab::{TabLayout, TabOptions};
use crate::AppScore;
use acorde_core::*;

pub const MAX_BARS: u32 = 500;
pub const MAX_INSTRUMENTS: usize = 40;
pub const TEMPO_RANGE: std::ops::RangeInclusive<u16> = 20..=300;
pub const METER_DENOMINATORS: [u8; 6] = [1, 2, 4, 8, 16, 32];

/// One instrument of the new score.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstrumentChoice {
    pub preset: &'static InstrumentPreset,
    /// Custom name; blank uses the instrument's own name, numbered when it appears twice.
    pub name: String,
    /// Custom abbreviation; blank uses one that goes with the name.
    pub short_name: String,
    /// Tablature settings, for instruments that can use it.
    pub tab: Option<TabOptions>,
}

impl InstrumentChoice {
    pub fn new(preset: &'static InstrumentPreset) -> Self {
        Self {
            preset,
            name: String::new(),
            short_name: String::new(),
            tab: TabOptions::for_preset(preset.id),
        }
    }

    fn with_layout(mut self, layout: TabLayout) -> Self {
        if let Some(tab) = &mut self.tab {
            tab.layout = layout;
        }
        self
    }

    fn has_tab(&self) -> bool {
        self.tab.is_some_and(|t| t.layout != TabLayout::Notation)
    }
}

/// A ready-made list of instruments.
#[derive(Debug, Clone, Copy)]
pub struct ScoreTemplate {
    pub name: &'static str,
    /// Identifiers from [`crate::instruments::INSTRUMENTS`], in score order.
    pub instruments: &'static [&'static str],
    /// How instruments that can use tablature are written.
    pub tab: TabLayout,
}

pub const TEMPLATES: &[ScoreTemplate] = &[
    ScoreTemplate {
        name: "Solo",
        instruments: &["flute"],
        tab: TabLayout::Notation,
    },
    ScoreTemplate {
        name: "Piano",
        instruments: &["piano"],
        tab: TabLayout::Notation,
    },
    ScoreTemplate {
        name: "Voice & Piano",
        instruments: &["voice", "piano"],
        tab: TabLayout::Notation,
    },
    ScoreTemplate {
        name: "SATB Choir",
        instruments: &["soprano", "alto", "tenor", "bass"],
        tab: TabLayout::Notation,
    },
    ScoreTemplate {
        name: "String Quartet",
        instruments: &["violin", "violin", "viola", "cello"],
        tab: TabLayout::Notation,
    },
    ScoreTemplate {
        name: "String Orchestra",
        instruments: &["violin", "violin", "viola", "cello", "contrabass"],
        tab: TabLayout::Notation,
    },
    ScoreTemplate {
        name: "Wind Quintet",
        instruments: &["flute", "oboe", "clarinet-bb", "horn-f", "bassoon"],
        tab: TabLayout::Notation,
    },
    ScoreTemplate {
        name: "Brass Quintet",
        instruments: &["trumpet-bb", "trumpet-bb", "horn-f", "trombone", "tuba"],
        tab: TabLayout::Notation,
    },
    ScoreTemplate {
        name: "Jazz Combo",
        instruments: &["trumpet-bb", "tenor-sax", "piano", "contrabass", "drum-kit"],
        tab: TabLayout::Notation,
    },
    ScoreTemplate {
        name: "Guitar & Tab",
        instruments: &["acoustic-guitar"],
        tab: TabLayout::Both,
    },
    ScoreTemplate {
        name: "Rock Band",
        instruments: &["voice", "electric-guitar", "bass-guitar", "drum-kit"],
        tab: TabLayout::Notation,
    },
];

impl ScoreTemplate {
    pub fn choices(&self) -> Vec<InstrumentChoice> {
        self.instruments
            .iter()
            .filter_map(|id| preset(id))
            .map(|p| InstrumentChoice::new(p).with_layout(self.tab))
            .collect()
    }
}

/// Settings of a score about to be created.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoreSetup {
    pub instruments: Vec<InstrumentChoice>,
    /// Concert key, in fifths (sharps positive).
    pub fifths: i8,
    pub minor: bool,
    pub numerator: u8,
    pub denominator: u8,
    pub tempo_bpm: u16,
    /// Full bars, not counting the pickup.
    pub bars: u32,
    /// Length of an extra short bar before the first full one.
    pub pickup: Option<MeasureLength>,
    pub title: String,
    pub subtitle: String,
    pub composer: String,
    pub lyricist: String,
    pub copyright: String,
}

impl Default for ScoreSetup {
    fn default() -> Self {
        Self {
            instruments: preset("piano")
                .map(InstrumentChoice::new)
                .into_iter()
                .collect(),
            fifths: 0,
            minor: false,
            numerator: 4,
            denominator: 4,
            tempo_bpm: 120,
            bars: 32,
            pickup: None,
            title: String::new(),
            subtitle: String::new(),
            composer: String::new(),
            lyricist: String::new(),
            copyright: String::new(),
        }
    }
}

impl ScoreSetup {
    fn meter(&self) -> TimeSignature {
        TimeSignature {
            numerator: self.numerator,
            denominator: self.denominator,
        }
    }

    fn key(&self) -> KeySignature {
        KeySignature {
            fifths: self.fifths,
            mode: if self.minor { "minor" } else { "major" }.to_string(),
        }
    }

    /// Why the score cannot be created yet, worded for the user.
    pub fn problem(&self) -> Option<String> {
        if self.instruments.is_empty() {
            return Some("Add at least one instrument.".into());
        }
        if self.instruments.len() > MAX_INSTRUMENTS {
            return Some(format!("Use at most {MAX_INSTRUMENTS} instruments."));
        }
        if !(-7..=7).contains(&self.fifths) {
            return Some("Choose a key with at most seven sharps or flats.".into());
        }
        if !(1..=32).contains(&self.numerator) || !METER_DENOMINATORS.contains(&self.denominator) {
            return Some("Choose a valid time signature.".into());
        }
        if !TEMPO_RANGE.contains(&self.tempo_bpm) {
            return Some("Choose a tempo between 20 and 300.".into());
        }
        if !(1..=MAX_BARS).contains(&self.bars) {
            return Some(format!("Choose between 1 and {MAX_BARS} bars."));
        }
        if let Some(pickup) = self.pickup {
            let Some(beats) = pickup.beats() else {
                return Some("Choose a pickup length.".into());
            };
            if beats >= self.meter().total_beats() - 1e-9 {
                return Some("The pickup must be shorter than a full bar.".into());
            }
        }
        None
    }

    /// Name and abbreviation each instrument gets, numbering repeated ones ("Violin 1").
    pub fn resolved_names(&self) -> Vec<(String, String)> {
        let unnamed = |c: &InstrumentChoice| c.name.trim().is_empty();
        let mut names = Vec::with_capacity(self.instruments.len());
        for (i, choice) in self.instruments.iter().enumerate() {
            let preset = choice.preset;
            if !unnamed(choice) {
                let name = choice.name.trim();
                names.push((name.to_string(), abbreviation(preset, name)));
                continue;
            }
            let same = |c: &&InstrumentChoice| unnamed(c) && c.preset.id == preset.id;
            if self.instruments.iter().filter(same).count() > 1 {
                let number = self.instruments[..=i].iter().filter(same).count();
                names.push((
                    format!("{} {number}", preset.name),
                    format!("{} {number}", preset.short_name),
                ));
            } else {
                names.push((preset.name.to_string(), preset.short_name.to_string()));
            }
        }
        for ((_, short), choice) in names.iter_mut().zip(&self.instruments) {
            if !choice.short_name.trim().is_empty() {
                *short = choice.short_name.trim().to_string();
            }
        }
        names
    }

    /// Written key of each transposing instrument whose key differs from the concert key.
    pub fn written_keys(&self) -> Vec<(String, i8)> {
        let key = self.key();
        self.instruments
            .iter()
            .zip(self.resolved_names())
            .filter(|(c, _)| !c.preset.drum_kit)
            .map(|(c, (name, _))| {
                let semitones = c.preset.transpose.saturating_neg();
                (name, transpose_fifths(key.fifths, &key.mode, semitones))
            })
            .filter(|(_, fifths)| *fifths != key.fifths)
            .collect()
    }

    /// Build the score, or explain what is missing.
    pub fn build(&self) -> Result<Score, String> {
        if let Some(problem) = self.problem() {
            return Err(problem);
        }
        let pickup_bars = u32::from(self.pickup.is_some());
        let title = match self.title.trim() {
            "" => "Untitled Score",
            title => title,
        };
        let mut base = Score::new(
            title,
            self.tempo_bpm,
            self.numerator,
            self.denominator,
            self.fifths,
            self.bars + pickup_bars,
        );
        base.settings.key_signature = self.key();
        base.metadata.print_subtitle = self.subtitle.trim().to_string();
        base.metadata.composer = self.composer.trim().to_string();
        base.metadata.lyricist = self.lyricist.trim().to_string();
        base.metadata.copyright = self.copyright.trim().to_string();
        // The engine's starter part only supplies the bar count and is removed below; keep it
        // off the channels real instruments are given.
        base.parts[0].midi_channel = crate::percussion::DRUM_CHANNEL;

        let mut app = AppScore::new_with_score(base);
        for choice in &self.instruments {
            let command = add_instrument_with_tab_command(app.score(), choice.preset, choice.tab);
            app.apply(command).map_err(|e| e.to_string())?;
        }
        let mut score = app.score().clone();
        score.parts.remove(0);

        for ((part, choice), (name, short_name)) in score
            .parts
            .iter_mut()
            .zip(&self.instruments)
            .zip(self.resolved_names())
        {
            part.name = name;
            part.short_name = short_name;
            if part.staves.len() > 1 && !choice.has_tab() {
                // Braces both hands; an organ's pedal staff stays outside.
                part.staff_groups = vec![StaffGroup {
                    first_staff: 0,
                    last_staff: 1,
                    symbol: PartGroupSymbol::Brace,
                    barlines_connect: true,
                }];
            }
            if let Some(length) = self.pickup {
                shorten_first_bar(part, length);
            }
        }
        score.part_groups = self.family_groups();
        Ok(score)
    }

    /// Brackets around neighbouring instruments of the same family.
    fn family_groups(&self) -> Vec<PartGroup> {
        let mut groups = Vec::new();
        let mut first = 0;
        while first < self.instruments.len() {
            let family = self.instruments[first].preset.family;
            let count = self.instruments[first..]
                .iter()
                .take_while(|c| c.preset.family == family)
                .count();
            if count > 1 && matches!(family, "Woodwinds" | "Brass" | "Voices" | "Strings") {
                groups.push(PartGroup {
                    first_part: first,
                    last_part: first + count - 1,
                    symbol: PartGroupSymbol::Bracket,
                    // Lyrics sit between choir staves, so their barlines stay separate.
                    barlines_connect: family != "Voices",
                });
            }
            first += count;
        }
        groups
    }
}

fn shorten_first_bar(part: &mut Part, length: MeasureLength) {
    let beats = length.beats().unwrap_or(0.0);
    for staff in &mut part.staves {
        if let Some(first) = staff.measures.first_mut() {
            first.actual_length = Some(length);
            first.voices[0] = decompose_beats(beats)
                .into_iter()
                .map(|(duration, dots)| {
                    let mut rest = Note::rest(duration);
                    rest.dot_count = dots;
                    rest
                })
                .collect();
        }
    }
}

/// Undoable command removing a part and keeping the brackets on the right instruments.
///
/// The engine leaves part groups untouched when a part goes, so they would cover the wrong
/// instruments or point past the end of the score.
pub fn delete_part_command(score: &Score, part_index: usize) -> Command {
    let delete = Command::DeletePart(DeletePartCmd { part_index });
    if score.part_groups.is_empty() {
        return delete;
    }
    let mut commands = vec![delete, Command::SetPartGroup(SetPartGroupCmd { group: None })];
    for group in &score.part_groups {
        let mut group = group.clone();
        let was_single = group.first_part == group.last_part;
        let contained = (group.first_part..=group.last_part).contains(&part_index);
        // A bracket around one remaining instrument would join nothing.
        if contained && (was_single || group.last_part - group.first_part == 1) {
            continue;
        }
        if part_index < group.first_part {
            group.first_part -= 1;
        }
        if part_index <= group.last_part {
            group.last_part -= 1;
        }
        commands.push(Command::SetPartGroup(SetPartGroupCmd { group: Some(group) }));
    }
    Command::Batch(BatchCmd {
        commands,
        label: Some("Delete Part".to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engraved_score, written_key_fifths};

    fn setup(ids: &[&str]) -> ScoreSetup {
        ScoreSetup {
            instruments: ids
                .iter()
                .map(|id| InstrumentChoice::new(preset(id).unwrap()))
                .collect(),
            bars: 4,
            ..Default::default()
        }
    }

    fn quarters(count: u32) -> Option<MeasureLength> {
        MeasureLength::from_beats(f64::from(count))
    }

    fn spans(score: &Score) -> Vec<(usize, usize)> {
        score
            .part_groups
            .iter()
            .map(|g| (g.first_part, g.last_part))
            .collect()
    }

    #[test]
    fn every_template_builds_a_valid_score_with_and_without_pickup() {
        for template in TEMPLATES {
            assert_eq!(template.choices().len(), template.instruments.len());
            for pickup in [None, quarters(1)] {
                let setup = ScoreSetup {
                    instruments: template.choices(),
                    pickup,
                    ..Default::default()
                };
                let score = setup.build().unwrap();
                assert_eq!(score.parts.len(), template.instruments.len());
                let errors = validate(&engraved_score(&score)).errors;
                assert!(errors.is_empty(), "{}: {errors:?}", template.name);
                let bars = 32 + usize::from(pickup.is_some());
                for staff in score.parts.iter().flat_map(|p| &p.staves) {
                    assert_eq!(staff.measures.len(), bars);
                    assert_eq!(staff.measures[0].actual_length, pickup);
                    assert_eq!(staff.measures[1].actual_length, None);
                }
            }
        }
    }

    #[test]
    fn settings_reach_the_score() {
        let mut setup = setup(&["clarinet-bb", "drum-kit"]);
        setup.fifths = -3;
        setup.minor = true;
        (setup.numerator, setup.denominator) = (6, 8);
        setup.tempo_bpm = 72;
        setup.title = "  Nocturne ".into();
        setup.subtitle = "for band".into();
        setup.composer = "C".into();
        assert_eq!(setup.written_keys(), [("Clarinet in B♭".to_string(), -1)]);

        let score = setup.build().unwrap();
        assert_eq!(score.settings.key_signature.mode, "minor");
        assert_eq!(written_key_fifths(&score, 0, 0, 0), -1);
        assert_eq!(score.settings.time_signature.denominator, 8);
        assert_eq!(score.settings.tempo_bpm, 72);
        assert_eq!(score.metadata.title, "Nocturne");
        assert_eq!(score.metadata.print_subtitle, "for band");
        assert_eq!(score.parts[1].midi_channel, crate::percussion::DRUM_CHANNEL);
        assert_eq!(score.parts[0].midi_channel, 0);
    }

    #[test]
    fn repeated_instruments_are_numbered_unless_renamed() {
        let mut setup = setup(&["violin", "violin", "viola", "violin"]);
        setup.instruments[1].name = "Fiddle".into();
        let names: Vec<_> = setup.resolved_names().into_iter().map(|n| n.0).collect();
        assert_eq!(names, ["Violin 1", "Fiddle", "Viola", "Violin 2"]);
        let short = |setup: &ScoreSetup| -> Vec<_> { setup.resolved_names().into_iter().map(|n| n.1).collect() };
        assert_eq!(short(&setup), ["Vln. 1", "Fid.", "Vla.", "Vln. 2"]);
        setup.instruments[1].short_name = " Fdl. ".into();
        assert_eq!(short(&setup)[1], "Fdl.");
        assert_eq!(setup.build().unwrap().parts[1].short_name, "Fdl.");
    }

    #[test]
    fn typed_names_are_abbreviated() {
        let short = |id: &str, name: &str| abbreviation(preset(id).unwrap(), name);
        assert_eq!(short("violin", "Violin 3"), "Vln. 3");
        assert_eq!(short("violin", "Solo violin"), "Solo Vln.");
        assert_eq!(short("bass-guitar", "Piano"), "Pno.");
        assert_eq!(short("bass-guitar", "Fretless Bass"), "Fret. Bass");
        assert_eq!(short("voice", "Lead Vocals"), "Lead Voc.");
        assert_eq!(short("piano", "Right Hand"), "Right Hand");
        assert_eq!(short("violin", "வயலின் 1"), "வயலின் 1");
        assert_eq!(short("violin", ""), "");
    }

    #[test]
    fn impossible_setups_are_explained() {
        assert!(setup(&[]).problem().unwrap().contains("instrument"));
        let mut bad = setup(&["flute"]);
        assert_eq!(bad.problem(), None);
        bad.pickup = quarters(4);
        assert!(bad.build().unwrap_err().contains("shorter"));
        bad.pickup = None;
        bad.denominator = 3;
        assert!(bad.problem().is_some());
    }

    #[test]
    fn brackets_follow_families_and_survive_deleting_parts() {
        let score = setup(&["flute", "oboe", "horn-f", "piano", "violin", "viola", "cello"])
            .build()
            .unwrap();
        assert_eq!(spans(&score), [(0, 1), (4, 6)]);

        let mut app = AppScore::new_with_score(score);
        for (delete, expected) in [
            (5, vec![(0, 1), (4, 5)]),
            (0, vec![(3, 4)]),
            (1, vec![(2, 3)]),
            (3, vec![]),
        ] {
            app.apply(delete_part_command(app.score(), delete)).unwrap();
            assert_eq!(spans(app.score()), expected);
            assert!(validate(app.score()).errors.is_empty());
        }
        for _ in 0..4 {
            app.undo().unwrap();
        }
        assert_eq!(spans(app.score()), [(0, 1), (4, 6)]);
    }
}
