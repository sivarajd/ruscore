//! One player's music taken out of the score: an instrument with all its staves.
//!
//! A part is worked out from the score whenever it is shown or exported, never stored. Its bars
//! and staves keep their numbers, so a place in it is the same place in the score, apart from the
//! number of the instrument. Only [`combine_rests`], for paper, joins bars.

use crate::details::{file_detail, set_file_detail, STYLE};
use acorde_core::*;
use std::collections::HashSet;

const EPS: f64 = 1e-6;

/// Words about tempo and jumps, which every player needs. The score does not say which texts are
/// for everyone and which for one player, such as "pizz.", so the words decide.
const FOR_ALL: [&str; 38] = [
    "a tempo", "accel", "adagietto", "adagio", "al coda", "al fine", "allarg", "allegretto", "allegro",
    "andante", "andantino", "calando", "coda", "d.c.", "d.s.", "da capo", "dal segno", "fine", "grave",
    "l'istesso", "largamente", "larghetto", "largo", "lento", "meno mosso", "moderato", "più mosso",
    "piu mosso", "prestissimo", "presto", "rall", "rit", "stringendo", "swing", "tempo", "to coda",
    "vivace", "vivo",
];
/// How the shortened ones of these go on when written out.
const ENDINGS: [&str; 5] = ["erando", "ando", "entando", "ardando", "enuto"];

fn is_for_all(text: &str) -> bool {
    let text = text.trim().to_lowercase();
    let ends = |rest: &str| !rest.starts_with(char::is_alphabetic);
    FOR_ALL.iter().any(|word| {
        text.match_indices(word).any(|(at, _)| {
            let rest = &text[at + word.len()..];
            let written_out = matches!(*word, "accel" | "allarg" | "rall" | "rit")
                && ENDINGS.iter().any(|e| rest.strip_prefix(e).is_some_and(ends));
            !text[..at].ends_with(char::is_alphabetic) && (ends(rest) || written_out)
        })
    })
}

/// What an instrument is called on its part and in lists. Later ones of the same name are
/// numbered to tell them apart.
pub fn player_name(score: &Score, part: usize) -> String {
    let name = |p: &Part| p.name.trim().to_string();
    let own = score.parts.get(part).map(name).unwrap_or_default();
    if own.is_empty() {
        return format!("Instrument {}", part + 1);
    }
    match score.parts[..part].iter().filter(|p| name(p) == own).count() {
        0 => own,
        before => format!("{own} ({})", before + 1),
    }
}

/// The score as the player of one instrument reads it, with the marks for everyone that are
/// written on another staff. Lines and pages break where they suit the part.
pub fn player_part(score: &Score, part: usize) -> Option<Score> {
    let mut out = score.extract_part(part)?;
    if let Some(style) = file_detail(score, STYLE) {
        set_file_detail(&mut out, STYLE, style.to_string());
    }
    let own = &mut out.parts[0].staves;
    if own.iter().all(|s| !s.presentation.visible) {
        // Left out of the full score, but this is the part itself.
        own.iter_mut().for_each(|s| s.presentation.visible = true);
    }
    let top = own.iter().position(|s| s.presentation.visible)?;
    for bar in 0..own[top].measures.len() {
        let all = || score.parts.iter().flat_map(|p| &p.staves).filter_map(|s| s.measures.get(bar));
        for staff in own.iter_mut() {
            let Some(m) = staff.measures.get_mut(bar) else { continue };
            m.system_break = false;
            m.page_break = false;
            m.multi_rest_count = None;
            m.section_break |= all().any(|a| a.section_break);
            if m.barline_left == Barline::Normal {
                let shared = all().map(|a| &a.barline_left).find(|b| is_shared(b));
                m.barline_left = shared.cloned().unwrap_or_default();
            }
            if m.barline_right == Barline::Normal {
                let shared = all().map(|a| &a.barline_right).find(|b| is_shared(b));
                m.barline_right = shared.cloned().unwrap_or_default();
            }
        }

        let has = |test: fn(&Measure) -> bool| own.iter().any(|s| s.measures.get(bar).is_some_and(test));
        let has_tempo = has(|m| m.metronome_mark.is_some() || m.tempo_text.is_some());
        let has_rehearsal = has(|m| m.rehearsal.is_some());
        let has_navigation = has(|m| m.navigation.is_some());
        let has_volta = has(|m| m.volta.is_some());
        let mut words: HashSet<String> = HashSet::new();
        for m in own.iter().filter_map(|s| s.measures.get(bar)) {
            words.extend(m.texts.iter().map(|t| t.text.clone()));
            words.extend(m.expression_text.clone());
        }

        let Some(m) = own[top].measures.get_mut(bar) else { continue };
        if !has_tempo {
            m.metronome_mark = all().find_map(|a| a.metronome_mark.clone());
            m.tempo_text = all().find_map(|a| a.tempo_text.clone());
        }
        m.tempo = m.tempo.or_else(|| all().find_map(|a| a.tempo));
        if !has_rehearsal {
            m.rehearsal = all().find_map(|a| a.rehearsal.clone());
        }
        if !has_navigation {
            m.navigation = all().find_map(|a| a.navigation.clone());
        }
        if !has_volta {
            if let Some(from) = all().find(|a| a.volta.is_some()) {
                m.volta = from.volta.clone();
                m.volta_hidden = from.volta_hidden;
            }
        }
        for from in all() {
            for text in &from.texts {
                let shared = text.style == TextStyle::RehearsalMark
                    || text.metronome.is_some()
                    || crate::tempo::is_tempo_text(from, text)
                    || crate::tempo::Gradual::of(text).is_some()
                    || is_for_all(&text.text);
                if shared && words.insert(text.text.clone()) {
                    m.texts.push(text.clone());
                }
            }
            let text = from.expression_text.as_ref().filter(|t| is_for_all(t));
            if let Some(text) = text.filter(|t| words.insert((*t).clone())) {
                m.texts.push(StyledText::new(TextStyle::Expression, text.clone()));
            }
        }
    }
    Some(out)
}

