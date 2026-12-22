mod mscx_marks;
mod mscx_mix;
mod mscx_tab;

pub use acorde_io::*;

use ruscore_core::tab::without_doubled_tabs;
use ruscore_core::{normalize_loaded_score, written_score, AppScore, Score};
use std::path::Path;

/// Import a score from a MusicXML (`.xml`, `.musicxml`, `.mxl`), MuseScore (`.mscx`, `.mscz`), or MIDI file.
///
/// Format is detected from the file extension.
pub fn import_score(path: &Path) -> Result<Score, Box<dyn std::error::Error + Send + Sync>> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let bytes = std::fs::read(path)?;

    let mut score = match extension.as_str() {
        "mxl" => acorde_io::parse_mxl(&bytes)?,
        "xml" | "musicxml" => {
            let text = acorde_io::decode_xml_text(&bytes)?;
            acorde_io::parse_musicxml(&text)?
        }
        "mscx" => {
            let text = acorde_io::decode_xml_text(&bytes)?;
            let mut score = acorde_io::parse_mscx(&text)?;
            mscx_tab::restore(&mut score, &text);
            mscx_marks::restore(&mut score, &text);
            mscx_mix::restore(&mut score, &text, None);
            score
        }
        "mscz" => {
            let mut score = acorde_io::parse_mscz(&bytes)?;
            let text = mscx_tab::mscx_text(&bytes)?;
            mscx_tab::restore(&mut score, &text);
            mscx_marks::restore(&mut score, &text);
            mscx_mix::restore(&mut score, &text, mscx_tab::audio_settings(&bytes).as_deref());
            score
        }
        "mid" | "midi" => acorde_io::parse_midi(&bytes)?,
        ext => return Err(format!("unsupported file extension: {ext}").into()),
    };

    normalize_loaded_score(&mut score);
    Ok(score)
}

/// Export a score to a file in the given format.
///
/// Format is detected from the file extension.
pub fn export_score(
    score: &Score,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let written = written_score(score);
    let score = written.as_ref();
    match extension.as_str() {
        "xml" | "musicxml" => {
            let xml = acorde_io::serialize_musicxml(score)?;
            std::fs::write(path, xml)?;
        }
        "mscx" => {
            let score = with_opening_signatures(score);
            let mut xml = mscx_tab::serialize(&score)?;
            mscx_marks::write(&mut xml, &score);
            mscx_mix::write(&mut xml, &score);
            std::fs::write(path, xml)?;
        }
        "mscz" => {
            let score = with_opening_signatures(score);
            let mixed = mscx_mix::needed(&score);
            let bytes = if mixed || mscx_tab::has_tab(&score) || mscx_marks::needed(&score) {
                let mut xml = mscx_tab::serialize(&score)?;
                mscx_marks::write(&mut xml, &score);
                mscx_mix::write(&mut xml, &score);
                let settings = mixed.then(|| mscx_mix::audio_settings(&score));
                mscx_tab::pack_mscz(&xml, settings.as_deref())?
            } else {
                acorde_io::serialize_mscz(&score)?
            };
            std::fs::write(path, bytes)?;
        }
        "mid" | "midi" => {
            let bytes = acorde_io::serialize_midi(&without_doubled_tabs(score))?;
            std::fs::write(path, bytes)?;
        }
        ext => return Err(format!("unsupported file extension: {ext}").into()),
    }

    Ok(())
}

/// Copy of `score` with the opening key, and a meter written C or cut C, on every staff.
///
/// The MuseScore writer only stores those found on measures, so a score whose key lives in its
/// settings would otherwise reopen in C major, and C as 4/4.
fn with_opening_signatures(score: &Score) -> Score {
    let mut out = score.clone();
    let key = out.settings.key_signature.clone();
    let time = out.settings.time_signature.clone();
    let symbol = ruscore_core::time_in_force(&out, 0).1;
    for staff in out.parts.iter_mut().flat_map(|p| &mut p.staves) {
        if let Some(first) = staff.measures.first_mut() {
            first.key_sig.get_or_insert_with(|| key.clone());
            if symbol.is_some() {
                first.time_sig.get_or_insert_with(|| time.clone());
                first.time_symbol = symbol;
            }
        }
    }
    out
}

