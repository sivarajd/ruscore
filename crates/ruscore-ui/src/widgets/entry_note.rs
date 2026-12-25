//! The note under the mouse in Note Input mode, drawn as a click would enter it.

use crate::fonts::{smufl, SCORE_FONT_FAMILY};
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Painter, Pos2, Stroke};
use ruscore_core::{Duration, NoteHead};

/// What a click enters, as chosen in the toolbar.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EntryNote {
    pub duration: Duration,
    pub dots: u8,
    pub accidental: Option<i8>,
    pub is_rest: bool,
}

/// The farthest from the middle line, in staff steps, that a note is still shown.
pub const FARTHEST: i32 = 18;

/// Where on the staff the note goes.
pub struct EntryPlace {
    /// Centre of the notehead.
    pub x: f32,
    pub middle_line: f32,
    /// Staff steps above the middle line.
    pub steps: i32,
    /// Distance between staff lines.
    pub space: f32,
    pub stem_up: bool,
    pub head: NoteHead,
}

impl EntryNote {
    pub fn paint(&self, painter: &Painter, at: &EntryPlace, color: Color32) {
        let space = at.space;
        let font = FontId::new(4.0 * space, FontFamily::Name(SCORE_FONT_FAMILY.into()));
        let glyph = |x: f32, y: f32, align: Align2, text: &str| {
            painter.text(pos2(x, y), align, text, font.clone(), color);
        };
        let dots = |x: f32, y: f32| {
            for i in 0..self.dots {
                painter.circle_filled(pos2(x + 0.6 * space * f32::from(i), y), 0.2 * space, color);
            }
        };
        if self.is_rest {
            let (rest, up) = self.rest();
            glyph(at.x, at.middle_line - up * space, Align2::CENTER_CENTER, rest);
            dots(at.x + 1.1 * space, at.middle_line - 0.5 * space);
            return;
        }

        let y = at.middle_line - at.steps as f32 * 0.5 * space;
        let line = Stroke::new((0.16 * space).max(1.0), color);
        for step in ledger_steps(at.steps) {
            let y = at.middle_line - step as f32 * 0.5 * space;
            painter.line_segment([pos2(at.x - space, y), pos2(at.x + space, y)], line);
        }
        glyph(at.x, y, Align2::CENTER_CENTER, self.head(&at.head));
        if let Some(sign) = self.accidental {
            let sign = match sign {
                -1 => smufl::FLAT,
                1 => smufl::SHARP,
                _ => smufl::NATURAL,
            };
            glyph(at.x - 0.9 * space, y, Align2::RIGHT_CENTER, sign);
        }
        // Dots stand in the space above a note on a line.
        dots(at.x + 1.2 * space, if at.steps % 2 == 0 { y - 0.5 * space } else { y });
        if matches!(self.duration, Duration::Whole | Duration::Breve | Duration::Longa) {
            return;
        }
        let side = if at.stem_up { 1.0 } else { -1.0 };
        let foot = pos2(at.x + side * 0.55 * space, y);
        let tip: Pos2 = foot - vec2(0.0, side * 3.5 * space);
        painter.line_segment([foot, tip], line);
        if let Some(flag) = self.flag(at.stem_up) {
            glyph(tip.x, tip.y, Align2::LEFT_CENTER, flag);
        }
    }

    fn head(&self, head: &NoteHead) -> &'static str {
        match (head, &self.duration) {
            (NoteHead::X | NoteHead::Cross, _) => smufl::NOTEHEAD_X,
            (_, Duration::Whole) => smufl::NOTEHEAD_WHOLE,
            (_, Duration::Half) => smufl::NOTEHEAD_HALF,
            _ => smufl::NOTEHEAD_BLACK,
        }
    }

    /// The rest, and how far above the middle line it hangs, in staff spaces.
    fn rest(&self) -> (&'static str, f32) {
        match self.duration {
            Duration::Whole => (smufl::REST_WHOLE, 1.0),
            Duration::Half => (smufl::REST_HALF, 0.0),
            Duration::Eighth => (smufl::REST_EIGHTH, 0.0),
            Duration::Sixteenth => (smufl::REST_SIXTEENTH, 0.0),
            Duration::ThirtySecond => (smufl::REST_THIRTY_SECOND, 0.0),
            Duration::SixtyFourth => (smufl::REST_SIXTY_FOURTH, 0.0),
            _ => (smufl::REST_QUARTER, 0.0),
        }
    }

    fn flag(&self, up: bool) -> Option<&'static str> {
        Some(match (&self.duration, up) {
            (Duration::Eighth, true) => "\u{E240}",
            (Duration::Eighth, false) => "\u{E241}",
            (Duration::Sixteenth, true) => "\u{E242}",
            (Duration::Sixteenth, false) => "\u{E243}",
            (Duration::ThirtySecond, true) => "\u{E244}",
            (Duration::ThirtySecond, false) => "\u{E245}",
            (Duration::SixtyFourth, true) => "\u{E246}",
            (Duration::SixtyFourth, false) => "\u{E247}",
            _ => return None,
        })
    }
}

/// The ledger lines a note needs on a staff of five lines, in steps from the middle line.
fn ledger_steps(steps: i32) -> impl Iterator<Item = i32> {
    (6..=steps.abs()).step_by(2).map(move |step| step * steps.signum())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ledger_lines_reach_the_note() {
        let lines = |steps| ledger_steps(steps).collect::<Vec<_>>();
        assert!(lines(5).is_empty() && lines(-5).is_empty());
        assert_eq!(lines(6), [6]);
        assert_eq!(lines(-9), [-6, -8]);
    }

    #[test]
    fn the_picture_is_of_the_chosen_length() {
        let note = |duration| EntryNote { duration, ..Default::default() };
        assert_eq!(note(Duration::Half).head(&NoteHead::Normal), smufl::NOTEHEAD_HALF);
        assert_eq!(note(Duration::Half).flag(true), None);
        assert!(note(Duration::Eighth).flag(true) != note(Duration::Sixteenth).flag(true));
        assert_eq!(note(Duration::Whole).rest().0, smufl::REST_WHOLE);
    }
}