/// Barlines that mean something to everyone, not a choice for the look of one staff.
fn is_shared(barline: &Barline) -> bool {
    matches!(
        barline,
        Barline::Double | Barline::Final | Barline::RepeatStart | Barline::RepeatEnd | Barline::RepeatBoth
    )
}

/// Join runs of empty bars of a part into one bar each, marked with the number of bars.
///
/// The bar is also marked as a repeat of the one before, which makes the renderer leave out its
/// rests and say where the sign goes. Bars change their numbers, so this is for paper only.
pub fn combine_rests(part: &mut Score) {
    let count = part.measure_count();
    // Bars that lines run through or that are bracketed by them.
    let held: HashSet<usize> =
        part.spanners.iter().flat_map(|s| s.start.measure..=s.end.measure).collect();
    let staves = || part.parts.iter().flat_map(|p| &p.staves);
    let quiet = |bar: usize, first: bool, last: bool| {
        !held.contains(&bar)
            && staves().all(|s| s.measures.get(bar).is_some_and(|m| is_empty_bar(m, first, last)))
    };
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    while start < count {
        let mut end = start + 1;
        // Each bar but the last must be plain at its end, and each but the first at its start.
        while end < count
            && end - start < usize::from(u8::MAX)
            && quiet(end - 1, end - 1 == start, false)
            && quiet(end, false, true)
        {
            end += 1;
        }
        if end - start > 1 {
            runs.push((start, end));
        }
        start = end;
    }

    let mut place: Vec<usize> = Vec::with_capacity(count);
    let mut kept = 0;
    for bar in 0..count {
        place.push(kept);
        let goes_on = runs.iter().any(|&(start, end)| (start..end - 1).contains(&bar));
        kept += usize::from(!goes_on);
    }
    for staff in part.parts.iter_mut().flat_map(|p| &mut p.staves) {
        for &(start, end) in runs.iter().rev() {
            let last = staff.measures.drain(start + 1..end).next_back();
            let bar = &mut staff.measures[start];
            bar.barline_right = last.map(|m| m.barline_right).unwrap_or_default();
            bar.multi_rest_count = Some((end - start) as u8);
            bar.measure_repeat = Some(1);
        }
    }
    for spanner in &mut part.spanners {
        spanner.start.measure = place.get(spanner.start.measure).copied().unwrap_or(kept);
        spanner.end.measure = place.get(spanner.end.measure).copied().unwrap_or(kept);
    }
}

