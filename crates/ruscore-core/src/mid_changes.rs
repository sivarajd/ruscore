//! Changes that start at a bar: another instrument for the same player, and repeats that are
//! played more than twice.

use crate::instruments::InstrumentPreset;
use crate::percussion::DRUM_CHANNEL;
use crate::AppScore;
use acorde_core::*;
use std::borrow::Cow;

/// Most times a repeat can be played.
pub const MAX_TIMES: u8 = 16;

/// Whether a part can go on with `preset` during the piece. The notes stay as they are written,
/// so both instruments have to read them alike.
pub fn can_change_to(part: &Part, preset: &InstrumentPreset) -> bool {
    let alike = part.staves.iter().all(|s| s.transpose_semitones == preset.transpose);
    alike && !preset.drum_kit && part.midi_channel != DRUM_CHANNEL
}

/// The instrument that starts at `measure` of a part, if it changes there.
pub fn instrument_change(part: &Part, measure: usize) -> Option<&InstrumentDefinition> {
    part.staves.iter().find_map(|s| s.measures.get(measure)?.instrument_change.as_ref())
}

/// `score` with every instrument change also on the bars after it, up to the next one. Playback
/// looks at each bar by itself.
pub fn with_lasting_instruments(score: &Score) -> Cow<'_, Score> {
    let mut out = Cow::Borrowed(score);
    for (p, part) in score.parts.iter().enumerate() {
        let bars = part.staves.iter().map(|s| s.measures.len()).max().unwrap_or(0);
        let Some(first) = (0..bars).find(|m| instrument_change(part, *m).is_some()) else {
            continue;
        };
        let mut now = None;
        for m in first..bars {
            now = instrument_change(part, m).cloned().or(now);
            // The notes stay written for the first instrument, so its transposition holds.
            now.iter_mut().for_each(|change| change.transpose_semitones = 0);
            for staff in &mut out.to_mut().parts[p].staves {
                if let Some(measure) = staff.measures.get_mut(m) {
                    measure.instrument_change.clone_from(&now);
                }
            }
        }
    }
    out
}

/// How often the bars before a repeat sign are played, for a bar that ends in one.
///
/// More than twice is kept as an ending that is not shown and holds for all the passes.
pub fn repeat_times(measure: &Measure) -> Option<u8> {
    if !matches!(measure.barline_right, Barline::RepeatEnd | Barline::RepeatBoth) {
        return None;
    }
    let hidden = measure.volta.as_ref().filter(|_| measure.volta_hidden);
    Some(hidden.and_then(|v| v.passes().into_iter().max()).unwrap_or(2))
}

/// Set how often a repeat is played. A bar with an ending that is shown stays as it is.
pub fn put_repeat_times(measure: &mut Measure, times: u8) {
    if measure.volta.is_some() && !measure.volta_hidden {
        return;
    }
    let times = times.min(MAX_TIMES);
    measure.volta_hidden = times > 2;
    measure.volta = (times > 2).then(|| {
        VoltaBracket { number: 1, kind: "begin_end".to_string(), numbers: (1..=times).collect() }
    });
}

impl AppScore {
    /// Let a part play another instrument from `measure` on, or go on with the one before when
    /// `preset` is `None`. The notes keep their sound.
    pub fn change_instrument_from(
        &mut self,
        part: usize,
        measure: usize,
        preset: Option<&InstrumentPreset>,
    ) -> Result<ChangeHint, Error> {
        let source = self.score().parts.get(part).ok_or(Error::PartNotFound(part))?;
        if preset.is_some_and(|p| !can_change_to(source, p)) {
            return Err(Error::InvalidCommand("its notes are written differently".into()));
        }
        let change = preset.map(|preset| {
            let mut change = InstrumentDefinition::new(preset.id, preset.name);
            change.short_name = preset.short_name.to_string();
            change.midi_program = preset.program;
            change.midi_channel = source.midi_channel;
            change.transpose_semitones = preset.transpose;
            change
        });
        self.edit_score("Change Instrument", |score| {
            for (s, staff) in score.parts[part].staves.iter_mut().enumerate() {
                let bar = staff.measures.get_mut(measure).ok_or(Error::MeasureNotFound(measure))?;
                bar.instrument_change = change.clone().filter(|_| s == 0);
            }
            Ok(())
        })
    }

