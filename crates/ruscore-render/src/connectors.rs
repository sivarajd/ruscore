//! The brackets and braces left of the staves they join.

use crate::svg::{attr, number, walk};
use crate::DEFAULT_SMUFL_FONT;
use ruscore_core::brackets::{drawn_brackets, BracketSpan};
use ruscore_core::Score;
use std::ops::Range;

/// Classes of the renderer's connectors. The line joining staves of one instrument is renamed
/// from `acorde-staff-line`, which is also what the lines of a staff are called.
pub(crate) const CLASSES: [&str; 8] = [
    "acorde-staff-brace",
    "acorde-part-brace",
    "acorde-staff-bracket",
    "acorde-part-bracket",
    "acorde-staff-square",
    "acorde-part-square",
    "acorde-staff-rule",
    "acorde-part-line",
];

/// From the opening barline to the nearest connector, in staff spaces, as the renderer has it.
const FIRST: f32 = 0.35;
/// Width of Leland's brace for its height, and the widest it gets, in staff spaces.
const BRACE_SHAPE: f32 = 0.063;
const WIDEST_BRACE: f32 = 1.4;
/// Thickness of a bracket, that of the font's curved tips (`U+E003` and `U+E004`), and how far it
/// goes past the staves before they start, in staff spaces.
const BRACKET: f32 = 0.488;
const BRACKET_PAST: f32 = 0.25;
/// How far a bar number moves up from the tip of a bracket, in staff spaces.
const NUMBER_LIFT: f32 = 0.6;
/// Length of a square bracket's tips, in staff spaces, and how much of it is left of the usual
/// place so that they end short of the staves.
const SQUARE_TIP: f32 = 0.8;
const SQUARE_OUT: f32 = 0.5;

/// Class of the undrawn boxes around the connectors.
const AREA: &str = "ruscore-bracket-area";

/// The box of one drawn bracket.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BracketBounds {
    pub span: BracketSpan,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Find every bracket of a page rendered from `score`.
pub fn bracket_bounds(svg: &str, score: &Score) -> Vec<BracketBounds> {
    let mut boxes = Vec::new();
    walk(svg, |e, _| {
        if attr(e.attrs, "class") == Some(AREA) {
            let n = |name| number::<f32>(e.attrs, name).unwrap_or(0.0);
            let (x, y) = e.place.point(n("x"), n("y"));
            boxes.push((x, y, n("width"), n("height")));
        }
    });
    // Every system has the same ones.
    let spans = drawn_brackets(score);
    if spans.is_empty() || !boxes.len().is_multiple_of(spans.len()) {
        return Vec::new();
    }
    let all = boxes.into_iter().zip(spans.into_iter().cycle());
    all.map(|((x, y, width, height), span)| BracketBounds { span, x, y, width, height }).collect()
}

struct Connector {
    span: Range<usize>,
    class: &'static str,
    top: f32,
    bottom: f32,
    /// How far left of the usual place it goes, past the ones it encloses.
    out: f32,
}

impl Connector {
    fn is_bracket(&self) -> bool {
        self.class.ends_with("bracket")
    }

    fn is_square(&self) -> bool {
        self.class.ends_with("square")
    }

    fn is_brace(&self) -> bool {
        self.class.ends_with("brace")
    }

    /// Height to draw a brace at, and its width.
    fn brace_size(&self, space: f32) -> (f32, f32) {
        let height = (self.bottom - self.top).max(4.0 * space);
        (height, (BRACE_SHAPE * height).min(WIDEST_BRACE * space))
    }

    /// Room it takes, with the white before the next one out.
    fn room(&self, space: f32) -> f32 {
        if self.is_brace() {
            self.brace_size(space).1 + 0.35 * space
        } else if self.is_bracket() {
            (BRACKET + 0.4) * space
        } else if self.is_square() {
            (SQUARE_OUT + 0.45) * space
        } else {
            0.75 * space
        }
    }
}

