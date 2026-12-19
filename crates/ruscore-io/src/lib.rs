pub use acorde_io::*;

use ruscore_core::{AppScore, Score};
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

    let score = match extension.as_str() {
        "mxl" => acorde_io::parse_mxl(&bytes)?,
        "xml" | "musicxml" => {
            let text = acorde_io::decode_xml_text(&bytes)?;
            acorde_io::parse_musicxml(&text)?
        }
        "mscx" => {
            let text = acorde_io::decode_xml_text(&bytes)?;
            acorde_io::parse_mscx(&text)?
        }
        "mscz" => acorde_io::parse_mscz(&bytes)?,
        "mid" | "midi" => acorde_io::parse_midi(&bytes)?,
        ext => return Err(format!("unsupported file extension: {ext}").into()),
    };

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

    match extension.as_str() {
        "xml" | "musicxml" => {
            let xml = acorde_io::serialize_musicxml(score)?;
            std::fs::write(path, xml)?;
        }
        "mscx" => {
            let xml = acorde_io::serialize_mscx(score)?;
            std::fs::write(path, xml)?;
        }
        "mscz" => {
            let bytes = acorde_io::serialize_mscz(score)?;
            std::fs::write(path, bytes)?;
        }
        "mid" | "midi" => {
            let bytes = acorde_io::serialize_midi(score)?;
            std::fs::write(path, bytes)?;
        }
        ext => return Err(format!("unsupported file extension: {ext}").into()),
    }

    Ok(())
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
    fn rejects_unsupported_extension() {
        let path = Path::new("score.unknown");
        assert!(export_score(&sample_score(), path).is_err());
    }
}
