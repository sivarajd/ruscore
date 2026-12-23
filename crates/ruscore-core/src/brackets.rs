//! Brackets and braces joining staves: those of one instrument, or whole instruments.

use crate::{tab, AppScore};
use acorde_core::{
    ChangeHint, Command, DeleteStaffCmd, Error, Part, PartGroup, PartGroupSymbol, Score, StaffGroup, StaffKind,
};

/// The staves a bracket joins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BracketSpan {
    /// Whole instruments, first to last.
    Parts { first: usize, last: usize },
    /// Staves of one instrument, first to last.
    Staves { part: usize, first: usize, last: usize },
}

/// Whether the page shows a brace on this part though none is stored: a two-staff keyboard part.
/// The renderer decides by the same names.
pub fn has_implied_brace(part: &Part) -> bool {
    const NAMES: [&str; 13] = [
        "piano",
        "harpsichord",
        "pianoforte",
        "fortepiano",
        "klavier",
        "clavier",
        "πιάνο",
        "фортепиано",
        "пианино",
        "ピアノ",
        "钢琴",
        "鋼琴",
        "피아노",
    ];
    let keyboard = NAMES.contains(&part.name.trim().to_lowercase().as_str())
        || part.instrument.as_ref().is_some_and(|instrument| {
            let id = instrument.id.to_lowercase();
            id.ends_with("piano") || id == "harpsichord" || id.ends_with(".harpsichord")
        });
    let usual = |s: &acorde_core::Staff| {
        s.presentation.visible && s.presentation.kind == StaffKind::Standard
    };
    part.staff_groups.is_empty() && keyboard && part.staves.len() == 2 && part.staves.iter().all(usual)
}

impl BracketSpan {
    /// Its first and last staff, as part and staff numbers.
    pub fn ends(self) -> [(usize, usize); 2] {
        match self {
            Self::Parts { first, last } => [(first, 0), (last, 0)],
            Self::Staves { part, first, last } => [(part, first), (part, last)],
        }
    }
}

/// The brackets the renderer draws on every system of `score`, in its order.
pub fn drawn_brackets(score: &Score) -> Vec<BracketSpan> {
    let mut out = Vec::new();
    let shown = |p: &Part, s: usize| p.staves.get(s).is_some_and(|s| s.presentation.visible);
    for g in score.part_groups.iter().filter(|g| drawn(&g.symbol)) {
        let mut parts = score.parts.iter().take(g.last_part + 1).skip(g.first_part);
        if parts.any(|p| (0..p.staves.len()).any(|s| shown(p, s))) {
            out.push(BracketSpan::Parts { first: g.first_part, last: g.last_part });
        }
    }
    for (part, p) in score.parts.iter().enumerate() {
        for g in p.staff_groups.iter().filter(|g| drawn(&g.symbol)) {
            let (first, last) = (g.first_staff, g.last_staff);
            if first <= last && shown(p, first) && shown(p, last) {
                out.push(BracketSpan::Staves { part, first, last });
            }
        }
        if has_implied_brace(p) {
            out.push(BracketSpan::Staves { part, first: 0, last: 1 });
        }
    }
    out
}

fn drawn(symbol: &PartGroupSymbol) -> bool {
    *symbol != PartGroupSymbol::None
}

