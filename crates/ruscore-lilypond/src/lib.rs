use ruscore_core::Score;

/// Convert a score to LilyPond `.ly` text.
///
/// Produces valid LilyPond absolute-pitch source that can be compiled by
/// GNU LilyPond to PDF, PS, SVG, PNG, or MIDI output.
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
    out.push_str(&format!(
        "  title = \"{}\"\n",
        escape_ly(&score.metadata.title)
    ));
    out.push_str(&format!(
        "  composer = \"{}\"\n",
        escape_ly(&score.metadata.composer)
    ));
    out.push_str("}\n\n");

    out.push_str("\\score {\n  <<\n");

    let ts = &score.settings.time_signature;
    let ks = &score.settings.key_signature;
    let tempo_bpm = score.settings.tempo_bpm;

    for (i, part) in score.parts.iter().enumerate() {
        out.push_str(&format!("    %% Part {}: {}\n", i + 1, part.name));
        let multi_staff = part.staves.len() > 1;
        if multi_staff {
            out.push_str("    \\new StaffGroup \\with {\n");
            out.push_str(&format!(
                "      instrumentName = \"{}\"\n",
                escape_ly(&part.name)
            ));
            out.push_str("    } <<\n");
        }

        for (s_idx, staff) in part.staves.iter().enumerate() {
            let indent = if multi_staff { "      " } else { "    " };
            if multi_staff {
                out.push_str(&format!("{indent}\\new Staff {{\n"));
            } else {
                out.push_str(&format!("{indent}\\new Staff \\with {{\n"));
                out.push_str(&format!(
                    "{indent}  instrumentName = \"{}\"\n",
                    escape_ly(&part.name)
                ));
                out.push_str(&format!("{indent}}} {{\n"));
            }

            out.push_str(&format!("{indent}  \\clef {}\n", clef_to_ly(&staff.clef)));
            out.push_str(&format!(
                "{indent}  \\key {} \\{}\n",
                key_tonic_to_ly(ks.fifths, &ks.mode),
                if ks.mode.eq_ignore_ascii_case("minor") {
                    "minor"
                } else {
                    "major"
                }
            ));
            out.push_str(&format!(
                "{indent}  \\time {}/{}\n",
                ts.numerator, ts.denominator
            ));
            if i == 0 && s_idx == 0 {
                out.push_str(&format!("{indent}  \\tempo 4 = {tempo_bpm}\n"));
            }

            for measure in &staff.measures {
                let non_empty_voices: Vec<&Vec<ruscore_core::Note>> =
                    measure.voices.iter().filter(|v| !v.is_empty()).collect();
                if non_empty_voices.len() <= 1 {
                    if let Some(voice) = non_empty_voices.first() {
                        let tokens: Vec<String> = voice.iter().map(note_to_ly).collect();
                        out.push_str(&format!("{indent}  {} |\n", tokens.join(" ")));
                    }
                } else {
                    let voice_blocks: Vec<String> = non_empty_voices
                        .iter()
                        .map(|voice| {
                            let tokens: Vec<String> = voice.iter().map(note_to_ly).collect();
                            format!("{{ {} }}", tokens.join(" "))
                        })
                        .collect();
                    out.push_str(&format!(
                        "{indent}  << {} >> |\n",
                        voice_blocks.join(" \\\\ ")
                    ));
                }
            }

            out.push_str(&format!("{indent}}}\n"));
        }

        if multi_staff {
            out.push_str("    >>\n");
        }
    }

    out.push_str("  >>\n");
    out.push_str("  \\layout { }\n");
    out.push_str("  \\midi { }\n");
    out.push_str("}\n");

    out
}

/// Render a LilyPond file to PDF/PS/SVG/PNG/MIDI using the `lilypond` CLI.
///
/// Requires GNU LilyPond to be installed and available on PATH.
pub fn render_with_lilypond(
    ly_text: &str,
    output_path: &std::path::Path,
    format: LilypondFormat,
) -> Result<std::path::PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    render_with_lilypond_at(ly_text, output_path, format, None)
}

