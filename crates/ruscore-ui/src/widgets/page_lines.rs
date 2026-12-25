//! The picture of the page, one line of music at a time.
//!
//! Painting is by far the slowest part of showing a score, so only the lines on screen are
//! painted, and those an edit did not change are kept. Their neighbours are painted in the
//! background, ready for scrolling.

use crate::fonts;
use egui::{pos2, vec2, Color32, ColorImage, Rect, TextureHandle, TextureOptions};
use std::sync::Arc;
use std::thread::JoinHandle;

/// Pixels for every unit of the page.
const SHARPNESS: f32 = 2.0;
/// Most rows of pixels in one picture. A tall line is painted in several at the same time.
const MAX_ROWS: usize = 800;
/// Lines out of view are forgotten when more than this many pixels are kept, at four bytes each.
const MAX_PIXELS: usize = 64_000_000;

/// Part of a painted line, from `top` on within it.
struct Strip<T> {
    top: f32,
    height: f32,
    picture: T,
}

type Painted = Result<Vec<Strip<ColorImage>>, String>;

/// A drawing that shows the width of the page from `top` on.
pub(crate) struct Drawing {
    pub svg: Arc<str>,
    pub top: f32,
    pub height: f32,
}

struct Line {
    svg: Arc<str>,
    top: f32,
    height: f32,
    /// Empty until the line is painted.
    strips: Vec<Strip<TextureHandle>>,
}

impl Line {
    fn pixels(&self) -> usize {
        self.strips.iter().map(|s| s.picture.size().iter().product::<usize>()).sum()
    }
}

#[derive(Default)]
pub(crate) struct PageLines {
    lines: Vec<Line>,
    /// The line being painted in the background.
    ahead: Option<(Arc<str>, JoinHandle<Painted>)>,
    error: Option<String>,
}

impl PageLines {
    /// Show these lines from now on. The ones that were there already stay painted.
    pub fn set(&mut self, lines: Vec<Drawing>) {
        self.error = None;
        let mut painted: Vec<Line> = self.lines.drain(..).filter(|l| !l.strips.is_empty()).collect();
        let lines = lines.into_iter().map(|Drawing { svg, top, height }| {
            let same = painted.iter().position(|l| Arc::ptr_eq(&l.svg, &svg) || l.svg == svg);
            let strips = same.map(|i| painted.swap_remove(i).strips).unwrap_or_default();
            Line { svg, top, height, strips }
        });
        self.lines = lines.collect();
    }

