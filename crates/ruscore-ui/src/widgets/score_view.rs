use crate::fonts;
use crate::{Backend, Theme};
use egui::{
    vec2, Color32, Modifiers, Pos2, Rect, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions,
    Vec2,
};
use ruscore_core::NoteAddr;
use ruscore_layout::LayoutConfig;
use ruscore_render::{
    compute_layout_for_score, render_svg_metadata_with_config, render_svg_with_layout_config,
    sheet_config_with_bars, AddressBounds,
};

/// Click event emitted when the user clicks inside the score sheet.
#[derive(Debug, Clone)]
pub struct ScoreClick {
    pub svg_pos: Pos2,
    pub hit: Option<NoteAddr>,
    pub nearest: Option<NoteAddr>,
    pub pitch_index: Option<usize>,
    pub modifiers: Modifiers,
}

/// Range of notes selected via Shift+Drag rectangular marquee.
#[derive(Debug, Clone)]
pub struct MarqueeSelection {
    pub addrs: Vec<NoteAddr>,
    pub additive: bool,
}

/// Right-click context menu trigger emitted by `ScoreView`.
#[derive(Debug, Clone)]
pub struct ScoreContextRequest {
    pub screen_pos: Pos2,
    pub hit: Option<NoteAddr>,
    pub nearest: Option<NoteAddr>,
    pub pitch_index: Option<usize>,
}

/// Score canvas: renders a score SVG via resvg (Leland SMuFL font) into a reusable egui texture.
///
/// Supports single click, Ctrl+Click (list selection), Shift+Click (range selection),
/// and Shift+Drag (rectangular marquee selection), matching MuseScore.
pub struct ScoreView {
    /// Zoom factor (1.0 = 100%).
    pub zoom: f32,
    /// Pan offset in screen pixels (kept for compatibility).
    pub pan_offset: Vec2,
    /// Primary / active note address (kept in sync with `selected_items`).
    pub selected: Option<NoteAddr>,
    /// Specific notehead indices per chord when individual noteheads are clicked.
    /// Absent (or empty) for a `NoteAddr` means the entire note/chord is selected.
    pub selected_pitches: Vec<(NoteAddr, Vec<usize>)>,
    /// All currently selected note addresses (single, discontinuous list, or range).
    pub selected_items: Vec<NoteAddr>,
    /// Anchor note used by Shift+Click and Shift+Arrow range selection.
    pub selection_anchor: Option<NoteAddr>,
    /// Last rendered SVG text.
    svg_text: String,
    /// Last rendered SVG logical size.
    svg_size: Vec2,
    /// Hit-test bounds for the current render.
    address_bounds: Vec<AddressBounds>,
    /// Backend score revision reflected in the current texture.
    rendered_revision: u64,
    /// Manual dirty flag.
    dirty: bool,
    /// Reusable egui texture handle for the rasterized SVG.
    rasterized_texture: Option<TextureHandle>,
    /// Rasterized image pixel size.
    rasterized_size: Vec2,
    /// Pending click event for `EditorPage`.
    pending_click: Option<ScoreClick>,
    /// Pending Shift+Drag marquee selection event.
    pending_marquee: Option<MarqueeSelection>,
    /// Pending right-click context menu trigger.
    pending_context: Option<ScoreContextRequest>,
    /// Active Shift+Drag start/current points in SVG coordinates.
    drag_start_svg: Option<Pos2>,
    drag_current_svg: Option<Pos2>,
    /// Whether the current drag started with Ctrl held (additive marquee).
    drag_additive: bool,
    /// Nearest note address from most recent click.
    click_addr: Option<NoteAddr>,
    /// Visual context synced from `EditorPage` each frame.
    note_input_active: bool,
    insert_mode: bool,
    active_voice: usize,
    entry_cursor: Option<NoteAddr>,
    /// Active playback note addresses (empty when stopped).
    active_playback: Vec<NoteAddr>,
    /// Last drawn screen rect of the rendered score image (for anchored popovers).
    last_image_rect: Option<Rect>,
}

impl Default for ScoreView {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan_offset: Vec2::ZERO,
            selected: None,
            selected_pitches: Vec::new(),
            selected_items: Vec::new(),
            selection_anchor: None,
            svg_text: String::new(),
            svg_size: Vec2::ZERO,
            address_bounds: Vec::new(),
            rendered_revision: 0,
            dirty: true,
            rasterized_texture: None,
            rasterized_size: Vec2::ZERO,
            pending_click: None,
            pending_marquee: None,
            pending_context: None,
            drag_start_svg: None,
            drag_current_svg: None,
            drag_additive: false,
            click_addr: None,
            note_input_active: false,
            insert_mode: false,
            active_voice: 0,
            entry_cursor: None,
            active_playback: Vec::new(),
            last_image_rect: None,
        }
    }
}

