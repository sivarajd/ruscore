mod rows;
mod signatures;
mod svg;
mod tab;
mod texts;
mod voices;

pub use acorde_render_svg::*;
pub use rows::{only_systems, systems, System};
pub use signatures::{signature_bounds, SignatureBounds};

use ruscore_core::Score;
use ruscore_layout::{compute_layout, LayoutConfig, LayoutResult};

/// Default SMuFL engraving font family (MuseScore 4's Leland, SIL OFL 1.1).
pub const DEFAULT_SMUFL_FONT: &str = "Leland";

/// Extra left clearance (in staff spaces) applied to SMuFL clefs, key signatures,
/// and time signatures so Leland's wider glyphs have clean breathing room before the first note.
const SMUFL_CLEF_SHIFT_SPACES: f32 = 2.0;

/// Default MuseScore-proportioned SVG rendering options.
pub fn default_sheet_options() -> SvgRenderOptions {
    SvgRenderOptions {
        width: 1000.0,
        staff_size: 8.5,
        measures_per_system: 4,
        interactive: true,
    }
}

/// Default SVG rendering configuration using the Leland SMuFL music font
/// and automatic beat-aware beaming for unmarked short-note runs.
pub fn default_sheet_config() -> SvgRenderConfig {
    sheet_config_with_bars(4)
}

/// Sheet rendering configuration with a custom `measures_per_system` (`1..=16`).
pub fn sheet_config_with_bars(bars_per_line: usize) -> SvgRenderConfig {
    let mut opts = default_sheet_options();
    opts.measures_per_system = bars_per_line.clamp(1, 16);
    SvgRenderConfig::new(opts)
        .with_smufl_font(DEFAULT_SMUFL_FONT)
        .with_auto_beams()
}

/// Render a score to an SVG string, computing layout first.
pub fn render_svg(score: &Score) -> Result<String, acorde_render_svg::RenderError> {
    acorde_render_svg::render_svg(score, &default_sheet_options())
}

/// Render a score to SVG using a precomputed layout result.
pub fn render_svg_with_layout(
    score: &Score,
    layout: &LayoutResult,
) -> Result<String, acorde_render_svg::RenderError> {
    acorde_render_svg::render_svg_with_layout(score, layout, &default_sheet_options())
}

/// Render a score to SVG using a precomputed layout result and explicit options.
pub fn render_svg_with_layout_options(
    score: &Score,
    layout: &LayoutResult,
    options: &SvgRenderOptions,
) -> Result<String, acorde_render_svg::RenderError> {
    acorde_render_svg::render_svg_with_layout(score, layout, options)
}

/// Render a score to SVG using a precomputed layout result and explicit `SvgRenderConfig`.
///
/// When using a SMuFL font, shifts clefs and staff left edges slightly left so
/// the wider engraved clef never crowds the time signature or first note.
pub fn render_svg_with_layout_config(
    score: &Score,
    layout: &LayoutResult,
    config: &SvgRenderConfig,
) -> Result<String, acorde_render_svg::RenderError> {
    Ok(engrave(&voices::align(score, layout, config), layout, config)?.0)
}

/// Render a page together with its size and hit-test bounds.
pub fn render_page(
    score: &Score,
    layout: &LayoutResult,
    config: &SvgRenderConfig,
) -> Result<(String, RenderMetadata), RenderError> {
    let score = &*voices::align(score, layout, config);
    let (svg, shifts) = engrave(score, layout, config)?;
    let mut metadata = acorde_render_svg::render_svg_metadata_with_config(score, layout, config)?;
    let rows = rows::Rows::read(&svg);
    let shift = |measure| rows.of_measure(measure).and_then(|r| shifts.get(r)).copied().unwrap_or(0.0);
    for bound in &mut metadata.address_bounds {
        bound.y += shift(bound.measure);
    }
    metadata.height += shifts.last().copied().unwrap_or(0.0);
    Ok((svg, metadata))
}

