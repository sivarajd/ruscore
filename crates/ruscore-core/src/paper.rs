//! The paper a score is printed on, kept in its style as MuseScore does.

use crate::details::{file_detail, set_file_detail, style_setting, STYLE};
use crate::AppScore;
use acorde_core::{ChangeHint, Error, Score};

const PER_INCH: f32 = 72.0;
const PER_MM: f32 = PER_INCH / 25.4;
/// MuseScore's own staff size: the distance between two lines, in millimetres.
const USUAL_SPACE: f32 = 1.75;

/// Sizes to choose from, upright, in millimetres.
pub const SIZES: [(&str, f32, f32); 6] = [
    ("A3", 297.0, 420.0),
    ("A4", 210.0, 297.0),
    ("A5", 148.0, 210.0),
    ("Letter", 215.9, 279.4),
    ("Legal", 215.9, 355.6),
    ("Tabloid", 279.4, 431.8),
];

/// A sheet and what stays white on it, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paper {
    pub width: f32,
    pub height: f32,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    /// Distance between the lines of a staff, if the score says.
    pub space: Option<f32>,
}

impl Default for Paper {
    fn default() -> Self {
        Self { width: 595.28, height: 841.89, left: 36.0, right: 36.0, top: 36.0, bottom: 44.0, space: None }
    }
}

impl Paper {
    pub fn of(score: &Score) -> Self {
        let plain = Self::default();
        let inches = |name: &str| {
            let value = style_setting(score, name)?.parse::<f32>().ok()?;
            Some(value * PER_INCH).filter(|v| v.is_finite() && *v >= 0.0)
        };
        let sheet = |name: &str, usual: f32| inches(name).filter(|v| (144.0..=7200.0).contains(v)).unwrap_or(usual);
        let (width, height) = (sheet("pageWidth", plain.width), sheet("pageHeight", plain.height));
        let left = inches("pageOddLeftMargin").unwrap_or(plain.left);
        let printed = inches("pagePrintableWidth").filter(|w| left + w <= width + 1.0);
        let right = printed.map_or(plain.right, |w| (width - left - w).max(0.0));
        let top = inches("pageOddTopMargin").unwrap_or(plain.top);
        let bottom = inches("pageOddBottomMargin").unwrap_or(plain.bottom);
        let space = ["spatium", "Spatium"].iter().find_map(|name| style_setting(score, name)?.parse::<f32>().ok());
        let space = space.filter(|mm| (0.5..=5.0).contains(mm)).map(|mm| mm * PER_MM);
        let paper = Self { width, height, left, right, top, bottom, space };
        // Margins that leave no room for music are not believed.
        if paper.print_width() < 0.3 * width || paper.print_height() < 0.3 * height {
            return Self { width, height, space, ..plain };
        }
        paper
    }

    /// The same sheet for one player, whose staves need not be as small as in a big score.
    pub fn for_part(self) -> Self {
        Self { space: self.space.map(|s| s.max(USUAL_SPACE * PER_MM)), ..self }
    }

    pub fn print_width(&self) -> f32 {
        self.width - self.left - self.right
    }

    pub fn print_height(&self) -> f32 {
        self.height - self.top - self.bottom
    }

    pub fn is_landscape(&self) -> bool {
        self.width > self.height
    }

    /// The name of the size, whichever way the sheet lies.
    pub fn size_name(&self) -> Option<&'static str> {
        let (short, long) = (self.width.min(self.height) / PER_MM, self.width.max(self.height) / PER_MM);
        SIZES.iter().find(|(_, w, h)| (w - short).abs() < 1.0 && (h - long).abs() < 1.0).map(|(name, ..)| *name)
    }

    /// Turn to another size of [`SIZES`]. The margins stay.
    pub fn with_size(self, size: (&str, f32, f32), landscape: bool) -> Self {
        let (short, long) = (size.1 * PER_MM, size.2 * PER_MM);
        let (width, height) = if landscape { (long, short) } else { (short, long) };
        Self { width, height, ..self }
    }

    /// Height of a staff of five lines in millimetres, if the score says.
    pub fn staff_height(&self) -> Option<f32> {
        self.space.map(|s| s * 4.0 / PER_MM)
    }

    pub fn with_staff_height(self, mm: Option<f32>) -> Self {
        Self { space: mm.map(|mm| mm / 4.0 * PER_MM), ..self }
    }
}

/// A style file that says nothing.
pub(crate) const EMPTY_STYLE: &str =
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<museScore version=\"4.50\"><Style></Style></museScore>";

/// Set or, with `None`, remove a setting in the text of a style file.
pub(crate) fn put_setting(style: &mut String, name: &str, value: Option<String>) {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    if let Some(start) = style.find(&open) {
        if let Some(end) = style[start..].find(&close) {
            style.replace_range(start..start + end + close.len(), "");
        }
    }
    if let (Some(value), Some(at)) = (value, style.rfind("</Style>")) {
        style.insert_str(at, &format!("{open}{value}{close}"));
    }
}

impl AppScore {
    /// Print on other paper from now on, as one undo step.
    pub fn set_paper(&mut self, paper: Paper) -> Result<ChangeHint, Error> {
        self.edit_score("Paper", |score| {
            let mut style = file_detail(score, STYLE).unwrap_or(EMPTY_STYLE).to_string();
            let inches = |points: f32| Some(format!("{:.4}", points / PER_INCH));
            let values = [
                ("pageWidth", inches(paper.width)),
                ("pageHeight", inches(paper.height)),
                ("pagePrintableWidth", inches(paper.print_width())),
                ("pageOddLeftMargin", inches(paper.left)),
                ("pageEvenLeftMargin", inches(paper.left)),
                ("pageOddTopMargin", inches(paper.top)),
                ("pageEvenTopMargin", inches(paper.top)),
                ("pageOddBottomMargin", inches(paper.bottom)),
                ("pageEvenBottomMargin", inches(paper.bottom)),
                ("Spatium", None),
                ("spatium", paper.space.map(|s| format!("{:.4}", s / PER_MM))),
            ];
            for (name, value) in values {
                put_setting(&mut style, name, value);
            }
            set_file_detail(score, STYLE, style);
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_is_kept_in_the_style_and_undone() {
        let mut app = AppScore::default_score();
        assert_eq!(Paper::of(app.score()), Paper::default());
        assert_eq!(Paper::default().size_name(), Some("A4"));
        let wide = Paper::default().with_size(SIZES[3], true).with_staff_height(Some(6.0));
        app.set_paper(wide).unwrap();
        app.set_paper(wide).unwrap();
        let read = Paper::of(app.score());
        assert_eq!((read.size_name(), read.is_landscape()), (Some("Letter"), true));
        assert!((read.staff_height().unwrap() - 6.0).abs() < 0.01);
        assert!((read.right - wide.right).abs() < 0.1 && (read.bottom - wide.bottom).abs() < 0.1, "{read:?}");
        assert_eq!(style_setting(app.score(), "pageWidth"), Some("11.0000"));
        assert!((read.for_part().staff_height().unwrap() - 7.0).abs() < 0.01);
        app.undo().unwrap();
        app.undo().unwrap();
        assert_eq!(Paper::of(app.score()), Paper::default());
    }

    #[test]
    fn nonsense_in_a_style_is_not_believed() {
        let mut score = Score::new("", 120, 4, 4, 0, 1);
        let style = "<Style><pageWidth>0</pageWidth><pageOddTopMargin>50</pageOddTopMargin><Spatium>-3</Spatium></Style>";
        set_file_detail(&mut score, STYLE, style.into());
        assert_eq!(Paper::of(&score), Paper::default());
    }
}