impl ScoreView {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_editor_overlay(
        &mut self,
        note_input_active: bool,
        insert_mode: bool,
        active_voice: usize,
        entry_cursor: Option<NoteAddr>,
    ) {
        self.note_input_active = note_input_active;
        self.insert_mode = insert_mode;
        self.active_voice = active_voice;
        self.entry_cursor = entry_cursor;
    }

    pub fn set_active_playback(&mut self, addrs: Vec<NoteAddr>) {
        self.active_playback = addrs;
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &Backend) {
        let rev = backend.score_revision();
        if self.dirty || self.rendered_revision != rev {
            match self.render_score(backend.score(), backend.bars_per_line(), ui.ctx()) {
                Ok(()) => {
                    self.dirty = false;
                    self.rendered_revision = rev;
                }
                Err(e) => {
                    ui.colored_label(Theme::ERROR_TEXT, format!("Render error: {e}"));
                    return;
                }
            }
        }

        let mut clicked_event: Option<(Pos2, Modifiers)> = None;
        let mut secondary_event: Option<(Pos2, Pos2)> = None;
        let mut drag_started: Option<(Pos2, bool)> = None;
        let mut drag_moved: Option<Pos2> = None;
        let mut drag_stopped = false;
        let mut drawn_image_rect: Option<Rect> = None;
        let modifiers = ui.input(|i| i.modifiers);

        egui::Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .inner_margin(egui::Margin::same(16))
            .show(ui, |ui| {
                ScrollArea::both()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            if let Some(tex) = &self.rasterized_texture {
                                let display_size = self.rasterized_size * self.zoom;
                                // Frame the score as an A4-proportioned page sheet instead of a short strip.
                                let min_page_height = (display_size.x * 1.414).max(display_size.y);
                                egui::Frame::new()
                                    .fill(Color32::WHITE)
                                    .stroke(Stroke::new(1.0, Color32::from_gray(165)))
                                    .shadow(egui::epaint::Shadow {
                                        offset: [0, 3],
                                        blur: 12,
                                        spread: 0,
                                        color: Color32::from_black_alpha(70),
                                    })
                                    .show(ui, |ui| {
                                        ui.set_min_size(vec2(display_size.x, min_page_height));
                                        let response = ui.add(
                                            egui::Image::new(tex)
                                                .fit_to_exact_size(display_size)
                                                .sense(Sense::click_and_drag()),
                                        );
                                        drawn_image_rect = Some(response.rect);

                                        let scale_to_screen_x =
                                            display_size.x / self.svg_size.x.max(1.0);
                                        let scale_to_screen_y =
                                            display_size.y / self.svg_size.y.max(1.0);
                                        let to_screen = |x: f32, y: f32| {
                                            Pos2::new(
                                                response.rect.min.x + x * scale_to_screen_x,
                                                response.rect.min.y + y * scale_to_screen_y,
                                            )
                                        };
                                        let to_svg = |p: Pos2| {
                                            let sx =
                                                self.svg_size.x.max(1.0) / display_size.x.max(1.0);
                                            let sy =
                                                self.svg_size.y.max(1.0) / display_size.y.max(1.0);
                                            Pos2::new(
                                                (p.x - response.rect.min.x) * sx,
                                                (p.y - response.rect.min.y) * sy,
                                            )
                                        };

                                        // Dim inactive voices when a staff has multiple voices populated.
                                        let painter = ui.painter();
                                        let has_multiple_voices = self
                                            .address_bounds
                                            .iter()
                                            .any(|b| b.voice != self.active_voice);
                                        if has_multiple_voices {
                                            for b in &self.address_bounds {
                                                if b.voice != self.active_voice {
                                                    let rect = Rect::from_min_size(
                                                        to_screen(b.x, b.y) - vec2(2.0, 2.0),
                                                        vec2(
                                                            b.width * scale_to_screen_x + 4.0,
                                                            b.height * scale_to_screen_y + 4.0,
                                                        ),
                                                    );
                                                    painter.rect_filled(
                                                        rect,
                                                        2.0,
                                                        Color32::from_rgba_unmultiplied(
                                                            255, 255, 255, 145,
                                                        ),
                                                    );
                                                }
                                            }
                                        }

                                        // Highlight every selected note/rest in `selected_items`.
                                        for sel in &self.selected_items {
                                            if let Some(b) = self.address_bounds.iter().find(|b| {
                                                b.part == sel.part
                                                    && b.staff == sel.staff
                                                    && b.measure == sel.measure
                                                    && b.voice == sel.voice
                                                    && b.note == sel.note
                                            }) {
                                                let is_primary =
                                                    self.selected.as_ref().is_some_and(|p| {
                                                        p == sel
                                                    });
                                                let head_ys =
                                                    chord_notehead_ys(b, backend.score());
                                                let space = (b.height / 1.2).max(1.0);
                                                let head_glyph = notehead_glyph_at(sel, backend.score());
                                                let sel_pis = self.selected_pitches_for(sel);

                                                if head_ys.is_empty() {
                                                    // Rest: color the rest glyph itself in Theme::ACCENT (no box).
                                                    let (rest_glyph, y_off) =
                                                        rest_glyph_and_offset(sel, backend.score(), space);
                                                    let font_id = egui::FontId::new(
                                                        4.0 * space * scale_to_screen_y,
                                                        egui::FontFamily::Name(
                                                            fonts::MUSIC_FONT_FAMILY.into(),
                                                        ),
                                                    );
                                                    let pos = to_screen(
                                                        b.x + b.width * 0.5,
                                                        b.y + b.height * 0.5 + y_off,
                                                    );
                                                    painter.text(
                                                        pos,
                                                        egui::Align2::CENTER_CENTER,
                                                        rest_glyph,
                                                        font_id,
                                                        Theme::ACCENT,
                                                    );
                                                } else if let Some(pis) = sel_pis {
                                                    // Individual notehead(s) selected: color each head, no square.
                                                    let font_id = egui::FontId::new(
                                                        4.0 * space * scale_to_screen_y,
                                                        egui::FontFamily::Name(
                                                            fonts::MUSIC_FONT_FAMILY.into(),
                                                        ),
                                                    );
                                                    for &pi in pis {
                                                        if let Some(&hy) = head_ys.get(pi) {
                                                            let pos = to_screen(
                                                                b.x + b.width * 0.5,
                                                                hy,
                                                            );
                                                            painter.text(
                                                                pos,
                                                                egui::Align2::CENTER_CENTER,
                                                                head_glyph,
                                                                font_id.clone(),
                                                                Theme::ACCENT,
                                                            );
                                                        }
                                                    }
                                                } else {
                                                    // Whole chord or single note selected: color head(s)
                                                    // and show rectangle around whole chord when len > 1.
                                                    let font_id = egui::FontId::new(
                                                        4.0 * space * scale_to_screen_y,
                                                        egui::FontFamily::Name(
                                                            fonts::MUSIC_FONT_FAMILY.into(),
                                                        ),
                                                    );
                                                    for &hy in &head_ys {
                                                        let pos =
                                                            to_screen(b.x + b.width * 0.5, hy);
                                                        painter.text(
                                                            pos,
                                                            egui::Align2::CENTER_CENTER,
                                                            head_glyph,
                                                            font_id.clone(),
                                                            Theme::ACCENT,
                                                        );
                                                    }
                                                    if head_ys.len() > 1 {
                                                        let min_y = head_ys
                                                            .iter()
                                                            .copied()
                                                            .fold(f32::INFINITY, f32::min)
                                                            - 0.6 * space;
                                                        let max_y = head_ys
                                                            .iter()
                                                            .copied()
                                                            .fold(f32::NEG_INFINITY, f32::max)
                                                            + 0.6 * space;
                                                        let rect = Rect::from_min_max(
                                                            to_screen(b.x, min_y) - vec2(3.0, 3.0),
                                                            to_screen(b.x + b.width, max_y)
                                                                + vec2(3.0, 3.0),
                                                        );
                                                        painter.rect(
                                                            rect,
                                                            3.0,
                                                            Theme::accent_alpha(32),
                                                            Stroke::new(
                                                                if is_primary { 1.8 } else { 1.2 },
                                                                Theme::ACCENT,
                                                            ),
                                                            egui::StrokeKind::Outside,
                                                        );
                                                    }
                                                }
                                            }
                                        }

                                        // Highlight active playback notes + green vertical playhead line.
                                        if !self.active_playback.is_empty() {
                                            let play_color = Theme::PLAYHEAD;
                                            let mut playhead_x: Option<(f32, f32, f32)> = None;
                                            for active in &self.active_playback {
                                                if let Some(b) = self.address_bounds.iter().find(|b| {
                                                    b.part == active.part
                                                        && b.staff == active.staff
                                                        && b.measure == active.measure
                                                        && b.voice == active.voice
                                                        && b.note == active.note
                                                }) {
                                                    let p0 = to_screen(b.x, b.y);
                                                    let rect = Rect::from_min_size(
                                                        p0 - vec2(3.0, 3.0),
                                                        vec2(
                                                            b.width * scale_to_screen_x + 6.0,
                                                            b.height * scale_to_screen_y + 6.0,
                                                        ),
                                                    );
                                                    painter.rect(
                                                        rect,
                                                        3.0,
                                                        Color32::from_rgba_unmultiplied(
                                                            56, 193, 114, 70,
                                                        ),
                                                        Stroke::new(1.8, play_color),
                                                        egui::StrokeKind::Outside,
                                                    );
                                                    playhead_x.get_or_insert((
                                                        p0.x,
                                                        p0.y - 12.0,
                                                        p0.y + b.height * scale_to_screen_y + 12.0,
                                                    ));
                                                }
                                            }
                                            if let Some((px, y0, y1)) = playhead_x {
                                                painter.line_segment(
                                                    [Pos2::new(px, y0), Pos2::new(px, y1)],
                                                    Stroke::new(2.2, play_color),
                                                );
                                            }
                                        }

                                        // Draw live Shift+Drag marquee rectangle.
                                        if let (Some(a), Some(b)) =
                                            (self.drag_start_svg, self.drag_current_svg)
                                        {
                                            let r = Rect::from_two_pos(
                                                to_screen(a.x, a.y),
                                                to_screen(b.x, b.y),
                                            );
                                            painter.rect(
                                                r,
                                                2.0,
                                                Theme::accent_alpha(36),
                                                Stroke::new(1.5, Theme::ACCENT),
                                                egui::StrokeKind::Inside,
                                            );
                                        }

                                        // Draw vertical insertion caret & hover ghost note in Note Input mode.
                                        if self.note_input_active {
                                            let caret_color = if self.insert_mode {
                                                Theme::INSERT
                                            } else {
                                                Theme::ACCENT
                                            };

                                            if let Some(cur) = &self.entry_cursor {
                                                let caret_bound = self
                                                    .address_bounds
                                                    .iter()
                                                    .find(|b| {
                                                        b.part == cur.part
                                                            && b.staff == cur.staff
                                                            && b.measure == cur.measure
                                                            && b.voice == cur.voice
                                                            && b.note == cur.note
                                                    })
                                                    .or_else(|| {
                                                        self.address_bounds
                                                            .iter()
                                                            .filter(|b| {
                                                                b.part == cur.part
                                                                    && b.staff == cur.staff
                                                                    && b.measure == cur.measure
                                                            })
                                                            .max_by_key(|b| b.note)
                                                    });
                                                if let Some(b) = caret_bound {
                                                    let x = if b.note == cur.note {
                                                        to_screen(b.x, b.y).x - 4.0
                                                    } else {
                                                        to_screen(b.x + b.width, b.y).x + 6.0
                                                    };
                                                    let y0 = to_screen(b.x, b.y).y - 10.0;
                                                    let y1 = to_screen(b.x, b.y + b.height).y + 10.0;
                                                    painter.line_segment(
                                                        [Pos2::new(x, y0), Pos2::new(x, y1)],
                                                        Stroke::new(2.0, caret_color),
                                                    );
                                                }
                                            }

                                            if response.hovered() {
                                                if let Some(hover_pos) = response.hover_pos() {
                                                    let svg_hover = to_svg(hover_pos);
                                                    let snapped_y = self
                                                        .snap_pitch_at(svg_hover, backend.score())
                                                        .map_or(svg_hover.y, |(y, _)| y);
                                                    let screen_ghost =
                                                        to_screen(svg_hover.x, snapped_y);
                                                    painter.circle(
                                                        screen_ghost,
                                                        4.5 * self.zoom.clamp(0.7, 1.8),
                                                        Color32::from_rgba_unmultiplied(
                                                            caret_color.r(),
                                                            caret_color.g(),
                                                            caret_color.b(),
                                                            110,
                                                        ),
                                                        Stroke::new(1.0, caret_color),
                                                    );
                                                    ui.ctx()
                                                        .set_cursor_icon(egui::CursorIcon::Crosshair);
                                                }
                                            }
                                        }

                                        if response.drag_started() && modifiers.shift {
                                            if let Some(pointer) = response.interact_pointer_pos() {
                                                drag_started = Some((
                                                    to_svg(pointer),
                                                    modifiers.command || modifiers.ctrl,
                                                ));
                                            }
                                        } else if response.dragged() && self.drag_start_svg.is_some()
                                        {
                                            if let Some(pointer) = response.interact_pointer_pos() {
                                                drag_moved = Some(to_svg(pointer));
                                            }
                                        }
                                        if response.drag_stopped() && self.drag_start_svg.is_some()
                                        {
                                            drag_stopped = true;
                                        }

                                        if response.clicked() {
                                            if let Some(pointer) = response.interact_pointer_pos() {
                                                clicked_event = Some((to_svg(pointer), modifiers));
                                            }
                                        }
                                        if response.secondary_clicked() {
                                            if let Some(pointer) = response.interact_pointer_pos() {
                                                secondary_event = Some((pointer, to_svg(pointer)));
                                            }
                                        }
                                    });
                            } else {
                                ui.label(
                                    egui::RichText::new("No score rendered")
                                        .color(Theme::MUTED_TEXT),
                                );
                            }
                        });
                    });
            });

        if let Some(rect) = drawn_image_rect {
            self.last_image_rect = Some(rect);
        }

        if let Some((start, additive)) = drag_started {
            self.drag_start_svg = Some(start);
            self.drag_current_svg = Some(start);
            self.drag_additive = additive;
        }
        if let Some(cur) = drag_moved {
            self.drag_current_svg = Some(cur);
        }
        if drag_stopped {
            if let (Some(a), Some(b)) = (self.drag_start_svg.take(), self.drag_current_svg.take()) {
                let rect = Rect::from_two_pos(a, b);
                if rect.width() > 3.0 || rect.height() > 3.0 {
                    let addrs = self.bounds_in_rect(rect);
                    self.pending_marquee = Some(MarqueeSelection {
                        addrs,
                        additive: self.drag_additive,
                    });
                }
            }
            self.drag_additive = false;
        }

        if let Some((svg_pos, mods)) = clicked_event {
            self.emit_click(svg_pos, mods, backend.score());
        }
        if let Some((screen_pos, svg_pos)) = secondary_event {
            let (hit, nearest, pitch_index) = self.hit_test_at(svg_pos, backend.score());
            self.pending_context = Some(ScoreContextRequest {
                screen_pos,
                hit,
                nearest,
                pitch_index,
            });
        }
    }

    fn render_score(
        &mut self,
        score: &ruscore_core::Score,
        bars_per_line: usize,
        ctx: &egui::Context,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let config = sheet_config_with_bars(bars_per_line);
        let layout = compute_layout_for_score(
            score,
            &LayoutConfig {
                measures_per_row: config.measures_per_system,
                ..Default::default()
            },
        );
        let svg = render_svg_with_layout_config(score, &layout, &config)?;
        let metadata = render_svg_metadata_with_config(score, &layout, &config)?;

        self.svg_text = svg.clone();
        self.svg_size = vec2(metadata.width.max(1.0), metadata.height.max(1.0));
        self.address_bounds = metadata.address_bounds;

        // Rasterize at 2x scale using the embedded Leland SMuFL font.
        let supersample = 2.0_f32;
        let tree = resvg::usvg::Tree::from_str(&svg, &fonts::usvg_options())?;
        let base_size = tree.size();
        let logical_w = base_size.width().max(1.0);
        let logical_h = base_size.height().max(1.0);
        let px_w = (logical_w * supersample).ceil().max(1.0) as u32;
        let px_h = (logical_h * supersample).ceil().max(1.0) as u32;
        let mut pixmap =
            resvg::tiny_skia::Pixmap::new(px_w, px_h).ok_or("Pixmap creation failed")?;
        pixmap.fill(resvg::tiny_skia::Color::from_rgba8(255, 255, 255, 255));
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(supersample, supersample),
            &mut pixmap.as_mut(),
        );

        let img = egui::ColorImage::from_rgba_unmultiplied(
            [px_w as usize, px_h as usize],
            pixmap.data(),
        );

        if let Some(handle) = &mut self.rasterized_texture {
            handle.set(img, TextureOptions::LINEAR);
        } else {
            self.rasterized_texture =
                Some(ctx.load_texture("svg_rasterized", img, TextureOptions::LINEAR));
        }
        self.rasterized_size = vec2(logical_w, logical_h);

        Ok(())
    }

    fn hit_test_at(
        &self,
        svg_pos: Pos2,
        score: &ruscore_core::Score,
    ) -> (Option<NoteAddr>, Option<NoteAddr>, Option<usize>) {
        let mut hit_pitch: Option<usize> = None;
        let hit = self.address_bounds.iter().find_map(|b| {
            let space = (b.height / 1.2).max(1.0);
            if svg_pos.x < b.x - 0.25 * space || svg_pos.x > b.x + b.width + 0.25 * space {
                return None;
            }
            let head_ys = chord_notehead_ys(b, score);
            if head_ys.len() > 1 {
                let min_y = head_ys.iter().copied().fold(f32::INFINITY, f32::min) - 0.6 * space;
                let max_y = head_ys.iter().copied().fold(f32::NEG_INFINITY, f32::max) + 0.6 * space;
                if svg_pos.y >= min_y && svg_pos.y <= max_y {
                    hit_pitch = head_ys
                        .iter()
                        .enumerate()
                        .min_by(|(_, a), (_, b)| {
                            ((*a - svg_pos.y).abs()).total_cmp(&((*b - svg_pos.y).abs()))
                        })
                        .map(|(idx, _)| idx);
                    return Some(bound_to_addr(b));
                }
                None
            } else if svg_pos.y >= b.y && svg_pos.y <= b.y + b.height {
                Some(bound_to_addr(b))
            } else {
                None
            }
        });

        let nearest = hit.clone().or_else(|| {
            self.address_bounds
                .iter()
                .map(|b| {
                    let cx = b.x + b.width / 2.0;
                    let cy = b.y + b.height / 2.0;
                    let dist = ((svg_pos.x - cx).powi(2) + (svg_pos.y - cy).powi(2)).sqrt();
                    (dist, bound_to_addr(b))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, addr)| addr)
        });
        (hit, nearest, hit_pitch)
    }

    fn emit_click(&mut self, svg_pos: Pos2, modifiers: Modifiers, score: &ruscore_core::Score) {
        let (hit, nearest, hit_pitch) = self.hit_test_at(svg_pos, score);
        self.click_addr = nearest.clone();
        self.pending_click = Some(ScoreClick {
            svg_pos,
            hit,
            nearest,
            pitch_index: hit_pitch,
            modifiers,
        });
    }

    fn bounds_in_rect(&self, marquee: Rect) -> Vec<NoteAddr> {
        let mut out = Vec::new();
        for b in &self.address_bounds {
            let note_rect = Rect::from_min_size(Pos2::new(b.x, b.y), vec2(b.width, b.height));
            if marquee.intersects(note_rect) {
                let addr = bound_to_addr(b);
                if !out.contains(&addr) {
                    out.push(addr);
                }
            }
        }
        out
    }

    pub fn note_screen_rect(&self, addr: &NoteAddr) -> Option<Rect> {
        let img = self.last_image_rect?;
        let sx = img.width() / self.svg_size.x.max(1.0);
        let sy = img.height() / self.svg_size.y.max(1.0);
        let b = self.address_bounds.iter().find(|b| {
            b.part == addr.part
                && b.staff == addr.staff
                && b.measure == addr.measure
                && b.voice == addr.voice
                && b.note == addr.note
        })?;
        Some(Rect::from_min_size(
            Pos2::new(img.min.x + b.x * sx, img.min.y + b.y * sy),
            vec2(b.width * sx, b.height * sy),
        ))
    }

    pub fn take_click(&mut self) -> Option<ScoreClick> {
        self.pending_click.take()
    }

    pub fn take_marquee(&mut self) -> Option<MarqueeSelection> {
        self.pending_marquee.take()
    }

    pub fn take_context_request(&mut self) -> Option<ScoreContextRequest> {
        self.pending_context.take()
    }

    pub fn selected_pitches_for(&self, addr: &NoteAddr) -> Option<&[usize]> {
        self.selected_pitches
            .iter()
            .find(|(a, _)| a == addr)
            .map(|(_, pis)| pis.as_slice())
            .filter(|pis| !pis.is_empty())
    }

    pub fn set_single_selection(&mut self, addr: Option<NoteAddr>) {
        self.selected = addr.clone();
        self.selected_pitches.clear();
        self.selection_anchor = addr.clone();
        self.selected_items = addr.into_iter().collect();
    }

    pub fn set_single_notehead_selection(&mut self, addr: NoteAddr, pitch_index: Option<usize>) {
        self.selected = Some(addr.clone());
        self.selection_anchor = Some(addr.clone());
        self.selected_items = vec![addr.clone()];
        self.selected_pitches.clear();
        if let Some(pi) = pitch_index {
            self.selected_pitches.push((addr, vec![pi]));
        }
    }

    pub fn toggle_in_selection(&mut self, addr: NoteAddr) {
        self.toggle_pitch_in_selection(addr, None);
    }

    /// Ctrl+Click: if `pitch_index` is `Some(pi)` on a chord, toggles that specific notehead
    /// within the chord (allowing multiple noteheads of the same chord to be selected).
    pub fn toggle_pitch_in_selection(&mut self, addr: NoteAddr, pitch_index: Option<usize>) {
        if let Some(pi) = pitch_index {
            if self.selected_items.contains(&addr) {
                if let Some(pos) = self.selected_pitches.iter().position(|(a, _)| a == &addr) {
                    let pis = &mut self.selected_pitches[pos].1;
                    if let Some(idx) = pis.iter().position(|&x| x == pi) {
                        pis.remove(idx);
                        if pis.is_empty() {
                            self.selected_pitches.remove(pos);
                            if let Some(s_idx) = self.selected_items.iter().position(|a| a == &addr)
                            {
                                self.selected_items.remove(s_idx);
                            }
                            self.selected = self.selected_items.last().cloned();
                        }
                    } else {
                        pis.push(pi);
                        self.selected = Some(addr);
                    }
                    return;
                }
                // Whole chord was selected; toggle it off.
                if let Some(s_idx) = self.selected_items.iter().position(|a| a == &addr) {
                    self.selected_items.remove(s_idx);
                }
                self.selected = self.selected_items.last().cloned();
                return;
            }
            self.selected_items.push(addr.clone());
            self.selected_pitches.push((addr.clone(), vec![pi]));
            self.selected = Some(addr.clone());
            self.selection_anchor = Some(addr);
            return;
        }

        self.selected_pitches.retain(|(a, _)| a != &addr);
        if let Some(idx) = self.selected_items.iter().position(|a| a == &addr) {
            self.selected_items.remove(idx);
            self.selected = self.selected_items.last().cloned();
        } else {
            self.selected_items.push(addr.clone());
            self.selected = Some(addr.clone());
            self.selection_anchor = Some(addr);
        }
    }

    pub fn expand_notehead_to_chord(&mut self) {
        self.selected_pitches.clear();
    }

    pub fn has_notehead_selection(&self) -> bool {
        self.selected_pitches.iter().any(|(_, pis)| !pis.is_empty())
    }

    pub fn set_multi_selection(&mut self, items: Vec<NoteAddr>, primary: Option<NoteAddr>) {
        self.selected_pitches.clear();
        let mut deduped = Vec::with_capacity(items.len());
        for a in items {
            if !deduped.contains(&a) {
                deduped.push(a);
            }
        }
        self.selected = primary.or_else(|| deduped.last().cloned());
        self.selected_items = deduped;
    }

    pub fn clear_selection(&mut self) {
        self.selected = None;
        self.selected_pitches.clear();
        self.selected_items.clear();
        self.selection_anchor = None;
        self.click_addr = None;
        self.pending_click = None;
        self.pending_marquee = None;
        self.drag_start_svg = None;
        self.drag_current_svg = None;
    }

    pub fn click_addr(&self) -> Option<NoteAddr> {
        self.click_addr.clone()
    }

    pub fn svg_size(&self) -> Vec2 {
        self.svg_size
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn adjust_zoom(&mut self, delta: f32) {
        self.zoom = (self.zoom + delta).clamp(0.4, 3.0);
    }

    pub fn reset_zoom(&mut self) {
        self.zoom = 1.0;
    }

    /// Snap `svg_pos.y` to the nearest diatonic line/space of the staff nearest `svg_pos`
    /// and return `(snapped_svg_y, Pitch)` using that staff's actual clef.
    pub fn snap_pitch_at(
        &self,
        svg_pos: Pos2,
        score: &ruscore_core::Score,
    ) -> Option<(f32, ruscore_core::Pitch)> {
        let b = self.address_bounds.iter().min_by(|a, b| {
            let da = (a.x + a.width * 0.5 - svg_pos.x).powi(2)
                + (a.y + a.height * 0.5 - svg_pos.y).powi(2);
            let db = (b.x + b.width * 0.5 - svg_pos.x).powi(2)
                + (b.y + b.height * 0.5 - svg_pos.y).powi(2);
            da.total_cmp(&db)
        })?;

        let staff = score.parts.get(b.part)?.staves.get(b.staff)?;
        let note = staff
            .measures
            .get(b.measure)
            .and_then(|m| m.voices.get(b.voice))
            .and_then(|v| v.get(b.note))?;

        let space = (b.height / 1.2).max(1.0);
        let half_space = 0.5 * space;
        let anchor_y = b.y + b.height * 0.5;
        let clef_bottom = clef_bottom_diatonic(&staff.clef);

        // Compute Y of the staff middle line (4 diatonic steps above bottom line).
        let mid_line_y = if note.is_rest || note.pitches.is_empty() {
            anchor_y
        } else {
            let positions: Vec<i32> = note
                .pitches
                .iter()
                .map(|p| pitch_diatonic(p) - clef_bottom)
                .collect();
            let sum: i32 = positions.iter().sum();
            let stem_up = sum < 4 * positions.len() as i32;
            let anchor_pos = if stem_up {
                *positions.iter().min().unwrap_or(&4)
            } else {
                *positions.iter().max().unwrap_or(&4)
            };
            anchor_y + (anchor_pos - 4) as f32 * half_space
        };

        let steps_from_mid = ((mid_line_y - svg_pos.y) / half_space).round() as i32;
        let snapped_y = mid_line_y - steps_from_mid as f32 * half_space;
        let total_diatonic = clef_bottom + 4 + steps_from_mid;

        const STEPS: [ruscore_core::Step; 7] = [
            ruscore_core::Step::C,
            ruscore_core::Step::D,
            ruscore_core::Step::E,
            ruscore_core::Step::F,
            ruscore_core::Step::G,
            ruscore_core::Step::A,
            ruscore_core::Step::B,
        ];
        let step = STEPS[total_diatonic.rem_euclid(7) as usize].clone();
        let octave = total_diatonic.div_euclid(7).clamp(0, 8) as i8;
        Some((
            snapped_y,
            ruscore_core::Pitch {
                step,
                octave,
                alter: 0,
                microtone_cents: 0,
            },
        ))
    }
}

