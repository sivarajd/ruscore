//! The systems of a rendered page: which one an element belongs to, and moving them apart
//! where marks between two of them would touch.

use crate::svg::{attr, walk, Element};
use crate::texts::{drawn_area, Area};
use std::collections::HashMap;
use std::ops::Range;

/// Top and bottom of every system's staves, and the system of every bar.
pub(crate) struct Rows {
    pub staves: Vec<(f32, f32)>,
    of_measure: HashMap<usize, usize>,
}

impl Rows {
    pub fn read(svg: &str) -> Self {
        let mut rows = Self { staves: Vec::new(), of_measure: HashMap::new() };
        walk(svg, |e, _| {
            if !e.has_class("acorde-measure-hit-region") {
                return;
            }
            let (Some(measure), Some(row)) =
                (e.number("data-measure"), e.number::<usize>("data-system-row"))
            else {
                return;
            };
            let top: f32 = e.number("y").unwrap_or(0.0);
            let bottom = top + e.number::<f32>("height").unwrap_or(0.0);
            if rows.staves.len() <= row {
                rows.staves.resize(row + 1, (f32::INFINITY, f32::NEG_INFINITY));
            }
            let staves = &mut rows.staves[row];
            *staves = (staves.0.min(top), staves.1.max(bottom));
            rows.of_measure.insert(measure, row);
        });
        rows
    }

    pub fn of_measure(&self, measure: usize) -> Option<usize> {
        self.of_measure.get(&measure).copied()
    }

    /// The system an element belongs to: by the bar or note it names, else by where it is.
    pub fn of(&self, e: &Element, open: &[Element], area: &Area) -> usize {
        self.named(e, open).unwrap_or_else(|| self.nearest(area))
    }

    fn named(&self, e: &Element, open: &[Element]) -> Option<usize> {
        let note = |g: &Element, name| {
            let measure = g.attr(name)?.split(':').nth(2)?.parse().ok()?;
            self.of_measure(measure)
        };
        let named = |g: &Element| {
            let line = note(g, "data-start-note-addr").zip(note(g, "data-end-note-addr"));
            g.number("data-row")
                .or_else(|| self.of_measure(g.number("data-measure")?))
                .or_else(|| note(g, "data-note-addr"))
                // A line over a system break is drawn in both.
                .or_else(|| line.filter(|(a, b)| a == b).map(|(a, _)| a))
        };
        let found = named(e).or_else(|| open.iter().rev().find_map(named));
        found.filter(|r| *r < self.staves.len())
    }

    fn nearest(&self, area: &Area) -> usize {
        let middle = (area.top + area.bottom) / 2.0;
        let away = |(top, bottom): (f32, f32)| (middle - middle.clamp(top.min(bottom), bottom)).abs();
        let rows = 0..self.staves.len();
        rows.min_by(|&a, &b| away(self.staves[a]).total_cmp(&away(self.staves[b]))).unwrap_or(0)
    }
}

/// The staff lines of one bar, from barline to barline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarBounds {
    pub part: usize,
    pub staff: usize,
    pub measure: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Every bar of every staff on a rendered page.
pub fn bar_bounds(svg: &str) -> Vec<BarBounds> {
    let mut bars = Vec::new();
    walk(svg, |e, _| {
        if !e.has_class("acorde-measure-hit-region") {
            return;
        }
        let at = ["data-part", "data-staff", "data-measure"].map(|name| e.number(name));
        let area = ["x", "y", "width", "height"].map(|name| e.number(name));
        if let ([Some(part), Some(staff), Some(measure)], [Some(x), Some(y), Some(width), Some(height)]) = (at, area) {
            let (x, y) = e.place.point(x, y);
            bars.push(BarBounds { part, staff, measure, x, y, width, height });
        }
    });
    bars
}

/// Where the group whose opening tag starts at `start` ends.
pub(crate) fn group_end(svg: &str, start: usize) -> usize {
    let mut depth = 0;
    let mut at = start;
    while let Some(next) = svg[at..].find('<').map(|i| at + i) {
        let tag_end = svg[next..].find('>').map_or(svg.len(), |i| next + i + 1);
        let tag = &svg[next..tag_end];
        if tag.starts_with("</g") {
            depth -= 1;
        } else if (tag.starts_with("<g ") || tag.starts_with("<g>")) && !tag.ends_with("/>") {
            depth += 1;
        }
        at = tag_end;
        if depth == 0 {
            return tag_end;
        }
    }
    svg.len()
}

