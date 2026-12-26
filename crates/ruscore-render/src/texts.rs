//! Makes the words on the page readable and puts them by their own note.
//!
//! The renderer writes staff text at two thirds of a staff space, starting at the left of the
//! bar whatever note it belongs to.

pub(crate) use acorde_render_svg::text_width;
use crate::rows::{group_end, moved, Rows};
use crate::svg::{attr, has_class, number, walk, Element};
use ruscore_core::tempo::{is_tempo_text, place_after, Gradual};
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

/// A line or tempo mark that moves as it is.
struct Block {
    span: Range<usize>,
    area: Area,
    below: bool,
    row: usize,
    dy: f32,
    /// Belongs to the words in front of it.
    paired: bool,
}

/// Places that are drawn on, by system.
#[derive(Default)]
struct Taken(Vec<Vec<Area>>);

impl Taken {
    fn push(&mut self, row: usize, area: Area) {
        if self.0.len() <= row {
            self.0.resize_with(row + 1, Vec::new);
        }
        self.0[row].push(area);
    }

    fn of(&self, row: usize) -> &[Area] {
        self.0.get(row).map_or(&[], Vec::as_slice)
    }
}

/// How far to move `area` away from the staff until it touches nothing drawn in its system.
fn clearance(area: &Area, row: usize, below: bool, taken: &Taken, space: f32) -> f32 {
    let step = if below { 0.4 } else { -0.4 } * space;
    let free = |dy: f32| {
        let area = area.moved(dy);
        !taken.of(row).iter().any(|t| t.hits(&area))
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
    /// A tempo or gradual change of it.
    bold: bool,
    /// Width of the metronome mark behind it, with the gap between them.
    mark: Option<(usize, f32)>,
    /// How far right the dashed line behind it reaches, here and on the systems that follow.
    line: Option<f32>,
    more_lines: Vec<Block>,
    row: usize,
}

impl Word<'_> {
    fn area(&self, space: f32) -> Area {
        let plain = crate::unescape_xml(self.text.trim());
        let width = text_width(&plain, self.size) * if self.bold { 1.08 } else { 1.0 };
        let left = match attr(self.attrs, "text-anchor") {
            Some("middle") => self.x - width / 2.0,
            Some("end") => self.x - width,
            _ => self.x,
        };
        let pad = if self.enclosed { 0.45 } else { 0.12 } * space;
        let right = left + width + self.mark.map_or(0.0, |(_, width)| width);
        Area::new(
            (left, self.baseline - 0.72 * self.size),
            (right.max(self.line.unwrap_or(right)), self.baseline + 0.2 * self.size),
            pad,
        )
    }
}

/// The last bar of the dashed line behind `text` in `bar`, if it has one.
pub(crate) fn tempo_line_end(score: &Score, bar: usize, text: &StyledText) -> Option<usize> {
    let gradual = Gradual::of(text).filter(|g| g.line)?;
    Some(place_after(score, (bar, text.position_beats.unwrap_or(0.0)), gradual.beats).0)
}

/// Where a dashed line has to go to show how long a gradual change lasts.
struct Spans<'a> {
    score: &'a Score,
    notes: &'a HashMap<[usize; 5], f32>,
    /// Left, top and right of every bar on every staff.
    bars: &'a HashMap<[usize; 3], [f32; 3]>,
    rows: &'a Rows,
    space: f32,
}

