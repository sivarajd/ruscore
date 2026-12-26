# RuScore's copy of acorde-render-svg 3.3.1

From <https://github.com/kent-tokyo/acorde>, by kent-tokyo, under MIT OR Apache-2.0. The examples,
tests and the Bravura Text font (used only with the `font-metrics` feature) are left out.

The host can choose the width of each measure and where its beats stand.

- `src/lib.rs`: `MeasureSpacing`, `SvgRenderConfig::with_measure_spacing` and its getters.
- `src/render.rs`: `HostSpacingScope` and `host_spacing`, used where a row's `width_weights` are
  worked out, and in `render_measure` for the lead and the beat-to-offset knots.
  `place_grace_notes` takes the place of `resolve_adjacent_event_spacing` in such measures.

- `text_width` in `src/lib.rs` estimates text by its letters, and is used by
  `lyric_collision_width_with_char_width_u` so that syllables that do not touch stay on one line.
- `src/annotations.rs`: words of the lyrics say which they are in `data-lyric`: part, staff, measure, voice, note, verse.
- `render_rows_with_config` in `src/lib.rs` draws only some systems, so that an edit need not draw the whole page
  again: `build_rows`, the `chosen` argument of `build_svg_inner`, `volta_after` and `address_bounds` in `src/render.rs`.
- `render_svg_with_margins` in `src/lib.rs` returns the drawing and its metadata, which the renderer makes together anyway,
  and like `render_rows_with_config` takes the margins from another score (`margins_of` in `build_svg_inner`).
- `name_row` in `src/render.rs`: ties, and the pieces of lines over a system break, say in which system they are.
- `resolve_lane_offsets` in `src/spans.rs` keeps the slurs, 8va lines and the like of every system apart by themselves.

To update, copy the new release and make these changes again (search for `host_spacing` and `text_width`). The root
`Cargo.toml` puts this copy in place of the published crate.
