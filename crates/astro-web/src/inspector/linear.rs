use astro_core::{
    BackgroundConfig, BackgroundMode, BayerPattern, ColorCalConfig, DeconvolutionConfig,
    StarCorrectionConfig, StfConfig, SurfaceModel,
};
use egui::{RichText, Stroke};

use crate::file_dialog::trigger_open_file_dialog;
use crate::state::AstroStudioApp;
use crate::widgets::draw_histogram;

pub fn render_single_exposure(app: &mut AstroStudioApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    let theme = app.theme();
    egui::Frame::group(ui.style())
        .fill(theme.bg_card)
        .stroke(Stroke::new(1.0, theme.border_subtle))
        .show(ui, |ui| {
            ui.label(
                RichText::new("STEP 1 — OPEN LOCAL EXPOSURE OR STACK")
                    .small()
                    .strong()
                    .color(theme.accent),
            );
            ui.add_space(4.0);
            let btn = egui::Button::new(
                RichText::new("Open Image from Device")
                    .strong()
                    .color(theme.text_primary),
            )
            .fill(theme.accent_fill)
            .stroke(Stroke::new(1.0, theme.border_active));
            if ui.add_sized([ui.available_width(), 30.0], btn).clicked() {
                trigger_open_file_dialog(app.file_tx.clone(), ctx.clone());
            }
            ui.add_space(3.0);
            ui.label(
                RichText::new("Supports FITS, FITS.GZ, XISF, DNG/CR2/NEF/ARW, TIFF, PNG, JPEG, or WebP. You can also drag & drop directly onto the canvas.")
                    .small()
                    .color(theme.text_secondary),
            );
        });

    let mut bayer_to_apply: Option<BayerPattern> = None;
    if app.raw_mono_bayer.is_some() {
        ui.add_space(4.0);
        let mut next_bayer = app.selected_bayer;
        egui::ComboBox::from_id_salt("step1_bayer_cfa")
            .selected_text(next_bayer.label())
            .show_ui(ui, |ui| {
                for pattern in BayerPattern::ALL {
                    ui.selectable_value(&mut next_bayer, pattern, pattern.label());
                }
            });
        if next_bayer != app.selected_bayer {
            bayer_to_apply = Some(next_bayer);
        }
    }
    if let Some(pattern) = bayer_to_apply {
        app.apply_bayer_change(pattern, ctx);
    }

    ui.add_space(6.0);
    render_stf(app, ui);
}

pub fn render_stf(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    ui.label(
        RichText::new("STEP 3 — AUTO STRETCH (STF)")
            .small()
            .strong()
            .color(theme.text_secondary),
    );
    ui.add_space(4.0);

    let mut dirty = false;
    ui.horizontal(|ui| {
        let chk = ui.checkbox(&mut app.params.stf.enabled, "Enable STF (View Only)");
        app.ui_probe.record_rect("step_enable_chk", chk.rect);
        dirty |= chk.changed();
        dirty |= ui.checkbox(&mut app.params.stf.linked, "Linked RGB").changed();
    });

    dirty |= ui
        .add(
            egui::Slider::new(&mut app.params.stf.target_background, 0.10..=0.40)
                .text("Target Bg")
                .fixed_decimals(3),
        )
        .changed();
    dirty |= ui
        .add(
            egui::Slider::new(&mut app.params.stf.shadows_clipping, -5.0..=-0.5)
                .text("Shadows Sigma")
                .fixed_decimals(2),
        )
        .changed();

    if ui.button("Reset STF Defaults").clicked() {
        app.params.stf = StfConfig::default();
        dirty = true;
    }
    if dirty {
        app.refresh_active_stage(true);
    }

    ui.add_space(6.0);
    if let Some(stats) = &app.active_stats {
        ui.horizontal(|ui| {
            ui.label(RichText::new("RGB Histogram").small().color(theme.text_secondary));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.checkbox(&mut app.histogram_stretched, "Stretched");
            });
        });
        draw_histogram(
            ui,
            stats,
            &app.active_stf_params,
            app.histogram_stretched && app.should_apply_stf_on_gpu(),
            &theme,
        );
        ui.add_space(4.0);
        for (idx, name) in ["R", "G", "B"].iter().enumerate() {
            let ch = app.active_stf_params.channels[idx];
            let st = stats.channels[idx];
            ui.label(
                RichText::new(format!(
                    "{name}: med {:.4} | mad {:.4} | S {:.4} M {:.4}",
                    st.median, st.mad, ch.shadows, ch.midtones
                ))
                .small()
                .monospace()
                .color(theme.text_primary),
            );
        }
    }
}