/// What a bracket would join when `staves` (part and staff numbers) are selected, or why it
/// cannot. A single staff stands for the closest bracket around it, so that can be changed.
pub fn bracket_span(score: &Score, staves: &[(usize, usize)]) -> Result<BracketSpan, &'static str> {
    const PICK: &str = "Click a bracket to change it. To add one, click a clef or note, then Shift+click another staff";
    let (Some(&(first, top)), Some(&(last, bottom))) = (staves.iter().min(), staves.iter().max())
    else {
        return Err(PICK);
    };
    if first != last {
        return Ok(BracketSpan::Parts { first, last });
    }
    let part = score.parts.get(first).ok_or(PICK)?;
    let pairs = tab::linked_pairs(part);
    if top != bottom {
        if pairs.iter().any(|s| *s <= bottom && s + 1 >= top) {
            return Err("A staff and its tablature always share a bracket");
        }
        return Ok(BracketSpan::Staves { part: first, first: top, last: bottom });
    }
    if pairs.is_empty() {
        let around = |g: &&StaffGroup| drawn(&g.symbol) && (g.first_staff..=g.last_staff).contains(&top);
        let closest = part.staff_groups.iter().filter(around).min_by_key(|g| g.last_staff - g.first_staff);
        if let Some(g) = closest {
            return Ok(BracketSpan::Staves { part: first, first: g.first_staff, last: g.last_staff });
        }
        if has_implied_brace(part) {
            return Ok(BracketSpan::Staves { part: first, first: 0, last: 1 });
        }
    }
    let around = |g: &&PartGroup| drawn(&g.symbol) && (g.first_part..=g.last_part).contains(&first);
    let closest = score.part_groups.iter().filter(around).min_by_key(|g| g.last_part - g.first_part);
    match closest {
        Some(g) => Ok(BracketSpan::Parts { first: g.first_part, last: g.last_part }),
        None if part.staves.len() > 1 && pairs.is_empty() => {
            Ok(BracketSpan::Staves { part: first, first: 0, last: part.staves.len() - 1 })
        }
        None => Err(PICK),
    }
}

/// The bracket joining exactly `span`.
pub fn bracket_on(score: &Score, span: BracketSpan) -> Option<PartGroupSymbol> {
    let symbol = match span {
        BracketSpan::Parts { first, last } => {
            let groups = &score.part_groups;
            groups.iter().find(|g| (g.first_part, g.last_part) == (first, last))?.symbol.clone()
        }
        BracketSpan::Staves { part, first, last } => {
            let part = score.parts.get(part)?;
            if has_implied_brace(part) && (first, last) == (0, 1) {
                return Some(PartGroupSymbol::Brace);
            }
            let groups = &part.staff_groups;
            groups.iter().find(|g| (g.first_staff, g.last_staff) == (first, last))?.symbol.clone()
        }
    };
    drawn(&symbol).then_some(symbol)
}

impl AppScore {
    /// Delete a staff of an instrument, with its place in the instrument's brackets.
    pub fn delete_staff(&mut self, part: usize, staff: usize) -> Result<ChangeHint, Error> {
        let cmd = DeleteStaffCmd { part_index: part, staff_index: staff };
        let hint = self.apply(Command::DeleteStaff(cmd))?;
        // Undo brings back the score from before the command, brackets included.
        drop_staff(&mut self.engine_mut().score.parts[part], staff);
        Ok(hint)
    }

    /// Join `span` with a bracket, or remove that same bracket.
    pub fn toggle_bracket(
        &mut self,
        span: BracketSpan,
        symbol: PartGroupSymbol,
    ) -> Result<ChangeHint, Error> {
        let on = bracket_on(self.score(), span).as_ref() == Some(&symbol);
        self.edit_score("Set Bracket", |score| {
            let count = score.parts.len();
            match span {
                BracketSpan::Parts { first, last } => {
                    if first >= last || last >= count {
                        return Err(Error::PartNotFound(last));
                    }
                    let groups = &mut score.part_groups;
                    groups.retain(|g| (g.first_part, g.last_part) != (first, last));
                    if !on {
                        groups.push(PartGroup {
                            first_part: first,
                            last_part: last,
                            symbol,
                            barlines_connect: true,
                        });
                    }
                }
                BracketSpan::Staves { part, first, last } => {
                    let part = score.parts.get_mut(part).ok_or(Error::PartNotFound(part))?;
                    if first >= last || last >= part.staves.len() {
                        return Err(Error::StaffNotFound(last));
                    }
                    part.staff_groups.retain(|g| (g.first_staff, g.last_staff) != (first, last));
                    let group = |symbol| StaffGroup {
                        first_staff: first,
                        last_staff: last,
                        symbol,
                        barlines_connect: true,
                    };
                    if !on {
                        part.staff_groups.push(group(symbol));
                    } else if has_implied_brace(part) {
                        // Left empty, the page would put the brace of a keyboard back.
                        part.staff_groups.push(group(PartGroupSymbol::None));
                    }
                }
            }
            Ok(())
        })
    }
}