/// Compile LilyPond text using an optional explicit `lilypond` binary path.
pub fn render_with_lilypond_at(
    ly_text: &str,
    output_path: &std::path::Path,
    format: LilypondFormat,
    lilypond_bin: Option<&std::path::Path>,
) -> Result<std::path::PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    use std::process::Command;

    let output_dir = output_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    std::fs::create_dir_all(output_dir)?;

    let stem = output_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("score");
    let ly_filename = format!("{stem}.ly");
    let ly_path = output_dir.join(&ly_filename);
    std::fs::write(&ly_path, ly_text)?;

    let format_flag = match format {
        LilypondFormat::Pdf => "--pdf",
        LilypondFormat::Png => "--png",
        LilypondFormat::Svg => "--svg",
        LilypondFormat::Midi => "--midi",
        LilypondFormat::Ps => "--ps",
    };

    let program = lilypond_bin
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("lilypond"));

    let output = Command::new(program)
        .current_dir(output_dir)
        .arg(format_flag)
        .arg(format!("--output={stem}"))
        .arg(&ly_filename)
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!(
                    "LilyPond not found at '{}' — configure path in Settings",
                    program.display()
                )
            } else {
                e.to_string()
            }
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr
            .lines()
            .rev()
            .find(|l| {
                let t = l.trim();
                !t.is_empty() && !t.starts_with("Changing working directory")
            })
            .or_else(|| stderr.lines().rev().find(|l| !l.trim().is_empty()))
            .unwrap_or("")
            .trim();
        let msg = if detail.is_empty() {
            format!("lilypond failed with status: {}", output.status)
        } else {
            format!("{} ({})", detail, output.status)
        };
        return Err(msg.into());
    }

    let ext = match format {
        LilypondFormat::Pdf => "pdf",
        LilypondFormat::Png => "png",
        LilypondFormat::Svg => "svg",
        LilypondFormat::Midi => "mid",
        LilypondFormat::Ps => "ps",
    };

    Ok(output_dir.join(format!("{stem}.{ext}")))
}

/// Probe `PATH` and common install locations for a `lilypond` executable.
pub fn detect_lilypond_path() -> Option<std::path::PathBuf> {
    if std::process::Command::new("lilypond")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return Some(std::path::PathBuf::from("lilypond"));
    }
    let candidates = [
        r"C:\LilyPond\bin\lilypond.exe",
        r"C:\Program Files\LilyPond\bin\lilypond.exe",
        r"C:\Program Files (x86)\LilyPond\usr\bin\lilypond.exe",
        "/usr/bin/lilypond",
        "/usr/local/bin/lilypond",
        "/opt/homebrew/bin/lilypond",
    ];
    candidates
        .iter()
        .map(std::path::PathBuf::from)
        .find(|p| p.exists())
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

fn clef_to_ly(clef: &ruscore_core::Clef) -> &'static str {
    match clef {
        ruscore_core::Clef::Treble => "treble",
        ruscore_core::Clef::Bass => "bass",
        ruscore_core::Clef::Alto => "alto",
        ruscore_core::Clef::Tenor => "tenor",
        ruscore_core::Clef::Percussion => "percussion",
        _ => "treble",
    }
}

fn key_tonic_to_ly(fifths: i8, mode: &str) -> &'static str {
    let minor = mode.eq_ignore_ascii_case("minor");
    if minor {
        match fifths {
            -7 => "aes",
            -6 => "ees",
            -5 => "bes",
            -4 => "f",
            -3 => "c",
            -2 => "g",
            -1 => "d",
            0 => "a",
            1 => "e",
            2 => "b",
            3 => "fis",
            4 => "cis",
            5 => "gis",
            6 => "dis",
            7 => "ais",
            _ => "a",
        }
    } else {
        match fifths {
            -7 => "ces",
            -6 => "ges",
            -5 => "des",
            -4 => "aes",
            -3 => "ees",
            -2 => "bes",
            -1 => "f",
            0 => "c",
            1 => "g",
            2 => "d",
            3 => "a",
            4 => "e",
            5 => "b",
            6 => "fis",
            7 => "cis",
            _ => "c",
        }
    }
}

fn note_to_ly(note: &ruscore_core::Note) -> String {
    let dur = duration_to_ly(&note.duration);
    let dots = ".".repeat(note.dot_count as usize);
    let tie = if note.tie_start { "~" } else { "" };

    if note.is_rest {
        format!("r{dur}{dots}")
    } else if note.pitches.len() > 1 {
        let pitches: Vec<String> = note.pitches.iter().map(pitch_to_ly).collect();
        format!("<{}>{dur}{dots}{tie}", pitches.join(" "))
    } else {
        let pitch = note.pitches.first().map(pitch_to_ly).unwrap_or_default();
        format!("{pitch}{dur}{dots}{tie}")
    }
}