/// Everything in `fragment` moved down by `dy`, by rewriting its coordinates.
///
/// Later steps read positions straight from the elements, so a wrapping transform will not do.
pub(crate) fn moved(fragment: &str, dy: f32) -> String {
    if dy.abs() < 0.005 {
        return fragment.to_string();
    }
    let mut out = String::with_capacity(fragment.len() + 64);
    let mut rest = fragment;
    while let Some(start) = rest.find('<') {
        let end = rest[start..].find('>').map_or(rest.len(), |i| start + i + 1);
        out.push_str(&rest[..start]);
        let tag = &rest[start..end];
        let transform = attr(&tag[1..], "transform");
        if let Some(t) = transform.filter(|t| t.contains("scale")) {
            // A scaled group moves as one; its inside stays in its own coordinates.
            let mut parts = t.splitn(2, ')');
            let first = parts.next().unwrap_or("");
            let numbers = first.trim_start_matches("translate(");
            let mut numbers = numbers.split([' ', ',']).filter_map(|n| n.parse::<f32>().ok());
            let (x, y) = (numbers.next().unwrap_or(0.0), numbers.next().unwrap_or(0.0));
            let new = format!("translate({x:.2} {:.2}){}", y + dy, parts.next().unwrap_or(""));
            out.push_str(&tag.replacen(t, &new, 1));
            let close = start + if tag.starts_with("<g") { group_end(&rest[start..], 0) } else { tag.len() };
            out.push_str(&rest[end..close]);
            rest = &rest[close..];
            continue;
        }
        out.push_str(&moved_tag(tag, dy));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn moved_tag(tag: &str, dy: f32) -> String {
    let mut out = String::with_capacity(tag.len() + 8);
    let mut rest = tag;
    while let Some(eq) = rest.find("=\"") {
        let (name, value) = (rest[..eq].rsplit(char::is_whitespace).next().unwrap_or(""), &rest[eq + 2..]);
        let end = value.find('"').unwrap_or(value.len());
        out.push_str(&rest[..eq + 2]);
        let old = &value[..end];
        match name {
            "y" | "y1" | "y2" | "cy" | "data-y" | "data-print-top" | "data-print-bottom" => {
                match old.parse::<f32>() {
                    Ok(y) => out.push_str(&format!("{:.2}", y + dy)),
                    Err(_) => out.push_str(old),
                }
            }
            "d" => out.push_str(&moved_path(old, dy)),
            "points" => out.push_str(&moved_path(&format!("L{old}"), dy)[1..]),
            "transform" if old.starts_with("rotate(") => {
                let numbers: Vec<f32> = old
                    .trim_start_matches("rotate(")
                    .trim_end_matches(')')
                    .split([' ', ','])
                    .filter_map(|n| n.parse().ok())
                    .collect();
                match numbers[..] {
                    [turn, x, y] => out.push_str(&format!("rotate({turn} {x:.2} {:.2})", y + dy)),
                    _ => out.push_str(old),
                }
            }
            _ => out.push_str(old),
        }
        rest = &value[end..];
    }
    out.push_str(rest);
    out
}

/// Path data moved down by `dy`. Relative commands need no change.
fn moved_path(path: &str, dy: f32) -> String {
    let mut out = String::with_capacity(path.len() + 16);
    let mut command = 'L';
    let mut index = 0;
    let mut rest = path;
    while let Some(c) = rest.chars().next() {
        let numeric = |c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+');
        if !numeric(c) {
            if c.is_ascii_alphabetic() {
                (command, index) = (c, 0);
            }
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let length = 1 + rest[1..].find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(rest.len() - 1);
        let is_y = match command {
            'M' | 'L' | 'C' | 'S' | 'Q' | 'T' => index % 2 == 1,
            'V' => true,
            'A' => index % 7 == 6,
            _ => false,
        };
        match rest[..length].parse::<f32>() {
            Ok(y) if is_y => out.push_str(&format!("{:.2}", y + dy)),
            _ => out.push_str(&rest[..length]),
        }
        index += 1;
        rest = &rest[length..];
    }
    out
}

/// The pieces of the page that move as one with a system: the children of the score group,
/// and of lines that run over a system break.
fn pieces(svg: &str, rows: &Rows) -> Vec<(Range<usize>, usize)> {
    struct Piece {
        span: Range<usize>,
        area: Option<Area>,
        /// The system its first element with a place is in, if it has any.
        inner: Option<Option<usize>>,
        /// The system by what is around it.
        outer: Option<usize>,
    }
    let mut out: Vec<Piece> = Vec::new();
    walk(svg, |e, open| {
        if out.last().is_none_or(|piece| e.span.start >= piece.span.end) {
            if !open.iter().any(|g| g.has_class("acorde-score")) {
                return;
            }
            let row_of_end = |name| {
                let measure = e.attr(name)?.split(':').nth(2)?.parse().ok()?;
                rows.of_measure(measure)
            };
            if e.tag == "g" && row_of_end("data-start-note-addr") != row_of_end("data-end-note-addr") {
                return; // Its parts are looked at one by one.
            }
            let span = if e.tag == "g" { e.span.start..group_end(svg, e.span.start) } else { e.span.clone() };
            out.push(Piece { span, area: None, inner: None, outer: rows.named(e, open) });
        }
        let Some(piece) = out.last_mut() else { return };
        if let Some(a) = drawn_area(e, 0.0).or_else(|| hidden_line(e)) {
            piece.area = Some(piece.area.map_or(a, |old| old.with(&a)));
        }
        if piece.inner.is_none() && names_a_place(e) {
            piece.inner = Some(rows.named(e, &[]));
        }
    });
    let row = |piece: Piece| {
        let area = piece.area.unwrap_or(Area { left: 0.0, top: 0.0, right: 0.0, bottom: 0.0 });
        let row = piece.inner.unwrap_or(piece.outer).unwrap_or_else(|| rows.nearest(&area));
        (piece.span, row)
    };
    out.into_iter().map(row).collect()
}

fn names_a_place(e: &Element) -> bool {
    ["data-row", "data-measure", "data-note-addr"].iter().any(|n| e.attr(n).is_some())
}

/// Barlines are no obstacle for words but still belong to a system.
fn hidden_line(e: &Element) -> Option<Area> {
    let n = |name| e.number::<f32>(name);
    Some(Area { left: n("x1")?, top: n("y1")?.min(n("y2")?), right: n("x2")?, bottom: n("y1")?.max(n("y2")?) })
}

/// How far the drawing of a system goes past its staves.
#[derive(Clone, Debug, Default)]
pub(crate) struct Reach {
    staves: (f32, f32),
    /// What it has below its staves and above them.
    below: Vec<Area>,
    above: Vec<Area>,
}

/// The reach of every system. Those that are not drawn have none.
pub(crate) fn reaches(svg: &str, rows: &Rows, space: f32) -> Vec<Reach> {
    reaches_of(svg, rows, &pieces(svg, rows), space)
}

fn reaches_of(svg: &str, rows: &Rows, pieces: &[(Range<usize>, usize)], space: f32) -> Vec<Reach> {
    let new = |staves: &(f32, f32)| Reach { staves: *staves, ..Default::default() };
    let mut out: Vec<Reach> = rows.staves.iter().map(new).collect();
    let mut next = 0;
    walk(svg, |e, _| {
        while pieces.get(next).is_some_and(|(span, _)| span.end <= e.span.start) {
            next += 1;
        }
        let Some((_, row)) = pieces.get(next).filter(|(span, _)| span.contains(&e.span.start)) else {
            return;
        };
        let Some(area) = drawn_area(e, space) else { return };
        let reach = &mut out[*row];
        if area.bottom > reach.staves.1 {
            reach.below.push(area);
        }
        if area.top < reach.staves.0 {
            reach.above.push(area);
        }
    });
    out
}

/// How far down each system has to go so that nothing hanging below one touches what stands
/// above the next.
pub(crate) fn shifts(systems: &[&Reach], space: f32) -> Vec<f32> {
    let mut shifts = vec![0.0_f32; systems.len()];
    for (row, pair) in systems.windows(2).enumerate() {
        let (upper, lower) = (pair[0], pair[1]);
        let floor = upper.staves.1;
        let mut need = 0.0_f32;
        for a in &lower.above {
            // Something above the staff of its own system, however far, stays off the last staff.
            need = need.max(floor + space - a.top);
            for b in &upper.below {
                if a.left < b.right + space && b.left < a.right + space {
                    need = need.max(b.bottom + 0.6 * space - a.top);
                }
            }
        }
        for b in &upper.below {
            need = need.max(b.bottom + space - lower.staves.0);
        }
        shifts[row + 1] = shifts[row] + need;
    }
    shifts
}

/// Move the systems by their [`shifts`]. Returns the page and how far each system moved.
pub(crate) fn spread(svg: &str, space: f32) -> (String, Vec<f32>) {
    let rows = Rows::read(svg);
    let count = rows.staves.len();
    if count < 2 {
        return (svg.to_string(), vec![0.0; count]);
    }
    let pieces = pieces(svg, &rows);
    let reaches = reaches_of(svg, &rows, &pieces, space);
    let shifts = shifts(&reaches.iter().collect::<Vec<_>>(), space);
    let total = shifts[count - 1];
    if total < 0.01 {
        return (svg.to_string(), shifts);
    }
    let mut out = String::with_capacity(svg.len() + 1024);
    let mut at = 0;
    for (span, row) in pieces {
        out.push_str(&svg[at..span.start]);
        out.push_str(&moved(&svg[span.clone()], shifts[row]));
        at = span.end;
    }
    out.push_str(&svg[at..]);
    (taller(&out, total), shifts)
}

/// One line of music on a rendered page.
#[derive(Debug, Clone, PartialEq)]
pub struct System {
    /// Bars drawn on it, in order.
    pub measures: Vec<usize>,
    /// Everything drawn for it lies between these.
    pub top: f32,
    pub bottom: f32,
}

/// The systems of a page rendered with `staff_size`, from the top.
pub fn systems(svg: &str, staff_size: f32) -> Vec<System> {
    let rows = Rows::read(svg);
    // Clefs reach out of the staves further than their text box tells.
    let mut out: Vec<System> = rows
        .staves
        .iter()
        .map(|(top, bottom)| System {
            measures: Vec::new(),
            top: top - 2.5 * staff_size,
            bottom: bottom + 2.5 * staff_size,
        })
        .collect();
    for (span, row) in pieces(svg, &rows) {
        walk(&svg[span], |e, _| {
            if let (Some(area), Some(system)) = (drawn_area(e, staff_size), out.get_mut(row)) {
                system.top = system.top.min(area.top - staff_size);
                system.bottom = system.bottom.max(area.bottom + staff_size);
            }
        });
    }
    for (measure, row) in rows.of_measure {
        out[row].measures.push(measure);
    }
    for system in &mut out {
        system.measures.sort_unstable();
    }
    out
}

/// One system of a page: its elements with the groups around them, and where they are drawn.
pub(crate) struct Drawing {
    pub body: String,
    pub top: f32,
    pub bottom: f32,
}

/// Take a page apart into its systems, without those that are not drawn. Everything drawn is in
/// one of them.
pub(crate) fn apart(svg: &str, staff_size: f32) -> Vec<Option<Drawing>> {
    let rows = Rows::read(svg);
    struct Line {
        body: String,
        /// Groups open at the end of `body`, by where they start on the page.
        open: Vec<usize>,
        top: f32,
        bottom: f32,
    }
    // Clefs reach out of the staves further than their text box tells.
    let reach = 2.5 * staff_size;
    let new = |&(top, bottom): &(f32, f32)| Line { body: String::new(), open: Vec::new(), top: top - reach, bottom: bottom + reach };
    let mut lines: Vec<Line> = rows.staves.iter().map(new).collect();
    if lines.is_empty() {
        return Vec::new();
    }
    let pieces = pieces(svg, &rows);
    let mut next = 0;
    let mut taken = 0;
    walk(svg, |e, open| {
        while pieces.get(next).is_some_and(|(span, _)| span.end <= e.span.start) {
            next += 1;
        }
        let piece = pieces.get(next).filter(|(span, _)| span.contains(&e.span.start));
        let area = drawn_area(e, staff_size);
        let row = match (piece, &area) {
            (Some((_, row)), _) => *row,
            (None, Some(area)) => rows.of(e, open, area),
            _ => return,
        };
        let line = &mut lines[row];
        if let Some(area) = area {
            line.top = line.top.min(area.top - staff_size);
            line.bottom = line.bottom.max(area.bottom + staff_size);
        }
        if e.span.start < taken {
            return; // Inside something that was added whole.
        }
        let span = piece.map_or(&e.span, |(span, _)| span);
        let around = || open.iter().filter(|g| g.tag == "g");
        if !around().map(|g| g.span.start).eq(line.open.iter().copied()) {
            line.body += &"</g>".repeat(line.open.len());
            around().for_each(|g| line.body += &svg[g.span.clone()]);
            line.open = around().map(|g| g.span.start).collect();
        }
        line.body += &svg[span.clone()];
        taken = span.end;
    });
    let close = |Line { mut body, open, top, bottom }: Line| {
        body += &"</g>".repeat(open.len());
        (top.is_finite() && bottom.is_finite()).then_some(Drawing { body, top, bottom })
    };
    lines.into_iter().map(close).collect()
}

/// The page with only the systems in `keep` drawn, where they were.
pub fn only_systems(svg: &str, keep: Range<usize>) -> String {
    let rows = Rows::read(svg);
    let mut out = String::with_capacity(svg.len());
    let mut at = 0;
    for (span, row) in pieces(svg, &rows) {
        out.push_str(&svg[at..span.start]);
        if keep.contains(&row) {
            out.push_str(&svg[span.clone()]);
        }
        at = span.end;
    }
    out.push_str(&svg[at..]);
    out
}

/// The page with `extra` added to its left side.
pub(crate) fn wider_left(svg: &str, extra: f32) -> String {
    let Some(start) = svg.find("<svg") else {
        return svg.to_string();
    };
    let (Some(open), Some(end)) = (svg[start..].find('>').map(|i| start + i), svg.rfind("</svg>"))
    else {
        return svg.to_string();
    };
    let tag = &svg[start..open];
    let (Some(width), Some(view)) = (attr(&tag[1..], "width"), attr(&tag[1..], "viewBox")) else {
        return svg.to_string();
    };
    let mut sides = view.split_whitespace();
    let (Some(x), Some(y), Some(_), Some(height)) =
        (sides.next(), sides.next(), sides.next(), sides.next())
    else {
        return svg.to_string();
    };
    let Ok(old) = width.parse::<f32>() else {
        return svg.to_string();
    };
    let wide = format!("{:.2}", old + extra);
    let tag = tag
        .replacen(&format!(" width=\"{width}\""), &format!(" width=\"{wide}\""), 1)
        .replacen(view, &format!("{x} {y} {wide} {height}"), 1);
    let (before, body, after) = (&svg[..start], &svg[open + 1..end], &svg[end..]);
    format!(r#"{before}{tag}><g transform="translate({extra:.2} 0)">{body}</g>{after}"#)
}

/// The page with `extra` added to its height.
fn taller(svg: &str, extra: f32) -> String {
    let (Some(start), Some(end)) = (svg.find("<svg"), svg.find("viewBox")) else {
        return svg.to_string();
    };
    let Some(close) = svg[end..].find('>').map(|i| end + i) else {
        return svg.to_string();
    };
    let tag = &svg[start..close];
    let mut new = tag.to_string();
    if let (Some(height), Some(view)) = (attr(&tag[1..], "height"), attr(&tag[1..], "viewBox")) {
        if let Ok(old) = height.parse::<f32>() {
            let tall = format!("{:.2}", old + extra);
            new = new.replacen(&format!("height=\"{height}\""), &format!("height=\"{tall}\""), 1);
            if let Some((start, _)) = view.rsplit_once(' ') {
                new = new.replacen(view, &format!("{start} {tall}"), 1);
            }
        }
    }
    format!("{}{new}{}", &svg[..start], &svg[close..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems_can_be_drawn_apart() {
        use crate::{compute_layout_for_score, render_svg_with_layout_config, sheet_config_with_bars};
        let score = ruscore_core::Score::new("T", 120, 4, 4, 0, 10);
        let config = sheet_config_with_bars(4);
        let options = ruscore_layout::LayoutConfig { measures_per_row: 4, ..Default::default() };
        let layout = compute_layout_for_score(&score, &options);
        let svg = render_svg_with_layout_config(&score, &layout, &config).unwrap();
        let all = systems(&svg, config.options().staff_size);
        let bars: Vec<_> = all.iter().map(|s| s.measures.clone()).collect();
        assert_eq!(bars, [vec![0, 1, 2, 3], vec![4, 5, 6, 7], vec![8, 9]]);
        let middle = only_systems(&svg, 1..2);
        let left = Rows::read(&middle).of_measure;
        assert_eq!(left.len(), 4);
        assert!(left.contains_key(&4) && left.contains_key(&7));
        assert!(middle.len() < svg.len() / 2 && middle.ends_with("</svg>"));
    }

    #[test]
    fn moving_a_fragment_rewrites_every_kind_of_position() {
        let old = concat!(
            r#"<g class="a"><text x="1.00" y="2.00">y="9"</text><path d="M 1,2 C 3,4 5,6 7,8 A 1 1 0 0 1 3 4 h5"/>"#,
            r#"<ellipse cx="1" cy="2.00" transform="rotate(-20 1.00 2.00)"/><polygon points="1,2 3,4"/>"#,
            r#"<g transform="translate(5.00 6.00) scale(2)"><text y="3.00">a</text></g></g>"#
        );
        let new = concat!(
            r#"<g class="a"><text x="1.00" y="12.00">y="9"</text><path d="M 1,12.00 C 3,14.00 5,16.00 7,18.00 A 1 1 0 0 1 3 14.00 h5"/>"#,
            r#"<ellipse cx="1" cy="12.00" transform="rotate(-20 1.00 12.00)"/><polygon points="1,12.00 3,14.00"/>"#,
            r#"<g transform="translate(5.00 16.00) scale(2)"><text y="3.00">a</text></g></g>"#
        );
        assert_eq!(moved(old, 10.0), new);
    }
}
