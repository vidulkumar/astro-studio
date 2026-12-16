use egui::Color32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemePreset {
    #[default]
    ObservatoryDark,
    NightVisionRed,
    HighContrastSlate,
}

impl ThemePreset {
    pub const ALL: [Self; 3] = [
        Self::ObservatoryDark,
        Self::NightVisionRed,
        Self::HighContrastSlate,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::ObservatoryDark => "Observatory Darkroom",
            Self::NightVisionRed => "Night Vision Red",
            Self::HighContrastSlate => "Neutral Color-Accurate",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::ObservatoryDark => Self::NightVisionRed,
            Self::NightVisionRed => Self::HighContrastSlate,
            Self::HighContrastSlate => Self::ObservatoryDark,
        }
    }
}

/// Centralized Digital Astrophotography Darkroom design tokens shared by desktop & mobile UI.
#[derive(Debug, Clone, Copy)]
pub struct ThemeTokens {
    pub bg_app: Color32,
    pub bg_panel: Color32,
    pub bg_card: Color32,
    pub bg_card_selected: Color32,
    pub bg_canvas: Color32,
    pub border_subtle: Color32,
    pub border_copper: Color32,
    pub border_active: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_fill: Color32,
    pub primary_cta: Color32,
    pub primary_cta_text: Color32,
    pub info_amber: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub curve_master: Color32,
    pub curve_r: Color32,
    pub curve_g: Color32,
    pub curve_b: Color32,
    pub sp_marker: Color32,
}