/// Bring the brackets of `part` in line after its staff `removed` is gone.
pub(crate) fn drop_staff(part: &mut Part, removed: usize) {
    part.staff_groups.retain_mut(|g| {
        if g.first_staff > removed {
            g.first_staff -= 1;
        }
        if g.last_staff >= removed {
            g.last_staff = g.last_staff.saturating_sub(1);
        }
        // Around one remaining staff it would join nothing.
        g.first_staff < g.last_staff
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruments::preset;
    use crate::setup::{InstrumentChoice, ScoreSetup};
    use PartGroupSymbol::{Brace, Bracket, Line, Square};

    fn app(ids: &[&str]) -> AppScore {
        let instruments = ids.iter().map(|id| InstrumentChoice::new(preset(id).unwrap())).collect();
        let score = ScoreSetup { instruments, bars: 2, ..Default::default() }.build().unwrap();
        AppScore::new_with_score(score)
    }

    #[test]
    fn a_selection_brackets_staves_instruments_or_what_is_around_it() {
        let app = app(&["flute", "piano", "flute"]);
        let score = app.score();
        let parts = |first, last| Ok(BracketSpan::Parts { first, last });
        let piano = Ok(BracketSpan::Staves { part: 1, first: 0, last: 1 });
        assert_eq!(bracket_span(score, &[(2, 0), (0, 0)]), parts(0, 2));
        assert_eq!(bracket_span(score, &[(1, 1), (1, 0)]), piano);
        // One staff of a braced instrument is enough to change the brace.
        assert_eq!(bracket_span(score, &[(1, 1)]), piano);
        assert!(bracket_span(score, &[(0, 0)]).is_err());
        assert!(bracket_span(score, &[]).is_err());

        let mut app = app;
        app.toggle_bracket(BracketSpan::Parts { first: 0, last: 2 }, Bracket).unwrap();
        assert_eq!(bracket_span(app.score(), &[(0, 0)]), parts(0, 2));
        assert_eq!(bracket_span(app.score(), &[(1, 0)]), piano);
    }

    #[test]
    fn brackets_of_one_instrument_change_come_off_and_undo() {
        let mut app = app(&["flute", "piano"]);
        for stored in [true, false] {
            if !stored {
                app.edit_score("", |s| {
                    s.parts[1].staff_groups.clear();
                    Ok(())
                })
                .unwrap();
                assert!(has_implied_brace(&app.score().parts[1]));
            }
            let span = BracketSpan::Staves { part: 1, first: 0, last: 1 };
            assert_eq!(bracket_on(app.score(), span), Some(Brace));
            app.toggle_bracket(span, Square).unwrap();
            assert_eq!(bracket_on(app.score(), span), Some(Square));
            app.undo().unwrap();
            assert_eq!(bracket_on(app.score(), span), Some(Brace));
            app.toggle_bracket(span, Brace).unwrap();
            assert_eq!(bracket_on(app.score(), span), None);
            // It can be put back from one of its staves.
            assert_eq!(bracket_span(app.score(), &[(1, 0)]), Ok(span));
            app.toggle_bracket(span, Line).unwrap();
            assert_eq!(bracket_on(app.score(), span), Some(Line));
            app.undo().unwrap();
            app.undo().unwrap();
        }
    }

    #[test]
    fn deleting_a_staff_shrinks_its_brackets() {
        let mut app = app(&["organ"]);
        let span = BracketSpan::Staves { part: 0, first: 0, last: 2 };
        app.toggle_bracket(span, Bracket).unwrap();
        app.delete_staff(0, 0).unwrap();
        let left = |app: &AppScore| -> Vec<_> {
            let groups = &app.score().parts[0].staff_groups;
            groups.iter().map(|g| (g.first_staff, g.last_staff)).collect()
        };
        assert_eq!(left(&app), [(0, 1)]);
        app.undo().unwrap();
        assert_eq!(left(&app), [(0, 1), (0, 2)]);
    }
}
