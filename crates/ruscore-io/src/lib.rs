pub use acorde_io::*;

use ruscore_core::{AppScore, Score};
use std::path::Path;

/// Import a score from a MusicXML, MSCX/MSCZ, or MIDI file.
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
        "xml" | "musicxml" | "mxl" => {
            let text = String::from_utf8_lossy(&bytes);
            acorde_io::parse_musicxml(&text)?
        }
        "mscx" => {
            let text = String::from_utf8_lossy(&bytes);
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
