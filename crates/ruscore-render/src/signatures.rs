//! Where the clefs, key and time signatures of a rendered page are, so they can be clicked.

use crate::svg::{attr, has_class, number, walk, Element};
use ruscore_core::{SignatureAddr, SignatureKind};

/// The box of one drawn clef or signature, with the bar it is drawn at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SignatureBounds {
    pub addr: SignatureAddr,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Find every clef, key and time signature of a page rendered with `staff_size`.
pub fn signature_bounds(svg: &str, staff_size: f32) -> Vec<SignatureBounds> {
    let mut out: Vec<SignatureBounds> = Vec::new();
    // First bar of each system, for the signatures repeated in front of it.
    let mut row_starts: Vec<(usize, usize)> = Vec::new();
    // Boxes drawn before the bar they belong to, waiting for its address.
    let mut waiting: Vec<(SignatureKind, [f32; 4])> = Vec::new();
    let mut headers: Vec<(usize, SignatureBounds)> = Vec::new();
    let mut staff_top = 0.0_f32;
    walk(svg, |e, open| {
        if has_class(e.attrs, "acorde-measure-hit-region") {
            let at = ["data-part", "data-staff", "data-measure", "data-system-row"];
            let [Some(part), Some(staff), Some(measure), Some(row)] = at.map(|n| number(e.attrs, n))
            else {
                return;
            };
            if row_starts.iter().all(|(r, _)| *r != row) {
                row_starts.push((row, measure));
            }
            let (y, height) = (number(e.attrs, "y"), number(e.attrs, "height"));
            let (y, height) = (y.unwrap_or(0.0_f32), height.unwrap_or(4.0 * staff_size));
            out.extend(waiting.drain(..).map(|(kind, area)| {
                let addr = SignatureAddr { kind, part, staff, measure };
                boxed(addr, area, y, height, staff_size)
            }));
            return;
        }
        let header = open.iter().find(|g| has_class(g.attrs, "acorde-staff-group"));
        if header.is_some() && has_class(e.attrs, "acorde-staff-line") {
            // Lines are written from the bottom up.
            staff_top = number(e.attrs, "y1").unwrap_or(staff_top);
        }
        let Some(kind) = kind_of(e, open) else { return };
        let Some(area) = ink(e) else { return };
        if let Some(group) = header {
            let at = ["data-part", "data-staff", "data-row"].map(|n| number(group.attrs, n));
            let [Some(part), Some(staff), Some(row)] = at else { return };
            let addr = SignatureAddr { kind, part, staff, measure: 0 };
            let new = boxed(addr, area, staff_top, 4.0 * staff_size, staff_size);
            match headers.iter_mut().find(|(r, b)| *r == row && b.addr == addr) {
                Some((_, old)) => *old = joined(*old, new),
                None => headers.push((row, new)),
            }
        } else {
            match waiting.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, old)) => {
                    *old = [old[0].min(area[0]), old[1].min(area[1]), old[2].max(area[2]), old[3].max(area[3])];
                }
                None => waiting.push((kind, area)),
            }
        }
    });
    for (row, mut bounds) in headers {
        if let Some((_, measure)) = row_starts.iter().find(|(r, _)| *r == row) {
            bounds.addr.measure = *measure;
            out.push(bounds);
        }
    }
    out
}

/// What a glyph belongs to. Clef changes inside a bar and reminders at a line's end are left
/// out: the change itself can be clicked.
fn kind_of(e: &Element, open: &[Element]) -> Option<SignatureKind> {
    let within = |class: &str| open.iter().any(|g| has_class(g.attrs, class));
    if within("acorde-measure") || within("acorde-courtesy-clef") || e.tag == "g" {
        return None;
    }
    if has_class(e.attrs, "acorde-clef") || within("acorde-clef") {
        Some(SignatureKind::Clef)
    } else if within("acorde-key-sig") {
        Some(SignatureKind::Key)
    } else if within("acorde-time-sig") || within("acorde-time-sig-change") {
        Some(SignatureKind::Time)
    } else {
        None
    }
}

/// Left, top, right and bottom of a glyph.
fn ink(e: &Element) -> Option<[f32; 4]> {
    if e.tag != "text" {
        return None;
    }
    let size: f32 = number(e.attrs, "font-size")?;
    let (x, y) = e.place.point(number(e.attrs, "x")?, number(e.attrs, "y")?);
    let space = size / 4.0 * e.place.scale;
    let (left, right) = if attr(e.attrs, "text-anchor") == Some("middle") {
        (x - 0.8 * space, x + 0.8 * space)
    } else {
        (x, x + 2.6 * space)
    };
    Some([left, y - space, right, y + space])
}

/// A box at least as tall as the staff around some glyphs.
fn boxed(addr: SignatureAddr, area: [f32; 4], top: f32, height: f32, space: f32) -> SignatureBounds {
    let reach = if addr.kind == SignatureKind::Clef { 1.2 } else { 0.4 } * space;
    let top = top.min(area[1]) - reach;
    let bottom = (top + reach + height).max(area[3]) + reach;
    SignatureBounds { addr, x: area[0], y: top, width: area[2] - area[0], height: bottom - top }
}

fn joined(a: SignatureBounds, b: SignatureBounds) -> SignatureBounds {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let right = (a.x + a.width).max(b.x + b.width);
    let bottom = (a.y + a.height).max(b.y + b.height);
    SignatureBounds { addr: a.addr, x, y, width: right - x, height: bottom - y }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{compute_layout_for_score, render_svg_with_layout_config, sheet_config_with_bars};
    use ruscore_core::{AppScore, Clef, Score, TimeSignature};
    use ruscore_layout::LayoutConfig;

    #[test]
    fn every_signature_is_found_at_its_bar() {
        let mut app = AppScore::new_with_score(Score::new("T", 120, 4, 4, 2, 8));
        app.set_clef_from(0, 0, 2, Clef::Bass).unwrap();
        app.set_key_from(3, -3).unwrap();
        app.set_time_from(5, TimeSignature { numerator: 3, denominator: 4 }, None).unwrap();
        let config = sheet_config_with_bars(4);
        let options = LayoutConfig { measures_per_row: 4, ..Default::default() };
        let layout = compute_layout_for_score(app.score(), &options);
        let svg = render_svg_with_layout_config(app.score(), &layout, &config).unwrap();
        let mut found: Vec<_> = signature_bounds(&svg, 8.5)
            .iter()
            .map(|b| (b.addr.measure, format!("{:?}", b.addr.kind)))
            .collect();
        found.sort();
        let expected = [
            (0, "Clef"), (0, "Key"), (0, "Time"), (2, "Clef"), (3, "Key"), (4, "Clef"), (4, "Key"), (5, "Time"),
        ];
        assert_eq!(found, expected.map(|(m, k)| (m, k.to_string())));
    }
}