    /// Everything that is drawn.
    #[cfg(test)]
    pub fn svg(&self) -> String {
        self.lines.iter().map(|line| &*line.svg).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Why a line could not be painted.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Draw the visible lines of a page `width` units wide into `rect`.
    pub fn paint(&mut self, ui: &egui::Ui, rect: Rect, width: f32) {
        let zoom = rect.width() / width.max(1.0);
        let shown = ui.clip_rect().intersect(rect);
        let shown = (shown.top() - rect.top()) / zoom..(shown.bottom() - rect.top()) / zoom;
        if shown.is_empty() {
            return;
        }
        self.prepare(ui.ctx(), shown.start, shown.end);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        for line in &self.lines {
            for strip in &line.strips {
                let top = rect.top() + (line.top + strip.top) * zoom;
                let place = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), strip.height * zoom));
                if ui.is_rect_visible(place) {
                    ui.painter().image(strip.picture.id(), place, uv, Color32::WHITE);
                }
            }
        }
    }

    /// Have every line between `top` and `bottom` painted.
    fn prepare(&mut self, ctx: &egui::Context, top: f32, bottom: f32) {
        // How far a line is out of view.
        let away = |line: &Line| (top - line.top - line.height).max(line.top - bottom).max(0.0);
        let max_side = ctx.input(|i| i.max_texture_side).clamp(1, 4096);

        let mut done: Vec<(usize, Painted)> = Vec::new();
        if let Some((svg, job)) = self.ahead.take() {
            let line = self.lines.iter().position(|l| l.svg == svg && l.strips.is_empty());
            let needed = line.is_some_and(|i| away(&self.lines[i]) == 0.0);
            if !needed && !job.is_finished() {
                self.ahead = Some((svg, job));
            } else if let (Some(i), Ok(painted)) = (line, job.join()) {
                done.push((i, painted));
            }
        }
        let missing = |(i, line): &(usize, &Line)| {
            line.strips.is_empty() && away(line) == 0.0 && !done.iter().any(|(d, _)| d == i)
        };
        let missing: Vec<(usize, &str)> =
            self.lines.iter().enumerate().filter(missing).map(|(i, l)| (i, &*l.svg)).collect();
        let threads = std::thread::available_parallelism().map_or(4, usize::from);
        for some in missing.chunks(threads) {
            std::thread::scope(|scope| {
                let jobs: Vec<_> =
                    some.iter().map(|&(i, svg)| (i, scope.spawn(move || paint_line(svg, max_side)))).collect();
                done.extend(jobs.into_iter().filter_map(|(i, job)| Some((i, job.join().ok()?))));
            });
        }
        for (i, painted) in done {
            match painted {
                Ok(strips) => {
                    let upload = |Strip { top, height, picture }| {
                        let picture = ctx.load_texture("score_line", picture, TextureOptions::LINEAR);
                        Strip { top, height, picture }
                    };
                    self.lines[i].strips = strips.into_iter().map(upload).collect();
                }
                Err(e) => self.error = Some(e),
            }
        }

        // Up to a screen further on, the nearest first.
        let near = |line: &&Line| line.strips.is_empty() && away(line) < bottom - top;
        let next = self.lines.iter().filter(near).min_by(|a, b| away(a).total_cmp(&away(b)));
        if let (None, None, Some(line)) = (&self.ahead, &self.error, next) {
            let (svg, ctx) = (line.svg.clone(), ctx.clone());
            let job = std::thread::spawn(move || {
                let painted = paint_line(&svg, max_side);
                ctx.request_repaint();
                painted
            });
            self.ahead = Some((line.svg.clone(), job));
        }

        let mut kept: usize = self.lines.iter().map(Line::pixels).sum();
        while kept > MAX_PIXELS {
            let far = |line: &&mut Line| !line.strips.is_empty() && away(line) >= bottom - top;
            let Some(line) = self.lines.iter_mut().filter(far).max_by(|a, b| away(a).total_cmp(&away(b))) else {
                break;
            };
            kept -= line.pixels();
            line.strips.clear();
        }
    }
}

/// Pixels per unit, and the (top, height) in pixels of each strip of a `width` x `height`
/// drawing, so that each fits the size limit of the graphics card.
fn strips(width: f32, height: f32, max_side: usize) -> (f32, Vec<(usize, usize)>) {
    let scale = SHARPNESS.min(max_side as f32 / width);
    let total = ((height * scale).ceil() as usize).max(1);
    let strips = (0..total).step_by(max_side.min(MAX_ROWS)).map(|top| (top, max_side.min(MAX_ROWS).min(total - top)));
    (scale, strips.collect())
}

