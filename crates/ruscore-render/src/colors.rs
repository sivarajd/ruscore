//! Noteheads in the color that a note has of its own.

use crate::svg::{attr, has_class, walk};
use ruscore_core::details::NoteDetails;
use ruscore_core::Score;

fn color(score: &Score, address: &str) -> Option<[u8; 3]> {
    let mut at = address.split(':').map(|n| n.parse::<usize>().ok());
    let mut next = || at.next().flatten();
    let staff = score.parts.get(next()?)?.staves.get(next()?)?;
    let note = staff.measures.get(next()?)?.voices.get(next()?)?.get(next()?)?;
    NoteDetails::of(note).color
}

/// `svg` with the noteheads of `score` in their colors.
pub fn color_notes(svg: String, score: &Score) -> String {
    let mut notes = score.parts.iter().flat_map(|p| &p.staves).flat_map(|s| &s.measures);
    if !notes.any(|m| m.voices.iter().flatten().any(|n| NoteDetails::of(n).color.is_some())) {
        return svg;
    }
    let mut found = Vec::new();
    walk(&svg, |element, around| {
        if has_class(element.attrs, "acorde-notehead") {
            let address = around.iter().rev().find_map(|e| attr(e.attrs, "data-note-addr"));
            if let Some(color) = address.and_then(|a| color(score, a)) {
                found.push((element.span.start + 1 + element.tag.len(), color));
            }
        }
    });
    let mut out = svg;
    for (at, [r, g, b]) in found.into_iter().rev() {
        out.insert_str(at, &format!(" fill=\"#{r:02x}{g:02x}{b:02x}\""));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::{Duration, Note, Pitch, Step};

    #[test]
    fn only_colored_notes_change() {
        let mut score = Score::new("Test", 120, 4, 4, 0, 1);
        let mut notes = vec![Note::new(Pitch::new(Step::C, 4), Duration::Half); 2];
        NoteDetails { color: Some([200, 0, 15]), ..Default::default() }.put(&mut notes[1]);
        score.parts[0].staves[0].measures[0].voices[0] = notes;
        let (layout, config) = crate::sheet_layout(&score, None);
        let (svg, _) = crate::render_page(&score, &layout, &config).unwrap();
        assert_eq!(svg.matches("fill=\"#c8000f\"").count(), 1);
        let second = svg.find("data-note-addr=\"0:0:0:0:1\"").unwrap();
        assert!(svg.find("#c8000f").unwrap() > second);
    }
}
