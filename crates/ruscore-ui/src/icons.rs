use crate::fonts::{music_font_id, smufl};
use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui};

/// Vector-painted icons rendered with `egui::Painter` so every button is crisp
/// at any DPI and never falls back to missing-glyph tofu boxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    // Main toolbar
    Home,
    NewFile,
    OpenFolder,
    Save,
    Export,
    Undo,
    Redo,
    AddBar,
    ZoomOut,
    ZoomIn,
    Palettes,
    Properties,
    MoveUp,
    MoveDown,
    // Transport
    Rewind,
    Play,
    Stop,
    // Note input & notation
    NoteInput,
    NoteWhole,
    NoteHalf,
    NoteQuarter,
    NoteEighth,
    Note16th,
    Note32nd,
    Note64th,
    Dot,
    Rest,
    Flat,
    Natural,
    Sharp,
    Tie,
    Delete,
    Filter,
    Piano,
    Mixer,
    Settings,
    Keyboard,
}

/// Paint an `Icon` centered inside `rect` using `color`.
///
/// Music notation glyphs use the embedded `Leland` / `LelandText` SMuFL font
/// optically centered by `galley.mesh_bounds`, matching MuseScore 4's clarity.
pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    if let Some((glyph, scale)) = smufl_glyph_for_icon(icon) {
        let font_size = rect.height().min(rect.width()) * scale;
        paint_smufl_centered(painter, rect, glyph, font_size, color);
        return;
    }

    let c = rect.center();
    let s = rect.width().min(rect.height());
    let stroke = Stroke::new((s * 0.095).max(1.2), color);
    let thin = Stroke::new((s * 0.075).max(1.0), color);

    match icon {
        Icon::Settings => {
            // A gear: eight teeth around a ring, with a hole in the middle.
            let tooth = Stroke::new(s * 0.15, color);
            for i in 0..8 {
                let dir = egui::Vec2::angled(i as f32 * std::f32::consts::TAU / 8.0);
                painter.line_segment([c + dir * s * 0.24, c + dir * s * 0.38], tooth);
            }
            painter.circle_stroke(c, s * 0.23, stroke);
            painter.circle_stroke(c, s * 0.09, thin);
        }
        Icon::Keyboard => {
            let case = Rect::from_center_size(c, vec2(s * 0.84, s * 0.56));
            painter.rect_stroke(case, s * 0.08, thin, egui::StrokeKind::Middle);
            for (row, keys) in [(-0.14, 4), (0.0, 3)] {
                for k in 0..keys {
                    let x = (k as f32 - (keys - 1) as f32 / 2.0) * s * 0.17;
                    let key = Rect::from_center_size(c + vec2(x, row * s), vec2(s * 0.08, s * 0.08));
                    painter.rect_filled(key, 0.0, color);
                }
            }
            let space = c.y + s * 0.14;
            painter.line_segment([pos2(c.x - s * 0.20, space), pos2(c.x + s * 0.20, space)], thin);
        }
        Icon::Home => {
            let roof = vec![
                pos2(c.x - s * 0.36, c.y - s * 0.02),
                pos2(c.x, c.y - s * 0.34),
                pos2(c.x + s * 0.36, c.y - s * 0.02),
            ];
            painter.add(Shape::line(roof, stroke));
            let base = Rect::from_min_max(
                pos2(c.x - s * 0.24, c.y - s * 0.06),
                pos2(c.x + s * 0.24, c.y + s * 0.32),
            );
            painter.rect_stroke(base, 1.0, stroke, egui::StrokeKind::Middle);
            let door = Rect::from_min_max(
                pos2(c.x - s * 0.07, c.y + s * 0.12),
                pos2(c.x + s * 0.07, c.y + s * 0.32),
            );
            painter.rect_filled(door, 0.5, color);
        }
        Icon::NewFile => {
            let x0 = c.x - s * 0.26;
            let x1 = c.x + s * 0.26;
            let y0 = c.y - s * 0.34;
            let y1 = c.y + s * 0.34;
            let fold = s * 0.16;
            let pts = vec![
                pos2(x0, y0),
                pos2(x1 - fold, y0),
                pos2(x1, y0 + fold),
                pos2(x1, y1),
                pos2(x0, y1),
                pos2(x0, y0),
            ];
            painter.add(Shape::line(pts, stroke));
            painter.line_segment(
                [pos2(x1 - fold, y0), pos2(x1 - fold, y0 + fold)],
                thin,
            );
            painter.line_segment(
                [pos2(x1 - fold, y0 + fold), pos2(x1, y0 + fold)],
                thin,
            );
            // small +
            painter.line_segment(
                [pos2(c.x - s * 0.11, c.y + s * 0.08), pos2(c.x + s * 0.11, c.y + s * 0.08)],
                stroke,
            );
            painter.line_segment(
                [pos2(c.x, c.y - s * 0.03), pos2(c.x, c.y + s * 0.19)],
                stroke,
            );
        }
        Icon::OpenFolder => {
            let pts = vec![
                pos2(c.x - s * 0.36, c.y - s * 0.16),
                pos2(c.x - s * 0.36, c.y - s * 0.28),
                pos2(c.x - s * 0.08, c.y - s * 0.28),
                pos2(c.x + s * 0.02, c.y - s * 0.16),
                pos2(c.x + s * 0.34, c.y - s * 0.16),
                pos2(c.x + s * 0.34, c.y + s * 0.28),
                pos2(c.x - s * 0.36, c.y + s * 0.28),
                pos2(c.x - s * 0.36, c.y - s * 0.16),
            ];
            painter.add(Shape::line(pts, stroke));
            painter.line_segment(
                [pos2(c.x - s * 0.36, c.y - s * 0.04), pos2(c.x + s * 0.34, c.y - s * 0.04)],
                thin,
            );
        }
        Icon::Save => {
            let outer = Rect::from_center_size(c, vec2(s * 0.64, s * 0.66));
            painter.rect_stroke(outer, 1.5, stroke, egui::StrokeKind::Middle);
            let slot = Rect::from_min_max(
                pos2(outer.min.x + s * 0.13, outer.min.y),
                pos2(outer.max.x - s * 0.13, outer.min.y + s * 0.22),
            );
            painter.rect_filled(slot, 0.5, color);
            let label = Rect::from_min_max(
                pos2(outer.min.x + s * 0.12, outer.max.y - s * 0.26),
                pos2(outer.max.x - s * 0.12, outer.max.y),
            );
            painter.rect_stroke(label, 0.5, thin, egui::StrokeKind::Middle);
        }
        Icon::Export => {
            // Tray
            let tray = vec![
                pos2(c.x - s * 0.32, c.y + s * 0.06),
                pos2(c.x - s * 0.32, c.y + s * 0.30),
                pos2(c.x + s * 0.32, c.y + s * 0.30),
                pos2(c.x + s * 0.32, c.y + s * 0.06),
            ];
            painter.add(Shape::line(tray, stroke));
            // Up arrow
            painter.line_segment(
                [pos2(c.x, c.y + s * 0.14), pos2(c.x, c.y - s * 0.30)],
                stroke,
            );
            painter.add(Shape::line(
                vec![
                    pos2(c.x - s * 0.16, c.y - s * 0.14),
                    pos2(c.x, c.y - s * 0.30),
                    pos2(c.x + s * 0.16, c.y - s * 0.14),
                ],
                stroke,
            ));
        }
        Icon::Undo => {
            let pts = vec![
                pos2(c.x - s * 0.28, c.y - s * 0.08),
                pos2(c.x + s * 0.06, c.y - s * 0.08),
                pos2(c.x + s * 0.24, c.y + s * 0.02),
                pos2(c.x + s * 0.24, c.y + s * 0.22),
                pos2(c.x + s * 0.04, c.y + s * 0.30),
            ];
            painter.add(Shape::line(pts, stroke));
            painter.add(Shape::line(
                vec![
                    pos2(c.x - s * 0.12, c.y - s * 0.24),
                    pos2(c.x - s * 0.28, c.y - s * 0.08),
                    pos2(c.x - s * 0.12, c.y + s * 0.08),
                ],
                stroke,
            ));
        }
        Icon::Redo => {
            let pts = vec![
                pos2(c.x + s * 0.28, c.y - s * 0.08),
                pos2(c.x - s * 0.06, c.y - s * 0.08),
                pos2(c.x - s * 0.24, c.y + s * 0.02),
                pos2(c.x - s * 0.24, c.y + s * 0.22),
                pos2(c.x - s * 0.04, c.y + s * 0.30),
            ];
            painter.add(Shape::line(pts, stroke));
            painter.add(Shape::line(
                vec![
                    pos2(c.x + s * 0.12, c.y - s * 0.24),
                    pos2(c.x + s * 0.28, c.y - s * 0.08),
                    pos2(c.x + s * 0.12, c.y + s * 0.08),
                ],
                stroke,
            ));
        }
        Icon::AddBar => {
            painter.line_segment(
                [pos2(c.x - s * 0.22, c.y - s * 0.32), pos2(c.x - s * 0.22, c.y + s * 0.32)],
                stroke,
            );
            painter.line_segment(
                [pos2(c.x - s * 0.08, c.y - s * 0.32), pos2(c.x - s * 0.08, c.y + s * 0.32)],
                thin,
            );
            let px = c.x + s * 0.18;
            painter.line_segment(
                [pos2(px - s * 0.16, c.y), pos2(px + s * 0.16, c.y)],
                stroke,
            );
            painter.line_segment(
                [pos2(px, c.y - s * 0.16), pos2(px, c.y + s * 0.16)],
                stroke,
            );
        }
        Icon::ZoomOut => {
            painter.line_segment(
                [pos2(c.x - s * 0.24, c.y), pos2(c.x + s * 0.24, c.y)],
                stroke,
            );
        }
        Icon::ZoomIn => {
            painter.line_segment(
                [pos2(c.x - s * 0.24, c.y), pos2(c.x + s * 0.24, c.y)],
                stroke,
            );
            painter.line_segment(
                [pos2(c.x, c.y - s * 0.24), pos2(c.x, c.y + s * 0.24)],
                stroke,
            );
        }
        Icon::Palettes => {
            let cell = s * 0.22;
            let gap = s * 0.08;
            for dx in [-1.0_f32, 1.0_f32] {
                for dy in [-1.0_f32, 1.0_f32] {
                    let r = Rect::from_center_size(
                        pos2(c.x + dx * (cell * 0.5 + gap * 0.5), c.y + dy * (cell * 0.5 + gap * 0.5)),
                        vec2(cell, cell),
                    );
                    painter.rect_stroke(r, 1.0, thin, egui::StrokeKind::Middle);
                }
            }
        }
        Icon::Properties => {
            for (dy, knob_x) in [(-0.22, -0.10), (0.0, 0.14), (0.22, -0.04)] {
                let y = c.y + s * dy;
                painter.line_segment([pos2(c.x - s * 0.30, y), pos2(c.x + s * 0.30, y)], thin);
                painter.circle_filled(pos2(c.x + s * knob_x, y), (s * 0.085).max(2.0), color);
            }
        }
        Icon::Rewind => {
            painter.line_segment(
                [pos2(c.x - s * 0.26, c.y - s * 0.28), pos2(c.x - s * 0.26, c.y + s * 0.28)],
                stroke,
            );
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(c.x - s * 0.18, c.y),
                    pos2(c.x + s * 0.26, c.y - s * 0.28),
                    pos2(c.x + s * 0.26, c.y + s * 0.28),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::MoveUp | Icon::MoveDown => {
            let dir = if icon == Icon::MoveUp { -1.0 } else { 1.0 };
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(c.x - s * 0.34, c.y - s * 0.20 * dir),
                    pos2(c.x + s * 0.34, c.y - s * 0.20 * dir),
                    pos2(c.x, c.y + s * 0.26 * dir),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Play => {
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(c.x - s * 0.18, c.y - s * 0.28),
                    pos2(c.x + s * 0.28, c.y),
                    pos2(c.x - s * 0.18, c.y + s * 0.28),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Stop => {
            let r = Rect::from_center_size(c, vec2(s * 0.50, s * 0.50));
            painter.rect_filled(r, 1.0, color);
        }
        Icon::NoteInput => {
            // Bold N
            let pts = vec![
                pos2(c.x - s * 0.26, c.y + s * 0.28),
                pos2(c.x - s * 0.26, c.y - s * 0.28),
                pos2(c.x + s * 0.24, c.y + s * 0.28),
                pos2(c.x + s * 0.24, c.y - s * 0.28),
            ];
            painter.add(Shape::line(pts, Stroke::new((s * 0.13).max(1.8), color)));
        }
        Icon::NoteWhole | Icon::NoteHalf | Icon::NoteQuarter | Icon::NoteEighth
        | Icon::Note16th | Icon::Note32nd | Icon::Note64th | Icon::Dot | Icon::Rest
        | Icon::Flat | Icon::Natural | Icon::Sharp => {
            // Handled above via Leland SMuFL glyphs.
        }
        Icon::Tie => {
            // Two tiny noteheads with stems and a smooth slur/tie arc beneath, matching MuseScore.
            let y_head = c.y + s * 0.04;
            let lx = c.x - s * 0.24;
            let rx = c.x + s * 0.20;
            draw_oval_filled(painter, pos2(lx, y_head), s * 0.11, s * 0.08, -0.35, color);
            draw_oval_filled(painter, pos2(rx, y_head), s * 0.11, s * 0.08, -0.35, color);
            let stem_stroke = Stroke::new((s * 0.065).max(1.0), color);
            painter.line_segment(
                [pos2(lx + s * 0.09, y_head), pos2(lx + s * 0.09, c.y - s * 0.34)],
                stem_stroke,
            );
            painter.line_segment(
                [pos2(rx + s * 0.09, y_head), pos2(rx + s * 0.09, c.y - s * 0.34)],
                stem_stroke,
            );
            let arc: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let t = i as f32 / 12.0;
                    let x = lx + t * (rx - lx);
                    let y = y_head + s * 0.12 + (t * std::f32::consts::PI).sin() * s * 0.17;
                    pos2(x, y)
                })
                .collect();
            painter.add(Shape::line(arc, Stroke::new((s * 0.075).max(1.1), color)));
        }
        Icon::Filter => {
            // Funnel
            let at = |x: f32, y: f32| pos2(c.x + s * x, c.y + s * y);
            let outline = vec![
                at(-0.36, -0.32),
                at(0.36, -0.32),
                at(0.09, 0.03),
                at(0.09, 0.26),
                at(-0.09, 0.36),
                at(-0.09, 0.03),
            ];
            painter.add(Shape::closed_line(outline, stroke));
        }
        Icon::Mixer => {
            // Three sliders set to different levels
            for (side, level) in [(-1.0, 0.14), (0.0, -0.18), (1.0, 0.04)] {
                let x = c.x + side * s * 0.28;
                painter.line_segment([pos2(x, c.y - s * 0.36), pos2(x, c.y + s * 0.36)], thin);
                let knob = Rect::from_center_size(pos2(x, c.y + s * level), vec2(s * 0.2, s * 0.13));
                painter.rect_filled(knob, 1.0, color);
            }
        }
        Icon::Piano => {
            // Three white keys and the two black ones between them
            let body = Rect::from_center_size(c, vec2(s * 0.78, s * 0.70));
            painter.rect_stroke(body, 1.5, stroke, egui::StrokeKind::Middle);
            for side in [-1.0, 1.0] {
                let x = c.x + side * body.width() / 6.0;
                painter.line_segment([pos2(x, c.y), pos2(x, body.max.y)], thin);
                let key = Rect::from_min_max(
                    pos2(x - s * 0.085, body.min.y),
                    pos2(x + s * 0.085, c.y + s * 0.08),
                );
                painter.rect_filled(key, 0.0, color);
            }
        }
        Icon::Delete => {
            // Trash can outline
            let lid_y = c.y - s * 0.20;
            painter.line_segment(
                [pos2(c.x - s * 0.28, lid_y), pos2(c.x + s * 0.28, lid_y)],
                stroke,
            );
            painter.line_segment(
                [pos2(c.x - s * 0.10, lid_y - s * 0.10), pos2(c.x + s * 0.10, lid_y - s * 0.10)],
                thin,
            );
            let body = vec![
                pos2(c.x - s * 0.20, lid_y),
                pos2(c.x - s * 0.16, c.y + s * 0.30),
                pos2(c.x + s * 0.16, c.y + s * 0.30),
                pos2(c.x + s * 0.20, lid_y),
            ];
            painter.add(Shape::line(body, stroke));
            painter.line_segment([pos2(c.x, lid_y + s * 0.10), pos2(c.x, c.y + s * 0.22)], thin);
        }
    }
}