impl ThemeTokens {
    pub const fn from_preset(preset: ThemePreset) -> Self {
        match preset {
            ThemePreset::ObservatoryDark => Self {
                bg_app: Color32::from_rgb(9, 9, 9),
                bg_panel: Color32::from_rgb(20, 16, 14),
                bg_card: Color32::from_rgb(31, 23, 20),
                bg_card_selected: Color32::from_rgb(45, 32, 27),
                bg_canvas: Color32::from_rgb(9, 9, 9),
                border_subtle: Color32::from_rgb(54, 35, 28),
                border_copper: Color32::from_rgb(84, 38, 25),
                border_active: Color32::from_rgb(241, 90, 36),
                text_primary: Color32::from_rgb(242, 233, 226),
                text_secondary: Color32::from_rgb(169, 157, 150),
                text_muted: Color32::from_rgb(122, 111, 105),
                accent: Color32::from_rgb(255, 179, 107),
                accent_fill: Color32::from_rgb(74, 32, 19),
                primary_cta: Color32::from_rgb(241, 90, 36),
                primary_cta_text: Color32::from_rgb(255, 248, 244),
                info_amber: Color32::from_rgb(255, 179, 107),
                success: Color32::from_rgb(76, 208, 128),
                warning: Color32::from_rgb(255, 179, 107),
                danger: Color32::from_rgb(242, 99, 104),
                curve_master: Color32::from_rgb(242, 233, 226),
                curve_r: Color32::from_rgb(242, 108, 104),
                curve_g: Color32::from_rgb(76, 208, 128),
                curve_b: Color32::from_rgb(104, 168, 248),
                sp_marker: Color32::from_rgb(255, 179, 107),
            },
            ThemePreset::NightVisionRed => Self {
                bg_app: Color32::from_rgb(12, 4, 5),
                bg_panel: Color32::from_rgb(24, 7, 9),
                bg_card: Color32::from_rgb(32, 9, 11),
                bg_card_selected: Color32::from_rgb(56, 15, 19),
                bg_canvas: Color32::from_rgb(9, 4, 5),
                border_subtle: Color32::from_rgb(76, 22, 28),
                border_copper: Color32::from_rgb(112, 28, 34),
                border_active: Color32::from_rgb(239, 68, 68),
                text_primary: Color32::from_rgb(254, 202, 202),
                text_secondary: Color32::from_rgb(220, 130, 130),
                text_muted: Color32::from_rgb(145, 76, 80),
                accent: Color32::from_rgb(248, 113, 113),
                accent_fill: Color32::from_rgb(127, 29, 29),
                primary_cta: Color32::from_rgb(220, 38, 38),
                primary_cta_text: Color32::from_rgb(254, 226, 226),
                info_amber: Color32::from_rgb(251, 146, 60),
                success: Color32::from_rgb(252, 165, 165),
                warning: Color32::from_rgb(251, 146, 60),
                danger: Color32::from_rgb(244, 63, 94),
                curve_master: Color32::from_rgb(254, 202, 202),
                curve_r: Color32::from_rgb(248, 113, 113),
                curve_g: Color32::from_rgb(251, 146, 60),
                curve_b: Color32::from_rgb(244, 114, 182),
                sp_marker: Color32::from_rgb(251, 191, 36),
            },
            ThemePreset::HighContrastSlate => Self {
                bg_app: Color32::from_rgb(9, 9, 10),
                bg_panel: Color32::from_rgb(20, 20, 22),
                bg_card: Color32::from_rgb(29, 30, 33),
                bg_card_selected: Color32::from_rgb(44, 45, 50),
                bg_canvas: Color32::from_rgb(9, 9, 10),
                border_subtle: Color32::from_rgb(52, 54, 60),
                border_copper: Color32::from_rgb(84, 52, 38),
                border_active: Color32::from_rgb(241, 90, 36),
                text_primary: Color32::from_rgb(244, 244, 245),
                text_secondary: Color32::from_rgb(176, 179, 188),
                text_muted: Color32::from_rgb(122, 126, 136),
                accent: Color32::from_rgb(255, 179, 107),
                accent_fill: Color32::from_rgb(72, 34, 20),
                primary_cta: Color32::from_rgb(241, 90, 36),
                primary_cta_text: Color32::from_rgb(255, 250, 246),
                info_amber: Color32::from_rgb(255, 179, 107),
                success: Color32::from_rgb(76, 208, 128),
                warning: Color32::from_rgb(255, 179, 107),
                danger: Color32::from_rgb(242, 99, 104),
                curve_master: Color32::from_rgb(244, 244, 245),
                curve_r: Color32::from_rgb(242, 108, 104),
                curve_g: Color32::from_rgb(76, 208, 128),
                curve_b: Color32::from_rgb(104, 168, 248),
                sp_marker: Color32::from_rgb(255, 179, 107),
            },
        }
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = egui::Visuals::dark();
        let radius = egui::CornerRadius::same(5);
        visuals.window_fill = self.bg_panel;
        visuals.panel_fill = self.bg_panel;
        visuals.faint_bg_color = self.bg_card_selected;
        visuals.extreme_bg_color = self.bg_canvas;
        visuals.slider_trailing_fill = true;
        visuals.selection.bg_fill = self.accent_fill;
        visuals.selection.stroke = egui::Stroke::new(1.0, self.border_active);
        visuals.window_stroke = egui::Stroke::new(1.0, self.border_copper);
        visuals.widgets.noninteractive.fg_stroke.color = self.text_primary;
        visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, self.border_subtle);
        visuals.widgets.noninteractive.corner_radius = radius;
        visuals.widgets.inactive.bg_fill = self.bg_card;
        visuals.widgets.inactive.weak_bg_fill = self.bg_card;
        visuals.widgets.inactive.fg_stroke.color = self.text_primary;
        visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, self.border_subtle);
        visuals.widgets.inactive.corner_radius = radius;
        visuals.widgets.hovered.bg_fill = self.bg_card_selected;
        visuals.widgets.hovered.weak_bg_fill = self.bg_card_selected;
        visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, self.border_copper);
        visuals.widgets.hovered.corner_radius = radius;
        visuals.widgets.active.bg_fill = self.accent_fill;
        visuals.widgets.active.weak_bg_fill = self.accent_fill;
        visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, self.border_active);
        visuals.widgets.active.corner_radius = radius;
        ctx.set_theme(egui::Theme::Dark);
        ctx.set_visuals_of(egui::Theme::Dark, visuals);
    }
}
