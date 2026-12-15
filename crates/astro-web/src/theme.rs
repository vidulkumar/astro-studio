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
            Self::ObservatoryDark => "Pro Darkroom",
            Self::NightVisionRed => "Night Vision Red",
            Self::HighContrastSlate => "High-Contrast Slate",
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

/// Centralized UI color & layout design tokens so re-skinning web or Linux/desktop builds
/// requires editing only this token table.
#[derive(Debug, Clone, Copy)]
pub struct ThemeTokens {
    pub bg_app: Color32,
    pub bg_panel: Color32,
    pub bg_card: Color32,
    pub bg_card_selected: Color32,
    pub bg_canvas: Color32,
    pub border_subtle: Color32,
    pub border_active: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_fill: Color32,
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
                bg_app: Color32::from_rgb(13, 14, 17),
                bg_panel: Color32::from_rgb(20, 22, 26),
                bg_card: Color32::from_rgb(27, 30, 36),
                bg_card_selected: Color32::from_rgb(38, 42, 50),
                bg_canvas: Color32::from_rgb(9, 10, 12),
                border_subtle: Color32::from_rgb(42, 46, 55),
                border_active: Color32::from_rgb(217, 155, 67),
                text_primary: Color32::from_rgb(236, 238, 242),
                text_secondary: Color32::from_rgb(154, 162, 177),
                text_muted: Color32::from_rgb(101, 109, 124),
                accent: Color32::from_rgb(224, 166, 80),
                accent_fill: Color32::from_rgb(62, 48, 26),
                success: Color32::from_rgb(72, 196, 120),
                warning: Color32::from_rgb(230, 162, 60),
                danger: Color32::from_rgb(224, 92, 104),
                curve_master: Color32::from_rgb(236, 238, 242),
                curve_r: Color32::from_rgb(239, 108, 108),
                curve_g: Color32::from_rgb(72, 196, 120),
                curve_b: Color32::from_rgb(104, 162, 244),
                sp_marker: Color32::from_rgb(234, 186, 62),
            },
            ThemePreset::NightVisionRed => Self {
                bg_app: Color32::from_rgb(14, 5, 6),
                bg_panel: Color32::from_rgb(20, 7, 9),
                bg_card: Color32::from_rgb(18, 6, 8),
                bg_card_selected: Color32::from_rgb(44, 12, 16),
                bg_canvas: Color32::from_rgb(10, 4, 5),
                border_subtle: Color32::from_rgb(76, 22, 28),
                border_active: Color32::from_rgb(239, 68, 68),
                text_primary: Color32::from_rgb(254, 202, 202),
                text_secondary: Color32::from_rgb(220, 130, 130),
                text_muted: Color32::from_rgb(145, 76, 80),
                accent: Color32::from_rgb(248, 113, 113),
                accent_fill: Color32::from_rgb(127, 29, 29),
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
                bg_app: Color32::from_rgb(18, 22, 30),
                bg_panel: Color32::from_rgb(26, 32, 44),
                bg_card: Color32::from_rgb(22, 27, 38),
                bg_card_selected: Color32::from_rgb(35, 48, 70),
                bg_canvas: Color32::from_rgb(14, 17, 24),
                border_subtle: Color32::from_rgb(64, 78, 102),
                border_active: Color32::from_rgb(224, 166, 80),
                text_primary: Color32::from_rgb(248, 250, 252),
                text_secondary: Color32::from_rgb(203, 213, 225),
                text_muted: Color32::from_rgb(148, 163, 184),
                accent: Color32::from_rgb(240, 184, 96),
                accent_fill: Color32::from_rgb(76, 56, 26),
                success: Color32::from_rgb(74, 222, 128),
                warning: Color32::from_rgb(250, 204, 21),
                danger: Color32::from_rgb(251, 113, 133),
                curve_master: Color32::from_rgb(248, 250, 252),
                curve_r: Color32::from_rgb(252, 129, 129),
                curve_g: Color32::from_rgb(110, 231, 183),
                curve_b: Color32::from_rgb(125, 211, 252),
                sp_marker: Color32::from_rgb(253, 224, 71),
            },
        }
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = egui::Visuals::dark();
        visuals.window_fill = self.bg_panel;
        visuals.panel_fill = self.bg_panel;
        visuals.faint_bg_color = self.bg_card_selected;
        visuals.extreme_bg_color = self.bg_canvas;
        visuals.selection.bg_fill = self.accent_fill;
        visuals.selection.stroke = egui::Stroke::new(1.0, self.border_active);
        visuals.window_stroke = egui::Stroke::new(1.0, self.border_subtle);
        visuals.widgets.noninteractive.fg_stroke.color = self.text_primary;
        visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, self.border_subtle);
        visuals.widgets.inactive.bg_fill = self.bg_card;
        visuals.widgets.inactive.fg_stroke.color = self.text_primary;
        visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, self.border_subtle);
        visuals.widgets.hovered.bg_fill = self.bg_card_selected;
        visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, self.border_active);
        visuals.widgets.active.bg_fill = self.accent_fill;
        visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, self.border_active);
        ctx.set_theme(egui::Theme::Dark);
        ctx.set_visuals_of(egui::Theme::Dark, visuals);
    }
}