/// Load a score into an `AppScore` from a file.
pub fn load_app_score(
    path: &Path,
) -> Result<AppScore, Box<dyn std::error::Error + Send + Sync>> {
    let score = import_score(path)?;
    Ok(AppScore::new_with_score(score))
}

/// Save an `AppScore` to a file.
pub fn save_app_score(
    app: &AppScore,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    export_score(app.score(), path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::{Duration, Note, Pitch, Step};

    #[test]
    fn new_wizard_scores_survive_saving() {
        use ruscore_core::setup::{ScoreSetup, TEMPLATES};
        let pickup = ruscore_core::MeasureLength::from_beats(1.5);
        for template in TEMPLATES {
            let setup = ScoreSetup {
                instruments: template.choices(),
                fifths: -4,
                minor: true,
                bars: 5,
                pickup,
                title: "Song".into(),
                ..Default::default()
            };
            let score = setup.build().unwrap();
            for ext in ["musicxml", "mscz"] {
                let name = format!("ruscore_wizard_{}.{ext}", std::process::id());
                let path = std::env::temp_dir().join(name);
                export_score(&score, &path).unwrap();
                let loaded = import_score(&path).unwrap();
                let _ = std::fs::remove_file(&path);
                let context = format!("{} {ext}", template.name);
                assert_eq!(loaded.metadata.title, "Song", "{context}");
                assert_eq!(loaded.settings.key_signature.fifths, -4, "{context}");
                assert_eq!(loaded.settings.key_signature.mode, "minor", "{context}");
                let names = |s: &Score| -> Vec<_> { s.parts.iter().map(|p| p.name.clone()).collect() };
                assert_eq!(names(&loaded), names(&score), "{context}");
                for staff in loaded.parts.iter().flat_map(|p| &p.staves) {
                    assert_eq!(staff.measures.len(), 6, "{context}");
                    assert_eq!(staff.measure_beats(0, &loaded.settings.time_signature), 1.5, "{context}");
                }
                if ext == "musicxml" {
                    assert_eq!(loaded.part_groups.len(), score.part_groups.len(), "{context}");
                }
            }
        }
    }

    fn sample_score() -> Score {
        let mut score = Score::new("IO Test", 120, 4, 4, 1, 2);
        let note = Note::new(
            Pitch {
                step: Step::G,
                octave: 4,
                alter: 0,
                microtone_cents: 0,
            },
            Duration::Quarter,
        );
        score.parts[0].staves[0].measures[0].voices[0] = vec![note];
        score
    }

    #[test]
    fn roundtrip_musicxml_and_mscx_and_midi() {
        let score = sample_score();
        let dir = std::env::temp_dir().join(format!("ruscore_io_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        for ext in ["musicxml", "mscx", "mscz", "mid"] {
            let path = dir.join(format!("sample.{ext}"));
            export_score(&score, &path).unwrap();
            let loaded = import_score(&path).unwrap();
            assert!(!loaded.parts.is_empty(), "empty parts for .{ext}");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn transposing_and_drum_parts_survive_saving() {
        use ruscore_core::instruments::{add_instrument_command, preset};
        use ruscore_core::percussion::{kit_note, kit_piece_for_letter};
        use ruscore_core::{written_key_fifths, Command, SetTempoCmd};

        let mut app = AppScore::new_with_score(Score::new("IO Test", 96, 4, 4, -1, 2));
        for id in ["clarinet-bb", "baritone-sax", "contrabass", "drum-kit"] {
            let cmd = add_instrument_command(app.score(), preset(id).unwrap());
            app.apply(cmd).unwrap();
        }
        let mut score = app.score().clone();
        let hats = kit_note(
            kit_piece_for_letter(&score.parts[4], 'E').unwrap(),
            Duration::Whole,
        );
        score.parts[4].staves[0].measures[0].voices[0] = vec![hats];

        let dir = std::env::temp_dir().join(format!("ruscore_io_parts_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["musicxml", "mscx", "mscz"] {
            let path = dir.join(format!("parts.{ext}"));
            export_score(&score, &path).unwrap();
            let mut loaded = load_app_score(&path).unwrap();
            let keys = |s: &Score| -> Vec<i8> {
                (0..5).map(|p| written_key_fifths(s, p, 0, 0)).collect()
            };
            assert_eq!(keys(loaded.score()), [-1, 1, 2, -1, 0], "{ext}");
            let shifts: Vec<i8> = loaded
                .score()
                .parts
                .iter()
                .map(|p| p.staves[0].transpose_semitones)
                .collect();
            assert_eq!(shifts, [0, -2, -21, -12, 0], "{ext}");
            assert_eq!(loaded.score().parts[1].midi_program, 71, "{ext}");

            let drums = &loaded.score().parts[4];
            assert_eq!(drums.midi_channel, 9, "{ext}");
            let note = &drums.staves[0].measures[0].voices[0][0];
            assert_eq!(drums.percussion_key(note, 0), Some(46), "{ext}");

            // Neither the key nor the tempo may be pinned by copies left in the file.
            loaded
                .apply(Command::SetTempo(SetTempoCmd { bpm: 60 }))
                .unwrap();
            let first = &loaded.score().parts[0].staves[0].measures[0];
            assert!(first.tempo.is_none() && first.metronome_mark.is_none(), "{ext}");
            assert!(first.key_sig.is_none(), "{ext}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn signature_and_tempo_changes_survive_saving() {
        use ruscore_core::{
            clef_in_force, key_in_force, tempo_in_force, time_in_force, Clef, TimeSignature,
            TimeSymbol, WrittenTempo,
        };
        let mut app = AppScore::new_with_score(Score::new("T", 120, 3, 4, 0, 6));
        let tempo = |unit, dots, per_minute| WrittenTempo { unit, dots, per_minute };
        app.set_time_from(0, TimeSignature { numerator: 4, denominator: 4 }, Some(TimeSymbol::Common))
            .unwrap();
        app.set_tempo_from(0, tempo(Duration::Quarter, 1, 80)).unwrap();
        app.set_clef_from(0, 0, 2, Clef::Bass).unwrap();
        app.set_key_from(2, -3).unwrap();
        app.set_tempo_from(2, tempo(Duration::Eighth, 0, 100)).unwrap();
        app.set_time_from(3, TimeSignature { numerator: 2, denominator: 2 }, Some(TimeSymbol::Cut))
            .unwrap();
        app.set_tempo_from(3, tempo(Duration::Half, 0, 60)).unwrap();
        app.set_tempo_from(4, tempo(Duration::Quarter, 0, 90)).unwrap();
        let facts = |score: &Score| {
            let bars = 0..score.measure_count();
            let staff = &score.parts[0].staves[0];
            let bar = |b| {
                format!(
                    "{b}: {:?} {} {:?} {:?}",
                    clef_in_force(staff, b),
                    key_in_force(score, 0, 0, b),
                    time_in_force(score, b),
                    tempo_in_force(score, b)
                )
            };
            (score.settings.tempo_bpm, bars.map(bar).collect::<Vec<_>>())
        };
        assert_eq!(app.score().settings.tempo_bpm, 120); // Playback counts quarters.
        for extension in ["mscz", "mscx", "musicxml", "mxl"] {
            let name = format!("ruscore-signs-{}.{extension}", std::process::id());
            let path = std::env::temp_dir().join(name);
            if export_score(app.score(), &path).is_err() {
                assert_eq!(extension, "mxl");
                continue;
            }
            let mut read = load_app_score(&path).unwrap();
            std::fs::remove_file(&path).ok();
            assert_eq!(facts(read.score()), facts(app.score()), "{extension}");
            // Nothing left in the file pins the opening tempo.
            read.set_tempo_from(0, tempo(Duration::Quarter, 0, 72)).unwrap();
            assert_eq!(tempo_in_force(read.score(), 1).per_minute, 72, "{extension}");
        }
    }

    #[test]
    fn rejects_unsupported_extension() {
        let path = Path::new("score.unknown");
        assert!(export_score(&sample_score(), path).is_err());
    }
}
