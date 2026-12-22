//! Makes the words on the page readable and puts them by their own note.
//!
//! The renderer writes staff text at two thirds of a staff space, starting at the left of the
//! bar whatever note it belongs to.

use crate::rows::{group_end, moved, Rows};
use crate::svg::{attr, has_class, number, walk, Element};
use ruscore_core::{Note, Score, StyledText};
use std::collections::HashMap;
use std::ops::Range;

/// Letter heights in staff spaces.
const TEXT: f32 = 1.75;
const REHEARSAL: f32 = 2.0;
const CHORD: f32 = 1.8;
const FINGERING: f32 = 1.35;

/// A box on the page.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Area {
    fn new(a: (f32, f32), b: (f32, f32), grow: f32) -> Self {
        Self {
            left: a.0.min(b.0) - grow,
            top: a.1.min(b.1) - grow,
            right: a.0.max(b.0) + grow,
            bottom: a.1.max(b.1) + grow,
        }
    }

    /// The box around both.
    pub fn with(&self, other: &Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn moved(&self, dy: f32) -> Self {
        Self { top: self.top + dy, bottom: self.bottom + dy, ..*self }
    }

    fn hits(&self, other: &Self) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }
}

/// Estimated width of `text` in a serif face at `size`.
pub(crate) fn text_width(text: &str, size: f32) -> f32 {
    let em: f32 = text
        .chars()
        .map(|c| match c {
            'i' | 'j' | 'l' | 't' | 'f' | 'r' | '.' | ',' | ';' | ':' | '\'' | '|' | '(' | ')' | ' ' => 0.32,
            'm' | 'M' | 'W' | 'w' => 0.85,
            'A'..='Z' | '&' | '@' => 0.7,
            _ => 0.5,
        })
        .sum();
    em * size
}

/// A line or tempo mark that moves as it is.
struct Block {
    span: Range<usize>,
    area: Area,
    below: bool,
    row: usize,
    dy: f32,
}

/// How far to move `area` away from the staff until it touches nothing drawn in its system.
fn clearance(area: &Area, row: usize, below: bool, taken: &[(usize, Area)], space: f32) -> f32 {
    let step = if below { 0.4 } else { -0.4 } * space;
    let free = |dy: f32| {
        let area = area.moved(dy);
        !taken.iter().any(|(r, t)| *r == row && t.hits(&area))
    };
    (0..60).map(|i| i as f32 * step).find(|dy| free(*dy)).unwrap_or(0.0)
}

/// A word to be drawn again, larger.
struct Word<'a> {
    span: Range<usize>,
    attrs: &'a str,
    text: &'a str,
    x: f32,
    baseline: f32,
    size: f32,
    below: bool,
    /// Framed, as rehearsal marks are.
    enclosed: bool,
    row: usize,
}

impl Word<'_> {
    fn area(&self, space: f32) -> Area {
        let plain = crate::unescape_xml(self.text.trim());
        let width = text_width(&plain, self.size);
        let left = match attr(self.attrs, "text-anchor") {
            Some("middle") => self.x - width / 2.0,
            Some("end") => self.x - width,
            _ => self.x,
        };
        let pad = if self.enclosed { 0.45 } else { 0.12 } * space;
        Area::new(
            (left, self.baseline - 0.72 * self.size),
            (left + width, self.baseline + 0.2 * self.size),
            pad,
        )
    }
}

fn address(value: &str) -> Option<[usize; 5]> {
    let mut parts = value.split(':').map(|p| p.parse().ok());
    let mut out = [0; 5];
    for slot in &mut out {
        *slot = parts.next()??;
    }
    Some(out)
}

