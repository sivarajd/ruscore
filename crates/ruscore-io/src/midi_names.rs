//! Instrument names for MIDI files, which often give a track only the number of its sound.

use ruscore_core::percussion::DRUM_CHANNEL;
use ruscore_core::Score;

/// Name and abbreviation for each General MIDI program.
#[rustfmt::skip]
const PROGRAMS: [(&str, &str); 128] = [
    ("Piano", "Pno."), ("Bright Piano", "Pno."), ("Electric Grand Piano", "E. Gr. Pno."), ("Honky-tonk Piano", "Hnk. Pno."),
    ("Electric Piano", "E. Pno."), ("Electric Piano", "E. Pno."), ("Harpsichord", "Hpsd."), ("Clavinet", "Clav."),
    ("Celesta", "Cel."), ("Glockenspiel", "Glock."), ("Music Box", "Mus. Box"), ("Vibraphone", "Vib."),
    ("Marimba", "Mar."), ("Xylophone", "Xyl."), ("Tubular Bells", "Tub. B."), ("Dulcimer", "Dulc."),
    ("Hammond Organ", "Hm. Org."), ("Percussive Organ", "Perc. Org."), ("Rock Organ", "Rk. Org."), ("Organ", "Org."),
    ("Reed Organ", "Rd. Org."), ("Accordion", "Acc."), ("Harmonica", "Harm."), ("Bandoneon", "Ban."),
    ("Classical Guitar", "Guit."), ("Acoustic Guitar", "Guit."), ("Electric Guitar", "E. Guit."), ("Electric Guitar", "E. Guit."),
    ("Electric Guitar", "E. Guit."), ("Electric Guitar", "E. Guit."), ("Electric Guitar", "E. Guit."), ("Electric Guitar", "E. Guit."),
    ("Acoustic Bass", "Bass"), ("Bass Guitar", "B. Guit."), ("Bass Guitar", "B. Guit."), ("Fretless Bass", "Frtl. B."),
    ("Slap Bass", "Sl. B."), ("Slap Bass", "Sl. B."), ("Bass Synthesizer", "Synth. B."), ("Bass Synthesizer", "Synth. B."),
    ("Violin", "Vln."), ("Viola", "Vla."), ("Violoncello", "Vc."), ("Contrabass", "Cb."),
    ("Strings", "Str."), ("Strings", "Str."), ("Harp", "Hrp."), ("Timpani", "Timp."),
    ("Strings", "Str."), ("Strings", "Str."), ("String Synthesizer", "Synth. Str."), ("String Synthesizer", "Synth. Str."),
    ("Choir", "Ch."), ("Voice", "Vo."), ("Synth Voice", "Synth. Vo."), ("Orchestra Hit", "Orch. Hit"),
    ("Trumpet", "Tpt."), ("Trombone", "Tbn."), ("Tuba", "Tba."), ("Trumpet", "Tpt."),
    ("Horn", "Hn."), ("Brass", "Br."), ("Brass Synthesizer", "Synth. Br."), ("Brass Synthesizer", "Synth. Br."),
    ("Soprano Saxophone", "S. Sax."), ("Alto Saxophone", "A. Sax."), ("Tenor Saxophone", "T. Sax."), ("Baritone Saxophone", "B. Sax."),
    ("Oboe", "Ob."), ("English Horn", "E. Hn."), ("Bassoon", "Bsn."), ("Clarinet", "Cl."),
    ("Piccolo", "Picc."), ("Flute", "Fl."), ("Recorder", "Rec."), ("Pan Flute", "Pan Fl."),
    ("Bottle", "Btl."), ("Shakuhachi", "Shak."), ("Whistle", "Wh."), ("Ocarina", "Oc."),
    ("Synth Lead", "Synth."), ("Synth Lead", "Synth."), ("Synth Lead", "Synth."), ("Synth Lead", "Synth."),
    ("Synth Lead", "Synth."), ("Synth Lead", "Synth."), ("Synth Lead", "Synth."), ("Synth Lead", "Synth."),
    ("Synth Pad", "Synth."), ("Synth Pad", "Synth."), ("Synth Pad", "Synth."), ("Synth Pad", "Synth."),
    ("Synth Pad", "Synth."), ("Synth Pad", "Synth."), ("Synth Pad", "Synth."), ("Synth Pad", "Synth."),
    ("Synth Effects", "Synth."), ("Synth Effects", "Synth."), ("Synth Effects", "Synth."), ("Synth Effects", "Synth."),
    ("Synth Effects", "Synth."), ("Synth Effects", "Synth."), ("Synth Effects", "Synth."), ("Synth Effects", "Synth."),
    ("Sitar", "Sit."), ("Banjo", "Bj."), ("Shamisen", "Sham."), ("Koto", "Koto"),
    ("Kalimba", "Kal."), ("Bagpipe", "Bagp."), ("Fiddle", "Fdl."), ("Shehnai", "Sheh."),
    ("Tinkle Bell", "T. Bell"), ("Agogo", "Ago."), ("Steel Drums", "St. Dr."), ("Woodblock", "Wd. Bl."),
    ("Taiko", "Taiko"), ("Toms", "Toms"), ("Synth Drum", "Synth. Dr."), ("Reverse Cymbal", "Rev. Cym."),
    ("Sound Effects", "S. Eff."), ("Sound Effects", "S. Eff."), ("Sound Effects", "S. Eff."), ("Sound Effects", "S. Eff."),
    ("Sound Effects", "S. Eff."), ("Sound Effects", "S. Eff."), ("Sound Effects", "S. Eff."), ("Sound Effects", "S. Eff."),
];

