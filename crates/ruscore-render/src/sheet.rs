//! A page kept as its lines of music, of which an edit draws only a few again.
//!
//! What a line looks like depends on its own bars, on the lines beside it, on those that a slur,
//! a hairpin or the like joins it to, and on a few margins shared by all. All of that is turned
//! into numbers; a line whose numbers are the same as before is left as it is.

use crate::fingerprint::{fingerprint, mix, score_fingerprint};
use crate::rows::{apart, reaches, shifts, Reach, Rows};
use crate::texts::tempo_line_end;
use crate::*;
use ruscore_core::{staff_ottava_octave_shifts, Barline, Clef, Measure};
use std::sync::Arc;

/// The fewest lines worth a thread of their own.
const FEWEST: usize = 3;

/// What goes left of the staves.
pub struct Margin<'a> {
    pub width: f32,
    /// SVG elements for a line, by its number and its own drawing. They may only depend on the
    /// parts of the score besides those.
    pub names: &'a (dyn Fn(usize, &str) -> String + Sync),
}

/// A line of music as a drawing of its own, and where things are on it.
///
/// All heights are those the line has with nothing moved to make room between lines.
#[derive(Clone, Debug)]
pub struct SheetLine {
    /// Shows the width of the page from `top` on, without a background.
    pub svg: Arc<str>,
    pub top: f32,
    pub height: f32,
    pub notes: Vec<AddressBounds>,
    pub signatures: Vec<SignatureBounds>,
    pub brackets: Vec<BracketBounds>,
    pub bars: Vec<BarBounds>,
    pub lyrics: Vec<LyricBounds>,
    reach: Reach,
}

/// The lines of a score as they were last drawn.
#[derive(Default)]
pub struct Sheet {
    lines: Vec<SheetLine>,
    /// How far each line is moved down.
    shifts: Vec<f32>,
    width: f32,
    height: f32,
    prints: Prints,
    shared: Vec<f32>,
    /// How much wider than the renderer's own page this is, without the margin.
    added: f32,
    drawn: usize,
}

/// Numbers for all that the look of the page depends on.
#[derive(Default)]
struct Prints {
    whole: u64,
    rows: Vec<u64>,
    /// The other lines that each line depends on.
    beside: Vec<Vec<usize>>,
}

/// Some lines, drawn in one go.
struct Batch {
    lines: Vec<(usize, SheetLine)>,
    width: f32,
    height: f32,
    shared: Vec<f32>,
    added: f32,
}

impl Sheet {
    /// Draw `score`, or as much of it as is not the same as last time.
    pub fn draw(
        &mut self,
        score: &Score,
        layout: &LayoutResult,
        config: &SvgRenderConfig,
        margin: &Margin,
    ) -> Result<(), RenderError> {
        let prints = Prints::of(score, layout, config, margin);
        let count = layout.rows.len();
        let same = |row: usize| self.prints.rows.get(row) == prints.rows.get(row);
        let stays = |row: usize| row < self.lines.len() && same(row) && prints.beside[row].iter().all(|r| same(*r));
        let kept = self.prints.whole == prints.whole;
        // The last line tells how high the page is.
        let ends = |row: usize| row + 1 == count && self.lines.len() != count;
        let changed: Vec<usize> = (0..count).filter(|row| !kept || ends(*row) || !stays(*row)).collect();

        let draw = |rows: &[usize]| draw_rows(score, layout, config, margin, rows, &prints);
        let mut batches = draw(&changed)?;
        let agree = |batches: &[Batch], shared: &[f32], added: f32| {
            batches.iter().all(|b| b.shared == shared && b.added == added)
        };
        self.drawn = changed.len();
        if changed.len() < count && !agree(&batches, &self.shared, self.added) {
            // The other lines are no longer right either.
            batches = draw(&(0..count).collect::<Vec<_>>())?;
            self.drawn = count;
        }
        if let Some(first) = batches.first() {
            let (shared, added) = (first.shared.clone(), first.added);
            if !agree(&batches, &shared, added) {
                // Lines with other brackets than the rest need room that only they know of.
                let all: Vec<usize> = (0..count).collect();
                batches = vec![Batch::draw(score, layout, config, margin, &all, &vec![true; count])?];
            }
        }

        // Nothing fails from here on, so the lines and what they were made from stay together.
        let mut old: Vec<Option<SheetLine>> = std::mem::take(&mut self.lines).into_iter().map(Some).collect();
        old.resize_with(count.max(old.len()), || None);
        if let Some(batch) = batches.first() {
            (self.shared, self.added) = (batch.shared.clone(), batch.added);
            self.width = batch.width + batch.added + margin.width;
        }
        // Every line is as high as the next on the renderer's page.
        let height = batches.first().map(|b| b.height);
        for (row, line) in batches.into_iter().flat_map(|b| b.lines) {
            old[row] = Some(line);
        }
        old.truncate(count);
        self.lines = old.into_iter().flatten().collect();
        self.prints = prints;
        let reaches: Vec<&Reach> = self.lines.iter().map(|line| &line.reach).collect();
        let shifts = shifts(&reaches, config.options().staff_size);
        let before = self.shifts.last().copied().unwrap_or(0.0);
        self.height = height.unwrap_or(self.height - before) + shifts.last().copied().unwrap_or(0.0);
        self.shifts = shifts;
        Ok(())
    }

