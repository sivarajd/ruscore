use crate::fonts;
use crate::widgets::entry_note::{EntryNote, EntryPlace, FARTHEST};
use crate::widgets::page_lines::{Drawing, PageLines};
use crate::{Backend, Theme};
use egui::{
    vec2, Color32, Modifiers, Pos2, Rect, ScrollArea, Sense, Stroke, Vec2,
};
use ruscore_core::brackets::BracketSpan;
use ruscore_core::percussion::{is_kit_part, kit_note, nearest_kit_piece};
use ruscore_core::player_parts::{player_name, player_part};
use ruscore_core::{clef_at_note, signature_source, tab, NoteAddr, SignatureAddr, SignatureKind};
use ruscore_render::{
    sheet_layout, AddressBounds, BarBounds, BracketBounds, LyricBounds, Margin, Sheet,
    SignatureBounds,
};
use std::collections::BTreeMap;

/// Click event emitted when the user clicks inside the score sheet.
#[derive(Debug, Clone)]
pub struct ScoreClick {
    pub svg_pos: Pos2,
    pub hit: Option<NoteAddr>,
    pub nearest: Option<NoteAddr>,
    pub pitch_index: Option<usize>,
    /// Clef or signature under the pointer, when there is no note.
    pub signature: Option<SignatureAddr>,
    /// Bracket under the pointer, when there is nothing else.
    pub bracket: Option<BracketSpan>,
    /// Word of the lyrics under the pointer, by its note and verse, when there is nothing else.
    pub lyric: Option<(NoteAddr, u8)>,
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

/// How far one zoom in or out goes.
pub const ZOOM_STEP: f32 = 0.05;

/// Score canvas: renders a score SVG via resvg (Leland SMuFL font) into a reusable egui texture.
///
/// Supports single click, Ctrl+Click (list selection), Shift+Click (range selection),
/// and Shift+Drag (rectangular marquee selection), matching MuseScore.
pub struct ScoreView {
    /// Zoom factor (1.0 = 100%).
    pub zoom: f32,
    /// Keep the whole page width in view, until the user picks a zoom.
    fit_width: bool,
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
    sheet: Sheet,
    /// Last rendered SVG logical size.
    svg_size: Vec2,
    /// Hit-test bounds for the current render.
    address_bounds: Vec<AddressBounds>,
    /// Where the bars were drawn.
    bar_bounds: Vec<BarBounds>,
    /// Where clefs and signatures were drawn.
    signatures: Vec<SignatureBounds>,
    /// Selected clef or signature, at the bar where it takes effect.
    selected_signatures: Vec<SignatureAddr>,
    /// Where brackets were drawn.
    brackets: Vec<BracketBounds>,
    selected_bracket: Option<BracketSpan>,
    /// Where the words of the lyrics were drawn.
    lyrics: Vec<LyricBounds>,
    selected_lyric: Option<(NoteAddr, u8)>,
    /// Backend score revision reflected in the current texture.
    rendered_revision: u64,
    /// Manual dirty flag.
    dirty: bool,
    /// The painted page.
    lines: PageLines,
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
    /// What a click enters in Note Input mode.
    entry_note: EntryNote,
    /// Where the cursor was when the view last moved to show it.
    cursor_shown: Option<NoteAddr>,
    /// Slot and string (counted from the lowest) being edited on a tab staff.
    string_cursor: Option<(NoteAddr, u8)>,
    /// Active playback note addresses (empty when stopped).
    active_playback: Vec<NoteAddr>,
    /// Where the view last scrolled to keep up with playback (`None` when stopped).
    followed: Option<Followed>,
    /// Last drawn screen rect of the rendered score image (for anchored popovers).
    last_image_rect: Option<Rect>,
}

/// The place in the score that the view has already been scrolled to during playback.
#[derive(Clone, Copy, PartialEq)]
struct Followed {
    /// First bar and top edge of the line being played.
    line: (usize, f32),
    /// Bar being played, and the note within it when the bar is wider than the view.
    bar: (usize, usize),
}

/// The largest whole percentage that shows a page of `width` in `room`. Never above 100%, nor so
/// small in a narrow window that the notes cannot be read.
fn zoom_to_fit(width: f32, room: f32) -> f32 {
    ((room / width.max(1.0) * 100.0).floor() / 100.0).clamp(0.6, 1.0)
}

impl Default for ScoreView {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            fit_width: true,
            pan_offset: Vec2::ZERO,
            selected: None,
            selected_pitches: Vec::new(),
            selected_items: Vec::new(),
            selection_anchor: None,
            sheet: Sheet::default(),
            svg_size: Vec2::ZERO,
            address_bounds: Vec::new(),
            bar_bounds: Vec::new(),
            signatures: Vec::new(),
            selected_signatures: Vec::new(),
            brackets: Vec::new(),
            selected_bracket: None,
            lyrics: Vec::new(),
            selected_lyric: None,
            rendered_revision: 0,
            dirty: true,
            lines: PageLines::default(),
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
            entry_note: EntryNote::default(),
            cursor_shown: None,
            string_cursor: None,
            active_playback: Vec::new(),
            followed: None,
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

    pub fn set_entry_note(&mut self, note: EntryNote) {
        self.entry_note = note;
    }

    pub fn set_string_cursor(&mut self, cursor: Option<(NoteAddr, u8)>) {
        self.string_cursor = cursor;
    }