impl Spans<'_> {
    /// Horizontal place of `beat` in a bar.
    fn x(&self, [part, staff, bar]: [usize; 3], beat: f64) -> Option<f32> {
        let measure = self.score.parts.get(part)?.staves.get(staff)?.measures.get(bar)?;
        let mut best: Option<(f64, f32)> = None;
        for (v, voice) in measure.voices.iter().enumerate() {
            let mut onset = 0.0;
            for (n, note) in voice.iter().enumerate() {
                let known = self.notes.get(&[part, staff, bar, v, n]).filter(|_| onset > beat - 1e-6);
                if let Some(&x) = known.filter(|_| best.is_none_or(|(b, _)| onset < b)) {
                    best = Some((onset, x));
                }
                onset += if note.is_grace { 0.0 } else { Note::beats(note) };
            }
        }
        best.map(|(_, x)| x)
    }

    /// The right end of the line on the system where `gradual` starts, and the whole lines on
    /// the systems after it, each with its system and place.
    fn lines(&self, [part, staff, bar]: [usize; 3], beat: f64, gradual: &Gradual) -> Option<(f32, Vec<Block>)> {
        let (mut last, mut end) = place_after(self.score, (bar, beat), gradual.beats);
        if end < 1e-6 && last > bar {
            // Up to the barline.
            (last, end) = (last - 1, f64::MAX);
        }
        let edges = |bar: usize| self.bars.get(&[part, staff, bar]);
        let stop = match self.x([part, staff, last], end) {
            Some(x) => x - 0.8 * self.space,
            None => edges(last)?[2] - 0.5 * self.space,
        };
        let row_of = |bar| self.rows.of_measure(bar);
        let first_row = row_of(bar)?;
        let row_end = |row| (bar..=last).rev().find(|b| row_of(*b) == Some(row)).and_then(edges).map(|e| e[2]);
        if row_of(last)? == first_row {
            return Some((stop, Vec::new()));
        }
        let mut more = Vec::new();
        for row in first_row + 1..=row_of(last)? {
            let first = (bar..=last).find(|b| row_of(*b) == Some(row))?;
            let [left, top, _] = *edges(first)?;
            let left = self.x([part, staff, first], 0.0).map_or(left, |x| x - 0.6 * self.space);
            let right = if row == row_of(last)? { stop } else { row_end(row)? };
            let y = top - 2.0 * self.space;
            let area = Area::new((left, y), (right, y), 0.3 * self.space);
            more.push(Block { span: 0..0, area, below: false, row, dy: 0.0, paired: false });
        }
        Some((row_end(first_row)?, more))
    }
}