    /// Every line, and how far down from the places it gives it is on the page.
    pub fn lines(&self) -> impl Iterator<Item = (&SheetLine, f32)> {
        self.lines.iter().zip(self.shifts.iter().copied())
    }

    /// Width and height of the page.
    pub fn size(&self) -> (f32, f32) {
        (self.width, self.height)
    }

    /// How many lines had to be drawn the last time.
    pub fn drawn(&self) -> usize {
        self.drawn
    }
}

/// Draw these lines, on several threads if there are many.
fn draw_rows(
    score: &Score,
    layout: &LayoutResult,
    config: &SvgRenderConfig,
    margin: &Margin,
    rows: &[usize],
    prints: &Prints,
) -> Result<Vec<Batch>, RenderError> {
    let threads = std::thread::available_parallelism().map_or(4, usize::from).min(8);
    let some = rows.len().div_ceil(threads).max(FEWEST);
    let batch = |rows: &[usize]| {
        let mut around = vec![false; layout.rows.len()];
        for &row in rows {
            around[row] = true;
            prints.beside[row].iter().for_each(|&r| around[r] = true);
        }
        Batch::draw(score, layout, config, margin, rows, &around)
    };
    if rows.len() <= some {
        return rows.chunks(some).map(batch).collect();
    }
    std::thread::scope(|scope| {
        let jobs: Vec<_> = rows.chunks(some).map(|rows| scope.spawn(move || batch(rows))).collect();
        jobs.into_iter().map(|job| job.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}

impl Batch {
    /// Draw the lines in `rows`, on a page with those in `around`.
    fn draw(
        score: &Score,
        layout: &LayoutResult,
        config: &SvgRenderConfig,
        margin: &Margin,
        rows: &[usize],
        around: &[bool],
    ) -> Result<Self, RenderError> {
        let before = &*opening::make_room(score, layout, config);
        let engine = |score: &Score| render_rows_with_config(&without_notes(score), layout, config, before, around);
        let bars: std::collections::HashSet<usize> = layout
            .rows
            .iter()
            .zip(around)
            .filter(|(_, around)| **around)
            .flat_map(|(row, _)| row.measure_indices.iter().copied())
            .collect();
        let in_reach = |bar: usize| bars.contains(&bar);
        let (score, page) = voices::align(before, layout, config, &in_reach, &|s| engine(s).ok(), |p| &p.address_bounds);
        let score = &*score;
        let page = page.map_or_else(|| engine(score), Ok)?;

        let space = config.options().staff_size;
        let svg = complete(page.svg, score, config);
        let mut reaches = reaches(&svg, &Rows::read(&svg), space);
        let (svg, added) = open_lines(&svg, config);
        let svg = apply_unicode_text_fonts(&svg);
        let (width, left) = (page.width + added + margin.width, added + margin.width);

        let mut drawings = apart(&svg, space);
        let mut notes: Vec<Vec<AddressBounds>> = vec![Vec::new(); layout.rows.len()];
        let in_rows = Rows::read(&svg);
        for mut bound in page.address_bounds {
            bound.x += left;
            if let Some(row) = in_rows.of_measure(bound.measure) {
                notes[row].push(bound);
            }
        }
        let mut lines = Vec::with_capacity(rows.len());
        for &row in rows {
            let Some(drawing) = drawings.get_mut(row).and_then(Option::take) else { continue };
            let mut body = drawing.body;
            let mut names = String::new();
            if margin.width > 0.0 {
                names = (margin.names)(row, &body);
                body = without_part_labels(&body);
            }
            let (top, height) = (drawing.top.floor(), drawing.bottom.ceil() - drawing.top.floor());
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 {top} {width} {height}">{names}<g transform="translate({left:.2} 0)">{body}</g></svg>"#,
            );
            let mut line = SheetLine {
                signatures: signature_bounds(&body, space),
                brackets: bracket_bounds(&body, score),
                bars: bar_bounds(&body),
                lyrics: lyric_bounds(&body, space),
                notes: std::mem::take(&mut notes[row]),
                reach: std::mem::take(&mut reaches[row]),
                svg: svg.into(),
                top,
                height,
            };
            line.signatures.iter_mut().for_each(|b| b.x += left);
            line.brackets.iter_mut().for_each(|b| b.x += left);
            line.bars.iter_mut().for_each(|b| b.x += left);
            line.lyrics.iter_mut().for_each(|b| b.x += left);
            lines.push((row, line));
        }
        Ok(Self { lines, width: page.width, height: page.height, shared: page.shared, added })
    }
}

/// Drop the tiny part label the renderer prints beside brackets.
pub fn without_part_labels(body: &str) -> String {
    const LABEL: &str = r#"<text class="acorde-part-label""#;
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(start) = rest.find(LABEL) {
        out.push_str(&rest[..start]);
        rest = rest[start..].split_once("</text>").map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}

/// What holds from the bars before a line on.
#[derive(Clone, Copy)]
struct InForce<'a> {
    clef: &'a Clef,
    key: i8,
    /// The last bars with a time signature, a sign for one and another tablature.
    time: Option<&'a Measure>,
    symbol: Option<&'a Measure>,
    tablature: Option<&'a Measure>,
    /// The ending that is open, and whether it is printed.
    ending: Option<(u8, bool)>,
}

impl<'a> InForce<'a> {
    fn go_on(&mut self, bar: &'a Measure) {
        self.clef = bar.mid_clefs.last().map(|c| &c.clef).or(bar.clef.as_ref()).unwrap_or(self.clef);
        self.key = bar.key_sig.as_ref().map_or(self.key, |key| key.fifths);
        self.time = bar.time_sig.is_some().then_some(bar).or(self.time);
        self.symbol = (bar.time_sig.is_some() || bar.time_symbol.is_some()).then_some(bar).or(self.symbol);
        self.tablature = bar.tablature_change.is_some().then_some(bar).or(self.tablature);
        let volta = bar.volta.as_ref();
        if let Some(volta) = volta.filter(|v| v.kind.starts_with("begin")) {
            self.ending = Some((volta.number, !bar.volta_hidden));
        }
        let repeats = matches!(bar.barline_right, Barline::RepeatEnd | Barline::RepeatBoth);
        if repeats || volta.is_some_and(|v| v.kind.ends_with("end")) {
            self.ending = None;
        }
    }

    fn print(&self) -> u64 {
        let time = self.time.map(|bar| (&bar.time_sig, bar.time_sig_hidden));
        let symbol = self.symbol.map(|bar| &bar.time_symbol);
        let tablature = self.tablature.map(|bar| &bar.tablature_change);
        fingerprint(&(self.clef, self.key, time, symbol, tablature, self.ending))
    }
}

impl Prints {
    fn of(score: &Score, layout: &LayoutResult, config: &SvgRenderConfig, margin: &Margin) -> Self {
        let count = layout.rows.len();
        let staves: Vec<_> = score.parts.iter().flat_map(|part| &part.staves).collect();
        let bar_count = staves.iter().map(|staff| staff.measures.len()).max().unwrap_or(0);
        let mut row_of = vec![usize::MAX; bar_count];
        for (row, bars) in layout.rows.iter().enumerate() {
            bars.measure_indices.iter().filter(|bar| **bar < bar_count).for_each(|&bar| row_of[bar] = row);
        }
        let row_of = |bar: usize| row_of.get(bar).copied().filter(|row| *row < count);

        let (bars, whole) = score_fingerprint(score);
        let options = config.options();
        let whole = mix(whole, fingerprint(&(options.width, options.staff_size, margin.width, bar_count == 0)));

        let mut rows: Vec<u64> = (0..count as u64).collect();
        let mut add = |row: Option<usize>, print: u64| {
            if let Some(row) = row {
                rows[row] = mix(rows[row].rotate_left(7), print);
            }
        };
        for (row, line) in layout.rows.iter().enumerate() {
            add(Some(row), fingerprint(&line.measure_indices));
        }
        let mut first = 0;
        let mut ottavas = Vec::new();
        for staff in staves {
            for (bar, print) in bars[first..].iter().enumerate().take(staff.measures.len()) {
                add(row_of(bar), *print);
            }
            first += staff.measures.len();
            // Notes under an 8va line are drawn where they are written, however far that goes.
            for ((bar, voice, note), octaves) in staff_ottava_octave_shifts(staff, &score.settings.time_signature) {
                ottavas.push((bar, voice, note, octaves));
            }
            ottavas.sort_unstable();
            ottavas.drain(..).for_each(|note| add(row_of(note.0), fingerprint(&note)));
            let key = score.settings.key_signature.fifths;
            let mut now = InForce { clef: &staff.clef, key, time: None, symbol: None, tablature: None, ending: None };
            for (bar, measure) in staff.measures.iter().enumerate() {
                let opens = |bar| row_of(bar).filter(|row| layout.rows[*row].measure_indices.first() == Some(&bar));
                // The bar before it counts too, for the naturals of a key that ends there.
                if let Some(row) = opens(bar + 1) {
                    add(Some(row), now.print());
                }
                if let Some(row) = opens(bar) {
                    add(Some(row), now.print());
                }
                now.go_on(measure);
            }
        }
        if let Some(spacing) = config.measure_spacing() {
            for (bar, spacing) in spacing.iter().enumerate() {
                add(row_of(bar), fingerprint(&(spacing.width, spacing.lead, spacing.length, &spacing.columns)));
            }
        }
        layout.accidentals.iter().for_each(|a| add(row_of(a.measure), fingerprint(a)));
        layout.courtesy_accidentals.iter().for_each(|a| add(row_of(a.measure), fingerprint(a)));
        layout.beam_groups.iter().for_each(|g| add(row_of(g.measure), fingerprint(g)));
        layout.tuplet_groups.iter().for_each(|g| add(row_of(g.measure), fingerprint(g)));

        let mut beside: Vec<Vec<usize>> = (0..count)
            .map(|row| [row.checked_sub(1), Some(row + 1).filter(|r| *r < count)].into_iter().flatten().collect())
            .collect();
        let mut join = |start: usize, end: usize, print: u64| {
            let (Some(a), Some(b)) = (row_of(start), row_of(end)) else { return };
            let (a, b) = (a.min(b), a.max(b));
            for (row, rows) in beside.iter_mut().enumerate().take(b + 1).skip(a) {
                add(Some(row), print);
                rows.extend((a..=b).filter(|r| *r != row));
            }
        };
        for span in &layout.spans {
            let (start, end) = span.endpoints();
            join(start.measure, end.measure, fingerprint(span));
        }
        for span in &score.spanners {
            join(span.start.measure, span.end.measure, fingerprint(span));
        }
        for staff in score.parts.iter().flat_map(|part| &part.staves) {
            for (bar, measure) in staff.measures.iter().enumerate() {
                for text in &measure.texts {
                    if let Some(end) = tempo_line_end(score, bar, text) {
                        join(bar, end, end as u64);
                    }
                }
            }
        }
        for rows in &mut beside {
            rows.sort_unstable();
            rows.dedup();
        }
        Self { whole, rows, beside }
    }
}
