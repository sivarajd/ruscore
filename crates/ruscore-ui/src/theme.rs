use egui::Color32;

/// MuseScore-like dark theme tokens.
pub struct Theme;

impl Theme {
    pub fn dark() -> egui::Visuals {
        let mut visuals = egui::Visuals::dark();
        visuals.window_fill = Color32::from_rgb(30, 30, 30);
        visuals.panel_fill = Color32::from_rgb(35, 35, 35);
        visuals.selection.bg_fill = Color32::from_rgb(0, 120, 215);
        visuals
    }

    pub fn accent() -> Color32 {
        Color32::from_rgb(0, 120, 215)
    }
}