const DRUMS: (&str, &str) = ("Drum Kit", "D. Kit");

/// The longest track name that is repeated in full at the start of every line.
const SHORT_ENOUGH: usize = 8;

/// Name the parts of a score read from a MIDI file as MuseScore does: a track keeps its own
/// name, and one without a name is called after its instrument. `tracks` has the name each
/// part's track gives itself.
pub fn name_parts(score: &mut Score, tracks: &[String]) {
    // The first track is where a file has its title, also when it is the only one with notes.
    let title = (tracks.len() == 1).then(|| score.metadata.title.trim().to_string());
    for (part, track) in score.parts.iter_mut().zip(tracks) {
        let instrument = if part.midi_channel == DRUM_CHANNEL {
            DRUMS
        } else {
            PROGRAMS[usize::from(part.midi_program.min(127))]
        };
        let known = PROGRAMS.iter().chain([&DRUMS]).find(|(name, _)| name.eq_ignore_ascii_case(track));
        let (name, short) = if let Some((_, short)) = known {
            (track.as_str(), *short)
        } else if track.is_empty() || title.as_ref() == Some(track) {
            instrument
        } else if track.chars().count() <= SHORT_ENOUGH {
            (track.as_str(), track.as_str())
        } else {
            (track.as_str(), instrument.1)
        };
        part.name = name.to_string();
        part.short_name = short.to_string();
    }
}

/// Text of a MIDI file, which does not say its encoding: UTF-8 in newer files and Latin-1 in
/// most older ones.
pub fn text(bytes: &[u8]) -> String {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    };
    text.replace(char::is_control, " ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use crate::import_bytes;
    use ruscore_core::Score;

    /// A MIDI file whose tracks hold one note each: `(name, channel, program)`.
    fn midi(tracks: &[(&[u8], u8, Option<u8>)]) -> Vec<u8> {
        let mut file = b"MThd\0\0\0\x06\0\x01".to_vec();
        file.extend((tracks.len() as u16).to_be_bytes());
        file.extend(480_u16.to_be_bytes());
        for (name, channel, program) in tracks {
            let mut track = vec![0, 0xff, 3, name.len() as u8];
            track.extend(*name);
            if let Some(program) = program {
                track.extend([0, 0xc0 | channel, *program]);
            }
            track.extend([0, 0x90 | channel, 60, 80, 0x83, 0x60, 0x80 | channel, 60, 0]);
            track.extend([0, 0xff, 0x2f, 0]);
            file.extend(b"MTrk");
            file.extend((track.len() as u32).to_be_bytes());
            file.extend(track);
        }
        file
    }

    fn names(score: &Score) -> Vec<(&str, &str)> {
        score.parts.iter().map(|p| (p.name.as_str(), p.short_name.as_str())).collect()
    }

    #[test]
    fn midi_tracks_without_names_are_called_after_their_instrument() {
        let file = midi(&[
            (b"", 1, Some(35)),
            (b" ", 2, Some(72)),
            (b"", 3, None),
            (b"", 9, None),
            (b"Lead", 4, Some(26)),
            (b"violin", 5, Some(40)),
            (b"Mar\xeda y los coros", 6, Some(52)),
        ]);
        let score = import_bytes(&file, "mid").unwrap();
        assert_eq!(
            names(&score),
            [
                ("Fretless Bass", "Frtl. B."),
                ("Piccolo", "Picc."),
                ("Piano", "Pno."),
                ("Drum Kit", "D. Kit"),
                ("Lead", "Lead"),
                ("violin", "Vln."),
                ("María y los coros", "Ch."),
            ]
        );
        assert_eq!(score.parts[3].midi_channel, 9);
    }

    #[test]
    fn a_title_is_not_an_instrument() {
        let score = import_bytes(&midi(&[(b"My Song", 0, Some(73))]), "mid").unwrap();
        assert_eq!(score.metadata.title, "My Song");
        assert_eq!(names(&score), [("Flute", "Fl.")]);
        let score = import_bytes(&midi(&[(b"Oboe", 0, Some(68))]), "mid").unwrap();
        assert_eq!(names(&score), [("Oboe", "Ob.")]);
    }
}
