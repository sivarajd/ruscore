//! Dynamics below low notes. The renderer sets some of them over the notehead.

use crate::svg::{has_class, number, walk};

/// Half the height of a notehead and the white below it, in staff spaces.
const CLEAR: f32 = 0.5 + 0.35;

pub fn lower(svg: String, space: f32) -> String {
    let mut heads: Vec<(f32, f32)> = Vec::new();
    // Where to put a shift, and the box of the mark: left, right, top, bottom.
    let mut marks: Vec<(usize, [f32; 4])> = Vec::new();
    walk(&svg, |e, _| {
        if has_class(e.attrs, "acorde-notehead") {
            if let (Some(x), Some(y)) = (number(e.attrs, "x"), number(e.attrs, "y")) {
                heads.push(e.place.point(x, y));
            }
        } else if e.tag == "g" && has_class(e.attrs, "acorde-dynamic") && !e.attrs.contains("transform=") {
            let edge = |name: &str| number::<f32>(e.attrs, &format!("data-print-{name}"));
            if let (Some(l), Some(r), Some(t), Some(b)) = (edge("left"), edge("right"), edge("top"), edge("bottom")) {
                let ((l, t), (r, b)) = (e.place.point(l, t), e.place.point(r, b));
                marks.push((e.span.start + "<g".len(), [l, r, t, b]));
            }
        }
    });
    let mut out = svg;
    for (at, [left, right, top, bottom]) in marks.into_iter().rev() {
        let beside = |x: f32| x + 0.7 * space > left && x - 0.7 * space < right;
        // Heads lower than its middle belong to the staff below.
        let over = heads.iter().filter(|(x, y)| beside(*x) && *y < (top + bottom) / 2.0);
        let lowest = over.map(|(_, y)| y + CLEAR * space).fold(top, f32::max);
        if lowest > top {
            out.insert_str(at, &format!(" transform=\"translate(0 {:.2})\"", lowest - top));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::svg::{has_class, number, walk};
    use ruscore_core::{Duration, Dynamic, Note, Pitch, Score, Step};

    /// How far the top of the dynamic is below the middle of a note, in staff spaces.
    fn gap(pitch: Pitch) -> f32 {
        let mut score = Score::new("Test", 120, 4, 4, 0, 1);
        let mut note = Note::new(pitch, Duration::Whole);
        note.dynamic = Some(Dynamic::F);
        score.parts[0].staves[0].measures[0].voices[0] = vec![note];
        let (layout, config) = crate::sheet_layout(&score, None);
        let (svg, _) = crate::render_page(&score, &layout, &config).unwrap();
        let (mut head, mut top) = (0.0, 0.0);
        walk(&svg, |e, _| {
            if has_class(e.attrs, "acorde-notehead") {
                head = e.place.point(0.0, number(e.attrs, "y").unwrap()).1;
            } else if has_class(e.attrs, "acorde-dynamic") {
                top = e.place.point(0.0, number(e.attrs, "data-print-top").unwrap()).1;
            }
        });
        (top - head) / config.options().staff_size
    }

    #[test]
    fn dynamics_clear_the_note_above_them() {
        for (step, octave) in [(Step::A, 4), (Step::C, 4), (Step::A, 3), (Step::G, 3), (Step::F, 3), (Step::E, 3)] {
            let gap = gap(Pitch::new(step.clone(), octave));
            assert!(gap > 0.8, "{step:?}{octave}: {gap}");
        }
    }
}