fn clef_bottom_diatonic(clef: &ruscore_core::Clef) -> i32 {
    match clef {
        ruscore_core::Clef::Bass => 2 * 7 + 4,  // G2
        ruscore_core::Clef::Alto => 3 * 7 + 3,  // F3
        ruscore_core::Clef::Tenor => 3 * 7 + 1, // D3
        _ => 4 * 7 + 2,                         // Treble E4
    }
}

fn pitch_diatonic(p: &ruscore_core::Pitch) -> i32 {
    let step = match p.step {
        ruscore_core::Step::C => 0,
        ruscore_core::Step::D => 1,
        ruscore_core::Step::E => 2,
        ruscore_core::Step::F => 3,
        ruscore_core::Step::G => 4,
        ruscore_core::Step::A => 5,
        ruscore_core::Step::B => 6,
    };
    p.octave as i32 * 7 + step
}

fn bound_to_addr(b: &AddressBounds) -> NoteAddr {
    NoteAddr {
        part: b.part,
        staff: b.staff,
        measure: b.measure,
        voice: b.voice,
        note: b.note,
    }
}

fn rest_glyph_and_offset(
    addr: &NoteAddr,
    score: &ruscore_core::Score,
    space: f32,
) -> (&'static str, f32) {
    let dur = score
        .parts
        .get(addr.part)
        .and_then(|p| p.staves.get(addr.staff))
        .and_then(|s| s.measures.get(addr.measure))
        .and_then(|m| m.voices.get(addr.voice))
        .and_then(|v| v.get(addr.note))
        .map(|n| &n.duration);
    match dur {
        Some(ruscore_core::Duration::Breve) => (fonts::smufl::REST_BREVE, 0.0),
        Some(ruscore_core::Duration::Whole) => (fonts::smufl::REST_WHOLE, -space),
        Some(ruscore_core::Duration::Half) => (fonts::smufl::REST_HALF, 0.0),
        Some(ruscore_core::Duration::Eighth) => (fonts::smufl::REST_EIGHTH, 0.0),
        Some(ruscore_core::Duration::Sixteenth) => (fonts::smufl::REST_SIXTEENTH, 0.0),
        Some(ruscore_core::Duration::ThirtySecond) => (fonts::smufl::REST_THIRTY_SECOND, 0.0),
        Some(ruscore_core::Duration::SixtyFourth) => (fonts::smufl::REST_SIXTY_FOURTH, 0.0),
        _ => (fonts::smufl::REST_QUARTER, 0.0),
    }
}