/// The finished page and how far down each of its systems was moved to make room for marks.
fn engrave(
    score: &Score,
    layout: &LayoutResult,
    config: &SvgRenderConfig,
) -> Result<(String, Vec<f32>), RenderError> {
    let svg = acorde_render_svg::render_svg_with_layout_config(score, layout, config)?;
    let space = config.options().staff_size;
    let svg = enlarge_metronome_marks(&svg);
    let svg = tab::engrave_tablature(&svg, score, space);
    let svg = texts::lower_lyrics(&svg, space);
    let svg = texts::place_words(&svg, score, space);
    let (svg, shifts) = rows::spread(&svg, space);
    if matches!(config.glyph_source(), SvgGlyphSource::Smufl { .. }) {
        let svg = join_clef_octaves(&svg);
        let shifted = shift_smufl_clefs_left(&svg, config.options().staff_size);
        Ok((apply_unicode_text_fonts(&shifted), shifts))
    } else {
        Ok((apply_unicode_text_fonts(&svg), shifts))
    }
}

/// Scale tempo marks up to a readable size. The renderer draws them at the size of a
/// notehead; each group carries its printed box, so it can grow in place from the lower left.
fn enlarge_metronome_marks(svg: &str) -> String {
    const MARKER: &str = r#"<g class="acorde-metronome""#;
    const SCALE: f32 = 2.6;
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(start) = rest.find(MARKER) {
        let after = start + MARKER.len();
        let tag = &rest[start..start + rest[start..].find('>').unwrap_or(0)];
        let edge = |name: &str| -> Option<f32> {
            find_attr_after(tag, MARKER, &format!("data-print-{name}=\""))?.parse().ok()
        };
        out.push_str(&rest[..after]);
        if let (Some(left), Some(top), Some(bottom)) = (edge("left"), edge("top"), edge("bottom")) {
            // The box spans 1.12 font sizes above the baseline and 0.3 below it.
            let baseline = bottom - 0.3 * (bottom - top) / 1.42;
            out.push_str(&format!(
                r#" transform="translate({:.2} {:.2}) scale({SCALE})""#,
                left * (1.0 - SCALE),
                baseline * (1.0 - SCALE),
            ));
        }
        rest = &rest[after..];
    }
    out.push_str(rest);
    out
}

/// Get render metadata (dimensions + hit-test bounds) for a score.
pub fn render_svg_metadata(
    score: &Score,
    layout: &LayoutResult,
) -> Result<acorde_render_svg::RenderMetadata, acorde_render_svg::RenderError> {
    acorde_render_svg::render_svg_metadata(score, layout, &default_sheet_options())
}

/// Get render metadata using explicit options.
pub fn render_svg_metadata_with_options(
    score: &Score,
    layout: &LayoutResult,
    options: &SvgRenderOptions,
) -> Result<acorde_render_svg::RenderMetadata, acorde_render_svg::RenderError> {
    acorde_render_svg::render_svg_metadata(score, layout, options)
}

/// Get render metadata using explicit `SvgRenderConfig` (e.g. SMuFL).
pub fn render_svg_metadata_with_config(
    score: &Score,
    layout: &LayoutResult,
    config: &SvgRenderConfig,
) -> Result<acorde_render_svg::RenderMetadata, acorde_render_svg::RenderError> {
    Ok(render_page(score, layout, config)?.1)
}

/// Compute layout for a score.
pub fn compute_layout_for_score(score: &Score, config: &LayoutConfig) -> LayoutResult {
    compute_layout(score, config)
}

