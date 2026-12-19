use crate::fonts;
use crate::{Backend, Theme};
use egui::{vec2, Color32, Pos2, Rect, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Vec2};
use ruscore_core::NoteAddr;
use ruscore_layout::LayoutConfig;
use ruscore_render::{
    compute_layout_for_score, default_sheet_config, render_svg_metadata_with_config,
    render_svg_with_layout_config, AddressBounds,
};

/// Click event emitted when the user clicks inside the score sheet.
#[derive(Debug, Clone)]
pub struct ScoreClick {
    pub svg_pos: Pos2,
    pub hit: Option<NoteAddr>,
    pub nearest: Option<NoteAddr>,
}

/// Score canvas: renders a score SVG via resvg into a reusable egui texture.
///
/// Automatically re-renders whenever `backend.score_revision()` advances.
pub struct ScoreView {
    /// Zoom factor (1.0 = 100%).
    pub zoom: f32,
    /// Pan offset in screen pixels (kept for compatibility).
    pub pan_offset: Vec2,
    /// Currently selected note address.
    pub selected: Option<NoteAddr>,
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
    /// Last click event pending consumption by `EditorPage`.
    pending_click: Option<ScoreClick>,
    /// Nearest note address from most recent click.
    click_addr: Option<NoteAddr>,
}

impl Default for ScoreView {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan_offset: Vec2::ZERO,
            selected: None,
            svg_text: String::new(),
            svg_size: Vec2::ZERO,
            address_bounds: Vec::new(),
            rendered_revision: 0,
            dirty: true,
            rasterized_texture: None,
            rasterized_size: Vec2::ZERO,
            pending_click: None,
            click_addr: None,
        }
    }
}

impl ScoreView {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &Backend) {
        let rev = backend.score_revision();
        if self.dirty || self.rendered_revision != rev {
            match self.render_score(backend.score(), ui.ctx()) {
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

        let mut clicked_svg_pos: Option<Pos2> = None;

        // Studio desk background around the white score page.
        egui::Frame::new()
            .fill(Theme::CANVAS_BG)
            .inner_margin(egui::Margin::same(16))
            .show(ui, |ui| {
                ScrollArea::both()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            if let Some(tex) = &self.rasterized_texture {
                                let display_size = self.rasterized_size * self.zoom;
                                let frame_resp = egui::Frame::new()
                                    .fill(Color32::WHITE)
                                    .stroke(Stroke::new(1.0, Color32::from_gray(180)))
                                    .show(ui, |ui| {
                                        let response = ui.add(
                                            egui::Image::new(tex)
                                                .fit_to_exact_size(display_size)
                                                .sense(Sense::click()),
                                        );

                                        // Draw selection highlight over the selected note's bounds.
                                        if let Some(sel) = &self.selected {
                                            if let Some(b) = self.address_bounds.iter().find(|b| {
                                                b.part == sel.part
                                                    && b.staff == sel.staff
                                                    && b.measure == sel.measure
                                                    && b.voice == sel.voice
                                                    && b.note == sel.note
                                            }) {
                                                let scale_x =
                                                    display_size.x / self.svg_size.x.max(1.0);
                                                let scale_y =
                                                    display_size.y / self.svg_size.y.max(1.0);
                                                let rect = Rect::from_min_size(
                                                    Pos2::new(
                                                        response.rect.min.x + b.x * scale_x - 3.0,
                                                        response.rect.min.y + b.y * scale_y - 3.0,
                                                    ),
                                                    vec2(
                                                        b.width * scale_x + 6.0,
                                                        b.height * scale_y + 6.0,
                                                    ),
                                                );
                                                ui.painter().rect(
                                                    rect,
                                                    3.0,
                                                    Color32::from_rgba_unmultiplied(
                                                        38, 128, 235, 50,
                                                    ),
                                                    Stroke::new(1.5, Theme::ACCENT),
                                                    egui::StrokeKind::Outside,
                                                );
                                            }
                                        }

                                        if response.clicked() {
                                            if let Some(pointer) =
                                                response.interact_pointer_pos()
                                            {
                                                let scale_x =
                                                    self.svg_size.x.max(1.0) / display_size.x.max(1.0);
                                                let scale_y =
                                                    self.svg_size.y.max(1.0) / display_size.y.max(1.0);
                                                clicked_svg_pos = Some(Pos2::new(
                                                    (pointer.x - response.rect.min.x) * scale_x,
                                                    (pointer.y - response.rect.min.y) * scale_y,
                                                ));
                                            }
                                        }
                                    });
                                let _ = frame_resp;
                            } else {
                                ui.label(
                                    egui::RichText::new("No score rendered")
                                        .color(Theme::MUTED_TEXT),
                                );
                            }
                        });
                    });
            });

        if let Some(svg_pos) = clicked_svg_pos {
            self.handle_hit_test(svg_pos);
        }
    }

    fn render_score(
        &mut self,
        score: &ruscore_core::Score,
        ctx: &egui::Context,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let config = default_sheet_config();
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
        // Fill opaque white backing so transparent SVG renders crisply over dark UI.
        pixmap.fill(resvg::tiny_skia::Color::from_rgba8(255, 255, 255, 255));
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(supersample, supersample),
            &mut pixmap.as_mut(),
        );

        // tiny_skia stores RGBA premultiplied; since the backing is opaque white, alpha is 255.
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
        // Display at logical SVG size so staff proportions match MuseScore (~44px staves).
        self.rasterized_size = vec2(logical_w, logical_h);

        Ok(())
    }

    fn handle_hit_test(&mut self, svg_pos: Pos2) {
        let hit = self
            .address_bounds
            .iter()
            .find(|b| {
                svg_pos.x >= b.x
                    && svg_pos.x <= b.x + b.width
                    && svg_pos.y >= b.y
                    && svg_pos.y <= b.y + b.height
            })
            .map(|b| NoteAddr {
                part: b.part,
                staff: b.staff,
                measure: b.measure,
                voice: b.voice,
                note: b.note,
            });

        let nearest = hit.clone().or_else(|| {
            self.address_bounds
                .iter()
                .map(|b| {
                    let cx = b.x + b.width / 2.0;
                    let cy = b.y + b.height / 2.0;
                    let dist = ((svg_pos.x - cx).powi(2) + (svg_pos.y - cy).powi(2)).sqrt();
                    (
                        dist,
                        NoteAddr {
                            part: b.part,
                            staff: b.staff,
                            measure: b.measure,
                            voice: b.voice,
                            note: b.note,
                        },
                    )
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, addr)| addr)
        });

        self.click_addr = nearest.clone();
        self.selected = hit.clone();
        self.pending_click = Some(ScoreClick {
            svg_pos,
            hit,
            nearest,
        });
    }

    pub fn take_click(&mut self) -> Option<ScoreClick> {
        self.pending_click.take()
    }

    pub fn clear_selection(&mut self) {
        self.selected = None;
        self.click_addr = None;
        self.pending_click = None;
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
}
