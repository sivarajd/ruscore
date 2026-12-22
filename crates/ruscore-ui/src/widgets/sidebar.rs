//! Shared building blocks for the two sidebars: the section header and palette grid cells.

use egui::{pos2, vec2, Color32, CornerRadius, FontId, Painter, Rect, Response, Sense, Shape, Stroke, Ui};

use crate::fonts::{music_font_id, smufl, time_sig_text, SCORE_FONT_FAMILY};
use crate::Theme;

/// Height of a section header row.
const HEADER_H: f32 = 26.0;

/// A collapsible sidebar section.
///
/// Draws a divider, then a full-width header row (chevron, label, hover fill) that toggles
/// the body. The open/closed state is remembered for the rest of the session, keyed by
/// `id_salt`, so it survives redraws and resizes.
pub fn section(
    ui: &mut Ui,
    id_salt: &str,
    title: &str,
    default_open: bool,
    add_body: impl FnOnce(&mut Ui),
) {
    let key = ui.make_persistent_id(id_salt);
    let mut open: bool = ui.data_mut(|d| *d.get_temp_mut_or(key, default_open));

    let visuals = ui.visuals().clone();
    let full = ui.available_width();

    // Divider above the section.
    let (line, _) = ui.allocate_exact_size(vec2(full, 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line, CornerRadius::ZERO, Theme::border(&visuals));
    ui.add_space(2.0);

    // Header row. The fill is reserved first so it paints behind the content.
    let fill_slot = ui.painter().add(Shape::Noop);
    let inner = ui.horizontal(|ui| {
        ui.set_min_height(HEADER_H);
        let (chev, _) = ui.allocate_exact_size(vec2(16.0, HEADER_H), Sense::hover());
        let c = chev.center();
        let points = if open {
            vec![pos2(c.x - 4.0, c.y - 2.5), pos2(c.x + 4.0, c.y - 2.5), pos2(c.x, c.y + 2.5)]
        } else {
            vec![pos2(c.x - 2.5, c.y - 4.0), pos2(c.x - 2.5, c.y + 4.0), pos2(c.x + 2.5, c.y)]
        };
        ui.painter()
            .add(Shape::convex_polygon(points, visuals.text_color(), Stroke::NONE));
        ui.label(egui::RichText::new(title).size(crate::theme::TEXT_SECTION).strong());
    });

    let row = Rect::from_min_max(
        pos2(ui.max_rect().left(), inner.response.rect.top()),
        pos2(ui.max_rect().right(), inner.response.rect.bottom()),
    );
    let resp = ui.interact(row, key.with("row"), Sense::click());
    if resp.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(key, open));
    }
    let fill = if resp.hovered() {
        Theme::ghost_hover(&visuals)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .set(fill_slot, Shape::rect_filled(row, CornerRadius::same(3), fill));

    if open {
        ui.add_space(4.0);
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: 6,
                right: 0,
                top: 0,
                bottom: 4,
            })
            .show(ui, add_body);
    }
    ui.add_space(6.0);
}

/// One cell of a palette grid: fixed size, thin grid lines on all sides, a hover fill, and
/// a soft accent fill when `selected`. `draw` paints the content centred in the cell.
pub fn grid_cell(
    ui: &mut Ui,
    size: egui::Vec2,
    selected: bool,
    enabled: bool,
    tip: &str,
    draw: impl FnOnce(&Painter, Rect, Color32),
) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let visuals = ui.visuals().clone();
    let hovered = enabled && resp.hovered();
    let fill = if selected {
        Theme::accent_soft(&visuals)
    } else if hovered {
        Theme::ghost_hover(&visuals)
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, fill);
    let line = Stroke::new(1.0, Theme::border(&visuals));
    painter.line_segment([rect.left_top(), rect.right_top()], line);
    painter.line_segment([rect.left_top(), rect.left_bottom()], line);
    painter.line_segment([rect.right_top(), rect.right_bottom()], line);
    painter.line_segment([rect.left_bottom(), rect.right_bottom()], line);
    if selected {
        let ring = Stroke::new(1.0, Theme::ACCENT);
        painter.rect_stroke(rect, CornerRadius::ZERO, ring, egui::StrokeKind::Inside);
    }
    let fg = if !enabled {
        visuals.weak_text_color()
    } else if selected {
        Theme::accent_soft_fg(&visuals)
    } else {
        visuals.text_color()
    };
    draw(painter, rect, fg);
    resp.on_hover_text(tip)
}

/// Font size of time signatures in palette cells.
pub const TIME_SIZE: f32 = 24.0;

/// Paint a centred time signature in the music font, numerator over denominator.
pub fn stacked_numerals(painter: &Painter, rect: Rect, top: u8, bottom: u8, color: Color32) {
    let c = rect.center();
    let font = music_font_id(TIME_SIZE);
    painter.text(
        pos2(c.x, c.y - 9.0),
        egui::Align2::CENTER_CENTER,
        time_sig_text(u32::from(top)),
        font.clone(),
        color,
    );
    painter.text(
        pos2(c.x, c.y + 9.0),
        egui::Align2::CENTER_CENTER,
        time_sig_text(u32::from(bottom)),
        font,
        color,
    );
}

/// Paint a key letter, with its flat (`alter` -1) or sharp (1) beside it.
pub fn key_letter(painter: &Painter, rect: Rect, letter: &str, alter: i8, color: Color32) {
    let sign = match alter {
        0 => "",
        a if a < 0 => smufl::FLAT,
        _ => smufl::SHARP,
    };
    let letter = painter.layout_no_wrap(letter.to_string(), FontId::proportional(16.0), color);
    let sign = painter.layout_no_wrap(sign.to_string(), score_font_id(24.0), color);
    let ink = sign.mesh_bounds;
    let gap = if alter == 0 { 0.0 } else { 2.0 + ink.width() };
    let c = rect.center();
    let x = c.x - (letter.size().x + gap) / 2.0;
    let sign_x = x + letter.size().x + 2.0;
    painter.galley(pos2(x, c.y - letter.size().y / 2.0), letter, color);
    if alter != 0 {
        painter.galley(pos2(sign_x - ink.left(), c.y - 1.0 - ink.center().y), sign, color);
    }
}

fn score_font_id(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(SCORE_FONT_FAMILY.into()))
}

/// Paint music glyphs centred by their ink, as large as `rect` allows up to font size `max`.
pub fn fit_glyph(painter: &Painter, rect: Rect, glyph: &str, max: f32, color: Color32) {
    let trial = painter.layout_no_wrap(glyph.to_string(), score_font_id(32.0), color);
    let ink = trial.mesh_bounds;
    if !ink.is_positive() {
        return;
    }
    let room = rect.size() - vec2(10.0, 8.0);
    let scale = (room.x / ink.width()).min(room.y / ink.height());
    let size = (32.0 * scale).min(max).floor().max(6.0);
    let galley = painter.layout_no_wrap(glyph.to_string(), score_font_id(size), color);
    let pos = rect.center() - galley.mesh_bounds.center().to_vec2();
    painter.galley(pos, galley, color);
}
