use ruscore_core::Score;

/// Convert a score to LilyPond `.ly` text.
///
/// Produces human-readable LilyPond source that can be processed by
/// GNU LilyPond to produce PDF, PS, SVG, or MIDI output.
pub fn to_ly(score: &Score) -> String {
    let mut out = String::new();
    out.push_str("\\version \"2.26.0\"\n\n");
    out.push_str("\\paper {\n");
    out.push_str("  #(set-paper-size \"a4\")\n");
    out.push_str("  top-margin = 15\\mm\n");
    out.push_str("  bottom-margin = 15\\mm\n");
    out.push_str("  left-margin = 15\\mm\n");
    out.push_str("  right-margin = 15\\mm\n");
    out.push_str("  indent = 0\\mm\n");
    out.push_str("}\n\n");

    out.push_str("\\header {\n");
    out.push_str("  tagline = ##f\n");
    out.push_str(&format!("  title = \"{}\"\n", escape_ly(&score.metadata.title)));
    out.push_str(&format!("  composer = \"{}\"\n", escape_ly(&score.metadata.composer)));
    out.push_str("}\n\n");

    for (i, part) in score.parts.iter().enumerate() {
        out.push_str(&format!("\n%% Part {}\n", i + 1));
        out.push_str("\\new Staff \\with {\n");
        out.push_str(&format!("  instrumentName = \"{}\"\n", escape_ly(&part.name)));
        out.push_str("} {\n");

        for staff in &part.staves {
            out.push_str(&format!("  \\clef {}\n", clef_to_ly(&staff.clef)));
            for measure in &staff.measures {
                for voice in &measure.voices {
                    for note in voice {
                        out.push_str(&format!("  {}\n", note_to_ly(note)));
                    }
                }
            }
        }

        out.push_str("}\n");
    }

    out
}

/// Render a LilyPond file to PDF/PS/SVG/MIDI using the `lilypond` CLI.
///
/// Requires GNU LilyPond to be installed and available on PATH.
/// Only available with the `lilypond-cli` feature.
#[cfg(feature = "lilypond-cli")]
pub fn render_with_lilypond(
    ly_text: &str,
    output_dir: &std::path::Path,
    format: LilypondFormat,
) -> Result<std::path::PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    use std::process::Command;

    std::fs::create_dir_all(output_dir)?;
    let ly_path = output_dir.join("score.ly");
    std::fs::write(&ly_path, ly_text)?;

    let mut cmd = Command::new("lilypond");
    cmd.current_dir(output_dir);
    match format {
        LilypondFormat::Pdf => {
            cmd.arg("--pdf");
        }
        LilypondFormat::Png => {
            cmd.arg("--png");
        }
        LilypondFormat::Svg => {
            cmd.arg("--svg");
        }
        LilypondFormat::Midi => {
            cmd.arg("--midi");
        }
        LilypondFormat::Ps => {
            cmd.arg("--ps");
        }
    }
    cmd.arg(&ly_path);

    let status = cmd.status()?;
    if !status.success() {
        return Err(format!("lilypond failed with status: {status}").into());
    }

    let ext = match format {
        LilypondFormat::Pdf => "pdf",
        LilypondFormat::Png => "png",
        LilypondFormat::Svg => "svg",
        LilypondFormat::Midi => "mid",
        LilypondFormat::Ps => "ps",
    };

    Ok(output_dir.join(format!("score.{ext}")))
}

/// LilyPond output formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LilypondFormat {
    Pdf,
    Png,
    Svg,
    Midi,
    Ps,
}

