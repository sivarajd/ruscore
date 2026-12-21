//! Finishing touches for tablature the SVG renderer leaves rough.
//!
//! The renderer draws fret numbers very small, spreads the notes of a chord sideways, and runs
//! stems through the staff. Here frets are stacked and enlarged, and rhythm is drawn as beamed
//! stems outside the staff.

use crate::{find_attr_after, DEFAULT_SMUFL_FONT};
use ruscore_core::{
    BeamState, Duration, Note, NoteAddr, Score, Staff, TablatureRhythmDisplay,
};
use std::collections::BTreeMap;
use std::fmt::Write;

/// Fret number size and baseline drop below the string, in staff spaces.
const FRET_SIZE: f32 = 1.25;
const FRET_DROP: f32 = 0.45;
/// How far below a string the renderer itself puts the baseline.
const RENDERER_DROP: f32 = 0.38;
const FRET: &str = r#"<text class="acorde-tab-fret""#;
const MISSING: &str = r#"<text class="acorde-tab-missing""#;

/// Where a tab note was drawn: its centre, and the outer lines of its staff.
#[derive(Clone, Copy)]
struct Spot {
    x: f32,
    top: f32,
    bottom: f32,
}

/// Rework every tab staff of a rendered page. `space` is the distance between lines.
pub(crate) fn engrave_tablature(svg: &str, score: &Score, space: f32) -> String {
    let has_tab = |s: &Staff| s.tablature.is_some();
    if !score.parts.iter().flat_map(|p| &p.staves).any(has_tab) {
        return svg.to_string();
    }
    let mut out = String::with_capacity(svg.len());
    let mut spots: BTreeMap<(usize, usize, usize, usize, usize), Spot> = BTreeMap::new();
    let mut rest = svg;
    // Marks drawn between two notes belong to the staff of the first one.
    let mut current: Option<(Spot, bool)> = None;
    const ADDRESS: &str = "data-note-addr=\"";
    while let Some(found) = rest.find(ADDRESS) {
        let after = found + ADDRESS.len();
        let Some(body_start) = rest[after..].find('>').map(|i| after + i + 1) else {
            break;
        };
        let address = rest[after..].split('"').next().and_then(parse_address);
        out.push_str(&move_marks(&rest[..found], current, space));
        out.push_str(&rest[found..body_start]);
        rest = &rest[body_start..];
        let Some(addr) = address else { continue };
        let staff = &score.parts[addr.part].staves[addr.staff];
        let Some(tab) = staff.tablature.as_ref() else {
            current = None;
            continue;
        };
        let body_len = group_body_len(rest);
        let body = &rest[..body_len];
        rest = &rest[body_len..];
        let is_rest = note_at(staff, &addr).is_some_and(|n| n.is_rest);
        let shows_rhythm = shows_rhythm(staff);
        if is_rest {
            // The notation staff already shows the rests of a linked pair.
            if shows_rhythm {
                out.push_str(body);
            }
            continue;
        }
        let (body, spot) = stack_frets(body, tab.lines, space);
        out.push_str(&without_renderer_stems(&body));
        current = spot.map(|spot| (spot, shows_rhythm)).or(current);
        if let Some(spot) = spot.filter(|_| shows_rhythm) {
            let key = (addr.part, addr.staff, addr.measure, addr.voice, addr.note);
            spots.insert(key, spot);
        }
    }
    out.push_str(&move_marks(rest, current, space));

    let mut rhythm = String::new();
    for (p, part) in score.parts.iter().enumerate() {
        for (s, staff) in part.staves.iter().enumerate() {
            if !has_tab(staff) || !shows_rhythm(staff) {
                continue;
            }
            for (m, measure) in staff.measures.iter().enumerate() {
                let sounding = |v: &Vec<Note>| v.iter().any(|n| !n.is_rest);
                let voices = measure.voices.iter().filter(|v| sounding(v)).count();
                let beat = beat_length(score, staff, m);
                for (v, voice) in measure.voices.iter().enumerate() {
                    let spot = |n: usize| spots.get(&(p, s, m, v, n)).copied();
                    // With several voices the first one points up, clear of the others.
                    let up = voices > 1 && v == 0;
                    draw_rhythm(&mut rhythm, voice, &spot, beat, up, space);
                }
            }
        }
    }
    if let (false, Some(end)) = (rhythm.is_empty(), out.rfind("</svg>")) {
        out.insert_str(end, &format!(r#"<g class="ruscore-tab-rhythm">{rhythm}</g>"#));
    }
    out
}

/// Clear the marks after a tab note out of the way of strings and stems.
fn move_marks(svg: &str, staff: Option<(Spot, bool)>, space: f32) -> String {
    let Some((spot, shows_rhythm)) = staff else {
        return svg.to_string();
    };
    // Tuplet numbers are drawn with the stems instead.
    let mut out = svg.to_string();
    for class in ["acorde-tuplet-number", "acorde-tuplet-bracket"] {
        let open = format!(r#"<g class="{class}">"#);
        while let Some(start) = out.find(&open) {
            let body = start + open.len();
            let end = body + group_body_len(&out[body..]) + "</g>".len();
            out.replace_range(start..end.min(out.len()), "");
        }
    }
    if shows_rhythm {
        out = out.replace(
            r#"<g class="acorde-dynamic""#,
            &format!(
                r#"<g transform="translate(0 {:.2})" class="acorde-dynamic""#,
                3.2 * space
            ),
        );
    }
    const MARK: &str = r#"<text class="acorde-articulation"#;
    let mut pos = 0;
    while let Some(start) = out[pos..].find(MARK).map(|i| pos + i) {
        pos = start + MARK.len();
        if let Some(y) = number(&out[start..], "y") {
            let shift = spot.top - 1.1 * space - y;
            let transform = format!(r#"<text transform="translate(0 {shift:.2})""#);
            out.replace_range(start..start + "<text".len(), &transform);
            pos += transform.len();
        }
    }
    out
}

fn shows_rhythm(staff: &Staff) -> bool {
    staff.presentation.tablature_rhythm_display == TablatureRhythmDisplay::Stems
}

fn parse_address(text: &str) -> Option<NoteAddr> {
    let mut numbers = text.split(':').map(|n| n.parse::<usize>());
    let mut next = || numbers.next()?.ok();
    Some(NoteAddr {
        part: next()?,
        staff: next()?,
        measure: next()?,
        voice: next()?,
        note: next()?,
    })
}

fn note_at<'a>(staff: &'a Staff, addr: &NoteAddr) -> Option<&'a Note> {
    let measure = staff.measures.get(addr.measure)?;
    measure.voices.get(addr.voice)?.get(addr.note)
}

/// Length of a group's content, up to its closing `</g>`.
fn group_body_len(content: &str) -> usize {
    let mut depth = 1;
    let mut pos = 0;
    while let Some(i) = content[pos..].find('<') {
        let tag = &content[pos + i..];
        if tag.starts_with("</g>") {
            depth -= 1;
            if depth == 0 {
                return pos + i;
            }
        } else if tag.starts_with("<g ") || tag.starts_with("<g>") {
            depth += 1;
        }
        pos += i + 1;
    }
    content.len()
}

fn number(tag: &str, name: &str) -> Option<f32> {
    find_attr_after(tag, "<", &format!(" {name}=\""))?.parse().ok()
}

/// Put all fret numbers of a chord at the note's centre and enlarge them.
fn stack_frets(body: &str, lines: u8, space: f32) -> (String, Option<Spot>) {
    struct Fret<'a> {
        range: std::ops::Range<usize>,
        x: f32,
        line_y: f32,
        string: f32,
        label: &'a str,
    }
    let mut frets = Vec::new();
    let mut pos = 0;
    while let Some(start) = body[pos..].find(FRET).map(|i| pos + i) {
        let Some(end) = body[start..].find("</text>").map(|i| start + i + 7) else {
            break;
        };
        pos = end;
        let element = &body[start..end];
        let label = element.split('>').nth(1).and_then(|t| t.split('<').next());
        if let (Some(x), Some(y), Some(string), Some(label)) = (
            number(element, "x"),
            number(element, "y"),
            number(element, "data-string"),
            label,
        ) {
            frets.push(Fret {
                range: start..end,
                x,
                line_y: y - RENDERER_DROP * space,
                string,
                label,
            });
        }
    }
    let height = f32::from(lines.saturating_sub(1)) * space;
    let (Some(first), Some(last)) = (frets.first(), frets.last()) else {
        // An unplayable note is marked "?" on the top line.
        let spot = body.find(MISSING).and_then(|i| {
            let top = number(&body[i..], "y")? - RENDERER_DROP * space;
            Some(Spot {
                x: number(&body[i..], "x")?,
                top,
                bottom: top + height,
            })
        });
        let marked = body.replace(
            MISSING,
            &format!(
                r#"<text transform="translate({x:.2} {y:.2}) scale(1.6) translate(-{x:.2} -{y:.2})" fill="firebrick" class="acorde-tab-missing""#,
                x = spot.map_or(0.0, |s| s.x),
                y = spot.map_or(0.0, |s| s.top),
            ),
        );
        return (marked, spot);
    };
    // Numbers were laid out left to right around the centre, each as wide as its digits.
    let half_width = |f: &Fret| 0.24 * f.label.len() as f32 * space;
    let x = (first.x - half_width(first) + last.x + half_width(last)) / 2.0;
    let bottom = first.line_y + (f32::from(lines) - first.string) * space;

    let mut out = String::with_capacity(body.len());
    let mut pos = 0;
    for fret in &frets {
        out.push_str(&body[pos..fret.range.start]);
        // The box hides the string behind the number.
        let width = (0.7 * fret.label.len() as f32 + 0.2) * space;
        let _ = write!(
            out,
            r#"<rect x="{:.2}" y="{:.2}" width="{width:.2}" height="{:.2}" fill="white"/>{FRET} x="{x:.2}" y="{:.2}" text-anchor="middle" font-family="sans-serif" font-size="{:.2}" data-string="{}">{}</text>"#,
            x - width / 2.0,
            fret.line_y - 0.48 * space,
            0.96 * space,
            fret.line_y + FRET_DROP * space,
            FRET_SIZE * space,
            fret.string,
            fret.label,
        );
        pos = fret.range.end;
    }
    out.push_str(&body[pos..]);
    let spot = Spot {
        x,
        top: bottom - height,
        bottom,
    };
    (out, Some(spot))
}

fn without_renderer_stems(body: &str) -> String {
    let mut out = body.to_string();
    for (open, close) in [
        (r#"<line class="acorde-tab-rhythm-stem""#, "/>"),
        (r#"<g class="acorde-tab-rhythm-flag">"#, "</g>"),
    ] {
        while let Some(start) = out.find(open) {
            let Some(end) = out[start..].find(close).map(|i| start + i + close.len()) else {
                break;
            };
            out.replace_range(start..end, "");
        }
    }
    out
}

/// Quarter notes per beamed group.
fn beat_length(score: &Score, staff: &Staff, measure: usize) -> f64 {
    let meter = staff.meter_at(measure, &score.settings.time_signature);
    let unit = 4.0 / f64::from(meter.denominator.max(1));
    if meter.denominator >= 8 && meter.numerator.is_multiple_of(3) {
        3.0 * unit
    } else {
        unit.max(1.0)
    }
}

/// Number of flags or beams, or `None` for notes without a stem.
fn flag_count(duration: &Duration) -> Option<usize> {
    match duration {
        Duration::Half | Duration::Quarter => Some(0),
        Duration::Eighth => Some(1),
        Duration::Sixteenth => Some(2),
        Duration::ThirtySecond => Some(3),
        Duration::SixtyFourth => Some(4),
        Duration::HundredTwentyEighth => Some(5),
        _ => None,
    }
}

fn draw_rhythm(
    out: &mut String,
    voice: &[Note],
    spot: &dyn Fn(usize) -> Option<Spot>,
    beat: f64,
    up: bool,
    space: f32,
) {
    // Notes that share a beam: neighbours shorter than a quarter within one beat.
    let mut group: Vec<(Spot, usize)> = Vec::new();
    let mut group_beat = -1;
    let mut start = 0.0;
    for (n, note) in voice.iter().enumerate() {
        let this_beat = ((start + 1e-6) / beat).floor() as i64;
        start += note.beats();
        let flags = flag_count(&note.duration).filter(|_| !note.is_rest && !note.is_grace);
        let at = spot(n);
        let (Some(flags), Some(at)) = (flags, at) else {
            draw_group(out, &mut group, up, space);
            continue;
        };
        let alone = flags == 0 || note.explicit_unbeamed;
        let breaks = matches!(note.beam, BeamState::Begin | BeamState::BeginEnd);
        if alone || breaks || this_beat != group_beat {
            draw_group(out, &mut group, up, space);
        }
        group_beat = this_beat;
        if alone {
            let short = note.duration == Duration::Half;
            draw_stem(out, at, short, up, space);
            if flags > 0 {
                draw_flag(out, at, flags, up, space);
            }
        } else {
            draw_stem(out, at, false, up, space);
            group.push((at, flags));
        }
        for dot in 0..note.dot_count {
            let x = at.x + (0.7 + 0.5 * f32::from(dot)) * space;
            let _ = write!(
                out,
                r#"<circle cx="{x:.2}" cy="{:.2}" r="{:.2}" fill="black"/>"#,
                stem_ends(at, true, up, space).0,
                0.18 * space
            );
        }
    }
    draw_group(out, &mut group, up, space);
    draw_tuplet_numbers(out, voice, spot, up, space);
}

fn draw_tuplet_numbers(
    out: &mut String,
    voice: &[Note],
    spot: &dyn Fn(usize) -> Option<Spot>,
    up: bool,
    space: f32,
) {
    let mut drawn: Vec<Spot> = Vec::new();
    let mut length = 0.0;
    let mut unit = f64::INFINITY;
    for (n, note) in voice.iter().enumerate() {
        let Some(tuplet) = note.tuplet.as_ref().filter(|t| t.normal_notes > 0) else {
            (length, unit) = (0.0, f64::INFINITY);
            drawn.clear();
            continue;
        };
        let normal = f64::from(tuplet.normal_notes);
        length += note.beats();
        unit = unit.min(note.beats() * f64::from(tuplet.actual_notes) / normal);
        drawn.extend(spot(n));
        if length + 1e-6 < normal * unit {
            continue;
        }
        if let (Some(first), Some(last)) = (drawn.first(), drawn.last()) {
            let far = stem_ends(*first, false, up, space).1;
            let y = if up { far - 0.6 * space } else { far + 1.5 * space };
            let _ = write!(
                out,
                r#"<text x="{:.2}" y="{y:.2}" text-anchor="middle" font-family="serif" font-style="italic" font-size="{:.2}">{}</text>"#,
                (first.x + last.x) / 2.0,
                1.4 * space,
                tuplet.actual_notes
            );
        }
        (length, unit) = (0.0, f64::INFINITY);
        drawn.clear();
    }
}

/// Near and far end of a stem. Half notes get a short one, set apart from the staff.
fn stem_ends(at: Spot, short: bool, up: bool, space: f32) -> (f32, f32) {
    let near = if short { 2.1 } else { 1.0 } * space;
    let far = 3.3 * space;
    if up {
        (at.top - near, at.top - far)
    } else {
        (at.bottom + near, at.bottom + far)
    }
}

fn draw_stem(out: &mut String, at: Spot, short: bool, up: bool, space: f32) {
    let (near, far) = stem_ends(at, short, up, space);
    let _ = write!(
        out,
        r#"<line x1="{x:.2}" y1="{near:.2}" x2="{x:.2}" y2="{far:.2}" stroke="black" stroke-width="{:.2}"/>"#,
        0.12 * space,
        x = at.x
    );
}

fn draw_flag(out: &mut String, at: Spot, flags: usize, up: bool, space: f32) {
    let code = 0xE240 + 2 * (flags as u32 - 1) + u32::from(!up);
    let _ = write!(
        out,
        r#"<text x="{:.2}" y="{:.2}" font-family="{DEFAULT_SMUFL_FONT}" font-size="{:.2}">&#x{code:X};</text>"#,
        at.x - 0.06 * space,
        stem_ends(at, false, up, space).1,
        4.0 * space
    );
}

/// Join collected notes with beams, or give a single one its flag.
fn draw_group(out: &mut String, group: &mut Vec<(Spot, usize)>, up: bool, space: f32) {
    let notes = std::mem::take(group);
    if let [(at, flags)] = notes[..] {
        draw_flag(out, at, flags, up, space);
        return;
    }
    let Some((first, _)) = notes.first() else {
        return;
    };
    let far = stem_ends(*first, false, up, space).1;
    let toward_staff = if up { 1.0 } else { -1.0 };
    let most = notes.iter().map(|(_, flags)| *flags).max().unwrap_or(0);
    for level in 0..most {
        let y = far + toward_staff * 0.75 * level as f32 * space;
        let mut beam = |from: f32, to: f32| {
            let _ = write!(
                out,
                r#"<line x1="{from:.2}" y1="{y:.2}" x2="{to:.2}" y2="{y:.2}" stroke="black" stroke-width="{:.2}"/>"#,
                0.5 * space
            );
        };
        let mut i = 0;
        while i < notes.len() {
            let run = notes[i..].iter().take_while(|(_, f)| *f > level).count();
            if run > 1 {
                beam(notes[i].0.x, notes[i + run - 1].0.x);
            } else if run == 1 {
                // A lone short note gets a stub pointing into the group.
                let inward = if i > 0 { -0.9 } else { 0.9 } * space;
                beam(notes[i].0.x, notes[i].0.x + inward);
            }
            i += run.max(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{compute_layout_for_score, render_svg_with_layout_config, sheet_config_with_bars};
    use ruscore_core::instruments::preset;
    use ruscore_core::setup::{InstrumentChoice, ScoreSetup};
    use ruscore_core::tab::TabLayout;
    use ruscore_core::{engraved_score, AppScore, Pitch};

    fn page(layout: TabLayout) -> String {
        let mut guitar = InstrumentChoice::new(preset("acoustic-guitar").unwrap());
        guitar.tab.as_mut().unwrap().layout = layout;
        let setup = ScoreSetup {
            instruments: vec![guitar],
            bars: 1,
            ..Default::default()
        };
        let mut app = AppScore::new_with_score(setup.build().unwrap());
        let at = |note| NoteAddr {
            part: 0,
            staff: 0,
            measure: 0,
            voice: 0,
            note,
        };
        let chord = |midi: &[u8]| {
            let mut note = Note::new(Pitch::from_midi(midi[0], false), Duration::Eighth);
            note.pitches = midi.iter().map(|m| Pitch::from_midi(*m, false)).collect();
            note
        };
        // E2 with E4, then B3, then a note below the lowest string.
        for (i, midi) in [&[40, 64][..], &[59], &[30]].iter().enumerate() {
            app.overwrite_note_at(&at(i), chord(midi)).unwrap();
        }
        let score = engraved_score(app.score());
        let config = sheet_config_with_bars(1);
        let layout = compute_layout_for_score(&score, &Default::default());
        render_svg_with_layout_config(&score, &layout, &config).unwrap()
    }

    #[test]
    fn chords_stack_on_their_strings() {
        let svg = page(TabLayout::Tab);
        let frets: Vec<(f32, f32, f32)> = svg
            .match_indices(FRET)
            .map(|(i, _)| {
                let read = |name| number(&svg[i..], name).unwrap();
                (read("data-string"), read("x"), read("y"))
            })
            .collect();
        let find = |string: f32| *frets.iter().find(|f| f.0 == string).unwrap();
        let (high, low, next) = (find(1.0), find(6.0), find(2.0));
        assert_eq!(frets.len(), 3);
        assert_eq!(high.1, low.1);
        // The lowest string is the bottom line, five spaces below the highest.
        assert!((low.2 - high.2 - 5.0 * (next.2 - high.2)).abs() < 0.1, "{frets:?}");
        assert!(low.2 > high.2);
        assert!(svg.contains(r#"fill="firebrick" class="acorde-tab-missing""#));
    }

    #[test]
    fn rhythm_is_drawn_only_without_a_notation_staff() {
        let rhythm = r#"class="ruscore-tab-rhythm""#;
        assert!(page(TabLayout::Tab).contains(rhythm));
        let linked = page(TabLayout::Both);
        assert!(!linked.contains(rhythm));
        assert!(!linked.contains("acorde-tab-rhythm-stem"));
        assert!(linked.contains(FRET));
        assert!(!page(TabLayout::Notation).contains(FRET));
    }
}