/// Use the music font's own clefs with an 8. The renderer sets a loose text 8 beside the plain
/// clef, some way off.
fn join_clef_octaves(svg: &str) -> String {
    const EIGHT: &str = r#"<text class="acorde-clef-octave""#;
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(start) = rest.find(EIGHT) {
        let end = rest[start..].find("</text>").map_or(rest.len(), |i| start + i + "</text>".len());
        out.push_str(&rest[..start]);
        let height = |tag: &str| find_attr_after(tag, "<text", " y=\"")?.parse::<f32>().ok();
        let joined = out.rfind("<text").and_then(|clef| {
            let above = height(&rest[start..end])? < height(&out[clef..])?;
            let (plain, whole) = match (out[clef..].contains("&#xE050;"), above) {
                (true, true) => ("&#xE050;", "&#xE053;"),
                (true, false) => ("&#xE050;", "&#xE052;"),
                (false, true) => ("&#xE062;", "&#xE065;"),
                (false, false) => ("&#xE062;", "&#xE064;"),
            };
            let glyph = out[clef..].contains(plain).then(|| out[clef..].replace(plain, whole))?;
            out.truncate(clef);
            out.push_str(&glyph);
            Some(())
        });
        if joined.is_none() {
            out.push_str(&rest[start..end]);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Shift SMuFL clefs, staff left endpoints, opening barlines, and system measure numbers
/// slightly left to compensate for Leland's wider engraved clef without moving any notes
/// or `RenderMetadata::address_bounds`.
fn shift_smufl_clefs_left(svg: &str, staff_size: f32) -> String {
    let desired = SMUFL_CLEF_SHIFT_SPACES * staff_size;

    // Discover the leftmost staff-line x1 so we never shift past the SVG edge.
    let Some(base_x1) = find_attr_after(svg, "class=\"acorde-staff-line\"", "x1=\"")
        .and_then(|s| s.parse::<f32>().ok())
    else {
        return svg.to_string();
    };
    // Leave extra room on the left when a grand-staff brace/bracket is present so it never clips.
    let has_connector = svg.contains("acorde-staff-brace")
        || svg.contains("acorde-part-brace")
        || svg.contains("acorde-staff-bracket")
        || svg.contains("acorde-part-bracket");
    let min_left = if has_connector {
        (1.9 * staff_size).max(16.0)
    } else {
        4.0
    };
    let shift = desired.min((base_x1 - min_left).max(0.0));
    if shift <= 0.1 {
        return svg.to_string();
    }

    let mut out = svg.to_string();
    out = shift_attr_for_marker(&out, "class=\"acorde-staff-line\"", "x1=\"", -shift, Some(base_x1));
    out = shift_attr_for_marker(&out, "class=\"acorde-clef ", "x=\"", -shift, Some(base_x1));
    out = out.replace(
        "<g class=\"acorde-clef acorde-clef-tab\">",
        &format!("<g transform=\"translate(-{shift:.2}, 0)\" class=\"acorde-clef acorde-clef-tab\">"),
    );
    out = shift_attr_for_marker(&out, "class=\"acorde-measure-number\"", "x=\"", -shift, Some(base_x1));
    out = shift_vertical_opening_barlines(&out, base_x1, -shift);
    out = replace_and_shift_group_connectors(&out, base_x1 - shift, shift, staff_size);

    // Also shift opening key/time signatures left (by 60% of `shift`) so the first note
    // gets extra breathing room after the time signature without crowding the clef.
    let sig_shift = shift * 0.6;
    if sig_shift > 0.1 {
        out = shift_header_signatures(&out, sig_shift);
    }
    out
}

/// Shift the key and time signatures that open each system. Changes within a line stay put:
/// the renderer has already spaced them from their neighbours.
fn shift_header_signatures(svg: &str, shift: f32) -> String {
    let moved = format!("<g transform=\"translate(-{shift:.2}, 0)\" class=");
    let mut out = String::with_capacity(svg.len() + 256);
    let mut rest = svg;
    while let Some(start) = rest.find("<g class=\"acorde-staff-group\"") {
        let end = rows::group_end(rest, start);
        out.push_str(&rest[..start]);
        let header = &rest[start..end];
        let header = header.replace("<g class=\"acorde-key-sig\">", &format!("{moved}\"acorde-key-sig\">"));
        out.push_str(&header.replace("<g class=\"acorde-time-sig", &format!("{moved}\"acorde-time-sig")));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn find_attr_after<'a>(haystack: &'a str, marker: &str, attr_prefix: &str) -> Option<&'a str> {
    let m_idx = haystack.find(marker)?;
    let rest = &haystack[m_idx..];
    let a_idx = rest.find(attr_prefix)? + attr_prefix.len();
    let val_rest = &rest[a_idx..];
    let end = val_rest.find('"')?;
    Some(&val_rest[..end])
}

fn shift_attr_for_marker(
    svg: &str,
    marker: &str,
    attr_prefix: &str,
    delta: f32,
    only_near: Option<f32>,
) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut pos = 0;

    while let Some(rel_m) = svg[pos..].find(marker) {
        let m_start = pos + rel_m;
        let tag_end = svg[m_start..].find('>').map_or(svg.len(), |i| m_start + i);
        let tag = &svg[m_start..tag_end];
        if let Some(rel_a) = tag.find(attr_prefix) {
            let val_start = m_start + rel_a + attr_prefix.len();
            if let Some(rel_end) = svg[val_start..tag_end].find('"') {
                let val_end = val_start + rel_end;
                if let Ok(val) = svg[val_start..val_end].parse::<f32>() {
                    let should_shift = only_near.is_none_or(|target| (val - target).abs() < 0.5);
                    if should_shift {
                        out.push_str(&svg[pos..val_start]);
                        out.push_str(&format!("{:.2}", val + delta));
                        pos = val_end;
                        continue;
                    }
                }
            }
        }
        out.push_str(&svg[pos..tag_end]);
        pos = tag_end;
    }
    out.push_str(&svg[pos..]);
    out
}

fn shift_vertical_opening_barlines(svg: &str, base_x: f32, delta: f32) -> String {
    let marker = "<line ";
    let mut out = String::with_capacity(svg.len());
    let mut pos = 0;

    while let Some(rel) = svg[pos..].find(marker) {
        let start = pos + rel;
        let end = svg[start..].find('>').map_or(svg.len(), |i| start + i);
        let tag = &svg[start..end];
        if !tag.contains("acorde-staff-line") {
            let x1 = find_attr_after(tag, "<line ", "x1=\"").and_then(|s| s.parse::<f32>().ok());
            let x2 = find_attr_after(tag, "<line ", "x2=\"").and_then(|s| s.parse::<f32>().ok());
            if let (Some(v1), Some(v2)) = (x1, x2) {
                if (v1 - base_x).abs() < 0.5 && (v2 - base_x).abs() < 0.5 {
                    let shifted = format!("{:.2}", v1 + delta);
                    let mut new_tag = tag.replace(&format!("x1=\"{v1:.2}\""), &format!("x1=\"{shifted}\""));
                    new_tag = new_tag.replace(&format!("x2=\"{v2:.2}\""), &format!("x2=\"{shifted}\""));
                    out.push_str(&svg[pos..start]);
                    out.push_str(&new_tag);
                    pos = end;
                    continue;
                }
            }
        }
        out.push_str(&svg[pos..end]);
        pos = end;
    }
    out.push_str(&svg[pos..]);
    out
}

/// Replace `acorde-*-brace` stroked fallback paths with Leland's engraved SMuFL brace (`U+E000`)
/// positioned cleanly to the left of the shifted opening barline, and shift bracket/square/line
/// connectors left by the same offset.
fn replace_and_shift_group_connectors(
    svg: &str,
    barline_x: f32,
    shift: f32,
    staff_size: f32,
) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut pos = 0;

    while let Some(rel) = svg[pos..].find("<path ") {
        let start = pos + rel;
        let Some(rel_end) = svg[start..].find("/>") else {
            break;
        };
        let end = start + rel_end + 2;
        let tag = &svg[start..end];

        let is_brace = tag.contains("class=\"acorde-staff-brace\"")
            || tag.contains("class=\"acorde-part-brace\"");
        let is_other_connector = tag.contains("class=\"acorde-staff-bracket\"")
            || tag.contains("class=\"acorde-part-bracket\"")
            || tag.contains("class=\"acorde-staff-square\"")
            || tag.contains("class=\"acorde-part-square\"")
            || tag.contains("class=\"acorde-staff-line\"")
            || tag.contains("class=\"acorde-part-line\"");

        if is_brace {
            let class = if tag.contains("acorde-part-brace") {
                "acorde-part-brace"
            } else {
                "acorde-staff-brace"
            };
            if let Some((top, bottom)) = find_attr_after(tag, "<path ", "d=\"")
                .and_then(parse_brace_top_bottom)
            {
                let h = (bottom - top).max(staff_size * 4.0);
                let brace_right_x = barline_x - 0.35 * staff_size;
                out.push_str(&svg[pos..start]);
                out.push_str(&format!(
                    r#"<text class="{class}" x="{brace_right_x:.2}" y="{bottom:.2}" text-anchor="end" font-family="{DEFAULT_SMUFL_FONT}" font-size="{h:.2}" fill="black">&#xE000;</text>"#
                ));
                pos = end;
                continue;
            }
        } else if is_other_connector && !tag.contains("acorde-staff-line") {
            out.push_str(&svg[pos..start]);
            out.push_str(&format!(r#"<g transform="translate(-{shift:.2}, 0)">{tag}</g>"#));
            pos = end;
            continue;
        }

        out.push_str(&svg[pos..end]);
        pos = end;
    }
    out.push_str(&svg[pos..]);
    out
}

/// Extract `(top_y, bottom_y)` from `d="M x,top C ... x,bottom"`.
fn parse_brace_top_bottom(d: &str) -> Option<(f32, f32)> {
    let after_m = d.trim().strip_prefix('M')?.trim();
    let first_pair = after_m.split_whitespace().next()?;
    let (_, top_str) = first_pair.split_once(',')?;
    let last_pair = d.split_whitespace().last()?;
    let (_, bot_str) = last_pair.split_once(',')?;
    let top = top_str.parse::<f32>().ok()?;
    let bottom = bot_str.parse::<f32>().ok()?;
    if bottom > top {
        Some((top, bottom))
    } else {
        None
    }
}

/// Return a script-appropriate `font-family` list for `<text>` elements containing Indic scripts.
pub fn unicode_font_family_for(text: &str) -> Option<&'static str> {
    if text.chars().any(|c| ('\u{0B80}'..='\u{0BFF}').contains(&c)) {
        Some("Nirmala UI, Noto Sans Tamil, Latha, serif")
    } else if text.chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c)) {
        Some("Nirmala UI, Noto Sans Devanagari, Mangal, serif")
    } else if text.chars().any(|c| ('\u{0980}'..='\u{0D7F}').contains(&c)) {
        Some("Nirmala UI, Noto Sans, serif")
    } else {
        None
    }
}