/// Whether a bar holds nothing but rests. The `first` bar of a run may open with signatures,
/// a tempo and other marks, and its `last` may end with a special barline.
fn is_empty_bar(measure: &Measure, first: bool, last: bool) -> bool {
    let silent = measure.voices.iter().flatten().all(|note| {
        let mut plain = Note::rest(note.duration.clone());
        plain.id = note.id.clone();
        plain.dot_count = note.dot_count;
        plain.hidden = note.hidden;
        *note == plain
    });
    if !silent {
        return false;
    }
    let mut left = measure.clone();
    left.number = 0;
    left.voices = Default::default();
    left.source_voice_numbers = Default::default();
    if first {
        left.time_sig = None;
        left.time_sig_hidden = false;
        left.time_symbol = None;
        left.key_sig = None;
        left.clef = None;
        left.tempo = None;
        left.metronome_mark = None;
        left.tempo_text = None;
        left.rehearsal = None;
        left.barline_left = Barline::Normal;
        left.texts.retain(|t| t.position_beats.is_some_and(|at| at > EPS));
    }
    if last {
        left.barline_right = Barline::Normal;
    }
    // Compared whole, so that marks added to the engine later also keep a bar apart.
    serde_json::to_value(left).ok() == serde_json::to_value(Measure::default()).ok()
}

/// The part of one player for paper, with its empty bars joined.
pub fn printed_part(score: &Score, part: usize) -> Option<Score> {
    let mut out = player_part(score, part)?;
    combine_rests(&mut out);
    Some(out)
}

/// A file name for every part, without extension: safe on Windows, and all different.
pub fn part_file_names(score: &Score) -> Vec<String> {
    let title = clean(crate::page_title(&score.metadata), 80);
    let mut used: HashSet<String> = HashSet::new();
    let names = (0..score.parts.len()).map(|p| {
        let player = clean(&player_name(score, p), 60);
        let base = match (title.is_empty(), player.is_empty()) {
            (_, true) => format!("Part {}", p + 1),
            (true, _) => player,
            _ => format!("{title} - {player}"),
        };
        // Windows keeps these for devices, whatever follows the first dot.
        let device = base.split('.').next().unwrap_or("").trim().to_uppercase();
        let numbered = |kind: &str| {
            let number = device.strip_prefix(kind).and_then(|n| n.parse::<char>().ok());
            number.is_some_and(|n| n.is_ascii_digit() || "¹²³".contains(n))
        };
        let taken = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT");
        let base = if taken { format!("_{base}") } else { base };
        let mut names = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base} ({n})")));
        names.find(|name| used.insert(name.to_lowercase())).unwrap_or(base)
    });
    names.collect()
}