fn smufl_glyph_for_icon(icon: Icon) -> Option<(&'static str, f32)> {
    match icon {
        Icon::NoteWhole => Some((smufl::NOTE_WHOLE, 0.90)),
        Icon::NoteHalf => Some((smufl::NOTE_HALF, 0.85)),
        Icon::NoteQuarter => Some((smufl::NOTE_QUARTER, 0.85)),
        Icon::NoteEighth => Some((smufl::NOTE_EIGHTH, 0.85)),
        Icon::Note16th => Some((smufl::NOTE_16TH, 0.85)),
        Icon::Note32nd => Some((smufl::NOTE_32ND, 0.82)),
        Icon::Note64th => Some((smufl::NOTE_64TH, 0.78)),
        Icon::Dot => Some((smufl::AUGMENTATION_DOT, 1.10)),
        Icon::Rest => Some((smufl::REST_QUARTER, 0.82)),
        Icon::Flat => Some((smufl::FLAT, 0.88)),
        Icon::Natural => Some((smufl::NATURAL, 0.84)),
        Icon::Sharp => Some((smufl::SHARP, 0.84)),
        _ => None,
    }
}

/// Paint a SMuFL music glyph optically centered inside `rect` using its tight ink bounds.
pub fn paint_smufl_centered(
    painter: &Painter,
    rect: Rect,
    glyph: &str,
    font_size: f32,
    color: Color32,
) {
    let galley = painter.layout_no_wrap(glyph.to_string(), music_font_id(font_size), color);
    let bounds = galley.mesh_bounds;
    let pos = if bounds.is_positive() {
        rect.center() - bounds.center().to_vec2()
    } else {
        rect.center() - galley.size() * 0.5
    };
    painter.galley(pos, galley, color);
}