pub fn render_background(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let mut dirty = false;
    let bg = &mut app.params.background;

    ui.horizontal(|ui| {
        let chk = ui.checkbox(&mut bg.enabled, "Enable Extraction");
        app.ui_probe.record_rect("step_enable_chk", chk.rect);
        dirty |= chk.changed();
        dirty |= ui.checkbox(&mut bg.show_model_only, "Show Model").changed();
    });
    ui.horizontal(|ui| {
        ui.label("Mode:");
        if ui.selectable_label(bg.mode == BackgroundMode::Subtraction, "Subtract").clicked() {
            bg.mode = BackgroundMode::Subtraction;
            dirty = true;
        }
        if ui.selectable_label(bg.mode == BackgroundMode::Division, "Divide").clicked() {
            bg.mode = BackgroundMode::Division;
            dirty = true;
        }
    });

    let mut model = bg.model_kind;
    egui::ComboBox::from_label("Surface Model")
        .selected_text(model.label())
        .show_ui(ui, |ui| {
            for m in SurfaceModel::ALL {
                ui.selectable_value(&mut model, m, m.label());
            }
        });
    if model != bg.model_kind {
        bg.model_kind = model;
        dirty = true;
    }

    dirty |= ui.add(egui::Slider::new(&mut bg.grid_cols, 4..=14).text("Grid Cols")).changed();
    dirty |= ui.add(egui::Slider::new(&mut bg.grid_rows, 3..=12).text("Grid Rows")).changed();
    dirty |= ui
        .add(egui::Slider::new(&mut bg.tolerance_sigma, 0.5..=4.0).text("Tolerance σ").fixed_decimals(2))
        .changed();
    dirty |= ui
        .add(egui::Slider::new(&mut bg.smoothing, 0.0..=1.5).text("Smoothing").fixed_decimals(2))
        .changed();

    ui.horizontal(|ui| {
        if ui.button("Clear Manual").clicked() {
            bg.manual_samples.clear();
            bg.removed_auto_points.clear();
            dirty = true;
        }
        if ui.button("Reset BG").clicked() {
            *bg = BackgroundConfig::default();
            dirty = true;
        }
    });
    ui.label(
        RichText::new("Canvas: Left-click adds sample, Right-click removes nearest sample.")
            .small()
            .color(theme.accent),
    );
    if dirty {
        app.refresh_active_stage(true);
    }

    if let Some(dag) = &app.proxy_dag
        && let Some(res) = dag.background_result()
    {
        let active_n = res.samples.iter().filter(|s| !s.rejected).count();
        let rejected_n = res.samples.iter().filter(|s| s.rejected).count();
        let reduction = if res.gradient_before > 1e-6 {
            ((res.gradient_before - res.gradient_after) / res.gradient_before * 100.0).clamp(-99.0, 99.9)
        } else {
            0.0
        };
        ui.add_space(4.0);
        ui.label(RichText::new(format!("Samples: {active_n} active, {rejected_n} rejected")).small().monospace());
        ui.label(
            RichText::new(format!("Sky Gradient: {:.4} -> {:.4} (-{reduction:.0}%)", res.gradient_before, res.gradient_after))
                .small()
                .monospace()
                .color(theme.success),
        );
    }
}

pub fn render_star_correction(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let mut dirty = false;
    let sc = &mut app.params.star_correction;

    let sc_chk = ui.checkbox(&mut sc.enabled, "Enable Star PSF Correction");
    app.ui_probe.record_rect("step_enable_chk", sc_chk.rect);
    dirty |= sc_chk.changed();
    dirty |= ui
        .add(egui::Slider::new(&mut sc.threshold_sigma, 3.0..=12.0).text("Detect σ").fixed_decimals(1))
        .changed();
    dirty |= ui
        .add(egui::Slider::new(&mut sc.psf_radius, 0.8..=3.2).text("PSF Radius").fixed_decimals(2))
        .changed();
    dirty |= ui
        .add(egui::Slider::new(&mut sc.strength, 0.0..=1.0).text("Strength").fixed_decimals(2))
        .changed();
    dirty |= ui.add(egui::Slider::new(&mut sc.iterations, 1..=12).text("Iterations")).changed();
    dirty |= ui
        .add(egui::Slider::new(&mut sc.elongation_fix, 0.0..=1.0).text("Elongation Fix").fixed_decimals(2))
        .changed();
    dirty |= ui
        .add(egui::Slider::new(&mut sc.star_reduction, 0.0..=0.50).text("Core Reduction").fixed_decimals(2))
        .changed();

    if ui.button("Reset Star PSF").clicked() {
        *sc = StarCorrectionConfig::default();
        dirty = true;
    }
    if dirty {
        app.refresh_active_stage(true);
    }

    if let Some(dag) = &app.proxy_dag
        && let Some(res) = dag.star_correction_result()
    {
        ui.add_space(6.0);
        ui.label(RichText::new(format!("Fitted Stars: {}", res.stars_detected)).small().monospace());
        ui.label(
            RichText::new(format!("FWHM: {:.2} px -> {:.2} px", res.fwhm_before, res.fwhm_after))
                .small()
                .monospace()
                .color(theme.success),
        );
        ui.label(
            RichText::new(format!("Elongation: {:.2} -> {:.2}", res.elongation_before, res.elongation_after))
                .small()
                .monospace()
                .color(theme.accent),
        );
    }
}