/// `text` without what Windows refuses in a file name, at most `most` letters long.
fn clean(text: &str, most: usize) -> String {
    let safe = |c: char| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c };
    let words: String = text.chars().map(safe).collect();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = words.chars().take(most).collect();
    short.trim_matches(|c: char| c == '.' || c == ' ').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruments::{add_instrument_command, preset};
    use crate::{written_key_fifths, AppScore};

    /// A flute, a clarinet and a piano with this many empty bars.
    fn trio(bars: u32) -> Score {
        let mut app = AppScore::new_with_score(Score::new("Trio", 96, 4, 4, 0, bars as _));
        for id in ["clarinet-bb", "piano"] {
            let cmd = add_instrument_command(app.score(), preset(id).unwrap());
            app.apply(cmd).unwrap();
        }
        let mut score = app.score().clone();
        score.parts[0].name = "Flute".into();
        score
    }

    fn bar(score: &mut Score, part: usize, bar: usize) -> &mut Measure {
        &mut score.parts[part].staves[0].measures[bar]
    }

    fn play(score: &mut Score, part: usize, at: usize) {
        bar(score, part, at).voices[0] = vec![Note::new(Pitch::new(Step::C, 5), Duration::Whole)];
    }

    /// Lengths of the bars of a part on paper, with 1 for a plain bar.
    fn lengths(score: &Score, part: usize) -> Vec<u8> {
        let part = printed_part(score, part).unwrap();
        part.parts[0].staves[0].measures.iter().map(|m| m.multi_rest_count.unwrap_or(1)).collect()
    }

    #[test]
    fn a_part_has_all_staves_and_nothing_of_others() {
        let mut score = trio(4);
        play(&mut score, 1, 2);
        let clarinet = player_part(&score, 1).unwrap();
        assert_eq!((clarinet.parts.len(), clarinet.parts[0].staves.len()), (1, 1));
        assert!(!clarinet.parts[0].staves[0].measures[2].voices[0][0].is_rest);
        assert_eq!(written_key_fifths(&clarinet, 0, 0, 0), written_key_fifths(&score, 1, 0, 0));
        assert_eq!(player_part(&score, 2).unwrap().parts[0].staves.len(), 2);
        assert!(player_part(&score, 3).is_none());
        assert!(score.views.is_empty() && clarinet.views.is_empty());
    }

    #[test]
    fn gradual_tempo_reaches_every_part_whatever_its_words() {
        let mut app = AppScore::new_with_score(trio(4));
        app.toggle_gradual((1, 0.0), 4.0, "ritardando").unwrap();
        let mut score = app.score().clone();
        let texts = |score: &Score, part: usize| score.parts[part].staves[0].measures[1].texts.clone();
        bar(&mut score, 0, 1).texts[0].text = "very broadly".into();
        let shown = player_part(&score, 2).unwrap();
        assert_eq!(texts(&shown, 0), texts(&score, 0));
    }

    #[test]
    fn marks_for_everyone_reach_every_part_once() {
        let mut score = trio(4);
        let top = bar(&mut score, 0, 1);
        top.rehearsal = Some("A".into());
        top.navigation = Some("Segno".into());
        top.metronome_mark = Some(MetronomeMark::new(Duration::Half, 60));
        top.barline_left = Barline::RepeatStart;
        top.barline_right = Barline::RepeatEnd;
        top.volta = Some(VoltaBracket { number: 1, kind: "begin_end".into(), numbers: vec![] });
        top.texts = ["pizz.", "poco rit.", "Swing", "straight mute"]
            .map(|t| StyledText::new(TextStyle::Generic, t))
            .to_vec();
        bar(&mut score, 2, 1).rehearsal = Some("B".into());
        bar(&mut score, 2, 1).texts = vec![StyledText::new(TextStyle::Generic, "poco rit.")];

        for part in [1, 2] {
            let shown = player_part(&score, part).unwrap();
            let staves = &shown.parts[0].staves;
            let m = &staves[0].measures[1];
            assert_eq!(m.rehearsal.as_deref(), Some(if part == 1 { "A" } else { "B" }));
            assert_eq!(m.navigation.as_deref(), Some("Segno"));
            assert_eq!(m.metronome_mark.as_ref().unwrap().per_minute, 60);
            assert_eq!(m.volta.as_ref().unwrap().number, 1);
            for staff in staves {
                assert_eq!(staff.measures[1].barline_left, Barline::RepeatStart);
                assert_eq!(staff.measures[1].barline_right, Barline::RepeatEnd);
            }
            let mut words: Vec<_> = m.texts.iter().map(|t| t.text.as_str()).collect();
            words.sort();
            assert_eq!(words, ["Swing", "poco rit."]);
            assert!(staves.iter().skip(1).all(|s| s.measures[1].rehearsal.is_none()));
        }
        let flute = player_part(&score, 0).unwrap();
        assert_eq!(flute.parts[0].staves[0].measures[1].texts.len(), 4);
    }

    #[test]
    fn tempo_and_jump_words_are_told_from_playing_directions() {
        for text in ["rit.", "Ritardando", "molto rall.", "a tempo", "Tempo I", "D.C. al Fine", "accelerando"] {
            assert!(is_for_all(text), "{text}");
        }
        for text in ["pizz.", "ritmico", "straight mute", "confined", "solo", "div.", ""] {
            assert!(!is_for_all(text), "{text}");
        }
    }

    #[test]
    fn empty_bars_are_joined_up_to_the_next_mark() {
        let mut score = trio(16);
        assert_eq!(lengths(&score, 1), [16]);
        play(&mut score, 1, 4);
        assert_eq!(lengths(&score, 1), [4, 1, 11]);
        // Marks on another staff count too.
        bar(&mut score, 0, 8).rehearsal = Some("A".into());
        assert_eq!(lengths(&score, 1), [4, 1, 3, 8]);
        bar(&mut score, 0, 10).tempo = Some(80);
        bar(&mut score, 0, 11).barline_right = Barline::Double;
        assert_eq!(lengths(&score, 1), [4, 1, 3, 2, 2, 4]);
        bar(&mut score, 0, 13).navigation = Some("Fine".into());
        assert_eq!(lengths(&score, 1), [4, 1, 3, 2, 2, 1, 1, 2]);
        assert_eq!(lengths(&score, 0), [8, 2, 2, 1, 1, 2]);
    }

    #[test]
    fn nothing_a_player_must_see_ends_up_inside_a_long_rest() {
        type Change = fn(&mut Measure);
        let opening: [Change; 5] = [
            |m| m.time_sig = Some(TimeSignature { numerator: 4, denominator: 4 }),
            |m| m.key_sig = Some(KeySignature { fifths: 2, ..Default::default() }),
            |m| m.clef = Some(Clef::Bass),
            |m| m.barline_left = Barline::RepeatStart,
            |m| m.texts = vec![StyledText::new(TextStyle::Generic, "to piccolo")],
        ];
        for change in opening {
            let mut score = trio(6);
            change(bar(&mut score, 1, 3));
            assert_eq!(lengths(&score, 1), [3, 3]);
        }
        let closing: [Change; 2] =
            [|m| m.barline_right = Barline::RepeatEnd, |m| m.barline_right = Barline::Final];
        for change in closing {
            let mut score = trio(6);
            change(bar(&mut score, 1, 3));
            assert_eq!(lengths(&score, 1), [4, 2]);
            let part = printed_part(&score, 1).unwrap();
            assert_ne!(part.parts[0].staves[0].measures[0].barline_right, Barline::Normal);
        }
        let alone: [Change; 4] = [
            |m| m.section_break = true,
            |m| m.volta = Some(VoltaBracket { number: 1, kind: "begin_end".into(), numbers: vec![] }),
            |m| m.voices[0][0].articulations.push(Articulation::Fermata),
            |m| m.actual_length = Some(MeasureLength { numerator: 1, denominator: 4 }),
        ];
        for change in alone {
            let mut score = trio(6);
            change(bar(&mut score, 1, 3));
            assert_eq!(lengths(&score, 1), [3, 1, 2]);
        }
    }

    #[test]
    fn both_staves_of_a_piano_rest_together_and_lines_keep_their_notes() {
        let mut score = trio(8);
        score.parts[2].staves[1].measures[3].voices[0] =
            vec![Note::new(Pitch::new(Step::C, 3), Duration::Whole)];
        play(&mut score, 2, 7);
        let at = |staff, measure| NoteAddr { part: 2, staff, measure, voice: 0, note: 0 };
        score.spanners = vec![NotationSpanner::new("s", NotationSpannerKind::Slur, at(1, 3), at(0, 7))];
        let part = printed_part(&score, 2).unwrap();
        assert_eq!(lengths(&score, 2), [3, 1, 1, 1, 1, 1]);
        let ends = (&part.spanners[0].start, &part.spanners[0].end);
        assert_eq!((ends.0.part, ends.0.measure, ends.1.part, ends.1.measure), (0, 1, 0, 5));
        assert!(part.parts[0].staves.iter().all(|s| s.measures.len() == 6));
    }

    #[test]
    fn file_names_are_safe_and_different() {
        let mut score = trio(1);
        score.metadata.title = "What? A/B: \"Trio\"...".into();
        let names = ["Horn", "horn", "Drums <1>"];
        for (part, name) in score.parts.iter_mut().zip(names) {
            part.name = name.into();
        }
        let title = "What A B Trio";
        let expected = [format!("{title} - Horn"), format!("{title} - horn (2)"), format!("{title} - Drums 1")];
        assert_eq!(part_file_names(&score), expected);

        score.metadata.title = String::new();
        score.metadata.print_title = String::new();
        for (part, name) in score.parts.iter_mut().zip(["aux", " ", "COM1.x"]) {
            part.name = name.into();
        }
        assert_eq!(part_file_names(&score), ["_aux", "Instrument 2", "_COM1.x"]);

        score.parts.iter_mut().for_each(|p| p.name = "Oboe".into());
        assert_eq!([0, 1, 2].map(|p| player_name(&score, p)), ["Oboe", "Oboe (2)", "Oboe (3)"]);
        assert_eq!(part_file_names(&score), ["Oboe", "Oboe (2)", "Oboe (3)"]);
    }
}
