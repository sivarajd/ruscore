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

/// Height of every button, field, drop-down and stepper.
pub const CONTROL_H: f32 = 28.0;

/// Text sizes; nothing is smaller than [`TEXT_HINT`].
pub const TEXT_TITLE: f32 = 18.0;
pub const TEXT_SECTION: f32 = 14.0;
pub const TEXT_BODY: f32 = 13.0;
pub const TEXT_HINT: f32 = 12.0;

/// Shared colors and control styles (see `DESIGN.md`).
pub struct Theme;

/// The colors that differ between light and dark.
struct Tokens {
    window: Color32,
    panel: Color32,
    canvas: Color32,
    field: Color32,
    hover: Color32,
    border: Color32,
}

impl Theme {
    pub const ACCENT: Color32 = Color32::from_rgb(26, 109, 212);
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(64, 148, 245);
    pub const ACCENT_SOFT: Color32 = Color32::from_rgb(48, 72, 104);
    pub const INSERT: Color32 = Color32::from_rgb(204, 118, 28);
    pub const INSERT_TEXT: Color32 = Color32::from_rgb(235, 148, 52);
    pub const PLAYHEAD: Color32 = Color32::from_rgb(56, 193, 114);
    pub const BORDER: Color32 = Color32::from_rgb(62, 66, 74);
    pub const MUTED_TEXT: Color32 = Color32::from_rgb(154, 160, 170);

    pub fn dark() -> egui::Visuals {
        Self::build(
            egui::Visuals::dark(),
            Tokens {
                window: Color32::from_rgb(32, 34, 38),
                panel: Color32::from_rgb(36, 38, 42),
                canvas: Color32::from_rgb(43, 46, 51),
                field: Color32::from_rgb(46, 50, 56),
                hover: Color32::from_rgb(66, 72, 82),
                border: Self::BORDER,
            },
        )
    }

    pub fn light() -> egui::Visuals {
        Self::build(
            egui::Visuals::light(),
            Tokens {
                window: Color32::from_rgb(248, 249, 251),
                panel: Color32::from_rgb(240, 242, 245),
                canvas: Color32::from_rgb(225, 228, 234),
                field: Color32::WHITE,
                hover: Color32::from_rgb(230, 233, 238),
                border: Color32::from_rgb(200, 206, 216),
            },
        )
    }

    /// Both themes set the same states, so a control looks alike in either.
    fn build(mut v: egui::Visuals, t: Tokens) -> egui::Visuals {
        v.window_fill = t.window;
        v.panel_fill = t.panel;
        v.extreme_bg_color = t.canvas;
        v.faint_bg_color = t.hover.gamma_multiply(0.6);
        v.text_edit_bg_color = Some(t.field);
        v.window_corner_radius = CornerRadius::same(8);
        v.selection.bg_fill = Self::accent_soft(&v);
        v.selection.stroke = Stroke::new(1.0, Self::accent_soft_fg(&v));

        let edge = Stroke::new(1.0, t.border);
        v.widgets.noninteractive.bg_stroke = edge;
        for (state, fill, stroke) in [
            (&mut v.widgets.inactive, t.field, edge),
            (&mut v.widgets.hovered, t.hover, edge),
            // Also the look of a focused control: a ring that "selected" never has.
            (&mut v.widgets.active, t.hover, Stroke::new(2.0, Self::ACCENT_HOVER)),
            (&mut v.widgets.open, t.hover, edge),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = stroke;
            state.corner_radius = CornerRadius::same(4);
            state.expansion = 0.0;
        }
        v
    }

    pub fn apply(ctx: &egui::Context, mode: ThemeMode) {
        // Both are styled, so a Windows theme change keeps RuScore's colors.
        ctx.set_visuals_of(egui::Theme::Dark, Self::dark());
        ctx.set_visuals_of(egui::Theme::Light, Self::light());
        ctx.set_theme(match mode {
            ThemeMode::Dark => egui::ThemePreference::Dark,
            ThemeMode::Light => egui::ThemePreference::Light,
            ThemeMode::System => egui::ThemePreference::System,
        });
        ctx.all_styles_mut(|style| {
            style.spacing.interact_size = egui::vec2(40.0, CONTROL_H);
            style.spacing.button_padding = egui::vec2(10.0, 4.0);
            for (name, size) in [
                (egui::TextStyle::Heading, TEXT_TITLE),
                (egui::TextStyle::Body, TEXT_BODY),
                (egui::TextStyle::Button, TEXT_BODY),
                (egui::TextStyle::Monospace, TEXT_HINT),
                (egui::TextStyle::Small, TEXT_HINT),
            ] {
                if let Some(font) = style.text_styles.get_mut(&name) {
                    font.size = size;
                }
            }
        });
    }

    pub fn error_text(visuals: &egui::Visuals) -> Color32 {
        if visuals.dark_mode {
            Color32::from_rgb(242, 108, 108)
        } else {
            Color32::from_rgb(179, 38, 30)
        }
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

    /// Flat buttons for toolbars and menus: no fill or border at rest, a soft fill on hover.
    pub fn flatten_buttons(ui: &mut egui::Ui) {
        let hover = Self::ghost_hover(ui.visuals());
        let v = ui.visuals_mut();
        v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        v.widgets.inactive.bg_stroke = Stroke::NONE;
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        for state in [&mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            state.weak_bg_fill = hover;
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

/// Make the title bar of the window dark or light.
///
/// egui asks for this too, but in a way that leaves the bar as it was until the window is next
/// switched to, with the title in the new color: dark on dark, if RuScore is light and Windows is not.
#[cfg(windows)]
pub(crate) fn set_title_bar(frame: &eframe::Frame, dark: bool) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(window: isize, attribute: u32, value: *const i32, size: u32) -> i32;
    }
    const USE_IMMERSIVE_DARK_MODE: u32 = 20;
    let Ok(RawWindowHandle::Win32(window)) = frame.window_handle().map(|handle| handle.as_raw()) else {
        return;
    };
    let value = i32::from(dark);
    // SAFETY: the window is open during a frame, and `value` is as large as is said. Versions of
    // Windows that do not know the attribute return an error and change nothing.
    unsafe { DwmSetWindowAttribute(window.hwnd.get(), USE_IMMERSIVE_DARK_MODE, &value, size_of::<i32>() as u32) };
}