fn escape_ly(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn clef_to_ly(clef: &ruscore_core::Clef) -> String {
    match clef {
        ruscore_core::Clef::Treble => "treble".to_string(),
        ruscore_core::Clef::Bass => "bass".to_string(),
        ruscore_core::Clef::Alto => "alto".to_string(),
        ruscore_core::Clef::Tenor => "tenor".to_string(),
        ruscore_core::Clef::Percussion => "percussion".to_string(),
        _ => "treble".to_string(),
    }
}

fn note_to_ly(note: &ruscore_core::Note) -> String {
    if note.is_rest {
        format!("r{}", duration_to_ly(&note.duration))
    } else if note.pitches.len() > 1 {
        let pitches: Vec<String> = note.pitches.iter().map(pitch_to_ly).collect();
        format!("<{}> {}", pitches.join(" "), duration_to_ly(&note.duration))
    } else {
        let pitch = note.pitches.first().map(pitch_to_ly).unwrap_or_default();
        format!("{}{}", pitch, duration_to_ly(&note.duration))
    }
}

fn pitch_to_ly(pitch: &ruscore_core::Pitch) -> String {
    let step = match pitch.step {
        ruscore_core::Step::C => "c",
        ruscore_core::Step::D => "d",
        ruscore_core::Step::E => "e",
        ruscore_core::Step::F => "f",
        ruscore_core::Step::G => "g",
        ruscore_core::Step::A => "a",
        ruscore_core::Step::B => "b",
    };
    let octave = pitch.octave;
    let accidental = match pitch.alter {
        0 => "",
        1 => "is",
        2 => "isis",
        -1 => "es",
        -2 => "eses",
        _ => "",
    };
    format!("{accidental}{step}{octave}")
}

fn duration_to_ly(duration: &ruscore_core::Duration) -> String {
    match duration {
        ruscore_core::Duration::Whole => "1".to_string(),
        ruscore_core::Duration::Half => "2".to_string(),
        ruscore_core::Duration::Quarter => "4".to_string(),
        ruscore_core::Duration::Eighth => "8".to_string(),
        ruscore_core::Duration::Sixteenth => "16".to_string(),
        ruscore_core::Duration::ThirtySecond => "32".to_string(),
        ruscore_core::Duration::SixtyFourth => "64".to_string(),
        _ => "4".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::{Score, Note, Pitch, Step, Duration, Clef, Staff, Measure, Part};

    fn score_with_note() -> Score {
        let mut score = Score::new("Test Score", 120, 4, 4, 0, 1);
        let mut part = Part::new("Piano", "Pno.");
        let mut staff = Staff::new(Clef::Treble);
        let mut measure = Measure::default();
        let note = Note::new(
            Pitch { step: Step::C, octave: 4, alter: 0, microtone_cents: 0 },
            Duration::Quarter,
        );
        measure.voices[0].push(note);
        staff.measures.push(measure);
        part.staves.push(staff);
        score.parts.push(part);
        score
    }

    #[test]
    fn to_ly_includes_version_and_header() {
        let ly = to_ly(&Score::new("Test", 120, 4, 4, 0, 1));
        assert!(ly.contains("\\version \"2.26.0\""));
        assert!(ly.contains("\\paper"));
        assert!(ly.contains("\\header"));
    }

    #[test]
    fn to_ly_includes_note() {
        let ly = to_ly(&score_with_note());
        assert!(ly.contains("c4"));
        assert!(ly.contains("Piano"));
        assert!(ly.contains("treble"));
    }

    #[test]
    fn to_ly_rest_note() {
        let mut score = Score::new("Test", 120, 4, 4, 0, 1);
        let mut part = Part::new("Piano", "Pno.");
        let mut staff = Staff::new(Clef::Treble);
        let mut measure = Measure::default();
        let mut rest_note = Note::new(
            Pitch { step: Step::C, octave: 4, alter: 0, microtone_cents: 0 },
            Duration::Half,
        );
        rest_note.is_rest = true;
        rest_note.pitches.clear();
        measure.voices[0].push(rest_note);
        staff.measures.push(measure);
        part.staves.push(staff);
        score.parts.push(part);
        let ly = to_ly(&score);
        assert!(ly.contains("r2"));
    }
}
