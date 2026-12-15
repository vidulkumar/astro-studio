use astro_core::{GhsConfig, LocalContrastConfig, PipelineStep, suggest_auto_ghs};
use egui::RichText;

use crate::state::AstroStudioApp;
use crate::widgets::draw_ghs_histogram;

pub fn render_ghs(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let mut dirty = false;

    ui.horizontal(|ui| {
        let chk = ui.checkbox(&mut app.params.ghs.enabled, "Enable GHS Stretch");
        app.ui_probe.record_rect("step_enable_chk", chk.rect);
        dirty |= chk.changed();
        if ui.button("Auto Preset").clicked()
            && let Some(dag) = &app.proxy_dag
        {
            let upstream = astro_core::compute_stats(
                dag.image_for_step_with_params(PipelineStep::Denoise, &app.params),
            );
            app.params.ghs = suggest_auto_ghs(&upstream);
            dirty = true;
        }
    });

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
    dirty |= ui
        .add(egui::Slider::new(&mut ghs.stretch_factor, 0.0..=10.0).text("Stretch (D)").fixed_decimals(2))
        .changed();
    dirty |= ui
        .add(egui::Slider::new(&mut ghs.local_intensity, -5.0..=12.0).text("Local Intensity (b)").fixed_decimals(2))
        .changed();

    if ui
        .add(egui::Slider::new(&mut ghs.symmetry_point, 0.001..=0.80).text("Symmetry Point (SP)").fixed_decimals(3))
        .changed()
    {
        ghs.shadow_protection = ghs.shadow_protection.min(ghs.symmetry_point);
        ghs.highlight_protection = ghs.highlight_protection.max(ghs.symmetry_point);
        dirty = true;
    }
    if ui
        .add(egui::Slider::new(&mut ghs.highlight_protection, 0.15..=1.0).text("Highlight Prot (HP)").fixed_decimals(3))
        .changed()
    {
        ghs.highlight_protection = ghs.highlight_protection.max(ghs.symmetry_point);
        dirty = true;
    }
    dirty |= ui
        .add(egui::Slider::new(&mut ghs.black_point, 0.0..=0.15).text("Black Point (BP)").fixed_decimals(4))
        .changed();
    dirty |= ui
        .add(egui::Slider::new(&mut ghs.color_blend, 0.0..=1.0).text("Colour Preserve").fixed_decimals(2))
        .changed();

    if ui.button("Reset GHS").clicked() {
        *ghs = GhsConfig::default();
        dirty = true;
    }
    if dirty {
        app.refresh_active_stage(true);
    }
}

pub fn render_local_contrast(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let mut dirty = false;
    let lc = &mut app.params.local_contrast;

    ui.horizontal(|ui| {
        let chk = ui.checkbox(&mut lc.enabled, "Enable CIELAB CLAHE");
        app.ui_probe.record_rect("step_enable_chk", chk.rect);
        dirty |= chk.changed();
        dirty |= ui.checkbox(&mut lc.multi_scale, "Multi-Scale").changed();
    });
    dirty |= ui
        .add(egui::Slider::new(&mut lc.kernel_radius, 32..=256).text("Kernel Radius px"))
        .changed();
    dirty |= ui
        .add(egui::Slider::new(&mut lc.contrast_limit, 1.1..=5.0).text("Contrast Limit").fixed_decimals(2))
        .changed();
    dirty |= ui
        .add(egui::Slider::new(&mut lc.amount, 0.0..=1.0).text("Blend Amount").fixed_decimals(2))
        .changed();

    if ui.button("Reset CLAHE").clicked() {
        *lc = LocalContrastConfig::default();
        dirty = true;
    }
    if dirty {
        app.refresh_active_stage(true);
    }

    if let Some(dag) = &app.proxy_dag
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
}
