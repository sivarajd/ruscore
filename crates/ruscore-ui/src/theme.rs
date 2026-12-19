use egui::{Color32, CornerRadius, Stroke};

/// MuseScore-inspired dark studio theme tokens.
pub struct Theme;

impl Theme {
    pub const ACCENT: Color32 = Color32::from_rgb(38, 128, 235);
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(64, 148, 245);
    pub const PANEL_BG: Color32 = Color32::from_rgb(36, 38, 42);
    pub const TOOLBAR_BG: Color32 = Color32::from_rgb(44, 47, 52);
    pub const CANVAS_BG: Color32 = Color32::from_rgb(43, 46, 51);
    pub const BORDER: Color32 = Color32::from_rgb(62, 66, 74);
    pub const MUTED_TEXT: Color32 = Color32::from_rgb(154, 160, 170);
    pub const ERROR_TEXT: Color32 = Color32::from_rgb(242, 108, 108);
    pub const SUCCESS_TEXT: Color32 = Color32::from_rgb(112, 204, 142);

    pub fn dark() -> egui::Visuals {
        let mut visuals = egui::Visuals::dark();
        visuals.window_fill = Color32::from_rgb(32, 34, 38);
        visuals.panel_fill = Self::PANEL_BG;
        visuals.extreme_bg_color = Self::CANVAS_BG;
        visuals.faint_bg_color = Color32::from_rgb(42, 45, 50);
        visuals.selection.bg_fill = Self::ACCENT;
        visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(52, 56, 63);
        visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(46, 50, 56);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(4);
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, Self::BORDER);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(66, 72, 82);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(4);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, Self::ACCENT_HOVER);
        visuals.widgets.active.bg_fill = Self::ACCENT;
        visuals.widgets.active.corner_radius = CornerRadius::same(4);
        visuals.widgets.open.bg_fill = Color32::from_rgb(58, 62, 70);
        visuals
    }

    pub fn accent() -> Color32 {
        Self::ACCENT
    }
}