fn dashes(x1: f32, x2: f32, y: f32, row: usize, space: f32) -> String {
    if x2 - x1 < space {
        return String::new();
    }
    format!(
        r#"<line class="acorde-tempo-line" data-row="{row}" x1="{x1:.2}" y1="{y:.2}" x2="{x2:.2}" y2="{y:.2}" stroke="black" stroke-width="{:.2}" stroke-dasharray="{:.2},{:.2}"/>"#,
        0.13 * space,
        0.7 * space,
        0.5 * space,
    )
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
    let mut bars: HashMap<[usize; 3], [f32; 3]> = HashMap::new();
    walk(svg, |e, open| {
        if e.has_class("acorde-measure-hit-region") {
            let at = ["data-part", "data-staff", "data-measure"].map(|n| e.number(n));
            let edge = e.number::<f32>("x").zip(e.number::<f32>("width"));
            if let ([Some(p), Some(s), Some(m)], Some((x, width))) = (at, edge) {
                bars.insert([p, s, m], [x, e.number("y").unwrap_or(0.0), x + width]);
            }
        }
        let note = open.iter().rev().find_map(|g| g.attr("data-note-addr"));
        if let (Some(at), Some(x)) = (note.and_then(address), e.number::<f32>("x")) {
            // Accidentals come before the head, so the head's place wins.
            if e.has_class("acorde-notehead") {
                notes.insert(at, x);
            } else {
                notes.entry(at).or_insert(x);
            }
        }
    });

    let mut words: Vec<Word> = Vec::new();
    let mut taken = Taken::default();
    let mut blocks: Vec<Block> = Vec::new();
    let rows = Rows::read(svg);
    let spans = Spans { score, notes: &notes, bars: &bars, rows: &rows, space };
    let mut frames: Vec<Range<usize>> = Vec::new();
    let mut frame: Option<Range<usize>> = None;
    walk(svg, |e, open| {
        let Some(area) = drawn_area(e, space) else {
            if e.has_class("acorde-text-enclosure") {
                frame = Some(e.span.clone());
            }
            return;
        };
        let row = rows.of(e, open, &area);
        let is_block = |g: &&Element| {
            ["acorde-metronome", "acorde-ottava", "acorde-pedal"].iter().any(|c| g.has_class(c))
        };
        if let Some(group) = open.iter().find(is_block) {
            match blocks.iter_mut().find(|b| b.span.start == group.span.start) {
                Some(block) => block.area = block.area.with(&area),
                None => blocks.push(Block {
                    span: group.span.start..group_end(svg, group.span.start),
                    area,
                    below: group.attr("data-above") == Some("false"),
                    row,
                    dy: 0.0,
                    paired: false,
                }),
            }
            return;
        }
        let is_text = e.has_class("acorde-measure-text") && !e.text.trim().is_empty();
        let word = |x, size: f32, below| Word {
            span: e.span.clone(),
            attrs: e.attrs,
            text: e.text,
            x,
            baseline: e.number("y").unwrap_or(0.0),
            size: size * space,
            below,
            enclosed: false,
            bold: false,
            mark: None,
            line: None,
            more_lines: Vec::new(),
            row,
        };
        let x: f32 = e.number("x").unwrap_or(0.0);
        if is_text {
            let names = ["data-part", "data-staff", "data-measure", "data-text-index"];
            let at = names.map(|n| e.number::<usize>(n).unwrap_or(usize::MAX));
            let (styled, note_x) = anchor(score, at, &notes);
            let rehearsal = e.has_class("acorde-measure-text-rehearsal-mark");
            let below = styled
                .as_ref()
                .and_then(|t| t.placement.as_deref())
                .map_or(e.has_class("acorde-measure-text-expression"), |p| p == "below");
            let mut w = word(x, if rehearsal { REHEARSAL } else { TEXT }, below);
            w.bold = says_tempo(score, at, styled.as_ref(), e.text);
            if let Some(gradual) = styled.as_ref().and_then(Gradual::of).filter(|g| g.line) {
                let beat = styled.as_ref().and_then(|t| t.position_beats).unwrap_or(0.0);
                if let Some((end, more)) = spans.lines([at[0], at[1], at[2]], beat, &gradual) {
                    (w.line, w.more_lines) = (Some(end), more);
                }
            }
            if let Some(note_x) = note_x {
                let nudged = styled.is_some_and(|t| t.offset_x.is_some() || t.relative_x.is_some());
                if !nudged {
                    w.x = note_x - 0.6 * space;
                }
            } else if jumps_back(score, at, e.text) {
                // "D.C." and the like are read at the end of the bar.
                let end = bars.get(&[at[0], at[1], at[2]]).map_or(x, |edges| edges[2]);
                w.x = end - text_width(e.text.trim(), w.size) - 0.3 * space;
            }
            w.enclosed = e.attr("data-acorde-enclosure").is_some();
            if w.enclosed {
                frames.extend(frame.take());
            }
            words.push(w);
        } else if e.has_class("acorde-chord-symbol") {
            words.push(word(x, CHORD, false));
        } else {
            let hidden = open.iter().any(|g| g.tag == "defs");
            let grown = e.has_class("acorde-fingering");
            if grown {
                taken.push(row, word(x, FINGERING, false).area(space));
            } else if !hidden {
                taken.push(row, area);
            }
        }
    });

    // Lines keep closest to the notes they span, then the tempo, chord symbols and words.
    blocks.sort_by_key(|b| svg[b.span.clone()].contains("acorde-metronome"));
    // Words with a metronome mark behind them take it along.
    for word in &mut words {
        if let Some(i) = blocks.iter().position(|b| b.span.start == word.span.end) {
            word.mark = Some((i, blocks[i].area.right - blocks[i].area.left + 0.35 * word.size));
            word.bold = true;
            blocks[i].paired = true;
        }
    }
    for block in blocks.iter_mut().filter(|b| !b.paired) {
        block.dy = clearance(&block.area, block.row, block.below, &taken, space);
        taken.push(block.row, block.area.moved(block.dy));
    }
    let mut order: Vec<usize> = (0..words.len()).collect();
    order.sort_by_key(|&i| !has_class(words[i].attrs, "acorde-chord-symbol"));
    for word in order {
        let word = &mut words[word];
        let area = word.area(space);
        let dy = clearance(&area, word.row, word.below, &taken, space);
        word.baseline += dy;
        taken.push(word.row, area.moved(dy));
        for line in &mut word.more_lines {
            line.dy = clearance(&line.area, line.row, false, &taken, space);
            taken.push(line.row, line.area.moved(line.dy));
        }
    }

    let mut edits: Vec<(Range<usize>, String)> =
        frames.into_iter().map(|span| (span, String::new())).collect();
    edits.extend(blocks.iter().filter(|b| !b.paired).map(|b| {
        let new = moved(&svg[b.span.clone()], b.dy);
        (b.span.clone(), new)
    }));
    // These are not part of the bar their words are in, which may move without them.
    let mut on_later_rows = String::new();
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
        let bold = if w.enclosed || w.bold { r#" font-weight="bold""# } else { "" };
        out.push_str(&format!("<text {attrs}{bold}>{}</text>", with_music_notes(w.text)));
        let behind = w.x + text_width(&crate::unescape_xml(w.text.trim()), w.size) * 1.08;
        if let Some((mark, _)) = w.mark {
            let mark = &blocks[mark];
            let old: f32 = number(w.attrs, "y").unwrap_or(0.0);
            let new = moved(&svg[mark.span.clone()], w.baseline - old);
            edits.push((mark.span.clone(), moved_right(&new, behind + 0.35 * w.size - mark.area.left)));
        }
        if let Some(end) = w.line {
            out += &dashes(behind + 0.5 * space, end, w.baseline - 0.25 * w.size, w.row, space);
        }
        for line in &w.more_lines {
            let y = (line.area.top + line.area.bottom) / 2.0 + line.dy;
            on_later_rows += &dashes(line.area.left, line.area.right, y, line.row, space);
        }
        edits.push((w.span.clone(), out));
    }
    walk(svg, |e, _| {
        if e.has_class("acorde-fingering") {
            let attrs = with_number(e.attrs, "font-size", FINGERING * space);
            edits.push((e.span.clone(), format!("<text {attrs}>{}</text>", e.text)));
        }
    });
    if let Some(end) = svg.rfind("</g></svg>") {
        edits.push((end..end, on_later_rows));
    }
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

/// Draw the notes in words such as "Faster (note) = 180" with the music font. Few text fonts have
/// them, and all the words would change to one that does.
fn with_music_notes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let own = match c {
            '\u{1D15D}' => '\u{ECA2}',
            '\u{1D15E}' => '\u{ECA3}',
            '\u{2669}' | '\u{1D15F}' => '\u{ECA5}',
            '\u{266A}' | '\u{1D160}' => '\u{ECA7}',
            '\u{1D161}' => '\u{ECA9}',
            '\u{1D16D}' => '\u{ECB7}',
            other => {
                out.push(other);
                continue;
            }
        };
        out += &format!(r#"<tspan font-family="Leland Text" font-weight="normal">{own}</tspan>"#);
    }
    out
}

