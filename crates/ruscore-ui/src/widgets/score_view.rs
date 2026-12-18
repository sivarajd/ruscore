use crate::Backend;
use egui::{vec2, Color32, RichText, ScrollArea, TextureHandle, TextureOptions, Vec2};
use ruscore_core::NoteAddr;
use ruscore_layout::LayoutConfig;
use ruscore_render::{
    AddressBounds, compute_layout_for_score, render_svg, render_svg_metadata,
};

/// Score canvas: renders a score with hit-test note selection via render bounds.
///
/// SVG is rasterized via resvg 0.44 into an egui texture for display.
/// Supports note placement on staff click (Phase 5, item 19).
pub struct ScoreView {
    /// Zoom factor (1.0 = 100%).
    pub zoom: f32,
    /// Pan offset in screen pixels.
    pub pan_offset: Vec2,
    /// Currently selected note address.
    pub selected: Option<NoteAddr>,
    /// Last rendered SVG text (for debugging/fallback).
    svg_text: String,
    /// Last rendered SVG dimensions.
    svg_size: Vec2,
    /// Hit-test bounds for the current render.
    address_bounds: Vec<AddressBounds>,
    /// Whether we need to re-render (score changed).
    dirty: bool,
    /// egui texture handle of the rasterized score image.
    rasterized_texture: Option<TextureHandle>,
    /// Rasterized image dimensions.
    rasterized_size: Vec2,
    /// Last click position in SVG coordinates (for note placement).
    click_svg_pos: Option<egui::Pos2>,
    /// Nearest address bound at last click (staff/measure/voice for placement).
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
            dirty: true,
            rasterized_texture: None,
            rasterized_size: Vec2::ZERO,
            click_svg_pos: None,
            click_addr: None,
        }
    }
}

impl ScoreView {
    pub fn new() -> Self {
        Self::default()
    }

    /// Render the score view into the given egui UI area.
    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &mut Backend) {
        let score = backend.score();

        // Re-render if dirty or if not yet rendered.
        if self.dirty {
            match self.render_score(score, ui.ctx()) {
                Ok(()) => self.dirty = false,
                Err(e) => {
                    ui.label(format!("Render error: {e}"));
                    return;
                }
            }
        }

        // Display the rasterized SVG image (if available).
        if let Some(tex_handle) = &self.rasterized_texture {
            ui.add(egui::Image::new(tex_handle).max_size(self.rasterized_size * self.zoom));
        } else {
            ScrollArea::both().show(ui, |ui| {
                ui.label(RichText::new(format!(
                    "SVG bounds: {} notes",
                    self.address_bounds.len()
                ))
                .color(Color32::WHITE));
                if !self.svg_text.is_empty() {
                    ui.label(RichText::new(&self.svg_text).color(Color32::WHITE));
                }
            });
        }

        // Handle click-to-select notes using address bounds.
        let response = ui.response();
        if response.clicked_by(egui::PointerButton::Primary) {
            let pointer_pos = ui.ctx().pointer_interact_pos().unwrap_or_default();
            self.handle_hit_test(pointer_pos);
        }
    }

    fn render_score(
        &mut self,
        score: &ruscore_core::Score,
        ctx: &egui::Context,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let layout = compute_layout_for_score(score, &LayoutConfig::default());
        let svg = render_svg(score)?;
        let metadata = render_svg_metadata(score, &layout)?;

        self.svg_text = svg.clone();
        self.svg_size = vec2(metadata.width.max(1.0), metadata.height.max(1.0));
        self.address_bounds = metadata.address_bounds;

        // Rasterize SVG using resvg 0.44.
        // Parse SVG string into usvg::Tree, render to tiny_skia Pixmap, upload as egui texture.
        let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default())?;
        let size = tree.size().to_int_size();
        let width = size.width() as u32;
        let height = size.height() as u32;
        let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height).ok_or("Pixmap creation failed")?;
        // Fill the pixmap with white first: the SVG background is transparent, so
        // without an opaque backing the dark UI shows through and the black staff
        // lines become almost invisible in dark themes.
        pixmap.fill(resvg::tiny_skia::Color::from_rgba8(255, 255, 255, 255));
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::default(),
            &mut pixmap.as_mut(),
        );

        // Pixmap data is BGRA, premultiplied alpha. Convert to RGBA unmultiplied for egui.
        let rgba_bytes: Vec<u8> = pixmap.data().to_vec();

        let img = egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba_bytes);
        let tex_handle = ctx.load_texture("svg_rasterized", img, TextureOptions::default());

        self.rasterized_texture = Some(tex_handle);
        self.rasterized_size = vec2(width as f32, height as f32);

        Ok(())
    }

    fn handle_hit_test(&mut self, pointer_pos: egui::Pos2) {
        // Convert pointer position to SVG coordinates (account for pan + zoom).
        let svg_x = (pointer_pos.x - self.pan_offset.x) / self.zoom;
        let svg_y = (pointer_pos.y - self.pan_offset.y) / self.zoom;

        self.click_svg_pos = Some(egui::Pos2::new(svg_x, svg_y));

        // Find the address bound that contains this point (for selection).
        let mut hit: Option<NoteAddr> = None;
        for bounds in &self.address_bounds {
            if svg_x >= bounds.x
                && svg_x <= bounds.x + bounds.width
                && svg_y >= bounds.y
                && svg_y <= bounds.y + bounds.height
            {
                hit = Some(NoteAddr {
                    part: bounds.part,
                    staff: bounds.staff,
                    measure: bounds.measure,
                    voice: bounds.voice,
                    note: bounds.note,
                });
                break;
            }
        }

        // If nothing directly hit, find nearest bound by center distance (for placement).
        if hit.is_none() {
            let mut nearest: Option<(f32, NoteAddr)> = None;
            for bounds in &self.address_bounds {
                let cx = bounds.x + bounds.width / 2.0;
                let cy = bounds.y + bounds.height / 2.0;
                let dist = ((svg_x - cx).powi(2) + (svg_y - cy).powi(2)).sqrt();
                match nearest {
                    Some((d, _)) if dist >= d => {}
                    _ => nearest = Some((dist, NoteAddr {
                        part: bounds.part,
                        staff: bounds.staff,
                        measure: bounds.measure,
                        voice: bounds.voice,
                        note: bounds.note,
                    })),
                }
            }
            self.click_addr = nearest.map(|(_, a)| a);
        } else {
            self.click_addr = hit.clone();
        }

        self.selected = hit;
    }

    /// Returns the last click position in SVG coordinates, if any.
    pub fn click_svg_pos(&self) -> Option<egui::Pos2> {
        self.click_svg_pos
    }

    /// Returns the nearest address bound at last click (staff/measure/voice for placement).
    pub fn click_addr(&self) -> Option<NoteAddr> {
        self.click_addr.clone()
    }

    /// Returns the rendered SVG size.
    pub fn svg_size(&self) -> Vec2 {
        self.svg_size
    }

    /// Mark the view as dirty so it re-renders on the next frame.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }
}
