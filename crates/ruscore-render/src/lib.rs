pub use acorde_render_svg::*;

use ruscore_core::Score;
use ruscore_layout::{compute_layout, LayoutConfig, LayoutResult};

/// Render a score to an SVG string, computing layout first.
pub fn render_svg(score: &Score) -> Result<String, acorde_render_svg::RenderError> {
    acorde_render_svg::render_svg(score, &Default::default())
}

/// Render a score to SVG using a precomputed layout result.
pub fn render_svg_with_layout(
    score: &Score,
    layout: &LayoutResult,
) -> Result<String, acorde_render_svg::RenderError> {
    acorde_render_svg::render_svg_with_layout(score, layout, &Default::default())
}

/// Get render metadata (dimensions + hit-test bounds) for a score.
pub fn render_svg_metadata(
    score: &Score,
    layout: &LayoutResult,
) -> Result<acorde_render_svg::RenderMetadata, acorde_render_svg::RenderError> {
    acorde_render_svg::render_svg_metadata(score, layout, &Default::default())
}

/// Compute layout for a score.
pub fn compute_layout_for_score(
    score: &Score,
    config: &LayoutConfig,
) -> LayoutResult {
    compute_layout(score, config)
}