    pub fn set_active_playback(&mut self, addrs: Vec<NoteAddr>) {
        self.active_playback = addrs;
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &Backend) {
        let rev = backend.score_revision();
        if self.dirty || self.rendered_revision != rev {
            match self.render_score(backend.score(), backend.shown_part(), backend.bars_per_line()) {
                Ok(()) => {
                    self.dirty = false;
                    self.rendered_revision = rev;
                }
                Err(e) => {
                    ui.colored_label(Theme::error_text(ui.visuals()), format!("Render error: {e}"));
                    return;
                }
            }
        }

        if let Some(e) = self.lines.error() {
            ui.colored_label(Theme::error_text(ui.visuals()), format!("Render error: {e}"));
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
                        if self.fit_width {
                            // The page has a line around it.
                            let room = ui.available_width() - 2.0;
                            self.zoom = zoom_to_fit(self.svg_size.x, room);
                        }
                        // Centering a page wider than the view would push its left edge out of
                        // reach of the scroll bar.
                        let page_width = self.svg_size.x * self.zoom;
                        let align = if page_width > ui.available_width() {
                            egui::Align::Min
                        } else {
                            egui::Align::Center
                        };
                        ui.with_layout(egui::Layout::top_down(align), |ui| {
                            if !self.lines.is_empty() {
                                let display_size = self.svg_size * self.zoom;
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
                                        let (_, response) = ui.allocate_exact_size(
                                            display_size,
                                            Sense::click_and_drag(),
                                        );
                                        self.lines.paint(ui, response.rect, self.svg_size.x);
                                        drawn_image_rect = Some(response.rect);
                                        let scale = display_size / self.svg_size.max(Vec2::splat(1.0));
                                        let visible = ui.clip_rect().translate(-response.rect.min.to_vec2());
                                        let visible = Rect::from_min_max(
                                            (visible.min.to_vec2() / scale).to_pos2(),
                                            (visible.max.to_vec2() / scale).to_pos2(),
                                        );
                                        let mut shift = Vec2::ZERO;
                                        if !self.active_playback.is_empty() {
                                            shift = self.follow_playback(visible);
                                        } else if !backend.is_playing() {
                                            // Rests keep the place; stopping forgets it.
                                            self.followed = None;
                                            shift = self.follow_cursor(visible);
                                        }
                                        if shift != Vec2::ZERO {
                                            ui.scroll_with_delta(-shift * scale);
                                        }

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
                                                if b.voice != self.active_voice
                                                    && !is_undrawn_rest(b, backend.score())
                                                {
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

                                        // Every place the selected clef, signature, bracket or word is drawn.
                                        let signs = self.drawn_selected_signature(backend.score());
                                        let signs = signs.map(|b| (b.x, b.y, b.width, b.height));
                                        let picked = |b: &&BracketBounds| Some(b.span) == self.selected_bracket;
                                        let brackets = self.brackets.iter().filter(picked);
                                        let brackets = brackets.map(|b| (b.x, b.y, b.width, b.height));
                                        let words = self.lyrics.iter().filter(|b| self.is_selected_lyric(b));
                                        let words = words.map(|b| (b.x, b.y, b.width, b.height));
                                        for (x, y, width, height) in signs.chain(brackets).chain(words) {
                                            let rect = Rect::from_min_max(
                                                to_screen(x, y),
                                                to_screen(x + width, y + height),
                                            );
                                            painter.rect(
                                                rect,
                                                3.0,
                                                Theme::ACCENT.gamma_multiply(0.18),
                                                Stroke::new(1.4, Theme::ACCENT),
                                                egui::StrokeKind::Outside,
                                            );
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
                                                let frets = fret_labels(sel, backend.score());

                                                if let Some(frets) = frets {
                                                    // Tab note: repaint its fret numbers on accent tiles.
                                                    for (i, (label, y)) in
                                                        frets.iter().zip(&head_ys).enumerate()
                                                    {
                                                        if sel_pis.is_some_and(|p| !p.contains(&i)) {
                                                            continue;
                                                        }
                                                        let size = vec2(
                                                            (0.7 * label.len() as f32 + 0.4) * space,
                                                            space,
                                                        );
                                                        let center =
                                                            to_screen(b.x + b.width * 0.5, *y);
                                                        painter.rect_filled(
                                                            Rect::from_center_size(
                                                                center,
                                                                size * scale_to_screen_y,
                                                            ),
                                                            2.0,
                                                            Theme::ACCENT,
                                                        );
                                                        painter.text(
                                                            center,
                                                            egui::Align2::CENTER_CENTER,
                                                            label,
                                                            egui::FontId::proportional(
                                                                1.2 * space * scale_to_screen_y,
                                                            ),
                                                            Color32::WHITE,
                                                        );
                                                    }
                                                } else if head_ys.is_empty() {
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
                                                if let Some(b) = self.cursor_bound() {
                                                    let (top, bottom) = tab_staff_span(b, backend.score())
                                                        .unwrap_or((b.y, b.y + b.height));
                                                    let x = if b.note == cur.note {
                                                        to_screen(b.x, b.y).x - 4.0
                                                    } else {
                                                        to_screen(b.x + b.width, b.y).x + 6.0
                                                    };
                                                    let y0 = to_screen(b.x, top).y - 10.0;
                                                    let y1 = to_screen(b.x, bottom).y + 10.0;
                                                    painter.line_segment(
                                                        [Pos2::new(x, y0), Pos2::new(x, y1)],
                                                        Stroke::new(2.0, caret_color),
                                                    );
                                                }
                                            }

                                            // On tablature a click picks a string; there is no note to preview.
                                            let hovers_tab = response.hover_pos().is_some_and(|p| {
                                                self.snap_string_at(to_svg(p), backend.score()).is_some()
                                            });
                                            let hover = response.hover_pos().filter(|_| !hovers_tab);
                                            let place = hover.and_then(|p| self.entry_place(to_svg(p), backend.score()));
                                            if let Some(place) = place {
                                                // The note takes the place of the pointer, which would hide it.
                                                let on_screen = to_screen(place.x, place.middle_line);
                                                let place = EntryPlace {
                                                    x: on_screen.x,
                                                    middle_line: on_screen.y,
                                                    space: place.space * scale_to_screen_y,
                                                    ..place
                                                };
                                                let color = caret_color.gamma_multiply(0.75);
                                                self.entry_note.paint(painter, &place, color);
                                                ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                                            } else if hover.is_some() {
                                                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                                            }
                                        }

                                        // Outline the string that typed frets go to.
                                        if let Some((addr, string)) = &self.string_cursor {
                                            let bound = self
                                                .address_bounds
                                                .iter()
                                                .find(|b| bound_to_addr(b) == *addr);
                                            let line = bound.and_then(|b| {
                                                let (_, bottom) = tab_staff_span(b, backend.score())?;
                                                let space = b.height / 1.2;
                                                Some((b, bottom - f32::from(string - 1) * space, space))
                                            });
                                            if let Some((b, y, space)) = line {
                                                painter.rect_stroke(
                                                    Rect::from_center_size(
                                                        to_screen(b.x + b.width * 0.5, y),
                                                        vec2(2.0, 1.3) * space * scale_to_screen_y,
                                                    ),
                                                    3.0,
                                                    Stroke::new(1.6, Theme::ACCENT),
                                                    egui::StrokeKind::Outside,
                                                );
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

    /// Draw the score, or one instrument of it. Addresses on the page are those of the score
    /// either way.
    fn render_score(
        &mut self,
        score: &ruscore_core::Score,
        part: Option<usize>,
        bars_per_line: Option<usize>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let own = part.and_then(|p| player_part(score, p).map(|music| (p, player_name(score, p), music)));
        let player = own.as_ref().map(|(_, name, _)| name.as_str());
        let engraved = ruscore_core::engraved_score(own.as_ref().map_or(score, |(.., music)| music));
        let score = engraved.as_ref();
        fonts::share_fonts();
        let (layout, config) = sheet_layout(score, bars_per_line);
        let margin = fonts::names_width(score, layout.rows.len());
        let names = |row: usize, line: &str| fonts::part_names(line, score, row == 0, margin);
        self.sheet.draw(score, &layout, &config, &Margin { width: margin, names: &names })?;
        let (width, height) = self.sheet.size();
        let block = fonts::title_block(width, &score.metadata, player);

        let mut drawings = Vec::new();
        if block.music_top > 0.0 {
            drawings.push(Drawing { svg: block.title.into(), top: 0.0, height: block.music_top });
        }
        self.address_bounds.clear();
        self.bar_bounds.clear();
        self.lyrics.clear();
        self.signatures.clear();
        self.brackets.clear();
        // The only instrument on the page may be one of several in the score.
        let part_of = |p: usize| own.as_ref().map_or(p, |(part, ..)| *part);
        for (line, shift) in self.sheet.lines() {
            let down = block.music_top + shift;
            drawings.push(Drawing { svg: line.svg.clone(), top: line.top + down, height: line.height });
            self.address_bounds.extend(line.notes.iter().cloned().map(|mut b| {
                (b.part, b.y) = (part_of(b.part), b.y + down);
                b
            }));
            self.bar_bounds.extend(line.bars.iter().map(|b| BarBounds { part: part_of(b.part), y: b.y + down, ..*b }));
            self.lyrics.extend(line.lyrics.iter().cloned().map(|mut b| {
                (b.addr.part, b.y) = (part_of(b.addr.part), b.y + down);
                b
            }));
            self.signatures.extend(line.signatures.iter().map(|b| {
                let addr = SignatureAddr { part: part_of(b.addr.part), ..b.addr };
                SignatureBounds { addr, y: b.y + down, ..*b }
            }));
            self.brackets.extend(line.brackets.iter().map(|b| {
                let span = match b.span {
                    BracketSpan::Parts { first, last } => BracketSpan::Parts { first: part_of(first), last: part_of(last) },
                    BracketSpan::Staves { part, first, last } => BracketSpan::Staves { part: part_of(part), first, last },
                };
                BracketBounds { span, y: b.y + down, ..*b }
            }));
        }
        let music_end = block.music_top + height;
        if block.copyright_height > 0.0 {
            drawings.push(Drawing { svg: block.copyright.into(), top: music_end, height: block.copyright_height });
        }
        self.svg_size = vec2(width.max(1.0), (music_end + block.copyright_height).max(1.0));
        self.lines.set(drawings);
        Ok(())
    }

    /// The note or rest at the entry cursor, or the last of its bar when the cursor is after it.
    fn cursor_bound(&self) -> Option<&AddressBounds> {
        let cursor = self.entry_cursor.as_ref()?;
        let in_bar = |b: &&AddressBounds| {
            (b.part, b.staff, b.measure) == (cursor.part, cursor.staff, cursor.measure)
        };
        self.address_bounds
            .iter()
            .find(|b| bound_to_addr(b) == *cursor)
            .or_else(|| self.address_bounds.iter().filter(in_bar).max_by_key(|b| b.note))
    }

    /// How far the view, showing `visible` of the page, must move to show the entry cursor. It
    /// moves only when the cursor has, so the page can be scrolled freely in between.
    fn follow_cursor(&mut self, visible: Rect) -> Vec2 {
        if self.cursor_shown == self.entry_cursor {
            return Vec2::ZERO;
        }
        let Some(b) = self.cursor_bound() else {
            return Vec2::ZERO;
        };
        // With its whole staff, and a little of what comes next.
        let room = vec2(40.0, 7.0 * b.height / 1.2);
        let place = Rect::from_min_size(Pos2::new(b.x, b.y), vec2(b.width, b.height));
        let place = place.expand2(room).intersect(Rect::from_min_size(Pos2::ZERO, self.svg_size));
        let first = self.cursor_shown.is_none();
        self.cursor_shown = self.entry_cursor.clone();
        if first {
            return Vec2::ZERO;
        }
        let along = |place: egui::Rangef, shown: egui::Rangef| {
            if place.min < shown.min || place.span() > shown.span() {
                place.min - shown.min
            } else {
                (place.max - shown.max).max(0.0)
            }
        };
        vec2(
            along(place.x_range(), visible.x_range()),
            along(place.y_range(), visible.y_range()),
        )
    }

    /// Where the notes of every bar are.
    fn bars(&self) -> BTreeMap<usize, Rect> {
        let mut bars: BTreeMap<usize, Rect> = BTreeMap::new();
        for b in &self.address_bounds {
            let rect = Rect::from_min_size(Pos2::new(b.x, b.y), vec2(b.width, b.height));
            bars.entry(b.measure).and_modify(|r| *r = r.union(rect)).or_insert(rect);
        }
        bars
    }

    /// The first bar of every line, and where its notes are.
    fn lines(bars: &BTreeMap<usize, Rect>) -> Vec<(usize, Rect)> {
        let mut lines: Vec<(usize, Rect)> = Vec::new();
        // Bars run left to right, so a line starts at any bar that is not right of the last.
        let mut last_right = f32::INFINITY;
        for (&measure, rect) in bars {
            match lines.last_mut() {
                Some(line) if rect.min.x > last_right => line.1 = line.1.union(*rect),
                _ => lines.push((measure, *rect)),
            }
            last_right = rect.max.x;
        }
        lines
    }

    /// First and last bar of the line that `measure` is on, of a score with `count` bars.
    pub fn line_of(&self, measure: usize, count: usize) -> (usize, usize) {
        let lines = Self::lines(&self.bars());
        let after = lines.partition_point(|line| line.0 <= measure);
        let first = after.checked_sub(1).map_or(0, |i| lines[i].0);
        (first, lines.get(after).map_or(count, |line| line.0).saturating_sub(1))
    }

    /// How far the view, showing `visible` of the page, must move to show the music being played.
    /// It moves only when playback reaches another line or bar, so the reader can scroll freely
    /// in between. Everything is in SVG units.
    fn follow_playback(&mut self, visible: Rect) -> Vec2 {
        /// Room kept around the notes for lyrics, dynamics and ledger lines.
        const MARGIN: f32 = 36.0;
        let Some(note) = self
            .active_playback
            .iter()
            .filter_map(|a| self.address_bounds.iter().find(|b| bound_to_addr(b) == *a))
            .max_by_key(|b| (b.measure, b.note))
        else {
            return Vec2::ZERO;
        };
        let (playing, note_index) = (note.measure, note.note);
        let note_x = (note.x, note.x + note.width);

        let bars = self.bars();
        let lines = Self::lines(&bars);
        let Some((first_bar, line)) = lines.into_iter().rev().find(|line| line.0 <= playing) else {
            return Vec2::ZERO;
        };
        let line = line.expand(MARGIN);
        let bar = bars[&playing].x_range().expand(MARGIN * 0.5);
        let bar_fits = bar.span() <= visible.width();

        let now = Followed {
            line: (first_bar, line.min.y),
            bar: (playing, if bar_fits { 0 } else { note_index }),
        };
        let before = self.followed.replace(now);
        let mut shift = Vec2::ZERO;

        if before.is_none_or(|f| f.line.0 != first_bar) && (line.min.y < visible.min.y || line.max.y > visible.max.y) {
            shift.y = line.min.y - visible.min.y;
            if line.height() > visible.height() {
                // Too tall to show whole: keep the same instruments in view from line to line.
                let same_place = before.map_or(0.0, |f| line.min.y - f.line.1);
                let moved = visible.translate(vec2(0.0, same_place));
                if moved.min.y >= line.min.y && moved.max.y <= line.max.y {
                    shift.y = same_place;
                }
            }
        }
        if before.is_none_or(|f| f.bar != now.bar) {
            let (left, right) = if bar_fits { (bar.min, bar.max) } else { note_x };
            if left < visible.min.x || right > visible.max.x {
                shift.x = left - MARGIN * 0.5 - visible.min.x;
            }
        }
        shift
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
        let hit = hit
            .or_else(|| self.rest_at(svg_pos, score).map(bound_to_addr))
            .or_else(|| {
                let sign = self.signature_at(svg_pos, score).is_some()
                    || self.bracket_at(svg_pos).is_some()
                    || self.lyric_at(svg_pos).is_some();
                self.empty_bar_at(svg_pos, score).filter(|_| !sign).map(bound_to_addr)
            });

        let nearest = hit
            .clone()
            .or_else(|| self.nearest_bound(svg_pos, score).map(bound_to_addr));
        (hit, nearest, hit_pitch)
    }

    /// The rest drawn at `svg_pos`. Rests are taller than the bounds the renderer gives them, and
    /// a whole rest hangs above the middle of its bounds.
    fn rest_at(&self, svg_pos: Pos2, score: &ruscore_core::Score) -> Option<&AddressBounds> {
        self.address_bounds.iter().find(|b| {
            let space = (b.height / 1.2).max(1.0);
            let area = Rect::from_min_size(Pos2::new(b.x, b.y), vec2(b.width, b.height));
            area.expand2(vec2(0.25, 0.9) * space).contains(svg_pos)
                && is_rest(b, score)
                && !is_undrawn_rest(b, score)
        })
    }

    /// The nearest rest of the bar at `svg_pos`, if there is nothing but rests in that bar.
    fn empty_bar_at(&self, svg_pos: Pos2, score: &ruscore_core::Score) -> Option<&AddressBounds> {
        let bar = self.bar_at(svg_pos)?;
        let measure = score.parts.get(bar.part)?.staves.get(bar.staff)?.measures.get(bar.measure)?;
        if !measure.voices.iter().flatten().all(|note| note.is_rest) {
            return None;
        }
        self.nearest_bound(svg_pos, score).filter(|b| !is_undrawn_rest(b, score))
    }

    fn bar_at(&self, svg_pos: Pos2) -> Option<&BarBounds> {
        self.bar_bounds.iter().find(|b| {
            Rect::from_min_size(Pos2::new(b.x, b.y), vec2(b.width, b.height)).contains(svg_pos)
        })
    }

    fn emit_click(&mut self, svg_pos: Pos2, modifiers: Modifiers, score: &ruscore_core::Score) {
        let (hit, nearest, hit_pitch) = self.hit_test_at(svg_pos, score);
        self.click_addr = nearest.clone();
        let signature = if hit.is_none() { self.signature_at(svg_pos, score) } else { None };
        let free = hit.is_none() && signature.is_none();
        let bracket = if free { self.bracket_at(svg_pos) } else { None };
        let lyric = if free && bracket.is_none() { self.lyric_at(svg_pos) } else { None };
        self.pending_click = Some(ScoreClick {
            svg_pos,
            hit,
            nearest,
            pitch_index: hit_pitch,
            signature,
            bracket,
            lyric,
            modifiers,
        });
    }

    /// The bracket drawn at or right beside `svg_pos`.
    fn bracket_at(&self, svg_pos: Pos2) -> Option<BracketSpan> {
        const NEAR: f32 = 2.5;
        let area = |b: &BracketBounds| Rect::from_min_size(Pos2::new(b.x, b.y), vec2(b.width, b.height));
        let near = self.brackets.iter().filter(|b| area(b).expand(NEAR).contains(svg_pos));
        let off = |b: &BracketBounds| (area(b).center().x - svg_pos.x).abs();
        near.min_by(|a, b| off(a).total_cmp(&off(b))).map(|b| b.span)
    }

    /// The word of the lyrics drawn at `svg_pos`.
    fn lyric_at(&self, svg_pos: Pos2) -> Option<(NoteAddr, u8)> {
        let area = |b: &LyricBounds| Rect::from_min_size(Pos2::new(b.x, b.y), vec2(b.width, b.height));
        let near = self.lyrics.iter().filter(|b| area(b).expand(2.0).contains(svg_pos));
        let off = |b: &LyricBounds| area(b).distance_sq_to_pos(svg_pos);
        near.min_by(|a, b| off(a).total_cmp(&off(b))).map(|b| (b.addr.clone(), b.verse))
    }

    fn is_selected_lyric(&self, b: &LyricBounds) -> bool {
        self.selected_lyric.as_ref().is_some_and(|(addr, verse)| *addr == b.addr && *verse == b.verse)
    }

    /// The selected word of the lyrics, by its note and verse.
    pub fn selected_lyric(&self) -> Option<&(NoteAddr, u8)> {
        self.selected_lyric.as_ref()
    }

    pub fn select_lyric(&mut self, word: (NoteAddr, u8)) {
        self.clear_selection();
        self.selected_lyric = Some(word);
    }

    pub fn selected_bracket(&self) -> Option<BracketSpan> {
        self.selected_bracket
    }

    pub fn select_bracket(&mut self, span: BracketSpan) {
        self.clear_selection();
        self.selected_bracket = Some(span);
    }

    /// The clef or signature drawn at `svg_pos`, at the bar where it takes effect.
    fn signature_at(&self, svg_pos: Pos2, score: &ruscore_core::Score) -> Option<SignatureAddr> {
        let inside = |b: &&SignatureBounds| {
            Rect::from_min_size(Pos2::new(b.x, b.y), vec2(b.width, b.height)).contains(svg_pos)
        };
        let middle = |b: &&SignatureBounds| (b.x + b.width / 2.0 - svg_pos.x).abs();
        let hit = self
            .signatures
            .iter()
            .filter(inside)
            .min_by(|a, b| middle(a).total_cmp(&middle(b)))?;
        Some(signature_source(score, hit.addr))
    }

    fn drawn_selected_signature<'a>(
        &'a self,
        score: &'a ruscore_core::Score,
    ) -> impl Iterator<Item = &'a SignatureBounds> {
        self.signatures.iter().filter(move |b| {
            self.selected_signatures.iter().any(|sel| {
                let source = signature_source(score, b.addr);
                // Keys and meters belong to every staff, a clef to its own.
                let staff = sel.kind != SignatureKind::Clef
                    || (source.part, source.staff) == (sel.part, sel.staff);
                source.kind == sel.kind && source.measure == sel.measure && staff
            })
        })
    }

    /// The selected clef or signature; the first one picked when there are several clefs.
    pub fn selected_signature(&self) -> Option<SignatureAddr> {
        self.selected_signatures.first().copied()
    }

    /// Several of them are always clefs.
    pub fn selected_signatures(&self) -> &[SignatureAddr] {
        &self.selected_signatures
    }

    pub fn select_signature(&mut self, at: SignatureAddr) {
        self.select_signatures(vec![at]);
    }

    pub fn select_signatures(&mut self, all: Vec<SignatureAddr>) {
        self.clear_selection();
        self.selected_signatures = all;
    }

    fn has_clefs(&self) -> bool {
        self.selected_signature().is_some_and(|s| s.kind == SignatureKind::Clef)
    }

    /// Ctrl+Click: add a clef to the selected ones, or take it out. Keys and meters belong to
    /// every staff, so those are selected alone.
    pub fn toggle_signature(&mut self, at: SignatureAddr) {
        if at.kind != SignatureKind::Clef || !self.has_clefs() {
            self.select_signature(at);
        } else if let Some(i) = self.selected_signatures.iter().position(|s| *s == at) {
            self.selected_signatures.remove(i);
        } else {
            self.selected_signatures.push(at);
        }
    }

    /// Shift+Click: select the clefs of all staves from the first selected one to `part` and
    /// `staff`. False when no clef is selected.
    pub fn extend_clefs(&mut self, score: &ruscore_core::Score, part: usize, staff: usize) -> bool {
        let Some(anchor) = self.selected_signature().filter(|_| self.has_clefs()) else {
            return false;
        };
        let (from, to) = ((anchor.part, anchor.staff), (part, staff));
        let staves = score.parts.iter().enumerate().flat_map(|(p, part)| {
            (0..part.staves.len()).map(move |s| (p, s))
        });
        let others = staves.filter(|at| (from.min(to)..=from.max(to)).contains(at) && *at != from);
        let clefs = others.map(|(part, staff)| signature_source(score, SignatureAddr { part, staff, ..anchor }));
        self.selected_signatures = std::iter::once(anchor).chain(clefs).collect();
        true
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
        self.selected_signatures.clear();
        self.selected_bracket = None;
        self.selected_lyric = None;
        self.selected = addr.clone();
        self.selected_pitches.clear();
        self.selection_anchor = addr.clone();
        self.selected_items = addr.into_iter().collect();
    }

    pub fn set_single_notehead_selection(&mut self, addr: NoteAddr, pitch_index: Option<usize>) {
        self.selected_signatures.clear();
        self.selected_bracket = None;
        self.selected_lyric = None;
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
        self.selected_signatures.clear();
        self.selected_bracket = None;
        self.selected_lyric = None;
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
        self.selected_signatures.clear();
        self.selected_bracket = None;
        self.selected_lyric = None;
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

    /// Let go of everything selected that is not on this instrument.
    pub fn select_only_in(&mut self, part: usize) {
        self.selected_items.retain(|a| a.part == part);
        self.selected_pitches.retain(|(a, _)| a.part == part);
        if self.selected.as_ref().is_some_and(|a| a.part != part) {
            self.selected = self.selected_items.last().cloned();
        }
        self.selection_anchor.take_if(|a| a.part != part);
        self.selected_signatures.retain(|s| s.part == part);
        self.selected_lyric.take_if(|(addr, _)| addr.part != part);
        self.selected_bracket
            .take_if(|span| !matches!(span, BracketSpan::Staves { part: owner, .. } if *owner == part));
    }

    pub fn clear_selection(&mut self) {
        self.selected_signatures.clear();
        self.selected_bracket = None;
        self.selected_lyric = None;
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
        self.fit_width = false;
        // Rounded so that repeated steps stay on whole percentages.
        self.zoom = (((self.zoom + delta) * 100.0).round() / 100.0).clamp(0.4, 3.0);
    }

    /// Go back to showing the whole page width.
    pub fn reset_zoom(&mut self) {
        self.fit_width = true;
    }

    /// Note or rest drawn closest to `svg_pos`, in the bar that is there if there is one. On tablature only the distance along the staff
    /// counts, because any string may be meant.
    fn nearest_bound(&self, svg_pos: Pos2, score: &ruscore_core::Score) -> Option<&AddressBounds> {
        let distance = |b: &AddressBounds| {
            let dx = svg_pos.x - (b.x + b.width * 0.5);
            let dy = match tab_staff_span(b, score) {
                Some((top, bottom)) => svg_pos.y - svg_pos.y.clamp(top, bottom),
                None => svg_pos.y - (b.y + b.height * 0.5),
            };
            dx * dx + dy * dy
        };
        let closest = |bar: Option<&BarBounds>| {
            let there = |b: &&AddressBounds| {
                bar.is_none_or(|bar| (b.part, b.staff, b.measure) == (bar.part, bar.staff, bar.measure))
            };
            let bounds = self.address_bounds.iter().filter(there);
            bounds.min_by(|a, b| distance(a).total_cmp(&distance(b)))
        };
        self.bar_at(svg_pos).and_then(|bar| closest(Some(bar))).or_else(|| closest(None))
    }

    /// Line position and string (counted from the lowest) nearest to `svg_pos`, when it is
    /// closest to a tab staff.
    pub fn snap_string_at(&self, svg_pos: Pos2, score: &ruscore_core::Score) -> Option<(f32, u8)> {
        let b = self.nearest_bound(svg_pos, score)?;
        let (top, bottom) = tab_staff_span(b, score)?;
        let space = b.height / 1.2;
        let above = ((bottom - svg_pos.y.clamp(top, bottom)) / space).round();
        Some((bottom - above * space, above as u8 + 1))
    }

    /// The pitch that a click at `svg_pos` means, on the staff nearest to it.
    pub fn snap_pitch_at(&self, svg_pos: Pos2, score: &ruscore_core::Score) -> Option<ruscore_core::Pitch> {
        self.snap_at(svg_pos, score).map(|(_, pitch)| pitch)
    }

    /// Where a click at `svg_pos` puts a note, unless that is far from any staff.
    fn entry_place(&self, svg_pos: Pos2, score: &ruscore_core::Score) -> Option<EntryPlace> {
        let (mut place, pitch) = self.snap_at(svg_pos, score)?;
        if place.steps.abs() > FARTHEST {
            return None;
        }
        let part = score.parts.get(self.nearest_bound(svg_pos, score)?.part)?;
        if let Some(piece) = nearest_kit_piece(part, &pitch).filter(|_| is_kit_part(part)) {
            // On a drum staff a click enters the closest drum.
            place.head = kit_note(piece, ruscore_core::Duration::Quarter).note_head;
            place.steps = piece.staff_position.map_or(place.steps, i32::from);
        }
        place.stem_up = self.active_voice.is_multiple_of(2) && place.steps < 0;
        Some(place)
    }

    /// Snap `svg_pos` to the nearest line or space of the staff nearest to it: where that is, and
    /// the pitch it means in that staff's clef.
    fn snap_at(
        &self,
        svg_pos: Pos2,
        score: &ruscore_core::Score,
    ) -> Option<(EntryPlace, ruscore_core::Pitch)> {
        let b = self.nearest_bound(svg_pos, score)?;

        let staff = score.parts.get(b.part)?.staves.get(b.staff)?;
        let note = staff
            .measures
            .get(b.measure)
            .and_then(|m| m.voices.get(b.voice))
            .and_then(|v| v.get(b.note))?;

        let space = (b.height / 1.2).max(1.0);
        let half_space = 0.5 * space;
        let anchor_y = b.y + b.height * 0.5;
        let clef_bottom = clef_bottom_diatonic(&clef_at_note(staff, b.measure, b.voice, b.note));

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
        let place = EntryPlace {
            x: svg_pos.x,
            middle_line: mid_line_y,
            steps: steps_from_mid,
            space,
            stem_up: steps_from_mid < 0,
            head: Default::default(),
        };
        let pitch = ruscore_core::Pitch { step, octave, alter: 0, microtone_cents: 0 };
        Some((place, pitch))
    }
}

pub(crate) fn clef_bottom_diatonic(clef: &ruscore_core::Clef) -> i32 {
    match clef {
        ruscore_core::Clef::Bass => 2 * 7 + 4,  // G2
        ruscore_core::Clef::Alto => 3 * 7 + 3,  // F3
        ruscore_core::Clef::Tenor => 3 * 7 + 1, // D3
        ruscore_core::Clef::Treble8vb => 3 * 7 + 2,
        ruscore_core::Clef::Treble8va => 5 * 7 + 2,
        ruscore_core::Clef::Bass8vb => 7 + 4,
        ruscore_core::Clef::Bass8va => 3 * 7 + 4,
        ruscore_core::Clef::Soprano => 4 * 7,
        ruscore_core::Clef::MezzoSoprano => 3 * 7 + 5,
        ruscore_core::Clef::Baritone => 2 * 7 + 6,
        _ => 4 * 7 + 2, // Treble and percussion E4
    }
}

pub(crate) fn pitch_diatonic(p: &ruscore_core::Pitch) -> i32 {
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

/// Top and bottom line of the tab staff that `b` is on, or `None` for other staves.
///
/// The renderer reports a rest two spaces above the bottom line and a note on the string of its
/// first pitch; a note that cannot be played is marked on the top line.
fn tab_staff_span(b: &AddressBounds, score: &ruscore_core::Score) -> Option<(f32, f32)> {
    let staff = score.parts.get(b.part)?.staves.get(b.staff)?;
    let lines = staff.tablature.as_ref()?.lines;
    let note = staff.measures.get(b.measure)?.voices.get(b.voice)?.get(b.note)?;
    let space = b.height / 1.2;
    let lines_below = match tab::positions(note).first() {
        _ if note.is_rest => 2.0,
        Some(position) => f32::from(position.string) - 1.0,
        None => f32::from(lines) - 1.0,
    };
    let bottom = b.y + b.height * 0.5 + lines_below * space;
    Some((bottom - (f32::from(lines) - 1.0) * space, bottom))
}

fn is_rest(b: &AddressBounds, score: &ruscore_core::Score) -> bool {
    let staff = score.parts.get(b.part).and_then(|part| part.staves.get(b.staff));
    let voice = staff.and_then(|s| s.measures.get(b.measure)?.voices.get(b.voice));
    voice.and_then(|v| v.get(b.note)).is_some_and(|note| note.is_rest)
}

/// Whether `b` is a rest on a linked tab staff, which only its notation staff shows.
fn is_undrawn_rest(b: &AddressBounds, score: &ruscore_core::Score) -> bool {
    score.parts.get(b.part).is_some_and(|part| {
        let measure = part.staves.get(b.staff).and_then(|s| s.measures.get(b.measure));
        let note = measure.and_then(|m| m.voices.get(b.voice)?.get(b.note));
        note.is_some_and(|n| n.is_rest) && tab::is_doubled_tab(part, b.staff)
    })
}

/// Fret numbers of a tab note, one per pitch; `None` for rests and other staves.
fn fret_labels(addr: &NoteAddr, score: &ruscore_core::Score) -> Option<Vec<String>> {
    let staff = score.parts.get(addr.part)?.staves.get(addr.staff)?;
    let measure = staff.measures.get(addr.measure)?;
    let note = measure.voices.get(addr.voice)?.get(addr.note)?;
    if !tab::is_tab_staff(staff) || note.is_rest {
        return None;
    }
    let frets = tab::positions(note);
    if frets.is_empty() {
        return Some(vec!["?".to_string()]);
    }
    Some(frets.iter().map(|p| p.fret.to_string()).collect())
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
    if let Some((_, bottom)) = tab_staff_span(b, score) {
        let frets = tab::positions(note);
        if frets.len() != note.pitches.len() {
            return vec![anchor_y];
        }
        let space = b.height / 1.2;
        return frets
            .iter()
            .map(|p| bottom - (f32::from(p.string) - 1.0) * space)
            .collect();
    }
    if note.pitches.len() == 1 {
        return vec![anchor_y];
    }

    let clef_bottom = clef_bottom_diatonic(&clef_at_note(staff, b.measure, b.voice, b.note));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A view of 16 empty bars, four to a line, with bar `bar` playing.
    fn view_playing(bar: usize) -> ScoreView {
        let setup = ruscore_core::setup::ScoreSetup {
            instruments: vec![ruscore_core::setup::InstrumentChoice::new(
                ruscore_core::instruments::preset("piano").unwrap(),
            )],
            bars: 16,
            ..Default::default()
        };
        let mut view = ScoreView::new();
        view.render_score(&setup.build().unwrap(), None, Some(4))
            .unwrap();
        play(&mut view, bar);
        view
    }

    fn play(view: &mut ScoreView, measure: usize) {
        view.set_active_playback(vec![NoteAddr {
            part: 0,
            staff: 0,
            measure,
            voice: 0,
            note: 0,
        }]);
    }

    fn bar_rect(view: &ScoreView, measure: usize) -> Rect {
        view.address_bounds
            .iter()
            .filter(|b| b.measure == measure)
            .map(|b| Rect::from_min_size(Pos2::new(b.x, b.y), vec2(b.width, b.height)))
            .fold(Rect::NOTHING, |a, b| a.union(b))
    }

    #[test]
    fn the_view_follows_playback_from_line_to_line() {
        let mut view = view_playing(0);
        let line = bar_rect(&view, 4).min.y - bar_rect(&view, 0).min.y;
        let mut shown = Rect::from_min_size(Pos2::ZERO, vec2(view.svg_size.x, line * 1.6));
        for bar in 0..16 {
            play(&mut view, bar);
            let shift = view.follow_playback(shown);
            assert!(shift.y == 0.0 || bar % 4 == 0, "moved within a line at bar {bar}");
            assert_eq!(shift.x, 0.0);
            shown = shown.translate(shift);
            assert!(shown.contains_rect(bar_rect(&view, bar)), "bar {bar} is out of view");
        }
        assert!(shown.min.y > line);
        // Scrolling away is respected until the next line; a repeat goes back up.
        play(&mut view, 13);
        assert_eq!(view.follow_playback(shown.translate(vec2(0.0, -line * 2.0))), Vec2::ZERO);
        play(&mut view, 0);
        shown = shown.translate(view.follow_playback(shown));
        assert!(shown.contains_rect(bar_rect(&view, 0)));
    }

    #[test]
    fn the_page_fits_until_a_zoom_is_picked() {
        assert_eq!(zoom_to_fit(1088.0, 1001.0), 0.92);
        assert_eq!(zoom_to_fit(1000.0, 1400.0), 1.0);
        assert_eq!(zoom_to_fit(1000.0, 300.0), 0.6);
        let mut view = ScoreView::new();
        assert!(view.fit_width);
        view.adjust_zoom(ZOOM_STEP);
        assert!(!view.fit_width);
        view.reset_zoom();
        assert!(view.fit_width);
    }

    #[test]
    fn a_zoomed_in_view_follows_playback_sideways() {
        let mut view = view_playing(0);
        let mut shown = Rect::from_min_size(Pos2::ZERO, view.svg_size * vec2(0.45, 1.0));
        for bar in 0..8 {
            play(&mut view, bar);
            shown = shown.translate(view.follow_playback(shown));
            let rect = bar_rect(&view, bar);
            assert!(shown.min.x <= rect.min.x && rect.max.x <= shown.max.x, "bar {bar}");
        }
    }

    #[test]
    fn the_score_scrolls_on_screen_while_playing() {
        let mut backend = Backend::new();
        backend.new_score();
        let last = backend.score().parts[0].staves[0].measures.len() - 1;
        backend.set_bars_per_line(Some(1));
        let mut view = ScoreView::new();
        let ctx = egui::Context::default();
        let top = |view: &mut ScoreView, time: f64| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 300.0))),
                time: Some(time),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| view.ui(ui, &backend));
            output.textures_delta.clear();
            view.last_image_rect.unwrap().min.y
        };
        let start = top(&mut view, 0.0);
        play(&mut view, last);
        let mut end = start;
        for i in 1..60 {
            end = top(&mut view, f64::from(i) * 0.05);
        }
        let y = end + bar_rect(&view, last).min.y;
        assert!(end < start && (0.0..300.0).contains(&y), "{start} -> {end}, bar at {y}");
    }

    #[test]
    fn tab_clicks_and_highlights_follow_the_drawn_frets() {
        use ruscore_core::instruments::preset;
        use ruscore_core::setup::{InstrumentChoice, ScoreSetup};
        use ruscore_core::tab::TabLayout;

        let mut guitar = InstrumentChoice::new(preset("acoustic-guitar").unwrap());
        guitar.tab.as_mut().unwrap().layout = TabLayout::Both;
        let setup = ScoreSetup {
            instruments: vec![guitar],
            bars: 2,
            ..Default::default()
        };
        let mut app = ruscore_core::AppScore::new_with_score(setup.build().unwrap());
        let slot = |staff, measure| NoteAddr {
            part: 0,
            staff,
            measure,
            voice: 0,
            note: 0,
        };
        for (string, fret) in [(1, 3), (3, 5), (6, 12)] {
            app.set_fret(&slot(1, 0), string, fret).unwrap();
        }
        let score = app.score();
        let mut view = ScoreView::new();
        view.render_score(score, None, Some(2)).unwrap();
        let bound = |addr| {
            let found = view.address_bounds.iter().find(|b| bound_to_addr(b) == addr);
            found.cloned().unwrap()
        };

        // Highlights sit where the page draws the numbers, up to the page's own margins.
        let note = bound(slot(1, 0));
        let drawn: Vec<f32> = view
            .lines
            .svg()
            .split("class=\"acorde-tab-fret\"")
            .skip(1)
            .filter_map(|t| t.split(" y=\"").nth(1)?.split('"').next()?.parse().ok())
            .collect();
        let mut heads = chord_notehead_ys(&note, score);
        assert_eq!(fret_labels(&slot(1, 0), score).unwrap(), ["3", "5", "12"]);
        assert_eq!((heads.len(), drawn.len()), (3, 3));
        assert!(heads[0] > heads[1] && heads[1] > heads[2]);
        heads.sort_by(f32::total_cmp);
        let mut drawn = drawn;
        drawn.sort_by(f32::total_cmp);
        for i in 1..3 {
            let error = (heads[i] - heads[0]) - (drawn[i] - drawn[0]);
            assert!(error.abs() < 0.1, "{heads:?} {drawn:?}");
        }

        // The empty bar next to it has the same lines, and every line answers to its string.
        let rest = bound(slot(1, 1));
        let (top, bottom) = tab_staff_span(&note, score).unwrap();
        let other = tab_staff_span(&rest, score).unwrap();
        assert!((top - other.0).abs() < 0.1 && (bottom - other.1).abs() < 0.1);
        for string in 1..=6_u8 {
            let y = bottom - f32::from(string - 1) * (bottom - top) / 5.0;
            let at = Pos2::new(rest.x, y + 1.0);
            assert_eq!(view.snap_string_at(at, score).map(|s| s.1), Some(string));
        }
        assert_eq!(view.nearest_bound(Pos2::new(rest.x, top), score).map(|b| b.measure), Some(1));
        let notation = bound(slot(0, 1));
        assert!(is_undrawn_rest(&rest, score));
        assert!(!is_undrawn_rest(&note, score) && !is_undrawn_rest(&notation, score));
        assert!(view.snap_string_at(Pos2::new(notation.x, notation.y), score).is_none());
    }

    #[test]
    fn clicking_a_signature_finds_the_bar_where_it_starts() {
        use ruscore_core::{AppScore, Clef, Score};
        let mut app = AppScore::new_with_score(Score::new("T", 120, 4, 4, 2, 8));
        app.set_clef_from(0, 0, 2, Clef::Bass).unwrap();
        let mut view = ScoreView::new();
        view.render_score(app.score(), None, Some(4)).unwrap();
        // The clef repeated at the start of the second line belongs to bar 3.
        let repeated = view.signatures.iter().find(|b| {
            b.addr.kind == SignatureKind::Clef && b.addr.measure == 4
        });
        let b = *repeated.unwrap();
        let middle = Pos2::new(b.x + b.width / 2.0, b.y + b.height / 2.0);
        view.emit_click(middle, Modifiers::NONE, app.score());
        let sign = view.take_click().unwrap().signature.unwrap();
        assert_eq!((sign.kind, sign.measure), (SignatureKind::Clef, 2));
        view.toggle_signature(sign);
        assert_eq!(view.drawn_selected_signature(app.score()).count(), 2);
        // Clicking a note still selects the note.
        let n = view.address_bounds[0].clone();
        let head = Pos2::new(n.x + n.width / 2.0, n.y + n.height / 2.0);
        view.emit_click(head, Modifiers::NONE, app.score());
        let click = view.take_click().unwrap();
        assert!(click.hit.is_some() && click.signature.is_none());
    }

    #[test]
    fn an_empty_bar_is_selected_by_a_click_anywhere_in_it() {
        use ruscore_core::{AppScore, Score};
        let app = AppScore::new_with_score(Score::new("T", 120, 4, 4, 0, 6));
        let mut score = app.score().clone();
        let note = |midi| ruscore_core::Note::new(ruscore_core::Pitch::from_midi(midi, false), ruscore_core::Duration::Quarter);
        score.parts[0].staves[0].measures[1].voices[0] = vec![note(60); 4];
        let mut view = ScoreView::new();
        view.render_score(&score, None, Some(3)).unwrap();
        assert_eq!(view.bar_bounds.len(), 6);
        for bar in view.bar_bounds.clone() {
            // Right of any clef and signatures.
            let left = if bar.measure % 3 == 0 { 0.6 } else { 0.03 };
            for (x, y) in [(left, 0.05), (left, 0.95), (0.97, 0.5), (0.97, 0.05)] {
                let at = Pos2::new(bar.x + x * bar.width, bar.y + y * bar.height);
                view.emit_click(at, Modifiers::NONE, &score);
                let click = view.take_click().unwrap();
                let hit = click.hit.map(|hit| hit.measure);
                assert_eq!(hit, (bar.measure != 1).then_some(bar.measure), "{x} {y}");
                assert_eq!(click.nearest.unwrap().measure, bar.measure);
            }
            // Above the staff is not in the bar.
            view.emit_click(Pos2::new(bar.x + 0.8 * bar.width, bar.y - bar.height), Modifiers::NONE, &score);
            assert_eq!(view.take_click().unwrap().hit, None);
        }
        // The black block itself, also with notes of another voice in the bar.
        score.parts[0].staves[0].measures[1].voices[1] = vec![ruscore_core::Note::rest(ruscore_core::Duration::Whole)];
        view.render_score(&score, None, Some(3)).unwrap();
        let rest = view.address_bounds.iter().find(|b| (b.measure, b.voice) == (1, 1)).unwrap().clone();
        let block = Pos2::new(rest.x + rest.width / 2.0, rest.y + rest.height * (0.5 - 0.8 / 1.2));
        view.emit_click(block, Modifiers::NONE, &score);
        assert_eq!(view.take_click().unwrap().hit, Some(bound_to_addr(&rest)));
        // The clef in front of an empty bar can still be picked.
        let clef = view.signatures.iter().find(|b| b.addr.kind == SignatureKind::Clef).unwrap();
        let middle = Pos2::new(clef.x + clef.width / 2.0, clef.y + clef.height / 2.0);
        view.emit_click(middle, Modifiers::NONE, &score);
        assert!(view.take_click().unwrap().signature.is_some());
    }

    #[test]
    fn clicking_a_bracket_picks_it_among_its_neighbours() {
        use ruscore_core::{AppScore, PartGroupSymbol, Score};
        let mut score = Score::new("T", 120, 4, 4, 0, 8);
        for _ in 0..2 {
            let part = score.parts[0].clone();
            score.parts.push(part);
        }
        let mut app = AppScore::new_with_score(score);
        let inner = BracketSpan::Parts { first: 0, last: 1 };
        let outer = BracketSpan::Parts { first: 0, last: 2 };
        app.toggle_bracket(outer, PartGroupSymbol::Bracket).unwrap();
        app.toggle_bracket(inner, PartGroupSymbol::Square).unwrap();
        let mut view = ScoreView::new();
        view.render_score(app.score(), None, Some(4)).unwrap();
        assert_eq!(view.brackets.len(), 4);
        for b in view.brackets.clone() {
            // Between the staves, where only the brackets are.
            let at = Pos2::new(b.x + 1.5, b.y + b.height * 0.3);
            view.emit_click(at, Modifiers::NONE, app.score());
            assert_eq!(view.take_click().unwrap().bracket, Some(b.span));
        }
        view.select_bracket(inner);
        assert_eq!(view.selected_bracket(), Some(inner));
        view.set_single_selection(None);
        assert_eq!(view.selected_bracket(), None);
    }

    #[test]
    fn clicking_a_word_picks_its_note_and_verse() {
        use ruscore_core::{AppScore, Duration, Note, Pitch, Score, Step};
        fonts::share_fonts();
        let mut score = Score::new("T", 120, 4, 4, 0, 2);
        let part = score.parts[0].clone();
        score.parts.push(part);
        for part in &mut score.parts {
            part.staves[0].measures[0].voices[0] =
                (0..4).map(|_| Note::new(Pitch::new(Step::C, 5), Duration::Quarter)).collect();
        }
        let mut app = AppScore::new_with_score(score);
        let at = |note| NoteAddr { part: 1, staff: 0, measure: 0, voice: 0, note };
        let words = [(at(0), 1, "one"), (at(1), 1, "\u{0b85}\u{0bae}\u{0bcd}"), (at(1), 2, "second"), (at(3), 1, "last")];
        for (addr, verse, text) in &words {
            app.set_lyric_full(addr, Some(text.to_string()), "single", false, Some(*verse)).unwrap();
        }
        let mut view = ScoreView::new();
        let mut widths = Vec::new();
        for font in [None, Some("Courier New")] {
            app.set_lyrics_font(font).unwrap();
            for part in [None, Some(1)] {
                view.render_score(app.score(), part, None).unwrap();
                assert_eq!(view.lyrics.len(), words.len());
                assert_eq!(view.lines.svg().contains("'Courier New', serif"), font.is_some());
                for b in view.lyrics.clone() {
                    let middle = Pos2::new(b.x + b.width / 2.0, b.y + b.height / 2.0);
                    view.emit_click(middle, Modifiers::NONE, app.score());
                    let click = view.take_click().unwrap();
                    assert_eq!((click.hit, click.lyric), (None, Some((b.addr.clone(), b.verse))));
                    assert!(words.iter().any(|(addr, verse, _)| (addr, *verse) == (&b.addr, b.verse)));
                }
            }
            widths.push(view.lyrics.iter().find(|b| b.verse == 2).unwrap().width);
        }
        if fonts::font_names().iter().any(|name| name == "Courier New") {
            // Six letters of the same width.
            assert!((widths[1] - 6.0 * 0.6 * 1.6 * 8.5).abs() < 1.0, "{widths:?}");
        }
        view.select_lyric((at(0), 1));
        assert!(view.lyrics.iter().filter(|b| view.is_selected_lyric(b)).count() == 1);
        view.set_single_selection(Some(at(0)));
        assert_eq!(view.selected_lyric(), None);
    }

    #[test]
    fn places_on_a_part_are_places_in_the_score() {
        use ruscore_core::setup::{ScoreSetup, TEMPLATES};
        let template = TEMPLATES.iter().find(|t| t.name == "Jazz Combo").unwrap();
        let setup = ScoreSetup { instruments: template.choices(), bars: 6, ..Default::default() };
        let mut score = setup.build().unwrap();
        score.parts[0].staves[0].measures[4].rehearsal = Some("A".into());
        let mut view = ScoreView::new();
        for (p, part) in score.parts.iter().enumerate() {
            view.render_score(&score, Some(p), None).unwrap();
            assert!(view.lines.svg().contains(&format!(">{}<", part.name)) && view.lines.svg().contains(">A<"));
            let staves = view.address_bounds.iter().map(|b| (b.part, b.staff));
            let staves: std::collections::BTreeSet<_> = staves.collect();
            assert!(staves.into_iter().eq((0..part.staves.len()).map(|s| (p, s))), "{}", part.name);
            assert!(view.signatures.iter().all(|b| b.addr.part == p));
            assert!(view.brackets.iter().all(|b| b.span.ends().iter().all(|end| end.0 == p)));
            for b in view.address_bounds.clone().iter().filter(|b| !is_undrawn_rest(b, &score)) {
                let at = Pos2::new(b.x + b.width / 2.0, b.y + b.height / 2.0);
                view.emit_click(at, Modifiers::NONE, &score);
                assert_eq!(view.take_click().unwrap().hit, Some(bound_to_addr(b)));
            }
        }
    }

    #[test]
    fn clefs_of_several_staves_are_selected_together() {
        use ruscore_core::Score;
        let mut score = Score::new("T", 120, 4, 4, 0, 2);
        for _ in 0..2 {
            let part = score.parts[0].clone();
            score.parts.push(part);
        }
        let sign = |kind, part| SignatureAddr { kind, part, staff: 0, measure: 0 };
        let clef = |part| sign(SignatureKind::Clef, part);
        let mut view = ScoreView::new();
        assert!(!view.extend_clefs(&score, 2, 0));
        view.toggle_signature(clef(2));
        assert!(view.extend_clefs(&score, 0, 0));
        assert_eq!(view.selected_signatures(), [clef(2), clef(0), clef(1)]);
        view.toggle_signature(clef(0));
        assert_eq!(view.selected_signatures(), [clef(2), clef(1)]);
        // Meters are the same on every staff.
        view.toggle_signature(sign(SignatureKind::Time, 0));
        assert_eq!(view.selected_signatures(), [sign(SignatureKind::Time, 0)]);
        assert!(!view.extend_clefs(&score, 2, 0));
    }
}
