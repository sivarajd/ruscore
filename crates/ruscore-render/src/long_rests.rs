//! The sign for several empty bars in a row, which the renderer does not have: a thick bar on the
//! middle line and the number of bars above it.

use crate::rows::group_end;
use crate::svg::{attr, has_class, number, walk};
use crate::DEFAULT_SMUFL_FONT;
use ruscore_core::Score;
use std::ops::Range;

/// The longest bar drawn, in staff spaces, either side of its middle.
const REACH: f32 = 9.0;
/// White between its ends and the barlines.
const ENDS: f32 = 1.5;

/// Draw the sign in every bar with a count. Such a bar is also marked as a repeat, so that the
/// renderer puts its repeat sign, which this replaces, in place of the rests.
pub(crate) fn draw(svg: &str, score: &Score, space: f32) -> String {
    let counted = score.parts.iter().flat_map(|p| &p.staves).flat_map(|s| &s.measures);
    if !counted.into_iter().any(|m| m.multi_rest_count.is_some() && m.measure_repeat.is_some()) {
        return svg.to_string();
    }
    let mut signs: Vec<(Range<usize>, String)> = Vec::new();
    // The bar drawn last: its count, left edge and width.
    let mut bar: Option<(u8, f32, f32)> = None;
    walk(svg, |e, _| {
        if has_class(e.attrs, "acorde-measure-hit-region") {
            let at = ["data-part", "data-staff", "data-measure"].map(|n| number::<usize>(e.attrs, n));
            let edge = number::<f32>(e.attrs, "x").zip(number::<f32>(e.attrs, "width"));
            let count = match at {
                [Some(p), Some(s), Some(m)] => score.parts.get(p).and_then(|p| {
                    p.staves.get(s)?.measures.get(m)?.multi_rest_count
                }),
                _ => None,
            };
            bar = count.zip(edge).map(|(count, (x, width))| (count, x, width));
        } else if has_class(e.attrs, "acorde-measure-repeat") {
            let Some((count, left, width)) = bar else { return };
            let end = group_end(svg, e.span.start);
            // Its slanted line runs through the middle of the bar.
            let line = svg[e.span.end..end].split("<path").nth(1).and_then(|p| attr(p, "d"));
            let places = line.unwrap_or("").split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'));
            let places: Vec<f32> = places.filter_map(|n| n.parse().ok()).collect();
            let [x1, y1, x2, y2] = places[..] else { return };
            let (x, y) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0);
            let room = (x - left).min(left + width - x) - ENDS * space;
            let reach = room.clamp(space, REACH * space);
            signs.push((e.span.start..end, sign(count, x, y, reach, space)));
        }
    });
    let mut out = String::with_capacity(svg.len());
    let mut at = 0;
    for (span, sign) in signs {
        out.push_str(&svg[at..span.start]);
        out.push_str(&sign);
        at = span.end;
    }
    out.push_str(&svg[at..]);
    out
}

fn sign(count: u8, x: f32, y: f32, reach: f32, space: f32) -> String {
    let line = |x1: f32, y1: f32, x2: f32, y2: f32, width: f32| {
        format!(
            r#"<path d="M {x1:.2},{y1:.2} L {x2:.2},{y2:.2}" stroke="black" stroke-width="{:.2}"/>"#,
            width * space
        )
    };
    let (left, right) = (x - reach, x + reach);
    let digits = count.to_string();
    // Digits of the music font are centred on their baseline and nearly two spaces wide.
    let first = x - (digits.len() - 1) as f32 * 0.9 * space;
    let number: String = digits
        .bytes()
        .enumerate()
        .map(|(i, digit)| {
            format!(
                r#"<text class="acorde-long-rest-digit" x="{:.2}" y="{:.2}" font-family="{DEFAULT_SMUFL_FONT}" font-size="{:.2}" text-anchor="middle">&#xE08{};</text>"#,
                first + i as f32 * 1.8 * space,
                y - 3.6 * space,
                4.0 * space,
                char::from(digit),
            )
        })
        .collect();
    format!(
        r#"<g class="acorde-long-rest" data-count="{count}">{}{}{}{number}</g>"#,
        line(left, y, right, y, 0.8),
        line(left, y - space, left, y + space, 0.2),
        line(right, y - space, right, y + space, 0.2),
    )
}

#[cfg(test)]
mod tests {
    use crate::{render_page, sheet_layout};
    use ruscore_core::player_parts::printed_part;
    use ruscore_core::{Barline, Score};

    #[test]
    fn a_long_rest_shows_its_number_and_no_rests() {
        let mut score = Score::new("Rests", 120, 4, 4, 0, 32);
        score.parts[0].staves[0].measures[19].barline_right = Barline::Double;
        let part = printed_part(&score, 0).unwrap();
        let (layout, config) = sheet_layout(&part, None);
        let (svg, _) = render_page(&part, &layout, &config).unwrap();
        assert_eq!(svg.matches("class=\"acorde-long-rest\"").count(), 2);
        assert!(!svg.contains("acorde-measure-repeat") && !svg.contains("&#xE4E3;"));
        let digits: Vec<&str> = svg.split("acorde-long-rest-digit").skip(1).filter_map(|t| t.split_once("&#xE08")?.1.get(..1)).collect();
        assert_eq!(digits, ["2", "0", "1", "2"]);
    }

    #[test]
    fn a_repeat_of_a_bar_keeps_its_sign() {
        let mut score = Score::new("Repeat", 120, 4, 4, 0, 4);
        score.parts[0].staves[0].measures[1].measure_repeat = Some(1);
        score.parts[0].staves[0].measures[0].multi_rest_count = Some(4);
        let (layout, config) = sheet_layout(&score, None);
        let (svg, _) = render_page(&score, &layout, &config).unwrap();
        assert!(svg.contains("acorde-measure-repeat") && !svg.contains("acorde-long-rest"));
    }
}