fn draw_oval_filled(painter: &Painter, center: Pos2, rx: f32, ry: f32, angle: f32, color: Color32) {
    let pts = oval_points(center, rx, ry, angle, 14);
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn oval_points(center: Pos2, rx: f32, ry: f32, angle: f32, segments: usize) -> Vec<Pos2> {
    let (sin_a, cos_a) = angle.sin_cos();
    (0..segments)
        .map(|i| {
            let t = (i as f32 / segments as f32) * std::f32::consts::TAU;
            let x = t.cos() * rx;
            let y = t.sin() * ry;
            pos2(
                center.x + x * cos_a - y * sin_a,
                center.y + x * sin_a + y * cos_a,
            )
        })
        .collect()
}

/// Flat control chrome: no resting background, a soft fill on hover, a soft blue fill when
/// `selected`, and an accent outline only while the control has keyboard focus.
fn flat_chrome(ui: &Ui, response: &Response, selected: bool, enabled: bool) -> (Color32, Stroke) {
    if !enabled {
        return (Color32::TRANSPARENT, Stroke::NONE);
    }
    let focus = if response.has_focus() {
        Stroke::new(2.0, crate::Theme::ACCENT_HOVER)
    } else {
        Stroke::NONE
    };
    if selected {
        return (crate::Theme::accent_soft(ui.visuals()), Stroke::new(1.0, crate::Theme::ACCENT));
    }
    if response.hovered() || response.is_pointer_button_down_on() {
        return (crate::Theme::ghost_hover(ui.visuals()), focus);
    }
    (Color32::TRANSPARENT, focus)
}

/// Icon-only button with optional selected highlight and tooltip.
pub fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    size: f32,
    selected: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let visuals = if enabled {
        ui.style().interact_selectable(&response, selected)
    } else {
        ui.visuals().widgets.noninteractive
    };

    let (bg, border) = flat_chrome(ui, &response, selected, enabled);
    let fg = if !enabled {
        Color32::from_rgba_unmultiplied(
            ui.visuals().text_color().r(),
            ui.visuals().text_color().g(),
            ui.visuals().text_color().b(),
            135,
        )
    } else if selected {
        crate::Theme::accent_soft_fg(ui.visuals())
    } else {
        visuals.fg_stroke.color
    };

    ui.painter().rect(
        rect,
        visuals.corner_radius,
        bg,
        border,
        egui::StrokeKind::Inside,
    );
    let icon_rect = if smufl_glyph_for_icon(icon).is_some() {
        rect.shrink(2.0)
    } else {
        rect.shrink((size * 0.16).max(3.0))
    };
    paint_icon(ui.painter(), icon_rect, icon, fg);

    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, tooltip)
    });
    response.on_hover_text(tooltip)
}