    /// Play the bars before the repeat sign at the end of `measure` this many times.
    pub fn set_repeat_times(&mut self, measure: usize, times: u8) -> Result<ChangeHint, Error> {
        self.edit_score("Repeat Count", |score| {
            for staff in score.parts.iter_mut().flat_map(|p| &mut p.staves) {
                if let Some(bar) = staff.measures.get_mut(measure) {
                    put_repeat_times(bar, times);
                }
            }
            Ok(())
        })
    }
}

/// Words above the staff that tell the player about these changes.
pub(crate) fn write_words(score: &mut Score) {
    for part in &mut score.parts {
        for staff in &mut part.staves {
            for measure in &mut staff.measures {
                if let Some(change) = &measure.instrument_change {
                    measure.texts.push(StyledText::new(TextStyle::Technique, format!("To {}", change.name)));
                }
            }
        }
    }
    let first = score.parts.first_mut().and_then(|p| p.staves.first_mut());
    for measure in first.into_iter().flat_map(|s| &mut s.measures) {
        if let Some(times) = repeat_times(measure).filter(|times| *times > 2) {
            measure.texts.push(StyledText::new(TextStyle::Generic, format!("Play {times} times")));
        }
    }
}

/// Whether [`write_words`] has anything to say.
pub(crate) fn has_words(score: &Score) -> bool {
    let mut measures = score.parts.iter().flat_map(|p| &p.staves).flat_map(|s| &s.measures);
    measures.any(|m| m.instrument_change.is_some() || repeat_times(m).is_some_and(|t| t > 2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruments::preset;

    fn song() -> AppScore {
        let mut score = Score::new("Test", 120, 4, 4, 0, 4);
        for measure in &mut score.parts[0].staves[0].measures {
            measure.voices[0] = vec![Note::new(Pitch::new(Step::A, 4), Duration::Whole)];
        }
        AppScore::new_with_score(score)
    }

    fn programs(app: &AppScore) -> Vec<(u8, u8)> {
        let score = with_lasting_instruments(app.score());
        let events = to_playback_events(&score, &PlaybackOptions::default());
        events.iter().map(|e| (e.program, e.pitch_midi)).collect()
    }

    #[test]
    fn another_instrument_plays_until_the_next_change() {
        let mut app = song();
        let (bassoon, oboe) = (preset("bassoon").unwrap(), preset("oboe").unwrap());
        app.change_instrument_from(0, 1, Some(bassoon)).unwrap();
        app.change_instrument_from(0, 3, Some(oboe)).unwrap();
        let old = programs(&song())[0].0;
        let expected = [old, bassoon.program, bassoon.program, oboe.program].map(|p| (p, 69));
        assert_eq!(programs(&app), expected, "at the same pitch");
        app.change_instrument_from(0, 1, None).unwrap();
        assert_eq!(programs(&app)[2].0, old);
        app.undo().unwrap();
        assert_eq!(programs(&app), expected);
        assert!(app.change_instrument_from(0, 9, None).is_err());
        // From a file, also an instrument that is written differently.
        assert!(app.change_instrument_from(0, 1, preset("clarinet-bb")).is_err());
        let mut score = app.score().clone();
        let change = score.parts[0].staves[0].measures[1].instrument_change.as_mut().unwrap();
        change.transpose_semitones = -2;
        assert_eq!(programs(&AppScore::new_with_score(score)), expected);
    }

    #[test]
    fn a_repeat_is_played_as_often_as_it_says() {
        let mut app = song();
        app.set_barline(1, "right", Barline::RepeatEnd).unwrap();
        assert_eq!(measure_sequence(app.score()).len(), 6);
        for times in [3, 5, 2] {
            app.set_repeat_times(1, times).unwrap();
            let bar = &app.score().parts[0].staves[0].measures[1];
            assert_eq!(repeat_times(bar), Some(times));
            assert_eq!(measure_sequence(app.score()).len(), 2 + 2 * usize::from(times));
        }
        // An ending that is shown is left alone.
        app.set_volta(1, Some(1)).unwrap();
        app.set_repeat_times(1, 4).unwrap();
        assert_eq!(app.score().parts[0].staves[0].measures[1].volta.as_ref().unwrap().passes(), [1]);
    }
}