fn contains_indic(text: &str) -> bool {
    text.chars().any(|c| ('\u{0900}'..='\u{0D7F}').contains(&c))
}

fn unescape_xml(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn load_indic_font_data() -> Option<&'static (Vec<u8>, u32)> {
    use std::sync::OnceLock;
    static FONT: OnceLock<Option<(Vec<u8>, u32)>> = OnceLock::new();
    FONT.get_or_init(|| {
        let candidates = [
            (r"C:\Windows\Fonts\Nirmala.ttc", 0u32),
            (r"C:\Windows\Fonts\Nirmala.ttf", 0u32),
            (r"C:\Windows\Fonts\latha.ttf", 0u32),
            ("/usr/share/fonts/truetype/noto/NotoSansTamil-Regular.ttf", 0u32),
            ("/usr/share/fonts/noto/NotoSansTamil-Regular.ttf", 0u32),
        ];
        for (path, face_index) in candidates {
            if let Ok(bytes) = std::fs::read(path) {
                return Some((bytes, face_index));
            }
        }
        None
    })
    .as_ref()
}

struct SvgPathBuilder {
    d: String,
    gx: f32,
    gy: f32,
    scale: f32,
}

impl rustybuzz::ttf_parser::OutlineBuilder for SvgPathBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        use std::fmt::Write;
        let _ = write!(self.d, "M{:.2} {:.2}", self.gx + x * self.scale, self.gy - y * self.scale);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        use std::fmt::Write;
        let _ = write!(self.d, "L{:.2} {:.2}", self.gx + x * self.scale, self.gy - y * self.scale);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        use std::fmt::Write;
        let _ = write!(
            self.d,
            "Q{:.2} {:.2} {:.2} {:.2}",
            self.gx + x1 * self.scale,
            self.gy - y1 * self.scale,
            self.gx + x * self.scale,
            self.gy - y * self.scale
        );
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        use std::fmt::Write;
        let _ = write!(
            self.d,
            "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
            self.gx + x1 * self.scale,
            self.gy - y1 * self.scale,
            self.gx + x2 * self.scale,
            self.gy - y2 * self.scale,
            self.gx + x * self.scale,
            self.gy - y * self.scale
        );
    }
    fn close(&mut self) {
        self.d.push('Z');
    }
}