/// Paint a drawing with the embedded Leland SMuFL font, on nothing.
fn paint_line(svg: &str, max_side: usize) -> Painted {
    use resvg::tiny_skia::{Pixmap, Transform};
    let tree = resvg::usvg::Tree::from_str(svg, &fonts::usvg_options()).map_err(|e| e.to_string())?;
    let (width, height) = (tree.size().width().max(1.0), tree.size().height().max(1.0));
    let (scale, strips) = strips(width, height, max_side);
    let across = ((width * scale).ceil() as usize).clamp(1, max_side);
    let paint = |(top, tall): (usize, usize)| -> Result<_, String> {
        let mut pixmap = Pixmap::new(across as u32, tall as u32).ok_or("no memory for the page")?;
        let place = Transform::from_scale(scale, scale).post_translate(0.0, -(top as f32));
        resvg::render(&tree, place, &mut pixmap.as_mut());
        let picture = ColorImage::from_rgba_premultiplied([across, tall], pixmap.data());
        Ok(Strip { top: top as f32 / scale, height: tall as f32 / scale, picture })
    };
    std::thread::scope(|scope| {
        let paint = &paint;
        let jobs: Vec<_> = strips.into_iter().map(|strip| scope.spawn(move || paint(strip))).collect();
        jobs.into_iter().map(|job| job.join().unwrap_or_else(|_| Err("painting failed".into()))).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::{AppScore, NoteAddr, Score};
    use ruscore_render::{Margin, Sheet};

    /// The whole page in one, as for a PDF.
    fn page(score: &Score) -> String {
        let score = ruscore_core::engraved_score(score);
        let (layout, config) = ruscore_render::sheet_layout(&score, Some(2));
        let (svg, _) = ruscore_render::render_page(&score, &layout, &config).unwrap();
        fonts::add_part_names(&svg, &score).0
    }

    /// The same page in lines, as the score view draws it.
    fn drawings(sheet: &mut Sheet, score: &Score) -> Vec<Drawing> {
        let score = ruscore_core::engraved_score(score);
        let (layout, config) = ruscore_render::sheet_layout(&score, Some(2));
        let width = fonts::names_width(&score, layout.rows.len());
        let names = |row: usize, line: &str| fonts::part_names(line, &score, row == 0, width);
        sheet.draw(&score, &layout, &config, &Margin { width, names: &names }).unwrap();
        let place = |(line, down): (&ruscore_render::SheetLine, f32)| {
            Drawing { svg: line.svg.clone(), top: line.top + down, height: line.height }
        };
        sheet.lines().map(place).collect()
    }

    fn song() -> AppScore {
        use ruscore_core::setup::{InstrumentChoice, ScoreSetup};
        let instruments = ["flute", "piano"].map(|id| InstrumentChoice::new(ruscore_core::instruments::preset(id).unwrap()));
        let setup = ScoreSetup {
            title: "A Song".into(),
            composer: "Someone".into(),
            copyright: "Public domain".into(),
            instruments: instruments.to_vec(),
            bars: 12,
            ..Default::default()
        };
        let mut app = AppScore::new_with_score(setup.build().unwrap());
        // Its dots are drawn by themselves, on a line that is not the first.
        app.set_barline(8, "right", ruscore_core::Barline::RepeatEnd).unwrap();
        app
    }

    #[test]
    fn tall_lines_are_split_into_strips_within_the_texture_limit() {
        assert_eq!(strips(1000.0, 500.0, 4096), (2.0, vec![(0, MAX_ROWS), (MAX_ROWS, 200)]));
        let (scale, strips) = strips(1000.0, 12_000.0, 4096);
        assert_eq!(scale, 2.0);
        assert!(strips.iter().all(|(_, h)| *h <= 4096));
        assert_eq!(strips.iter().map(|(_, h)| h).sum::<usize>(), 24_000);
        assert!(strips.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0));
    }

    /// Paints a page whole and in lines, and returns how many pixels differ and how many are inked.
    fn difference(svg: &str, lines: Vec<Drawing>) -> (usize, usize) {
        let view = svg.split("viewBox=\"").nth(1).unwrap().split('"').next().unwrap();
        let sides: Vec<f32> = view.split(' ').map(|n| n.parse().unwrap()).collect();
        // Lines start at whole units, so the page has to as well.
        let (top, height) = (sides[1].floor(), sides[3].ceil() + 1.0);
        let whole = svg
            .replacen(view, &format!("0 {top} {} {height}", sides[2]), 1)
            .replacen(&format!("height=\"{:.2}\"", sides[3]), &format!("height=\"{height}\""), 1);
        let across = (sides[2] * SHARPNESS).ceil() as usize;
        let canvas = |drawings: Vec<(String, f32)>| {
            let mut out = vec![255_u8; across * (height * SHARPNESS) as usize];
            for (svg, down) in drawings {
                for strip in paint_line(&svg, 4096).unwrap() {
                    let first = ((down + strip.top) * SHARPNESS).round() as isize * across as isize;
                    for (i, p) in strip.picture.pixels.iter().enumerate().filter(|(_, p)| p.a() > 0) {
                        if let Some(under) = usize::try_from(first + i as isize).ok().and_then(|at| out.get_mut(at)) {
                            *under = p.r() + (u16::from(*under) * u16::from(255 - p.a()) / 255) as u8;
                        }
                    }
                }
            }
            out
        };
        let a = canvas(vec![(whole, 0.0)]);
        let b = canvas(lines.into_iter().map(|l| (l.svg.to_string(), l.top + sides[1] - top)).collect());
        let differ = a.iter().zip(&b).filter(|(a, b)| a.abs_diff(**b) > 64).count();
        (differ, a.iter().filter(|p| **p < 128).count())
    }

    #[test]
    fn lines_together_show_the_whole_page() {
        let song = song();
        let lines = drawings(&mut Sheet::default(), song.score());
        assert!(lines.len() > 3);
        let (differ, inked) = difference(&page(song.score()), lines);
        assert!(inked > 10_000);
        // A line may stand between two rows of pixels, which softens its edges.
        assert!(differ < inked / 100, "{differ} of {inked}");
    }

    #[test]
    fn only_lines_that_are_seen_or_changed_are_painted() {
        let mut app = song();
        let mut lines = PageLines::default();
        let mut sheet = Sheet::default();
        let mut show = |lines: &mut PageLines, app: &AppScore, top: f32| {
            let ctx = egui::Context::default();
            lines.set(drawings(&mut sheet, app.score()));
            let kept: Vec<bool> = lines.lines.iter().map(|l| !l.strips.is_empty()).collect();
            lines.prepare(&ctx, top, top + 100.0);
            assert!(lines.error().is_none());
            kept
        };
        assert!(show(&mut lines, &app, 0.0).iter().all(|kept| !kept));
        assert!(!lines.lines[0].strips.is_empty() && lines.lines.last().unwrap().strips.is_empty());

        // An edit further down leaves the first line as it is, and one in it does not.
        let note = |measure| NoteAddr { part: 0, staff: 0, measure, voice: 0, note: 0 };
        let high = ruscore_core::Pitch::new(ruscore_core::Step::C, 5);
        let sounding = ruscore_core::Note::new(high, ruscore_core::Duration::Quarter);
        app.overwrite_note_at(&note(11), sounding.clone()).unwrap();
        assert!(show(&mut lines, &app, 0.0)[0]);
        app.overwrite_note_at(&note(0), sounding).unwrap();
        assert!(!show(&mut lines, &app, 0.0)[0]);
        assert!(!lines.lines[0].strips.is_empty());

        // Scrolled to the end, that is painted too.
        let end = lines.lines.last().unwrap().top;
        show(&mut lines, &app, end);
        assert!(!lines.lines.last().unwrap().strips.is_empty());
    }

    /// Makes one of many kinds of edits somewhere in the score. Not every kind is possible
    /// everywhere. Returns what was tried.
    fn edit(app: &mut AppScore, random: &mut impl FnMut(usize) -> usize) -> String {
        use ruscore_core::*;
        let kind = random(26);
        let (part, bar) = (random(app.score().parts.len()), random(app.score().parts[0].staves[0].measures.len()));
        let staff = random(app.score().parts[part].staves.len());
        let mut at = NoteAddr { part, staff, measure: bar, voice: 0, note: 0 };
        let voices = &app.score().parts[part].staves[staff].measures[bar].voices;
        at.voice = (0..4).filter(|v| !voices[*v].is_empty()).nth(random(2)).unwrap_or(0);
        at.note = random(voices[at.voice].len().max(1));
        // A note further on, often on another line.
        let bars = app.score().parts[part].staves[staff].measures.len();
        let far = NoteAddr { measure: (bar + random(9)).min(bars - 1), voice: 0, note: 0, ..at };
        let high = Pitch::new(Step::C, 3 + random(4) as i8);
        let note = Note::new(high, [Duration::Quarter, Duration::Eighth, Duration::Half][random(3)].clone());
        let done = match kind {
            0..=2 => app.transpose_notes(&[at.clone()], [1, -1, 12, -12][random(4)]).is_ok(),
            3 => app.insert_note_reflow(&at, note).is_ok(),
            4 | 5 => app.overwrite_note_at(&at, note).is_ok(),
            6 => app.toggle_slur(&NoteAddr { voice: 0, note: 0, ..at.clone() }, &far).is_ok(),
            7 => app.add_hairpin(part, staff, bar, at.voice, 0, at.note.max(1), HairpinKind::Crescendo).is_ok(),
            8 => app.set_ottava(&NoteAddr { voice: 0, note: 0, ..at.clone() }, Some(&far), Some(OttavaKind::Va8)).is_ok(),
            9 => app.set_barline(bar, "right", Barline::RepeatEnd).is_ok(),
            10 => app.set_volta(bar, Some(1)).is_ok(),
            11 => app.set_system_break(bar, random(2) == 0).is_ok(),
            12 => app.set_lyric(&at, Some(["a", "syllable"][random(2)].into())).is_ok(),
            13 => app.set_grace(&at, true, false).is_ok(),
            14 => app.delete_note(part, staff, bar, at.voice, at.note).is_ok(),
            15 => app.remove_note_ripple(part, staff, bar, at.voice, at.note).is_ok(),
            16 => app.toggle_articulation(&at, Articulation::Staccato).is_ok(),
            17 => app.set_dynamic(&at, Some(Dynamic::F)).is_ok(),
            18 => app.toggle_tie(&at).is_ok(),
            19 => app.set_rehearsal_mark(bar, Some("A".into())).is_ok(),
            20 => app.set_clef_from(part, staff, bar, [Clef::Bass, Clef::Treble][random(2)].clone()).is_ok(),
            21 => app.set_key_from(bar, random(9) as i8 - 4).is_ok(),
            22 => app.delete_measure(0, 0, bar).is_ok(),
            23 => {
                let mut score = app.score().clone();
                let words = tempo::Gradual::new("ritardando", random(30) as f64 + 1.0).text("rit.", 0.0);
                score.parts[0].staves[0].measures[bar].texts.push(words);
                *app = AppScore::new_with_score(score);
                true
            }
            _ => app.undo().is_ok(),
        };
        format!("{kind} at {at:?} to {far:?}: {done}")
    }

    /// Keeps a sheet through `count` edits, and compares it with one drawn from scratch after
    /// each. Returns how many lines were drawn of how many.
    fn stays_right(name: &str, app: &mut AppScore, count: usize, seed: u64) -> (usize, usize) {
        let mut state = seed;
        let mut random = |below: usize| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize % below
        };
        let mut kept = Sheet::default();
        drawings(&mut kept, app.score());
        let (mut drawn, mut all) = (0, 0);
        for i in 0..count {
            let what = edit(app, &mut random);
            let mut fresh = Sheet::default();
            drawings(&mut kept, app.score());
            drawings(&mut fresh, app.score());
            assert_eq!(kept.lines().count(), fresh.lines().count(), "{name} {i}: {what}");
            for (row, (a, b)) in kept.lines().zip(fresh.lines()).enumerate() {
                let (a, b) = (format!("{a:?}"), format!("{b:?}"));
                if a != b {
                    let at = a.bytes().zip(b.bytes()).position(|(a, b)| a != b).unwrap_or(0);
                    let near = |s: &str| s.get(at.saturating_sub(300)..(at + 100).min(s.len())).unwrap_or("").to_string();
                    panic!("{name} {i}, line {row}: {what}\n{}\n{}", near(&a), near(&b));
                }
            }
            assert_eq!(kept.size(), fresh.size(), "{name} {i}: {what}");
            drawn += kept.drawn();
            all += fresh.lines().count();
        }
        (drawn, all)
    }

    #[test]
    fn an_edited_page_is_the_same_as_a_new_one() {
        for seed in 1..=3 {
            let (drawn, all) = stays_right("song", &mut song(), 40, seed);
            assert!(drawn < all, "{drawn} of {all}");
        }
    }

    #[test]
    fn moving_a_note_draws_only_the_lines_near_it() {
        use ruscore_core::{Duration, Note, Pitch, Step};
        let mut app = song();
        let at = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        app.overwrite_note_at(&at, Note::new(Pitch::new(Step::C, 5), Duration::Quarter)).unwrap();
        let mut sheet = Sheet::default();
        drawings(&mut sheet, app.score());
        let count = sheet.lines().count();
        assert_eq!(sheet.drawn(), count);
        drawings(&mut sheet, app.score());
        assert_eq!(sheet.drawn(), 0);
        app.transpose_notes(&[at], 1).unwrap();
        drawings(&mut sheet, app.score());
        assert!((1..=2).contains(&sheet.drawn()) && count > 3, "{} of {count}", sheet.drawn());
    }
}
