//! Mixer settings kept in the score: each instrument's volume and pan.
//!
//! They live where MusicXML and MIDI files already put them, as MIDI controllers 7 and 10 at the
//! start of the part.

use crate::AppScore;
use acorde_core::{ChangeHint, Error, MidiControlChange, Part};

pub const DEFAULT_VOLUME: u8 = 100;
pub const DEFAULT_PAN: u8 = 64;
pub const MAX_LEVEL: u8 = 127;

const VOLUME: u8 = 7;
const PAN: u8 = 10;

/// One instrument's volume (0 to 127) and pan (0 left, 64 centre, 127 right).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StripMix {
    pub volume: u8,
    pub pan: u8,
}

impl Default for StripMix {
    fn default() -> Self {
        Self { volume: DEFAULT_VOLUME, pan: DEFAULT_PAN }
    }
}

/// Decibels of a volume on the MIDI curve: 0 at the default, minus infinity when silent.
pub fn decibels(volume: u8) -> f64 {
    40.0 * (f64::from(volume) / f64::from(DEFAULT_VOLUME)).log10()
}

/// The mix stored for `part`.
pub fn part_mix(part: &Part) -> StripMix {
    let opening = |controller: u8| {
        let mut changes = part.midi_control_changes.iter().rev();
        changes
            .find(|c| c.tick == 0 && c.controller == controller && c.channel == part.midi_channel)
            .map(|c| c.value.min(MAX_LEVEL))
    };
    StripMix {
        volume: opening(VOLUME).unwrap_or(DEFAULT_VOLUME),
        pan: opening(PAN).unwrap_or(DEFAULT_PAN),
    }
}

/// Store `mix` for `part`; default values leave nothing behind.
pub fn set_part_mix(part: &mut Part, mix: StripMix) {
    let channel = part.midi_channel;
    let opening = |c: &MidiControlChange| {
        c.tick == 0 && c.channel == channel && [VOLUME, PAN].contains(&c.controller)
    };
    part.midi_control_changes.retain(|c| !opening(c));
    let values = [(VOLUME, mix.volume, DEFAULT_VOLUME), (PAN, mix.pan, DEFAULT_PAN)];
    let changed = values.into_iter().filter(|(_, value, default)| value != default);
    let changes = changed.map(|(controller, value, _)| MidiControlChange {
        tick: 0,
        channel,
        controller,
        value: value.min(MAX_LEVEL),
    });
    part.midi_control_changes.splice(0..0, changes.collect::<Vec<_>>());
}

impl AppScore {
    /// Change one instrument's volume and pan as one undo step.
    pub fn set_part_mix(&mut self, part: usize, mix: StripMix) -> Result<ChangeHint, Error> {
        self.edit_score("Mixer", |score| {
            let part = score.parts.get_mut(part).ok_or(Error::PartNotFound(part))?;
            set_part_mix(part, mix);
            Ok(())
        })
    }

    /// Give one instrument another General MIDI sound as one undo step.
    pub fn set_part_sound(&mut self, part: usize, program: u8) -> Result<ChangeHint, Error> {
        self.edit_score("Sound", |score| {
            let part = score.parts.get_mut(part).ok_or(Error::PartNotFound(part))?;
            part.midi_program = program.min(MAX_LEVEL);
            // Files may select the opening sound again, over the instrument's own.
            part.midi_program_changes.retain(|change| change.tick > 0);
            if let Some(instrument) = &mut part.instrument {
                instrument.midi_program = part.midi_program;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mix_is_stored_and_undone_in_one_step() {
        let mut app = AppScore::default_score();
        let mix = |app: &AppScore| part_mix(&app.score().parts[0]);
        assert_eq!(mix(&app), StripMix::default());
        let quiet = StripMix { volume: 30, pan: 0 };
        app.set_part_mix(0, quiet).unwrap();
        assert_eq!(mix(&app), quiet);
        app.undo().unwrap();
        assert_eq!(mix(&app), StripMix::default());
        app.set_part_mix(0, quiet).unwrap();
        app.set_part_mix(0, StripMix::default()).unwrap();
        assert!(app.score().parts[0].midi_control_changes.is_empty());
        assert!(app.set_part_mix(9, quiet).is_err());
    }

    #[test]
    fn setting_a_mix_keeps_other_controllers() {
        let mut part = Part::new("Piano", "Pno.");
        let pedal = MidiControlChange { tick: 0, channel: 0, controller: 64, value: 127 };
        let later = MidiControlChange { tick: 480, channel: 0, controller: 7, value: 20 };
        part.midi_control_changes = vec![pedal.clone(), later.clone()];
        assert_eq!(part_mix(&part), StripMix::default());
        set_part_mix(&mut part, StripMix { volume: 80, pan: 64 });
        assert_eq!(part_mix(&part).volume, 80);
        assert_eq!(part.midi_control_changes[1..], [pedal, later]);
    }

    #[test]
    fn a_sound_change_can_be_undone() {
        let mut app = AppScore::default_score();
        let before = app.score().parts[0].midi_program;
        app.set_part_sound(0, 73).unwrap();
        assert_eq!(app.score().parts[0].midi_program, 73);
        app.undo().unwrap();
        assert_eq!(app.score().parts[0].midi_program, before);
    }
}
