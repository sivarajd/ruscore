use egui::{Color32, CornerRadius, Stroke};

/// Application theme preference.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::System => "system",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "system" => Self::System,
            _ => Self::Dark,
        }
    }
}

/// MuseScore-inspired dark studio theme tokens.
pub struct Theme;

impl Theme {
    pub const ACCENT: Color32 = Color32::from_rgb(38, 128, 235);
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(64, 148, 245);
    pub const ACCENT_SOFT: Color32 = Color32::from_rgb(48, 72, 104);
    pub const INSERT: Color32 = Color32::from_rgb(204, 118, 28);
    pub const INSERT_TEXT: Color32 = Color32::from_rgb(235, 148, 52);
    pub const PLAYHEAD: Color32 = Color32::from_rgb(56, 193, 114);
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

    pub fn light() -> egui::Visuals {
        let mut visuals = egui::Visuals::light();
        visuals.window_fill = Color32::from_rgb(248, 249, 251);
        visuals.panel_fill = Color32::from_rgb(240, 242, 245);
        visuals.extreme_bg_color = Color32::from_rgb(225, 228, 234);
        visuals.faint_bg_color = Color32::from_rgb(234, 237, 242);
        visuals.selection.bg_fill = Self::ACCENT;
        visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(4);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(4);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, Self::ACCENT_HOVER);
        visuals.widgets.active.bg_fill = Self::ACCENT;
        visuals.widgets.active.corner_radius = CornerRadius::same(4);
        visuals
    }

    pub fn apply(ctx: &egui::Context, mode: ThemeMode) {
        let use_dark = match mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => !matches!(ctx.system_theme(), Some(egui::Theme::Light)),
        };
        ctx.set_visuals(if use_dark {
            Self::dark()
        } else {
            Self::light()
        });
    }

    pub fn accent() -> Color32 {
        Self::ACCENT
    }

    pub fn accent_alpha(alpha: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(Self::ACCENT.r(), Self::ACCENT.g(), Self::ACCENT.b(), alpha)
    }

    pub fn accent_soft(visuals: &egui::Visuals) -> Color32 {
        if visuals.dark_mode {
            Self::ACCENT_SOFT
        } else {
            Color32::from_rgb(214, 231, 253)
        }
    }

    /// Flatten the plain egui buttons in this scope: no resting fill, a soft fill on hover.
    /// With `outline` the thin border stays, so buttons next to fields still read as controls.
    pub fn flatten_buttons(ui: &mut egui::Ui, outline: bool) {
        let hover = Self::ghost_hover(ui.visuals());
        let v = ui.visuals_mut();
        v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        for state in [&mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            state.weak_bg_fill = hover;
        }
        if outline {
            let edge = Stroke::new(1.0, Self::border(v));
            v.widgets.inactive.bg_stroke = edge;
            v.widgets.hovered.bg_stroke = edge;
            // Text fields look like the other fields, not greyed out.
            v.text_edit_bg_color = Some(Color32::TRANSPARENT);
        } else {
            v.widgets.inactive.bg_stroke = Stroke::NONE;
            v.widgets.hovered.bg_stroke = Stroke::NONE;
            v.widgets.active.bg_stroke = Stroke::NONE;
        }
    }

    /// Hover fill for flat controls: a light wash over the panel in either mode.
    pub fn ghost_hover(visuals: &egui::Visuals) -> Color32 {
        if visuals.dark_mode {
            Color32::from_white_alpha(20)
        } else {
            Color32::from_black_alpha(13)
        }
    }

    /// Text that acts as a link, readable on the panel background in either mode.
    pub fn link(visuals: &egui::Visuals) -> Color32 {
        if visuals.dark_mode {
            visuals.hyperlink_color
        } else {
            Color32::from_rgb(18, 78, 160)
        }
    }

    pub fn accent_soft_fg(visuals: &egui::Visuals) -> Color32 {
        if visuals.dark_mode {
            Color32::WHITE
        } else {
            Color32::from_rgb(18, 78, 160)
        }
    }

    pub fn border(visuals: &egui::Visuals) -> Color32 {
        if visuals.dark_mode {
            Self::BORDER
        } else {
            Color32::from_rgb(200, 206, 216)
        }
    }

    pub fn muted_text(visuals: &egui::Visuals) -> Color32 {
        if visuals.dark_mode {
            Self::MUTED_TEXT
        } else {
            Color32::from_rgb(86, 92, 104)
        }
    }

    pub fn insert_text(visuals: &egui::Visuals) -> Color32 {
        if visuals.dark_mode {
            Self::INSERT_TEXT
        } else {
            Color32::from_rgb(176, 86, 8)
        }
    }
}