pub fn render_color_cal(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let mut dirty = false;
    let cc = &mut app.params.color_cal;

    let cc_chk = ui.checkbox(&mut cc.enabled, "Enable Colour Calibration");
    app.ui_probe.record_rect("step_enable_chk", cc_chk.rect);
    dirty |= cc_chk.changed();
    dirty |= ui.checkbox(&mut cc.neutralize_background, "Background Neutralization").changed();
    dirty |= ui.checkbox(&mut cc.white_balance_stars, "Star White-Reference Balance").changed();
    dirty |= ui
        .add(egui::Slider::new(&mut cc.white_ref_sigma, 2.0..=10.0).text("Star Threshold σ").fixed_decimals(1))
        .changed();
    dirty |= ui
        .add(egui::Slider::new(&mut cc.saturation_ceiling, 0.5..=0.99).text("Max Sat Ceiling").fixed_decimals(2))
        .changed();
    ui.add_space(4.0);
    for (idx, label) in ["Red Gain", "Green Gain", "Blue Gain"].iter().enumerate() {
        dirty |= ui
            .add(egui::Slider::new(&mut cc.manual_gains[idx], 0.6..=1.4).text(*label).fixed_decimals(3))
            .changed();
    }
    if ui.button("Reset Calibration").clicked() {
        *cc = ColorCalConfig::default();
        dirty = true;
    }
    if dirty {
        app.refresh_active_stage(true);
    }

    if let Some(dag) = &app.proxy_dag
        && let Some(res) = dag.color_cal_result()
    {
        ui.add_space(6.0);
        ui.label(RichText::new(format!("White-Ref Star Samples: {}", res.star_pixel_count)).small().monospace());
        ui.label(
            RichText::new(format!("Sky Before: [{:.4}, {:.4}, {:.4}]", res.bg_before[0], res.bg_before[1], res.bg_before[2]))
                .small()
                .monospace()
                .color(theme.text_secondary),
        );
        ui.label(
            RichText::new(format!("Sky After:  [{:.4}, {:.4}, {:.4}]", res.bg_after[0], res.bg_after[1], res.bg_after[2]))
                .small()
                .monospace()
                .color(theme.success),
        );
        ui.label(
            RichText::new(format!("Applied Gains: [{:.3}, {:.3}, {:.3}]", res.applied_gains[0], res.applied_gains[1], res.applied_gains[2]))
                .small()
                .monospace()
                .color(theme.accent),
        );
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new("Preview uses Linked RGB STF so sky cast & RGB gain edits stay visible.")
            .small()
            .color(theme.text_muted),
    );
}

pub fn render_deconvolution(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let mut dirty = false;
    let dec = &mut app.params.deconvolution;

    ui.horizontal(|ui| {
        let dec_chk = ui.checkbox(&mut dec.enabled, "Enable RL Deconvolution");
        app.ui_probe.record_rect("step_enable_chk", dec_chk.rect);
        dirty |= dec_chk.changed();
        dirty |= ui.checkbox(&mut dec.luminance_only, "Luminance Only").changed();
    });
    dirty |= ui
        .add(egui::Slider::new(&mut dec.psf_sigma, 0.6..=3.0).text("PSF Sigma").fixed_decimals(2))
        .changed();
    dirty |= ui
        .add(egui::Slider::new(&mut dec.moffat_beta, 1.5..=5.5).text("Moffat β").fixed_decimals(2))
        .changed();
    dirty |= ui.add(egui::Slider::new(&mut dec.iterations, 1..=25).text("Iterations")).changed();
    dirty |= ui
        .add(egui::Slider::new(&mut dec.regularization, 0.0..=0.80).text("Regularization").fixed_decimals(2))
        .changed();
    dirty |= ui
        .add(egui::Slider::new(&mut dec.dering_threshold, 0.4..=5.0).text("Dering SNR σ").fixed_decimals(2))
        .changed();
    dirty |= ui
        .add(egui::Slider::new(&mut dec.amount, 0.0..=1.0).text("Blend Amount").fixed_decimals(2))
        .changed();

    if ui.button("Reset Deconvolution").clicked() {
        *dec = DeconvolutionConfig::default();
        dirty = true;
    }
    if dirty {
        app.refresh_active_stage(true);
    }

    if let Some(dag) = &app.proxy_dag
        && let Some(res) = dag.deconvolution_result()
    {
        let gain = if res.sharpness_before > 1e-6 {
            (res.sharpness_after - res.sharpness_before) / res.sharpness_before * 100.0
        } else {
            0.0
        };
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!("Nebula Sharpness: +{gain:.1}% ({} RL iters)", res.iterations_run))
                .small()
                .monospace()
                .color(theme.success),
        );
    }
}
