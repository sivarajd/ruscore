use ruscore_core::percussion::{is_kit_part, is_percussion_staff};
use ruscore_core::tab::{config_at, is_doubled_tab, is_tab_staff, positions};
use ruscore_core::tempo::tempo_words_at;
use ruscore_core::{
    page_title, tempo_in_force, time_in_force, written_score, KeySignature, Part, Pitch, Score,
    Staff, TimeSignature, TimeSymbol, WrittenTempo,
};

/// Convert a score to LilyPond `.ly` text.
///
/// Produces valid LilyPond absolute-pitch source that can be compiled by
/// GNU LilyPond to PDF, PS, SVG, PNG, or MIDI output.
pub fn to_ly(score: &Score) -> String {
    let written = written_score(score);
    let score = written.as_ref();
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
    let meta = &score.metadata;
    for (field, value) in [
        ("title", page_title(meta)),
        ("subtitle", meta.display_subtitle()),
        ("composer", &meta.composer),
        ("poet", &meta.lyricist),
        ("copyright", &meta.copyright),
    ] {
        // Title and composer are always present so the file is easy to complete by hand.
        if !value.trim().is_empty() || matches!(field, "title" | "composer") {
            out.push_str(&format!("  {field} = \"{}\"\n", escape_ly(value.trim())));
        }
    }
    out.push_str("}\n\n");

    out.push_str("\\score {\n  <<\n");

    let ts = &score.settings.time_signature;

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
            let drums = is_kit_part(part);
            let tab = is_tab_staff(staff);
            let context = match (drums, tab) {
                (true, _) => "DrumStaff",
                (_, true) => "TabStaff",
                _ => "Staff",
            };
            let mut settings = Vec::new();
            if !multi_staff {
                settings.push(format!("instrumentName = \"{}\"", escape_ly(&part.name)));
            }
            if let Some(tuning) = string_tunings_to_ly(staff) {
                settings.push(format!("stringTunings = {tuning}"));
            }
            if is_doubled_tab(part, s_idx) {
                // The notation staff above already plays these notes in the MIDI output.
                settings.push("midiMinimumVolume = #0".to_string());
                settings.push("midiMaximumVolume = #0".to_string());
            }
            if settings.is_empty() {
                out.push_str(&format!("{indent}\\new {context} {{\n"));
            } else {
                out.push_str(&format!("{indent}\\new {context} \\with {{\n"));
                for setting in settings {
                    out.push_str(&format!("{indent}  {setting}\n"));
                }
                out.push_str(&format!("{indent}}} {{\n"));
            }

            if drums {
                out.push_str(&format!("{indent}  \\drummode {{\n"));
            } else if tab {
                // Show stems and rests unless a notation staff already does.
                if !is_doubled_tab(part, s_idx) {
                    out.push_str(&format!("{indent}  \\tabFullNotation\n"));
                }
            } else {
                out.push_str(&format!("{indent}  \\clef {}\n", clef_to_ly(&staff.clef)));
            }
            if !is_percussion_staff(part, staff) {
                let ks = opening_key(score, staff);
                out.push_str(&format!("{indent}  {}\n", key_to_ly(ks)));
                if let Some(pitch) = transposition_to_ly(staff.transpose_semitones) {
                    out.push_str(&format!("{indent}  \\transposition {pitch}\n"));
                }
            }
            out.push_str(&format!("{indent}  {}\n", time_to_ly(ts, time_in_force(score, 0).1)));
            if i == 0 && s_idx == 0 {
                out.push_str(&format!("{indent}  {}\n", tempo_to_ly(&tempo_in_force(score, 0), tempo_words_at(score, 0))));
            }

            if let Some(length) = pickup_to_ly(score, staff) {
                out.push_str(&format!("{indent}  \\partial {length}\n"));
            }

            for (m_idx, measure) in staff.measures.iter().enumerate() {
                if m_idx > 0 {
                    if let (Some(clef), false, false) = (&measure.clef, drums, tab) {
                        out.push_str(&format!("{indent}  \\clef {}\n", clef_to_ly(clef)));
                    }
                    if let Some(key) = measure.key_sig.as_ref().filter(|_| !drums) {
                        out.push_str(&format!("{indent}  {}\n", key_to_ly(key)));
                    }
                    if let Some(time) = &measure.time_sig {
                        out.push_str(&format!("{indent}  {}\n", time_to_ly(time, measure.time_symbol)));
                    }
                    if i == 0 && s_idx == 0 && (measure.tempo.is_some() || measure.metronome_mark.is_some()) {
                        let tempo = tempo_in_force(score, m_idx);
                        out.push_str(&format!("{indent}  {}\n", tempo_to_ly(&tempo, tempo_words_at(score, m_idx))));
                    }
                }
                let lines = config_at(staff, m_idx).map(|c| c.lines);
                let note_to_ly = |note: &ruscore_core::Note| {
                    if drums {
                        drum_note_to_ly(part, note)
                    } else {
                        note_to_ly(note, lines)
                    }
                };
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

            if drums {
                out.push_str(&format!("{indent}  }}\n"));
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

    let output = quiet_command(program)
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

/// A command that does not flash a console window when the Windows app starts it.
fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Probe `PATH` and common install locations for a `lilypond` executable.
pub fn detect_lilypond_path() -> Option<std::path::PathBuf> {
    if quiet_command("lilypond")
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
        ruscore_core::Clef::Treble8vb => "\"treble_8\"",
        ruscore_core::Clef::Treble8va => "\"treble^8\"",
        ruscore_core::Clef::Bass8vb => "\"bass_8\"",
        ruscore_core::Clef::Bass8va => "\"bass^8\"",
        ruscore_core::Clef::Soprano => "soprano",
        ruscore_core::Clef::MezzoSoprano => "mezzosoprano",
        ruscore_core::Clef::Baritone => "baritone",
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

/// Key printed at the start of `staff` (`written_score` has already filled transposed keys in).
fn opening_key<'a>(score: &'a Score, staff: &'a Staff) -> &'a KeySignature {
    staff
        .measures
        .first()
        .and_then(|m| m.key_sig.as_ref())
        .unwrap_or(&score.settings.key_signature)
}

fn key_to_ly(key: &KeySignature) -> String {
    let mode = if key.mode.eq_ignore_ascii_case("minor") { "minor" } else { "major" };
    format!("\\key {} \\{mode}", key_tonic_to_ly(key.fifths, &key.mode))
}

/// LilyPond writes 4/4 and 2/2 as C and cut C unless told to use numbers.
fn time_to_ly(time: &TimeSignature, symbol: Option<TimeSymbol>) -> String {
    let style = if symbol.is_some() { "\\defaultTimeSignature" } else { "\\numericTimeSignature" };
    format!("{style} \\time {}/{}", time.numerator, time.denominator)
}

fn tempo_to_ly(tempo: &WrittenTempo, words: &str) -> String {
    let dots = ".".repeat(usize::from(tempo.dots));
    let words = if words.is_empty() { String::new() } else { format!("\"{}\" ", escape_ly(words)) };
    format!("\\tempo {words}{}{dots} = {}", duration_to_ly(&tempo.unit), tempo.per_minute)
}

/// Sounding pitch of a written middle C, as LilyPond's `\transposition` expects.
fn transposition_to_ly(semitones: i8) -> Option<String> {
    if semitones == 0 {
        return None;
    }
    let sounding = (60 + i16::from(semitones)).clamp(0, 127) as u8;
    Some(pitch_to_ly(&Pitch::from_midi(sounding, true)))
}

/// Length of a pickup bar for `\partial`, or `None` when the first bar is full.
fn pickup_to_ly(score: &Score, staff: &Staff) -> Option<String> {
    let meter = staff.meter_at(0, &score.settings.time_signature);
    let beats = staff.measures.first()?.duration_beats(meter);
    if beats >= meter.total_beats() - 1e-6 {
        return None;
    }
    let units = (beats * 16.0).round() as u32; // 64th notes
    if units == 0 {
        return None;
    }
    // Largest plain note value dividing the length: 1 beat -> `4`, 3 beats -> `4*3`.
    let value = 1 << units.trailing_zeros().min(6);
    let (denominator, count) = (64 / value, units / value);
    Some(if count == 1 {
        denominator.to_string()
    } else {
        format!("{denominator}*{count}")
    })
}

fn drum_note_to_ly(part: &Part, note: &ruscore_core::Note) -> String {
    let dur = duration_to_ly(&note.duration);
    let dots = ".".repeat(note.dot_count as usize);
    if note.is_rest {
        return format!("r{dur}{dots}");
    }
    let names: Vec<&str> = (0..note.pitches.len())
        .map(|i| part.percussion_key(note, i).map_or("sn", drum_name))
        .collect();
    let tie = if note.tie_start { "~" } else { "" };
    if let [name] = names[..] {
        format!("{name}{dur}{dots}{tie}")
    } else {
        format!("<{}>{dur}{dots}{tie}", names.join(" "))
    }
}

/// LilyPond drum name for a General MIDI percussion key.
fn drum_name(key: u8) -> &'static str {
    match key {
        35 => "bda",
        36 => "bd",
        37 => "ss",
        39 => "hc",
        40 => "sne",
        41 => "tomfl",
        42 => "hhc",
        43 => "tomfh",
        44 => "hhp",
        45 => "toml",
        46 => "hho",
        47 => "tomml",
        48 => "tommh",
        49 => "cymca",
        50 => "tomh",
        51 => "cymra",
        52 => "cymch",
        53 => "rb",
        54 => "tamb",
        55 => "cyms",
        56 => "cb",
        57 => "cymcb",
        59 => "cymrb",
        _ => "sn",
    }
}

/// Open strings of a tab staff, lowest first, in written pitch and with the capo on: LilyPond
/// works out the frets from the pitches in the file.
fn string_tunings_to_ly(staff: &Staff) -> Option<String> {
    let config = staff.tablature.as_ref()?;
    let shift = i16::from(config.capo) - i16::from(staff.transpose_semitones);
    let strings: Vec<String> = config
        .tuning_midi
        .iter()
        .map(|open| pitch_to_ly(&Pitch::from_midi((open + shift).clamp(0, 127) as u8, true)))
        .collect();
    Some(format!("\\stringTuning <{}>", strings.join(" ")))
}

/// `tab_lines` is the string count on a tab staff, where every pitch names its string.
fn note_to_ly(note: &ruscore_core::Note, tab_lines: Option<u8>) -> String {
    let dur = duration_to_ly(&note.duration);
    let dots = ".".repeat(note.dot_count as usize);
    let tie = if note.tie_start { "~" } else { "" };

    // LilyPond numbers strings from the highest.
    let string = |i: usize| match (tab_lines, positions(note).get(i)) {
        (Some(lines), Some(position)) => {
            format!("\\{}", (lines + 1).saturating_sub(position.string))
        }
        _ => String::new(),
    };
    if note.is_rest {
        format!("r{dur}{dots}")
    } else if note.pitches.len() > 1 {
        let pitches: Vec<String> = note
            .pitches
            .iter()
            .enumerate()
            .map(|(i, pitch)| pitch_to_ly(pitch) + &string(i))
            .collect();
        format!("<{}>{dur}{dots}{tie}", pitches.join(" "))
    } else {
        let pitch = note.pitches.first().map(pitch_to_ly).unwrap_or_default();
        format!("{pitch}{dur}{dots}{}{tie}", string(0))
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
    fn pickup_bar_and_credits_are_written() {
        let mut score = Score::new("Waltz", 120, 3, 4, 0, 2);
        assert!(!to_ly(&score).contains("\\partial"));
        for (beats, expected) in [(1.0, "4"), (2.0, "2"), (1.5, "8*3"), (0.5, "8"), (0.25, "16")] {
            score.parts[0].staves[0].measures[0].actual_length =
                ruscore_core::MeasureLength::from_beats(beats);
            let ly = to_ly(&score);
            assert!(ly.contains(&format!("\\partial {expected}\n")), "{ly}");
        }

        assert!(!to_ly(&score).contains("poet"));
        score.metadata.print_subtitle = "for \"two\"".into();
        score.metadata.lyricist = "A. Poet".into();
        score.metadata.copyright = "Public domain".into();
        let ly = to_ly(&score);
        assert!(ly.contains("subtitle = \"for \\\"two\\\"\""), "{ly}");
        assert!(ly.contains("poet = \"A. Poet\""));
        assert!(ly.contains("copyright = \"Public domain\""));
    }

    #[test]
    fn tab_staves_name_their_tuning_and_strings() {
        use ruscore_core::instruments::preset;
        use ruscore_core::setup::{InstrumentChoice, ScoreSetup};
        use ruscore_core::tab::TabLayout;
        use ruscore_core::{AppScore, NoteAddr};

        let choice = |id, layout, capo| {
            let mut choice = InstrumentChoice::new(preset(id).unwrap());
            let tab = choice.tab.as_mut().unwrap();
            (tab.layout, tab.capo) = (layout, capo);
            choice
        };
        let setup = ScoreSetup {
            instruments: vec![
                choice("acoustic-guitar", TabLayout::Both, 2),
                choice("bass-guitar", TabLayout::Tab, 0),
            ],
            bars: 1,
            ..Default::default()
        };
        let mut app = AppScore::new_with_score(setup.build().unwrap());
        for (part, staff, string, fret) in [(0, 1, 6, 1), (0, 1, 1, 0), (1, 0, 1, 3)] {
            let addr = NoteAddr {
                part,
                staff,
                measure: 0,
                voice: 0,
                note: 0,
            };
            app.set_fret(&addr, string, fret).unwrap();
        }
        let ly = to_ly(app.score());
        // The capo raises the strings; the bass is written an octave above its sound.
        assert!(ly.contains("stringTunings = \\stringTuning <ges, b, e a des' ges'>"), "{ly}");
        assert!(ly.contains("stringTunings = \\stringTuning <e, a, d g>"), "{ly}");
        assert!(ly.contains("<fis,\\6 g'\\1>1"), "{ly}");
        assert!(ly.contains("g,1\\4"), "{ly}");
        // Only the linked staff is muted, and only the lone one shows rhythm.
        assert_eq!(ly.matches("midiMaximumVolume = #0").count(), 1, "{ly}");
        assert_eq!(ly.matches("\\tabFullNotation").count(), 1, "{ly}");
    }

    fn band_score() -> Score {
        use ruscore_core::instruments::{add_instrument_command, preset};
        use ruscore_core::percussion::{kit_note, kit_piece_for_letter};
        let mut app = ruscore_core::AppScore::new_with_score(Score::new("Band", 120, 4, 4, 0, 1));
        for id in ["clarinet-bb", "alto-sax", "tenor", "drum-kit"] {
            let cmd = add_instrument_command(app.score(), preset(id).unwrap());
            app.apply(cmd).unwrap();
        }
        let mut score = app.score().clone();
        let drums = &score.parts[4];
        let hit = |letter| kit_note(kit_piece_for_letter(drums, letter).unwrap(), Duration::Half);
        let (hats, kick, snare) = (hit('G'), hit('B'), hit('A'));
        let bar = &mut score.parts[4].staves[0].measures[0];
        bar.voices[0] = vec![hats.clone(), hats];
        bar.voices[1] = vec![kick, snare];
        score
    }

    #[test]
    fn transposing_and_drum_staves_are_written() {
        let ly = to_ly(&band_score());
        assert!(ly.contains("\\key d \\major"), "{ly}");
        assert!(ly.contains("\\transposition bes\n"), "{ly}");
        assert!(ly.contains("\\key a \\major"), "{ly}");
        assert!(ly.contains("\\transposition ees\n"), "{ly}");
        assert!(ly.contains("\\clef \"treble_8\""), "{ly}");
        assert!(ly.contains("\\new DrumStaff"), "{ly}");
        assert!(ly.contains("{ hhc2 hhc2 } \\\\ { bd2 sn2 }"), "{ly}");
    }

    /// Compiles the generated source with a real LilyPond:
    /// `LILYPOND=<path> cargo test -p ruscore-lilypond -- --ignored`
    #[test]
    #[ignore = "needs a LilyPond install"]
    fn lilypond_accepts_pickup_band_score() {
        let mut score = band_score();
        for part in &mut score.parts {
            let first = &mut part.staves[0].measures[0];
            first.actual_length = ruscore_core::MeasureLength::from_beats(2.0);
            first.voices = Default::default();
            first.voices[0] = vec![Note::rest(Duration::Half)];
        }
        let out = std::env::temp_dir().join(format!("ruscore_ly_{}/band.pdf", std::process::id()));
        let bin = std::env::var_os("LILYPOND").map(std::path::PathBuf::from);
        for score in [score, band_score(), changing_score()] {
            let pdf =
                render_with_lilypond_at(&to_ly(&score), &out, LilypondFormat::Pdf, bin.as_deref())
                    .unwrap();
            assert!(pdf.exists());
        }
        let _ = std::fs::remove_dir_all(out.parent().unwrap());
    }

    #[test]
    fn to_ly_includes_valid_absolute_note() {
        let ly = to_ly(&score_with_note());
        assert!(ly.contains("c'4"), "expected c'4 in:\n{ly}");
        assert!(ly.contains("Piano"));
        assert!(ly.contains("treble"));
    }

    fn changing_score() -> Score {
        let mut app = ruscore_core::AppScore::new_with_score(Score::new("T", 120, 4, 4, 0, 6));
        app.set_clef_from(0, 0, 2, ruscore_core::Clef::Bass).unwrap();
        app.set_key_from(2, -3).unwrap();
        let cut = TimeSignature { numerator: 2, denominator: 2 };
        app.set_time_from(4, cut, Some(TimeSymbol::Cut)).unwrap();
        let dotted = WrittenTempo { unit: Duration::Quarter, dots: 1, per_minute: 80 };
        app.set_tempo_from(0, dotted).unwrap();
        app.set_tempo_from(4, WrittenTempo { unit: Duration::Half, dots: 0, per_minute: 60 }).unwrap();
        app.score().clone()
    }

    #[test]
    fn changes_inside_the_score_are_written() {
        let ly = to_ly(&changing_score());
        assert!(ly.contains("\\numericTimeSignature \\time 4/4"), "{ly}");
        assert!(ly.contains("\\tempo 4. = 80"), "{ly}");
        assert!(ly.contains("\\clef bass\n") || ly.contains("\\clef \"bass\""), "{ly}");
        assert!(ly.contains("\\key ees \\major") || ly.contains("\\key es \\major"), "{ly}");
        assert!(ly.contains("\\defaultTimeSignature \\time 2/2"), "{ly}");
        let mut app = ruscore_core::AppScore::new_with_score(changing_score());
        app.set_tempo_words(0, "Allegro").unwrap();
        let ly = to_ly(app.score());
        assert!(ly.contains("\\tempo \"Allegro\" 4. = 80"), "{ly}");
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
        assert_eq!(note_to_ly(&note, None), "<c' e'>4~");
    }
}
