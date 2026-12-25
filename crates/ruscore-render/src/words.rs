//! The font of the lyrics: how wide words are in it, and where they were drawn.

use crate::svg::{walk, Element};
use crate::texts::drawn_area;
use crate::{find_attr_after, text_width, unescape_xml};
use ruscore_core::NoteAddr;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// Finds an installed font by its name: the bytes of its file, and which face in it.
pub type FontSource = fn(&str) -> Option<(Vec<u8>, u32)>;
type Font = Arc<(Vec<u8>, u32)>;

static SOURCE: OnceLock<FontSource> = OnceLock::new();

/// Say where fonts come from. Until then, words are measured by a rule of thumb.
pub fn set_font_source(source: FontSource) {
    let _ = SOURCE.set(source);
}

fn font(name: &str) -> Option<Font> {
    static FONTS: Mutex<Option<HashMap<String, Option<Font>>>> = Mutex::new(None);
    let source = SOURCE.get()?;
    let mut fonts = FONTS.lock().ok()?;
    let fonts = fonts.get_or_insert_default();
    fonts.entry(name.to_string()).or_insert_with(|| source(name).map(Arc::new)).clone()
}

/// The font `name`, if it is installed and has every letter of `text`.
pub(crate) fn font_for(name: &str, text: &str) -> Option<Font> {
    let font = font(name)?;
    let face = rustybuzz::ttf_parser::Face::parse(&font.0, font.1).ok()?;
    let has_all = text.chars().all(|c| c.is_whitespace() || face.glyph_index(c).is_some());
    has_all.then_some(font)
}

/// Width of `text`, `size` high, in the font of the lyrics.
pub(crate) fn width(text: &str, size: f32, name: Option<&str>) -> f32 {
    /// By font and text, for a size of 1.
    type Widths = HashMap<(String, String), Option<f32>>;
    static WIDTHS: Mutex<Option<Widths>> = Mutex::new(None);
    let measured = |name: &str| {
        let mut widths = WIDTHS.lock().ok()?;
        let key = (name.to_string(), text.to_string());
        *widths.get_or_insert_default().entry(key).or_insert_with(|| {
            let font = font_for(name, text)?;
            let face = rustybuzz::Face::from_slice(&font.0, font.1)?;
            let mut buffer = rustybuzz::UnicodeBuffer::new();
            buffer.push_str(text);
            buffer.guess_segment_properties();
            let shaped = rustybuzz::shape(&face, &[], buffer);
            let units: i32 = shaped.glyph_positions().iter().map(|p| p.x_advance).sum();
            Some(units as f32 / face.units_per_em().max(1) as f32)
        })
    };
    match name.filter(|_| SOURCE.get().is_some()).and_then(measured) {
        Some(em) => em * size,
        None => text_width(text, size),
    }
}

fn is_lyric(e: &Element) -> bool {
    e.has_class("acorde-lyric") || e.has_class("acorde-lyric-verse")
}

/// Print the lyrics in the font `name`. The renderer has them in the usual serif one, which also
/// stands in where the font is not installed.
pub(crate) fn set_font(svg: &str, name: Option<&str>) -> String {
    let Some(name) = name else { return svg.to_owned() };
    // Inside an attribute, and quoted there, as names may have spaces and digits.
    let plain: String = name.chars().filter(|c| !matches!(c, '\'' | '"' | '\\' | '<' | '>')).collect();
    let family = format!("font-family=\"'{}', serif\"", plain.replace('&', "&amp;"));
    let mut out = String::with_capacity(svg.len());
    let mut done = 0;
    walk(svg, |e, _| {
        if e.tag != "text" || !is_lyric(e) {
            return;
        }
        let whole = &svg[e.span.clone()];
        out.push_str(&svg[done..e.span.start]);
        done = e.span.end;
        let tag = whole.split('>').next().unwrap_or_default();
        match crate::shape_text_to_path(tag, e.text, Some(name)) {
            Some(path) => out.push_str(&path),
            None => out.push_str(&whole.replacen("font-family=\"serif\"", &family, 1)),
        }
    });
    out.push_str(&svg[done..]);
    out
}

/// Which word a `<text>` is, to be kept when it is drawn in another way.
pub(crate) fn mark(tag: &str) -> String {
    let word = find_attr_after(tag, "<text", "data-lyric=\"");
    word.map(|word| format!(r#" data-lyric="{word}""#)).unwrap_or_default()
}

/// The box of one drawn word of the lyrics.
#[derive(Debug, Clone, PartialEq)]
pub struct LyricBounds {
    pub addr: NoteAddr,
    pub verse: u8,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Find every word of the lyrics on a page.
pub fn lyric_bounds(svg: &str, space: f32) -> Vec<LyricBounds> {
    let mut out = Vec::new();
    walk(svg, |e, _| {
        let Some(word) = e.attr("data-lyric") else { return };
        let numbers: Option<Vec<usize>> = word.split(':').map(|n| n.parse().ok()).collect();
        let Some(&[part, staff, measure, voice, note, verse]) = numbers.as_deref() else { return };
        let Some(mut area) = drawn_area(e, space) else { return };
        if let Some((name, size)) = e.attr("font-family")
            .and_then(|names| names.strip_prefix('\'')?.split('\'').next())
            .zip(e.attr("font-size").and_then(|size| size.parse::<f32>().ok()))
        {
            let text = unescape_xml(e.text.trim());
            let half = width(&text, size, Some(&unescape_xml(name))) * e.place.scale / 2.0;
            let middle = (area.left + area.right) / 2.0;
            (area.left, area.right) = (middle - half, middle + half);
        }
        out.push(LyricBounds {
            addr: NoteAddr { part, staff, measure, voice, note },
            verse: u8::try_from(verse).unwrap_or(1),
            x: area.left,
            y: area.top,
            width: area.right - area.left,
            height: area.bottom - area.top,
        });
    });
    out
}