/// Top and bottom of a connector, from the ends of its path.
fn extent(path: &str) -> Option<(f32, f32)> {
    let y = |pair: &str| pair.split_once(',')?.1.parse::<f32>().ok();
    let mut pairs = path.split_whitespace().filter(|p| p.contains(','));
    let first = y(pairs.next()?)?;
    let last = y(pairs.next_back()?)?;
    (last > first).then_some((first, last))
}

fn find(svg: &str) -> Vec<Connector> {
    let mut out = Vec::new();
    walk(svg, |e, _| {
        if e.tag != "path" {
            return;
        }
        let class = attr(e.attrs, "class").unwrap_or_default();
        let Some(class) = CLASSES.into_iter().find(|c| *c == class) else {
            return;
        };
        if let Some((top, bottom)) = attr(e.attrs, "d").and_then(extent) {
            out.push(Connector { span: e.span.clone(), class, top, bottom, out: 0.0 });
        }
    });
    out
}

/// Move the connectors along with the staves, whose left end was at `staff_x` and is `shift`
/// further left now, side by side where one encloses another, and draw the braces with the
/// brackets with the music font. Also returns how far left they reach.
pub(crate) fn place(svg: &str, staff_x: f32, shift: f32, space: f32) -> (String, f32) {
    let mut all = find(svg);
    // From the shortest to the tallest, so what a connector encloses is placed before it.
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by(|a, b| {
        let height = |i: &usize| all[*i].bottom - all[*i].top;
        height(a).total_cmp(&height(b))
    });
    for (n, &i) in order.iter().enumerate() {
        let overlaps = |j: &&usize| all[**j].top < all[i].bottom && all[i].top < all[**j].bottom;
        let inside = order[..n].iter().filter(overlaps);
        all[i].out = inside.map(|&j| all[j].out + all[j].room(space)).fold(0.0, f32::max);
    }

    let mut left = staff_x - shift;
    let mut text = String::with_capacity(svg.len());
    let mut done = 0;
    for c in &all {
        text += &svg[done..c.span.start];
        let x = staff_x - shift - FIRST * space - c.out;
        let mut start = x;
        if c.is_brace() {
            let (height, width) = c.brace_size(space);
            // Tall ones would grow too wide, so they are drawn narrower than the font has them.
            let squeeze = width / (BRACE_SHAPE * height);
            let (class, y) = (c.class, c.bottom);
            let brace = |x: f32| {
                format!(
                    r#"<text class="{class}" x="{x:.2}" y="{y:.2}" text-anchor="end" font-family="{DEFAULT_SMUFL_FONT}" font-size="{height:.2}" fill="black">&#xE000;</text>"#
                )
            };
            if squeeze < 1.0 {
                let group = format!(r#"<g transform="translate({x:.2} 0) scale({squeeze:.4} 1)">"#);
                text += &format!("{group}{}</g>", brace(0.0));
            } else {
                text += &brace(x);
            }
            start = x - width;
        } else if c.is_bracket() {
            // The renderer's own reaches a little past the staves already.
            let (top, bottom) = (c.top + (0.2 - BRACKET_PAST) * space, c.bottom + (BRACKET_PAST - 0.2) * space);
            let (class, width) = (c.class, BRACKET * space);
            start = x - width;
            let middle = start + width / 2.0;
            text += &format!(
                r#"<path class="{class}" d="M {middle:.2},{top:.2} L {middle:.2},{bottom:.2}" fill="none" stroke="black" stroke-width="{width:.2}"/>"#
            );
            for (y, tip) in [(top, "&#xE003;"), (bottom, "&#xE004;")] {
                let size = 4.0 * space;
                text += &format!(
                    r#"<text class="{class}-tip" x="{start:.2}" y="{y:.2}" font-family="{DEFAULT_SMUFL_FONT}" font-size="{size:.2}" fill="black">{tip}</text>"#
                );
            }
        } else if c.is_square() {
            let (class, top, bottom) = (c.class, c.top, c.bottom);
            start = x - SQUARE_OUT * space;
            let (end, width) = (start + SQUARE_TIP * space, 0.16 * space);
            text += &format!(
                r#"<path class="{class}" d="M {end:.2},{top:.2} L {start:.2},{top:.2} L {start:.2},{bottom:.2} L {end:.2},{bottom:.2}" fill="none" stroke="black" stroke-width="{width:.2}"/>"#
            );
        } else {
            let moved = shift + c.out;
            text += &format!(r#"<g transform="translate(-{moved:.2}, 0)">{}</g>"#, &svg[c.span.clone()]);
        }
        left = left.min(start - 0.1 * space);
        let (width, height) = (x + 0.3 * space - start, c.bottom - c.top);
        text += &format!(
            r#"<rect class="{AREA}" x="{start:.2}" y="{:.2}" width="{width:.2}" height="{height:.2}" fill="none"/>"#,
            c.top
        );
        done = c.span.end;
    }
    text += &svg[done..];
    let tips: Vec<f32> = all.iter().filter(|c| c.is_bracket()).map(|c| c.top).collect();
    (lift_numbers(&text, &tips, space), left)
}

/// Move the bar numbers right above the staves at `tips` clear of the tips of their brackets.
fn lift_numbers(svg: &str, tips: &[f32], space: f32) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut done = 0;
    walk(svg, |e, _| {
        if attr(e.attrs, "class") != Some("acorde-measure-number") {
            return;
        }
        let Some(old) = attr(e.attrs, "y") else { return };
        let Ok(y) = old.parse::<f32>() else { return };
        if tips.iter().any(|top| (0.0..2.5 * space).contains(&(top - y))) {
            let new = format!(" y=\"{:.2}\"", y - NUMBER_LIFT * space);
            out += &svg[done..e.span.start];
            out += &svg[e.span.clone()].replacen(&format!(" y=\"{old}\""), &new, 1);
            done = e.span.end;
        }
    });
    out + &svg[done..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{compute_layout_for_score, render_page, sheet_config_with_bars};
    use ruscore_core::{PartGroup, PartGroupSymbol, Score, StaffGroup};
    use ruscore_layout::LayoutConfig;

    /// The leftmost point of each connector drawn, with its class, and of the staves.
    fn drawn(score: &Score) -> (Vec<(String, f32)>, f32) {
        let layout = compute_layout_for_score(score, &LayoutConfig::default());
        let (svg, _) = render_page(score, &layout, &sheet_config_with_bars(4)).unwrap();
        let (mut out, mut staves) = (Vec::new(), f32::MAX);
        walk(&svg, |e, _| {
            let class = attr(e.attrs, "class").unwrap_or_default();
            let x = |name| attr(e.attrs, name).and_then(|v| v.parse::<f32>().ok());
            if CLASSES.contains(&class) {
                let start = attr(e.attrs, "d").map(|d| {
                    let xs = d.split_whitespace().filter_map(|p| p.split_once(',')?.0.parse().ok());
                    xs.fold(f32::MAX, f32::min)
                });
                let width = x("font-size").map_or(0.0, |h| h * BRACE_SHAPE);
                out.push((class.to_string(), e.place.point(start.or(x("x")).unwrap() - width, 0.0).0));
            } else if class == "acorde-staff-line" {
                staves = staves.min(e.place.point(x("x1").unwrap(), 0.0).0);
            }
        });
        (out, staves)
    }

    #[test]
    fn nested_brackets_stand_side_by_side_on_the_page() {
        let mut score = Score::new("T", 120, 4, 4, 0, 2);
        let staff = score.parts[0].staves[0].clone();
        score.parts[0].staves.push(staff);
        for _ in 0..3 {
            let part = score.parts[0].clone();
            score.parts.push(part);
        }
        let own = |symbol| StaffGroup { first_staff: 0, last_staff: 1, symbol, barlines_connect: true };
        let group = |last_part, symbol| PartGroup {
            first_part: 0,
            last_part,
            symbol,
            barlines_connect: true,
        };
        let one = |score: &Score, class: &str| {
            let (all, staves) = drawn(score);
            let x = all.iter().find(|(c, _)| c == class).unwrap_or_else(|| panic!("{class}: {all:?}")).1;
            (x, staves)
        };
        score.parts[0].staff_groups = vec![own(PartGroupSymbol::Brace)];
        score.parts[1].staff_groups = vec![own(PartGroupSymbol::Line)];
        score.part_groups = vec![group(1, PartGroupSymbol::Bracket), group(3, PartGroupSymbol::Brace)];
        let (line, staves) = one(&score, "acorde-staff-rule");
        let (brace, _) = one(&score, "acorde-staff-brace");
        let (bracket, _) = one(&score, "acorde-part-bracket");
        let (outer, _) = one(&score, "acorde-part-brace");
        assert!(staves > line && line > bracket && brace > bracket + 1.0, "{line} {brace} {bracket}");
        assert!(bracket > outer && outer > 0.0, "{bracket} {outer}");

        // Each can be told apart by its box, on both systems. The other two parts are pianos, with
        // the brace those get by themselves.
        let layout = compute_layout_for_score(&score, &LayoutConfig { measures_per_row: 1, ..Default::default() });
        let (svg, _) = render_page(&score, &layout, &sheet_config_with_bars(1)).unwrap();
        let boxes = bracket_bounds(&svg, &score);
        assert_eq!(boxes.len(), 2 * 6);
        let find = |span| boxes.iter().find(|b| b.span == span).unwrap();
        let brace = find(BracketSpan::Staves { part: 0, first: 0, last: 1 });
        let bracket = find(BracketSpan::Parts { first: 0, last: 1 });
        let outer = find(BracketSpan::Parts { first: 0, last: 3 });
        assert!(bracket.x + bracket.width < brace.x + 1.0 && outer.x + outer.width < bracket.x + 1.0);
        assert!(brace.height < bracket.height && bracket.height < outer.height);
    }

    #[test]
    fn bar_numbers_clear_the_tips_of_brackets() {
        let mut score = Score::new("T", 120, 4, 4, 0, 8);
        let part = score.parts[0].clone();
        score.parts.push(part);
        let mut heights = [PartGroupSymbol::Square, PartGroupSymbol::Bracket].map(|symbol| {
            score.part_groups =
                vec![PartGroup { first_part: 0, last_part: 1, symbol, barlines_connect: true }];
            let config = LayoutConfig { measures_per_row: 4, ..Default::default() };
            let layout = compute_layout_for_score(&score, &config);
            let (svg, _) = render_page(&score, &layout, &sheet_config_with_bars(4)).unwrap();
            let mut ys = Vec::new();
            walk(&svg, |e, _| {
                if attr(e.attrs, "class") == Some("acorde-measure-number") {
                    ys.push(attr(e.attrs, "y").unwrap().parse::<f32>().unwrap());
                }
            });
            ys
        });
        assert!(!heights[0].is_empty());
        heights[1].iter_mut().for_each(|y| *y += NUMBER_LIFT * sheet_config_with_bars(4).options().staff_size);
        for (a, b) in heights[0].iter().zip(&heights[1]) {
            assert!((a - b).abs() < 0.1, "{heights:?}");
        }
    }

    #[test]
    fn the_width_of_the_brace_is_that_of_the_font() {
        let font = concat!(env!("CARGO_MANIFEST_DIR"), "/../ruscore-ui/assets/fonts/Leland.otf");
        let bytes = std::fs::read(font).unwrap();
        let face = rustybuzz::ttf_parser::Face::parse(&bytes, 0).unwrap();
        let brace = face.glyph_index('\u{E000}').unwrap();
        let shape = face.glyph_bounding_box(brace).unwrap();
        let width = f32::from(shape.width()) / f32::from(face.units_per_em());
        assert!((width - BRACE_SHAPE).abs() < 0.01, "{width}");
    }
}