fn notehead_glyph_at(addr: &NoteAddr, score: &ruscore_core::Score) -> &'static str {
    let dur = score
        .parts
        .get(addr.part)
        .and_then(|p| p.staves.get(addr.staff))
        .and_then(|s| s.measures.get(addr.measure))
        .and_then(|m| m.voices.get(addr.voice))
        .and_then(|v| v.get(addr.note))
        .map(|n| &n.duration);
    match dur {
        Some(ruscore_core::Duration::Whole) => fonts::smufl::NOTEHEAD_WHOLE,
        Some(ruscore_core::Duration::Half) => fonts::smufl::NOTEHEAD_HALF,
        _ => fonts::smufl::NOTEHEAD_BLACK,
    }
}

/// Compute the SVG Y center of each pitch in `b`'s note/chord.
fn chord_notehead_ys(b: &AddressBounds, score: &ruscore_core::Score) -> Vec<f32> {
    let Some(staff) = score.parts.get(b.part).and_then(|p| p.staves.get(b.staff)) else {
        return Vec::new();
    };
    let Some(note) = staff
        .measures
        .get(b.measure)
        .and_then(|m| m.voices.get(b.voice))
        .and_then(|v| v.get(b.note))
    else {
        return Vec::new();
    };
    if note.is_rest || note.pitches.is_empty() {
        return Vec::new();
    }
    let anchor_y = b.y + b.height * 0.5;
    if note.pitches.len() == 1 {
        return vec![anchor_y];
    }

    let clef_bottom: i32 = match staff.clef {
        ruscore_core::Clef::Bass => 2 * 7 + 4,  // G2
        ruscore_core::Clef::Alto => 3 * 7 + 3,  // F3
        ruscore_core::Clef::Tenor => 3 * 7 + 1, // D3
        _ => 4 * 7 + 2,                         // Treble E4
    };
    let positions: Vec<i32> = note
        .pitches
        .iter()
        .map(|p| {
            let step = match p.step {
                ruscore_core::Step::C => 0,
                ruscore_core::Step::D => 1,
                ruscore_core::Step::E => 2,
                ruscore_core::Step::F => 3,
                ruscore_core::Step::G => 4,
                ruscore_core::Step::A => 5,
                ruscore_core::Step::B => 6,
            };
            p.octave as i32 * 7 + step - clef_bottom
        })
        .collect();
    let sum: i32 = positions.iter().sum();
    let stem_up = sum < 4 * positions.len() as i32;
    let space = (b.height / 1.2).max(1.0);
    if stem_up {
        let min_pos = *positions.iter().min().unwrap_or(&0);
        positions
            .into_iter()
            .map(|pos| anchor_y - (pos - min_pos) as f32 * 0.5 * space)
            .collect()
    } else {
        let max_pos = *positions.iter().max().unwrap_or(&0);
        positions
            .into_iter()
            .map(|pos| anchor_y + (max_pos - pos) as f32 * 0.5 * space)
            .collect()
    }
}
