pub use acorde_render_svg::*;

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
    SvgRenderConfig::new(default_sheet_options())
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
    let svg = acorde_render_svg::render_svg_with_layout_config(score, layout, config)?;
    if matches!(config.glyph_source(), SvgGlyphSource::Smufl { .. }) {
        Ok(shift_smufl_clefs_left(&svg, config.options().staff_size))
    } else {
        Ok(svg)
    }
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
    acorde_render_svg::render_svg_metadata_with_config(score, layout, config)
}

/// Compute layout for a score.
pub fn compute_layout_for_score(score: &Score, config: &LayoutConfig) -> LayoutResult {
    compute_layout(score, config)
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
    let shift = desired.min((base_x1 - 4.0).max(0.0));
    if shift <= 0.1 {
        return svg.to_string();
    }

    let mut out = svg.to_string();
    out = shift_attr_for_marker(&out, "class=\"acorde-staff-line\"", "x1=\"", -shift, Some(base_x1));
    out = shift_attr_for_marker(&out, "class=\"acorde-clef ", "x=\"", -shift, Some(base_x1));
    out = shift_attr_for_marker(&out, "class=\"acorde-measure-number\"", "x=\"", -shift, Some(base_x1));
    out = shift_vertical_opening_barlines(&out, base_x1, -shift);

    // Also shift opening key/time signatures left (by 60% of `shift`) so the first note
    // gets extra breathing room after the time signature without crowding the clef.
    let sig_shift = shift * 0.6;
    if sig_shift > 0.1 {
        let tx = format!("translate(-{sig_shift:.2}, 0)");
        out = out.replace(
            "<g class=\"acorde-key-sig\">",
            &format!("<g transform=\"{tx}\" class=\"acorde-key-sig\">"),
        );
        out = out.replace(
            "<g class=\"acorde-time-sig\">",
            &format!("<g transform=\"{tx}\" class=\"acorde-time-sig\">"),
        );
        out = out.replace(
            "<g class=\"acorde-time-sig ",
            &format!("<g transform=\"{tx}\" class=\"acorde-time-sig "),
        );
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::Score;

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
