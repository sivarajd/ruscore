pub use acorde_render_svg::*;

use ruscore_core::Score;
use ruscore_layout::{compute_layout, LayoutConfig, LayoutResult};

/// Default SMuFL engraving font family (MuseScore 4's Leland, SIL OFL 1.1).
pub const DEFAULT_SMUFL_FONT: &str = "Leland";

/// Default MuseScore-proportioned SVG rendering options.
///
/// `width: 1000.0` with `staff_size: 8.5` (~34 px staff height) gives ~27 staff
/// spaces per measure across 4 measures/system, preventing 16th/8th-note clutter
/// while matching MuseScore's default page view.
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

/// Render a score to SVG using a precomputed layout result and explicit `SvgRenderConfig` (e.g. SMuFL).
pub fn render_svg_with_layout_config(
    score: &Score,
    layout: &LayoutResult,
    config: &SvgRenderConfig,
) -> Result<String, acorde_render_svg::RenderError> {
    acorde_render_svg::render_svg_with_layout_config(score, layout, config)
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