/// Compact toolbar button with painted left icon + text label.
pub fn icon_text_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id, Color32::WHITE);
    let icon_size = 16.0;
    let pad_x = 8.0;
    let gap = 5.0;
    let height = 28.0;
    let width = pad_x * 2.0 + icon_size + gap + galley.size().x;

    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let visuals = if enabled {
        ui.style().interact_selectable(&response, selected)
    } else {
        ui.visuals().widgets.noninteractive
    };

    let (bg, border) = flat_chrome(ui, &response, selected, enabled);
    let fg = if !enabled {
        Color32::from_rgba_unmultiplied(
            ui.visuals().text_color().r(),
            ui.visuals().text_color().g(),
            ui.visuals().text_color().b(),
            135,
        )
    } else if selected {
        crate::Theme::accent_soft_fg(ui.visuals())
    } else {
        visuals.fg_stroke.color
    };

    ui.painter().rect(
        rect,
        visuals.corner_radius,
        bg,
        border,
        egui::StrokeKind::Inside,
    );

    let icon_rect = Rect::from_center_size(
        pos2(rect.min.x + pad_x + icon_size * 0.5, rect.center().y),
        vec2(icon_size, icon_size),
    );
    paint_icon(ui.painter(), icon_rect, icon, fg);

    let text_pos = pos2(
        icon_rect.max.x + gap,
        rect.center().y - galley.size().y * 0.5,
    );
    let text_galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), egui::TextStyle::Button.resolve(ui.style()), fg);
    ui.painter().galley(text_pos, text_galley, fg);

    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, tooltip)
    });
    response.on_hover_text(tooltip)
}