/// Convert a pitch to valid LilyPond absolute-pitch syntax (e.g. C4 -> `c'`, F#4 -> `fis'`, Bb2 -> `bes,`).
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
    let accidental = match pitch.alter {
        0 => "",
        1 => "is",
        2 => "isis",
        -1 => "es",
        -2 => "eses",
        _ => "",
    };
    // In LilyPond absolute notation, c3 is unmarked, c4 is c', c2 is c,.
    let octave_diff = pitch.octave as i32 - 3;
    let octave_marks = if octave_diff > 0 {
        "'".repeat(octave_diff as usize)
    } else if octave_diff < 0 {
        ",".repeat((-octave_diff) as usize)
    } else {
        String::new()
    };
    format!("{step}{accidental}{octave_marks}")
}

fn duration_to_ly(duration: &ruscore_core::Duration) -> &'static str {
    match duration {
        ruscore_core::Duration::Whole => "1",
        ruscore_core::Duration::Half => "2",
        ruscore_core::Duration::Quarter => "4",
        ruscore_core::Duration::Eighth => "8",
        ruscore_core::Duration::Sixteenth => "16",
        ruscore_core::Duration::ThirtySecond => "32",
        ruscore_core::Duration::SixtyFourth => "64",
        _ => "4",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::{Clef, Duration, Measure, Note, Part, Pitch, Score, Staff, Step};

    fn score_with_note() -> Score {
        let mut score = Score::new("Test Score", 120, 4, 4, 0, 1);
        let mut part = Part::new("Piano", "Pno.");
        let mut staff = Staff::new(Clef::Treble);
        let mut measure = Measure::default();
        let note = Note::new(
            Pitch {
                step: Step::C,
                octave: 4,
                alter: 0,
                microtone_cents: 0,
            },
            Duration::Quarter,
        );
        measure.voices[0].push(note);
        staff.measures.push(measure);
        part.staves.push(staff);
        score.parts = vec![part];
        score
    }

    #[test]
    fn to_ly_includes_version_and_header() {
        let ly = to_ly(&Score::new("Test", 120, 4, 4, 0, 1));
        assert!(ly.contains("\\version \"2.26.0\""));
        assert!(ly.contains("\\paper"));
        assert!(ly.contains("\\header"));
        assert!(ly.contains("\\score"));
        assert!(ly.contains("\\time 4/4"));
        assert!(ly.contains("\\key c \\major"));
        assert!(ly.contains("\\tempo 4 = 120"));
    }

    #[test]
    fn to_ly_includes_valid_absolute_note() {
        let ly = to_ly(&score_with_note());
        assert!(ly.contains("c'4"), "expected c'4 in:\n{ly}");
        assert!(ly.contains("Piano"));
        assert!(ly.contains("treble"));
    }

    #[test]
    fn to_ly_rest_note() {
        let mut score = Score::new("Test", 120, 4, 4, 0, 1);
        let mut rest_note = Note::rest(Duration::Half);
        rest_note.dot_count = 1;
        score.parts[0].staves[0].measures[0].voices[0] = vec![rest_note];
        let ly = to_ly(&score);
        assert!(ly.contains("r2."), "expected r2. in:\n{ly}");
    }

    #[test]
    fn pitch_accidental_and_octave_syntax() {
        assert_eq!(
            pitch_to_ly(&Pitch {
                step: Step::F,
                octave: 4,
                alter: 1,
                microtone_cents: 0
            }),
            "fis'"
        );
        assert_eq!(
            pitch_to_ly(&Pitch {
                step: Step::B,
                octave: 2,
                alter: -1,
                microtone_cents: 0
            }),
            "bes,"
        );
        assert_eq!(
            pitch_to_ly(&Pitch {
                step: Step::C,
                octave: 3,
                alter: 0,
                microtone_cents: 0
            }),
            "c"
        );
    }

    #[test]
    fn chord_and_tie_formatting() {
        let mut note = Note::new(
            Pitch {
                step: Step::C,
                octave: 4,
                alter: 0,
                microtone_cents: 0,
            },
            Duration::Quarter,
        );
        note.pitches.push(Pitch {
            step: Step::E,
            octave: 4,
            alter: 0,
            microtone_cents: 0,
        });
        note.tie_start = true;
        assert_eq!(note_to_ly(&note), "<c' e'>4~");
    }
}