/// A tempo mark, which is one scaled group, moved to the right.
fn moved_right(group: &str, dx: f32) -> String {
    let old = attr(group, "transform").filter(|t| t.starts_with("translate("));
    let place = old.and_then(|t| t.strip_prefix("translate(")?.split_once(' '));
    let Some((x, _)) = place.and_then(|(x, _)| Some((x, x.parse::<f32>().ok()?))) else {
        return group.to_string();
    };
    let new = x.parse::<f32>().unwrap_or(0.0) + dx;
    group.replacen(&format!("translate({x} "), &format!("translate({new:.2} "), 1)
}

/// Whether a text of a bar is part of a tempo mark or a gradual change.
fn says_tempo(score: &Score, [part, staff, measure, _]: [usize; 4], styled: Option<&StyledText>, text: &str) -> bool {
    let bar = score.parts.get(part).and_then(|p| p.staves.get(staff)?.measures.get(measure));
    bar.is_some_and(|m| match styled {
        Some(t) => Gradual::of(t).is_some() || is_tempo_text(m, t),
        None => m.tempo_text.as_deref() == Some(crate::unescape_xml(text.trim()).as_ref()),
    })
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
            let named = g.number("data-part").zip(g.number("data-staff"));
            let start = g.attr("data-start-note-addr").and_then(address);
            named.or(start.map(|a| (a[0], a[1])))
        };
        let Some((part, staff)) = staff(e).or_else(|| open.iter().rev().find_map(staff)) else {
            return;
        };
        let line = (part, staff, rows.of(e, open, &area));
        if open.iter().any(|g| g.has_class("acorde-note")) || e.has_class("acorde-beam") {
            ink.push((line, area));
            return;
        }
        if e.has_class("acorde-lyric") || e.has_class("acorde-lyric-verse") {
            words.entry(line).or_default().push(area);
        }
        if e.place.scale == 1.0 && !e.has_class("acorde-staff-line") {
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
    let classes = e.attr("class").unwrap_or_default();
    if classes
        .split_whitespace()
        .any(|c| matches!(c, "acorde-measure-hit-region" | "acorde-text-enclosure" | "acorde-barline"))
    {
        return None;
    }
    let n = |name: &str| e.number::<f32>(name);
    let area = |a: (f32, f32), b: (f32, f32), grow: f32| {
        Some(Area::new(e.place.point(a.0, a.1), e.place.point(b.0, b.1), grow))
    };
    match e.tag {
        "text" => {
            let (x, y, size) = (n("x")?, n("y")?, n("font-size")?);
            let music = e.attr("font-family") == Some(crate::DEFAULT_SMUFL_FONT);
            if music {
                // Four staff spaces to the em; most glyphs are about one space round.
                let reach = size / 4.0;
                let middle = e.attr("text-anchor") == Some("middle");
                let left = if middle { x - 0.6 * reach } else { x };
                return area((left, y - 0.6 * reach), (left + 1.3 * reach, y + 0.6 * reach), 0.0);
            }
            let width = text_width(e.text.trim(), size);
            let left = match e.attr("text-anchor") {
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
        "circle" => {
            let (x, y, r) = (n("cx")?, n("cy")?, n("r")?);
            area((x - r, y - r), (x + r, y + r), 0.0)
        }
        "path" | "polygon" => {
            let shape = e.attr("d").or_else(|| e.attr("points"))?;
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
                let n = |name| e.number(name).unwrap();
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

    /// Every dashed line: system, both ends and height.
    fn dashed(svg: &str) -> Vec<(usize, f32, f32, f32)> {
        let mut out = Vec::new();
        walk(svg, |e, _| {
            if e.attrs.contains("acorde-tempo-line") {
                let n = |name| e.number(name).unwrap();
                out.push((n("data-row") as usize, n("x1"), n("x2"), n("y1")));
            }
        });
        out
    }

    #[test]
    fn a_tempo_word_and_its_mark_stand_side_by_side() {
        let mut app = song();
        app.set_tempo_mark(1, "Allegro", ruscore_core::WrittenTempo::quarter(132)).unwrap();
        let (svg, _) = page(&app);
        let (x, _, size) = find(&svg, "Allegro");
        let end = x + text_width("Allegro", size) * 1.08;
        // The number stands behind the note, about 1.3 sizes from the left of the mark.
        let (number, y, _) = find(&svg, "=132");
        let gap = number - 1.3 * size - end;
        assert!(gap > 0.0 && gap < size, "{gap} at size {size}");
        assert!((y - find(&svg, "Allegro").1).abs() < 0.1);
    }

    #[test]
    fn notes_in_words_use_the_music_font() {
        assert_eq!(with_music_notes("Fast & loud"), "Fast & loud");
        let faster = with_music_notes("Faster \u{2669} = 180");
        assert!(faster.starts_with("Faster <tspan") && faster.ends_with("\u{ECA5}</tspan> = 180"), "{faster}");
    }

    #[test]
    fn a_gradual_change_shows_how_long_it_lasts() {
        let mut app = song();
        app.toggle_gradual((1, 1.0), 2.0, "ritardando").unwrap();
        let (svg, notes) = page(&app);
        let x = |bar, note| notes.iter().find(|n| (n.0, n.1) == (bar, note)).unwrap().2;
        let lines = dashed(&svg);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].1 > x(1, 1) && lines[0].2 > x(1, 2) && lines[0].2 < x(1, 3), "{lines:?}");

        // Over the end of a system it goes on in the next one.
        app.toggle_gradual((3, 0.0), 6.0, "accelerando").unwrap();
        let (svg, _) = page(&app);
        let rows: Vec<usize> = dashed(&svg).iter().map(|l| l.0).collect();
        assert_eq!(rows, [0, 0, 1]);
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
            let first_bar = open.iter().any(|g| g.attr("data-measure") == Some("0"));
            if first_bar && e.has_class("acorde-stem") {
                let end = |name| e.number::<f32>(name).unwrap();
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
            if e.has_class("acorde-notehead") {
                heads.push(e.number::<f32>("y").unwrap());
            }
        });
        assert!((heads[16] - heads[0] - (row(&notes, 4) - row(&notes, 0))).abs() < 0.1);
    }
}