/// Shape an Indic `<text>` element into an SVG `<path>` using `rustybuzz` directly,
/// bypassing `usvg 0.44`'s cluster-reordering bug that overlaps Tamil/Indic vowel signs.
pub fn shape_indic_text_to_path(tag: &str, raw_text: &str) -> Option<String> {
    let text = unescape_xml(raw_text);
    if !contains_indic(&text) {
        return None;
    }
    let (font_bytes, face_index) = load_indic_font_data()?;
    let face = rustybuzz::Face::from_slice(font_bytes, *face_index)?;

    let x: f32 = find_attr_after(tag, "<text", "x=\"")?.parse().ok()?;
    let y: f32 = find_attr_after(tag, "<text", "y=\"")?.parse().ok()?;
    let font_size: f32 = find_attr_after(tag, "<text", "font-size=\"")?.parse().ok()?;
    let anchor = find_attr_after(tag, "<text", "text-anchor=\"").unwrap_or("start");
    let fill = find_attr_after(tag, "<text", "fill=\"").unwrap_or("black");
    let class_attr = find_attr_after(tag, "<text", "class=\"")
        .map(|c| format!(r#" class="{c}""#))
        .unwrap_or_default();

    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(&text);
    buffer.guess_segment_properties();
    let output = rustybuzz::shape(&face, &[], buffer);
    let infos = output.glyph_infos();
    let positions = output.glyph_positions();

    let scale = font_size / face.units_per_em().max(1) as f32;
    let total_adv: i32 = positions.iter().map(|p| p.x_advance).sum();
    let total_w = total_adv as f32 * scale;
    let mut cur_x = match anchor {
        "middle" => x - total_w * 0.5,
        "end" => x - total_w,
        _ => x,
    };

    let mut builder = SvgPathBuilder {
        d: String::new(),
        gx: cur_x,
        gy: y,
        scale,
    };
    for (info, pos) in infos.iter().zip(positions.iter()) {
        builder.gx = cur_x + pos.x_offset as f32 * scale;
        builder.gy = y - pos.y_offset as f32 * scale;
        let gid = rustybuzz::ttf_parser::GlyphId(info.glyph_id as u16);
        let _ = face.outline_glyph(gid, &mut builder);
        cur_x += pos.x_advance as f32 * scale;
    }

    if builder.d.is_empty() {
        return None;
    }
    Some(format!(
        r#"<path{class_attr} d="{}" fill="{fill}"/>"#,
        builder.d
    ))
}

pub fn apply_unicode_text_fonts(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut pos = 0;

    while let Some(rel) = svg[pos..].find("<text ") {
        let start = pos + rel;
        let Some(rel_tag_end) = svg[start..].find('>') else {
            break;
        };
        let tag_end = start + rel_tag_end;
        let Some(rel_close) = svg[tag_end..].find("</text>") else {
            break;
        };
        let content_end = tag_end + rel_close;
        let end = content_end + "</text>".len();

        let tag = &svg[start..tag_end];
        let text = &svg[tag_end + 1..content_end];

        if let Some(path_svg) = shape_indic_text_to_path(tag, text) {
            out.push_str(&svg[pos..start]);
            out.push_str(&path_svg);
            pos = end;
            continue;
        }
        if tag.contains("font-family=\"serif\"") {
            if let Some(family) = unicode_font_family_for(text) {
                let new_tag = tag.replace(
                    "font-family=\"serif\"",
                    &format!("font-family=\"{family}\""),
                );
                out.push_str(&svg[pos..start]);
                out.push_str(&new_tag);
                out.push_str(&svg[tag_end..end]);
                pos = end;
                continue;
            }
        }
        out.push_str(&svg[pos..end]);
        pos = end;
    }
    out.push_str(&svg[pos..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::Score;

    #[test]
    fn piano_grand_staff_uses_smufl_brace_left_of_barline() {
        let score = Score::template(ruscore_core::ScoreTemplate::Piano);
        let config = default_sheet_config();
        let layout = compute_layout_for_score(
            &score,
            &LayoutConfig {
                measures_per_row: config.measures_per_system,
                ..Default::default()
            },
        );
        let svg = render_svg_with_layout_config(&score, &layout, &config).unwrap();
        assert!(
            svg.contains("&#xE000;") && svg.contains("class=\"acorde-staff-brace\""),
            "expected Leland SMuFL brace glyph in piano SVG"
        );
        let barline_x: f32 = find_attr_after(&svg, "class=\"acorde-staff-line\"", "x1=\"")
            .unwrap()
            .parse()
            .unwrap();
        let brace_x: f32 = find_attr_after(&svg, "class=\"acorde-staff-brace\"", "x=\"")
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            brace_x < barline_x,
            "expected brace right edge ({brace_x}) left of opening barline ({barline_x})"
        );
    }

    #[test]
    fn tempo_marks_grow_in_place() {
        let svg = r#"<svg><g class="acorde-metronome" data-print-left="100" data-print-right="120" data-print-top="38.8" data-print-bottom="53"><text/></g></svg>"#;
        let out = enlarge_metronome_marks(svg);
        assert!(
            out.contains(r#"transform="translate(-160.00 -80.00) scale(2.6)""#),
            "{out}"
        );
        assert!(out.ends_with("<text/></g></svg>"));
        assert_eq!(enlarge_metronome_marks("<svg></svg>"), "<svg></svg>");
    }

    #[test]
    fn smufl_clef_shift_adds_clearance_before_time_sig() {
        let score = Score::new("ClefSpace", 120, 4, 4, 0, 4);
        let config = default_sheet_config();
        let layout = compute_layout_for_score(
            &score,
            &LayoutConfig {
                measures_per_row: config.measures_per_system,
                ..Default::default()
            },
        );
        let raw = acorde_render_svg::render_svg_with_layout_config(&score, &layout, &config).unwrap();
        let adjusted = render_svg_with_layout_config(&score, &layout, &config).unwrap();

        let raw_clef_x: f32 = find_attr_after(&raw, "acorde-clef-treble", "x=\"")
            .unwrap()
            .parse()
            .unwrap();
        let adj_clef_x: f32 = find_attr_after(&adjusted, "acorde-clef-treble", "x=\"")
            .unwrap()
            .parse()
            .unwrap();
        let adj_time_x: f32 = find_attr_after(&adjusted, "acorde-digit", "x=\"")
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            raw_clef_x - adj_clef_x > 10.0,
            "expected clef shifted left > 10px, got {raw_clef_x} -> {adj_clef_x}"
        );
        assert!(
            adj_time_x - adj_clef_x > 38.0,
            "expected comfortable gap between clef and time signature"
        );
        assert!(
            adjusted.contains("transform=\"translate(-")
                && adjusted.contains("class=\"acorde-time-sig\""),
            "expected time signature shifted left to open clearance before first note"
        );
    }
}