/// The staff text drawn as entry `index` of a bar, and the horizontal place of its note.
fn anchor(
    score: &Score,
    [part, staff, measure, index]: [usize; 4],
    notes: &HashMap<[usize; 5], f32>,
) -> (Option<StyledText>, Option<f32>) {
    let staves = score.parts.get(part).map(|p| &p.staves);
    let Some(bar) = staves.and_then(|s| s.get(staff)?.measures.get(measure)) else {
        return (None, None);
    };
    // The renderer lists a bar's styled texts first, without later metronome marks.
    let texts = bar.texts.iter();
    let mut texts = texts.filter(|t| t.metronome.is_none() || bar.metronome_mark.is_none());
    let Some(text) = texts.nth(index) else {
        return (None, None);
    };
    let beat = text.position_beats.unwrap_or(0.0);
    let mut best: Option<(f64, f32)> = None;
    for (v, voice) in bar.voices.iter().enumerate() {
        let mut onset = 0.0;
        for (n, note) in voice.iter().enumerate() {
            let away = (onset - beat).abs();
            if let Some(&x) = notes.get(&[part, staff, measure, v, n]) {
                if !note.is_grace && best.is_none_or(|(d, _)| away < d - 1e-6) {
                    best = Some((away, x));
                }
            }
            onset += Note::beats(note);
        }
    }
    (Some(text.clone()), best.map(|(_, x)| x))
}