/// Quiet panel toggle button (tinted accent bg + accent border) so panel switches
/// don't compete visually with the active note tool or selected notes.
pub fn icon_text_toggle_subtle(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    tooltip: &str,
) -> Response {
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id, Color32::WHITE);
    let icon_size = 16.0;
    let pad_x = 8.0;
    let gap = 5.0;
    let height = 28.0;
    let width = pad_x * 2.0 + icon_size + gap + galley.size().x;

    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let visuals = ui.style().interact_selectable(&response, selected);
    let (bg, border) = flat_chrome(ui, &response, selected, true);
    let fg = if selected {
        crate::Theme::accent_soft_fg(ui.visuals())
    } else {
        visuals.fg_stroke.color
    };

    ui.painter().rect(
        rect,
        visuals.corner_radius,
        bg,
        border,
        egui::StrokeKind::Inside,
    );

    let icon_rect = Rect::from_center_size(
        pos2(rect.min.x + pad_x + icon_size * 0.5, rect.center().y),
        vec2(icon_size, icon_size),
    );
    paint_icon(ui.painter(), icon_rect, icon, fg);

    let text_pos = pos2(
        icon_rect.max.x + gap,
        rect.center().y - galley.size().y * 0.5,
    );
    let text_galley = ui.painter().layout_no_wrap(
        label.to_string(),
        egui::TextStyle::Button.resolve(ui.style()),
        fg,
    );
    ui.painter().galley(text_pos, text_galley, fg);

    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, selected, tooltip)
    });
    response.on_hover_text(tooltip)
}
