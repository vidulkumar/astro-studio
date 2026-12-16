use astro_core::{GhsConfig, LocalContrastConfig, PipelineStep, suggest_auto_ghs};
use egui::RichText;

use crate::state::AstroStudioApp;
use crate::widgets::draw_ghs_histogram;

use super::TipContext;

pub fn render_ghs(app: &mut AstroStudioApp, ui: &mut egui::Ui, tips: TipContext) -> bool {
    let theme = app.theme();
    let mut dirty = false;

    if ui.button("Auto-Compute Stretch (SP)").clicked()
        && let Some(dag) = &app.proxy_dag
    {
        let upstream = astro_core::compute_stats(
            dag.image_for_step_with_params(PipelineStep::Denoise, &app.params),
        );
        app.params.ghs = suggest_auto_ghs(&upstream);
        app.params.ghs.enabled = true;
        dirty = true;
    }

    if let Some(stats) = &app.active_stats {
        ui.label(
            RichText::new("Drag yellow SP marker or adjust sliders:")
                .small()
                .color(theme.sp_marker),
        );
        if draw_ghs_histogram(ui, stats, &mut app.params.ghs, &theme) {
            dirty = true;
        }
    }

    let ghs = &mut app.params.ghs;
    dirty |= tips.slider(ui, egui::Slider::new(&mut ghs.stretch_factor, 0.0..=10.0).text("Stretch (D)").fixed_decimals(2), "ghs_d").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut ghs.local_intensity, -5.0..=12.0).text("Local Intensity (b)").fixed_decimals(2), "ghs_b").changed();

    if tips.slider(ui, egui::Slider::new(&mut ghs.symmetry_point, 0.001..=0.80).text("Symmetry Point (SP)").fixed_decimals(3), "ghs_sp").changed() {
        ghs.shadow_protection = ghs.shadow_protection.min(ghs.symmetry_point);
        ghs.highlight_protection = ghs.highlight_protection.max(ghs.symmetry_point);
        dirty = true;
    }
    if tips.slider(ui, egui::Slider::new(&mut ghs.highlight_protection, 0.15..=1.0).text("Highlight Prot (HP)").fixed_decimals(3), "ghs_hp").changed() {
        ghs.highlight_protection = ghs.highlight_protection.max(ghs.symmetry_point);
        dirty = true;
    }
    dirty |= tips.slider(ui, egui::Slider::new(&mut ghs.black_point, 0.0..=0.15).text("Black Point (BP)").fixed_decimals(4), "ghs_bp").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut ghs.color_blend, 0.0..=1.0).text("Colour Preserve").fixed_decimals(2), "ghs_color").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut ghs.pollution_rolloff, 0.0..=1.0).text("Polluted Edge Roll-off").fixed_decimals(2), "ghs_rolloff").changed();

    if ui.button("Reset GHS").clicked() {
        let enabled = ghs.enabled;
        *ghs = GhsConfig {
            enabled,
            ..Default::default()
        };
        dirty = true;
    }
    dirty
}

pub fn render_local_contrast(app: &mut AstroStudioApp, ui: &mut egui::Ui, tips: TipContext) -> bool {
    let theme = app.theme();
    let mut dirty = false;
    let lc = &mut app.params.local_contrast;

    dirty |= tips.checkbox(ui, &mut lc.multi_scale, "Multi-Scale", "lc_multiscale").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut lc.kernel_radius, 32..=256).text("Kernel Radius px"), "lc_radius").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut lc.contrast_limit, 1.1..=5.0).text("Contrast Limit").fixed_decimals(2), "lc_limit").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut lc.amount, 0.0..=1.0).text("Blend Amount").fixed_decimals(2), "lc_amount").changed();
    dirty |= tips.checkbox(ui, &mut lc.protect_stars, "Protect Stars (if Step 8 OFF)", "lc_protect_stars").changed();

    if ui.button("Reset CLAHE").clicked() {
        let enabled = lc.enabled;
        *lc = LocalContrastConfig {
            enabled,
            ..Default::default()
        };
        dirty = true;
    }

    if lc.enabled
        && let Some(dag) = &app.proxy_dag
        && let Some(res) = dag.local_contrast_result()
    {
        let lift = if res.local_contrast_before > 1e-6 {
            (res.local_contrast_after - res.local_contrast_before) / res.local_contrast_before * 100.0
        } else {
            0.0
        };
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!("Midtone L* Contrast: +{lift:.1}%"))
                .small()
                .monospace()
                .color(theme.success),
        );
    }
    dirty
}