/// Redraw staff text, chord symbols and fingerings at a readable size, each by its note and
/// clear of the music around it.
pub(crate) fn place_words(svg: &str, score: &Score, space: f32) -> String {
    let mut notes: HashMap<[usize; 5], f32> = HashMap::new();
    let mut bar_ends: HashMap<[usize; 3], f32> = HashMap::new();
    walk(svg, |e, open| {
        if has_class(e.attrs, "acorde-measure-hit-region") {
            let at = ["data-part", "data-staff", "data-measure"].map(|n| number(e.attrs, n));
            let edge = number::<f32>(e.attrs, "x").zip(number::<f32>(e.attrs, "width"));
            if let ([Some(p), Some(s), Some(m)], Some((x, width))) = (at, edge) {
                bar_ends.insert([p, s, m], x + width);
            }
        }
        let note = open.iter().rev().find_map(|g| attr(g.attrs, "data-note-addr"));
        if let (Some(at), Some(x)) = (note.and_then(address), number::<f32>(e.attrs, "x")) {
            // Accidentals come before the head, so the head's place wins.
            if has_class(e.attrs, "acorde-notehead") {
                notes.insert(at, x);
            } else {
                notes.entry(at).or_insert(x);
            }
        }
    });

    let mut words: Vec<Word> = Vec::new();
    let mut taken: Vec<(usize, Area)> = Vec::new();
    let mut blocks: Vec<Block> = Vec::new();
    let rows = Rows::read(svg);
    let mut frames: Vec<Range<usize>> = Vec::new();
    let mut frame: Option<Range<usize>> = None;
    walk(svg, |e, open| {
        let Some(area) = drawn_area(e, space) else {
            if has_class(e.attrs, "acorde-text-enclosure") {
                frame = Some(e.span.clone());
            }
            return;
        };
        let row = rows.of(e, open, &area);
        let is_block = |g: &&Element| {
            ["acorde-metronome", "acorde-ottava", "acorde-pedal"].iter().any(|c| has_class(g.attrs, c))
        };
        if let Some(group) = open.iter().find(is_block) {
            match blocks.iter_mut().find(|b| b.span.start == group.span.start) {
                Some(block) => block.area = block.area.with(&area),
                None => blocks.push(Block {
                    span: group.span.start..group_end(svg, group.span.start),
                    area,
                    below: attr(group.attrs, "data-above") == Some("false"),
                    row,
                    dy: 0.0,
                }),
            }
            return;
        }
        let is_text = has_class(e.attrs, "acorde-measure-text") && !e.text.trim().is_empty();
        let word = |x, size: f32, below| Word {
            span: e.span.clone(),
            attrs: e.attrs,
            text: e.text,
            x,
            baseline: number(e.attrs, "y").unwrap_or(0.0),
            size: size * space,
            below,
            enclosed: false,
            row,
        };
        let x: f32 = number(e.attrs, "x").unwrap_or(0.0);
        if is_text {
            let names = ["data-part", "data-staff", "data-measure", "data-text-index"];
            let at = names.map(|n| number::<usize>(e.attrs, n).unwrap_or(usize::MAX));
            let (styled, note_x) = anchor(score, at, &notes);
            let rehearsal = has_class(e.attrs, "acorde-measure-text-rehearsal-mark");
            let below = styled
                .as_ref()
                .and_then(|t| t.placement.as_deref())
                .map_or(has_class(e.attrs, "acorde-measure-text-expression"), |p| p == "below");
            let mut w = word(x, if rehearsal { REHEARSAL } else { TEXT }, below);
            if let Some(note_x) = note_x {
                let nudged = styled.is_some_and(|t| t.offset_x.is_some() || t.relative_x.is_some());
                if !nudged {
                    w.x = note_x - 0.6 * space;
                }
            } else if jumps_back(score, at, e.text) {
                // "D.C." and the like are read at the end of the bar.
                let end = bar_ends.get(&[at[0], at[1], at[2]]).copied().unwrap_or(x);
                w.x = end - text_width(e.text.trim(), w.size) - 0.3 * space;
            }
            w.enclosed = attr(e.attrs, "data-acorde-enclosure").is_some();
            if w.enclosed {
                frames.extend(frame.take());
            }
            words.push(w);
        } else if has_class(e.attrs, "acorde-chord-symbol") {
            words.push(word(x, CHORD, false));
        } else {
            let hidden = open.iter().any(|g| g.tag == "defs");
            let grown = has_class(e.attrs, "acorde-fingering");
            if grown {
                taken.push((row, word(x, FINGERING, false).area(space)));
            } else if !hidden {
                taken.push((row, area));
            }
        }
    });

    // Lines keep closest to the notes they span, then the tempo, chord symbols and words.
    blocks.sort_by_key(|b| svg[b.span.clone()].contains("acorde-metronome"));
    for block in &mut blocks {
        block.dy = clearance(&block.area, block.row, block.below, &taken, space);
        taken.push((block.row, block.area.moved(block.dy)));
    }
    let mut order: Vec<usize> = (0..words.len()).collect();
    order.sort_by_key(|&i| !has_class(words[i].attrs, "acorde-chord-symbol"));
    for word in order {
        let word = &mut words[word];
        let area = word.area(space);
        let dy = clearance(&area, word.row, word.below, &taken, space);
        word.baseline += dy;
        taken.push((word.row, area.moved(dy)));
    }

    let mut edits: Vec<(Range<usize>, String)> =
        frames.into_iter().map(|span| (span, String::new())).collect();
    edits.extend(blocks.into_iter().map(|b| {
        let new = moved(&svg[b.span.clone()], b.dy);
        (b.span, new)
    }));
    for w in &words {
        let area = w.area(space);
        let mut out = String::new();
        if w.enclosed {
            out = format!(
                r#"<rect class="acorde-text-enclosure" x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="none" stroke="black" stroke-width="{:.2}"/>"#,
                area.left,
                area.top,
                area.right - area.left,
                area.bottom - area.top,
                0.12 * space,
            );
        }
        let attrs = with_number(w.attrs, "x", w.x);
        let attrs = with_number(&attrs, "y", w.baseline);
        let attrs = with_number(&attrs, "font-size", w.size);
        let bold = if w.enclosed { r#" font-weight="bold""# } else { "" };
        out.push_str(&format!("<text {attrs}{bold}>{}</text>", w.text));
        edits.push((w.span.clone(), out));
    }
    walk(svg, |e, _| {
        if has_class(e.attrs, "acorde-fingering") {
            let attrs = with_number(e.attrs, "font-size", FINGERING * space);
            edits.push((e.span.clone(), format!("<text {attrs}>{}</text>", e.text)));
        }
    });
    edits.sort_by_key(|(span, _)| span.start);
    let mut out = String::with_capacity(svg.len() + 256);
    let mut at = 0;
    for (span, new) in edits {
        out.push_str(&svg[at..span.start]);
        out.push_str(&new);
        at = span.end;
    }
    out.push_str(&svg[at..]);
    out
}

/// Move the lyrics of a staff, with the hyphens and dynamics around them, below the stems and
/// notes they would touch. A lower voice has its stems down, right above the words.
pub(crate) fn lower_lyrics(svg: &str, space: f32) -> String {
    if !svg.contains("\"acorde-lyric") {
        return svg.to_owned();
    }
    type Line = (usize, usize, usize);
    let rows = Rows::read(svg);
    let mut words: HashMap<Line, Vec<Area>> = HashMap::new();
    let mut ink: Vec<(Line, Area)> = Vec::new();
    let mut under: Vec<(Line, Area, Range<usize>)> = Vec::new();
    walk(svg, |e, open| {
        let Some(area) = drawn_area(e, space) else { return };
        let staff = |g: &Element| {
            let named = number(g.attrs, "data-part").zip(number(g.attrs, "data-staff"));
            let start = attr(g.attrs, "data-start-note-addr").and_then(address);
            named.or(start.map(|a| (a[0], a[1])))
        };
        let Some((part, staff)) = staff(e).or_else(|| open.iter().rev().find_map(staff)) else {
            return;
        };
        let line = (part, staff, rows.of(e, open, &area));
        if open.iter().any(|g| has_class(g.attrs, "acorde-note")) || has_class(e.attrs, "acorde-beam") {
            ink.push((line, area));
            return;
        }
        if has_class(e.attrs, "acorde-lyric") || has_class(e.attrs, "acorde-lyric-verse") {
            words.entry(line).or_default().push(area);
        }
        if e.place.scale == 1.0 && !has_class(e.attrs, "acorde-staff-line") {
            under.push((line, area, e.span.clone()));
        }
    });

    let gap = 0.4 * space;
    let mut lower: HashMap<Line, f32> = HashMap::new();
    for (line, ink) in &ink {
        for word in words.get(line).into_iter().flatten() {
            if ink.left < word.right + 0.2 * space && word.left < ink.right + 0.2 * space {
                let dy = lower.entry(*line).or_default();
                *dy = dy.max((ink.bottom + gap - word.top).min(6.0 * space));
            }
        }
    }
    let mut out = String::with_capacity(svg.len());
    let mut at = 0;
    for (line, area, span) in under {
        let top = words.get(&line).into_iter().flatten().map(|w| w.top).fold(f32::INFINITY, f32::min);
        let dy = lower.get(&line).copied().unwrap_or(0.0);
        if dy > 0.0 && area.top >= top - 0.01 {
            out.push_str(&svg[at..span.start]);
            out.push_str(&moved(&svg[span.clone()], dy));
            at = span.end;
        }
    }
    out.push_str(&svg[at..]);
    out
}

/// Whether a text is a jump, printed under the end of its bar, rather than a tempo word.
fn jumps_back(score: &Score, [part, staff, measure, _]: [usize; 4], text: &str) -> bool {
    let bar = score.parts.get(part).and_then(|p| p.staves.get(staff)?.measures.get(measure));
    bar.is_some_and(|m| {
        let jump = m.navigation.as_deref().is_some_and(|n| !matches!(n, "Segno" | "Coda"));
        let other = [&m.tempo_text, &m.rehearsal, &m.expression_text];
        jump && other.iter().all(|t| t.as_deref() != Some(text.trim()))
    })
}

fn with_number(attrs: &str, name: &str, value: f32) -> String {
    match attr(attrs, name) {
        Some(old) => attrs.replacen(&format!(" {name}=\"{old}\""), &format!(" {name}=\"{value:.2}\""), 1),
        None => format!("{attrs} {name}=\"{value:.2}\""),
    }
}

/// Where an element left ink that words must keep clear of.
pub(crate) fn drawn_area(e: &Element, space: f32) -> Option<Area> {
    if ["acorde-measure-hit-region", "acorde-text-enclosure", "acorde-barline"]
        .iter()
        .any(|c| has_class(e.attrs, c))
    {
        return None;
    }
    let n = |name: &str| number::<f32>(e.attrs, name);
    let area = |a: (f32, f32), b: (f32, f32), grow: f32| {
        Some(Area::new(e.place.point(a.0, a.1), e.place.point(b.0, b.1), grow))
    };
    match e.tag {
        "text" => {
            let (x, y, size) = (n("x")?, n("y")?, n("font-size")?);
            let music = attr(e.attrs, "font-family") == Some(crate::DEFAULT_SMUFL_FONT);
            if music {
                // Four staff spaces to the em; most glyphs are about one space round.
                let reach = size / 4.0;
                let middle = attr(e.attrs, "text-anchor") == Some("middle");
                let left = if middle { x - 0.6 * reach } else { x };
                return area((left, y - 0.6 * reach), (left + 1.3 * reach, y + 0.6 * reach), 0.0);
            }
            let width = text_width(e.text.trim(), size);
            let left = match attr(e.attrs, "text-anchor") {
                Some("middle") => x - width / 2.0,
                Some("end") => x - width,
                _ => x,
            };
            area((left, y - 0.72 * size), (left + width, y + 0.2 * size), 0.0)
        }
        "line" => area((n("x1")?, n("y1")?), (n("x2")?, n("y2")?), 0.1 * space),
        "rect" => {
            let (x, y) = (n("x")?, n("y")?);
            area((x, y), (x + n("width")?, y + n("height")?), 0.0)
        }
        "ellipse" => {
            let (x, y, rx, ry) = (n("cx")?, n("cy")?, n("rx")?, n("ry")?);
            area((x - rx, y - ry), (x + rx, y + ry), 0.0)
        }
        "path" | "polygon" => {
            let shape = attr(e.attrs, "d").or_else(|| attr(e.attrs, "points"))?;
            // A brace or a page-wide shape says nothing about the space above a note.
            let mut numbers = shape
                .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
                .filter_map(|n| n.parse::<f32>().ok());
            let mut out: Option<Area> = None;
            while let (Some(x), Some(y)) = (numbers.next(), numbers.next()) {
                let (x, y) = e.place.point(x, y);
                let a = out.get_or_insert(Area { left: x, top: y, right: x, bottom: y });
                *a = Area::new((a.left.min(x), a.top.min(y)), (a.right.max(x), a.bottom.max(y)), 0.0);
            }
            out
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{compute_layout_for_score, render_page, sheet_config_with_bars};
    use ruscore_core::{AppScore, Duration, LineMark, NoteAddr, Pitch, Step, TextStyle};
    use ruscore_layout::LayoutConfig;

    fn at(measure: usize, note: usize) -> NoteAddr {
        NoteAddr { part: 0, staff: 0, measure, voice: 0, note }
    }

    fn page(app: &AppScore) -> (String, Vec<(usize, usize, f32, f32)>) {
        let config = sheet_config_with_bars(4);
        let options = LayoutConfig { measures_per_row: 4, ..Default::default() };
        let layout = compute_layout_for_score(app.score(), &options);
        let (svg, meta) = render_page(app.score(), &layout, &config).unwrap();
        let bounds = meta.address_bounds.iter().map(|b| (b.measure, b.note, b.x + b.width / 2.0, b.y));
        (svg, bounds.collect())
    }

    /// Position and size of the text reading `text`.
    fn find(svg: &str, text: &str) -> (f32, f32, f32) {
        let mut out = None;
        walk(svg, |e, _| {
            if e.tag == "text" && e.text.trim() == text {
                let n = |name| number(e.attrs, name).unwrap();
                let (x, y) = e.place.point(n("x"), n("y"));
                out = Some((x, y, n("font-size")));
            }
        });
        out.unwrap_or_else(|| panic!("{text} is not on the page"))
    }

    fn song() -> AppScore {
        let mut score = Score::new("T", 120, 4, 4, 0, 8);
        for m in &mut score.parts[0].staves[0].measures {
            m.voices[0] = (0..4).map(|_| Note::new(Pitch::new(Step::E, 4), Duration::Quarter)).collect();
        }
        AppScore::new_with_score(score)
    }

    #[test]
    fn a_word_is_readable_and_under_its_own_note() {
        let mut app = song();
        app.toggle_staff_text(&at(0, 2), TextStyle::Expression, "legato").unwrap();
        app.toggle_staff_text(&at(0, 0), TextStyle::Generic, "first").unwrap();
        let (svg, notes) = page(&app);
        let (x, _, size) = find(&svg, "legato");
        assert!((x - notes[2].2).abs() < 8.5, "{x} is not at {}", notes[2].2);
        assert!((find(&svg, "first").0 - notes[0].2).abs() < 8.5);
        assert!(size > 13.0, "{size}");
    }

    #[test]
    fn lyrics_stay_below_the_stems_of_a_lower_voice() {
        let mut app = song();
        app.set_lyric(&at(0, 0), Some("ba".into())).unwrap();
        let (_, plain, _) = find(&page(&app).0, "ba");
        let mut score = app.score().clone();
        score.parts[0].staves[0].measures[0].voices[1] =
            vec![Note::new(Pitch::new(Step::C, 4), Duration::Quarter); 4];
        let (svg, _) = page(&AppScore::new_with_score(score));
        let mut stem: f32 = 0.0;
        walk(&svg, |e, open| {
            let first_bar = open.iter().any(|g| attr(g.attrs, "data-measure") == Some("0"));
            if first_bar && has_class(e.attrs, "acorde-stem") {
                let end = |name| number::<f32>(e.attrs, name).unwrap();
                stem = stem.max(end("y1")).max(end("y2"));
            }
        });
        let (_, y, size) = find(&svg, "ba");
        assert!(y - 0.72 * size > stem && y > plain, "{y} is not below {stem}");
    }

    #[test]
    fn words_on_one_note_do_not_overlap() {
        let mut app = song();
        for text in ["one", "two", "three"] {
            app.toggle_staff_text(&at(0, 1), TextStyle::Generic, text).unwrap();
        }
        let (svg, _) = page(&app);
        let mut lines = ["one", "two", "three"].map(|t| find(&svg, t).1);
        lines.sort_by(f32::total_cmp);
        assert!(lines.windows(2).all(|w| w[1] - w[0] > 10.0), "{lines:?}");
    }

    #[test]
    fn crowded_systems_move_apart_with_their_hit_boxes() {
        let plain = page(&song());
        let mut app = song();
        for m in 0..2 {
            for text in ["a", "b", "c", "d", "e", "f"] {
                app.toggle_staff_text(&at(m, 0), TextStyle::Expression, text).unwrap();
            }
        }
        app.toggle_line(&at(5, 0), &at(5, 2), LineMark::Pedal).unwrap();
        let (svg, notes) = page(&app);
        let row = |notes: &[(usize, usize, f32, f32)], m| notes.iter().find(|n| n.0 == m).unwrap().3;
        let moved = row(&notes, 4) - row(&plain.1, 4);
        assert!(moved > 20.0, "{moved}");
        assert!((row(&notes, 0) - row(&plain.1, 0)).abs() < 0.01);
        let rows = Rows::read(&svg);
        assert!(find(&svg, "f").1 < rows.staves[1].0);
        assert!(find(&svg, "Ped.").1 > rows.staves[1].1, "the pedal line is on the staff");
        // The drawn heads moved as far as their boxes.
        let mut heads = Vec::new();
        walk(&svg, |e, _| {
            if has_class(e.attrs, "acorde-notehead") {
                heads.push(number::<f32>(e.attrs, "y").unwrap());
            }
        });
        assert!((heads[16] - heads[0] - (row(&notes, 4) - row(&notes, 0))).abs() < 0.1);
    }
}
