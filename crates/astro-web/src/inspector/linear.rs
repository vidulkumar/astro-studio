use astro_core::{
    BackgroundConfig, BackgroundMode, BayerPattern, ColorCalConfig, DeconvolutionConfig,
    LinearCropConfig, StarCorrectionConfig, StfConfig, SurfaceModel, control_hint,
};
use egui::{RichText, Stroke};

use crate::file_dialog::trigger_open_file_dialog;
use crate::state::AstroStudioApp;
use crate::widgets::draw_histogram;

use super::{ControlChange, TipContext, control_hint_line};

pub fn render_single_exposure(
    app: &mut AstroStudioApp,
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    tips: TipContext,
) -> bool {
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
                RichText::new("Open Photo from Device")
                    .strong()
                    .color(theme.text_primary),
            )
            .fill(theme.accent_fill)
            .stroke(Stroke::new(1.0, theme.border_active));
            if ui.add_sized([ui.available_width(), 30.0], btn).clicked() {
                let load_id = app.next_file_load_id();
                let tx = app.file_tx.clone();
                trigger_open_file_dialog(load_id, tx, ctx.clone());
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
        ui.horizontal(|ui| {
            ui.label("Bayer CFA:");
            egui::ComboBox::from_id_salt("step1_bayer_cfa")
                .selected_text(next_bayer.label())
                .show_ui(ui, |ui| {
                    for pattern in BayerPattern::ALL {
                        ui.selectable_value(&mut next_bayer, pattern, pattern.label());
                    }
                });
        });
        if next_bayer != app.selected_bayer {
            bayer_to_apply = Some(next_bayer);
        }
    }
    if let Some(pattern) = bayer_to_apply {
        app.apply_bayer_change(pattern, ctx);
    }

    ui.add_space(6.0);
    render_stf(app, ui, tips)
}

pub fn render_stf(app: &mut AstroStudioApp, ui: &mut egui::Ui, tips: TipContext) -> bool {
    let theme = app.theme();
    let mut dirty = false;

    dirty |= tips.checkbox(ui, &mut app.params.stf.linked, "Linked RGB Channels", "stf_linked").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut app.params.stf.target_background, 0.10..=0.40).text("Target Bg").fixed_decimals(3), "stf_target_bg").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut app.params.stf.shadows_clipping, -5.0..=-0.5).text("Shadows Sigma").fixed_decimals(2), "stf_shadows").changed();

    if ui.button("Reset STF Defaults").clicked() {
        let enabled = app.params.stf.enabled;
        app.params.stf = StfConfig {
            enabled,
            ..Default::default()
        };
        dirty = true;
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
    dirty
}

pub fn render_linear_crop(app: &mut AstroStudioApp, ui: &mut egui::Ui, tips: TipContext) -> bool {
    let theme = app.theme();
    let mut dirty = false;
    let lc = &mut app.params.linear_crop;

    let r_left = tips.slider(ui, egui::Slider::new(&mut lc.left, 0.0..=0.25).text("Trim Left").fixed_decimals(3), "crop_left");
    app.ui_probe.record_rect("linear_crop_left", r_left.rect);
    dirty |= r_left.changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut lc.right, 0.75..=1.0).text("Trim Right").fixed_decimals(3), "crop_right").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut lc.top, 0.0..=0.25).text("Trim Top").fixed_decimals(3), "crop_top").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut lc.bottom, 0.75..=1.0).text("Trim Bottom").fixed_decimals(3), "crop_bottom").changed();

    if ui.button("Reset Trim").clicked() {
        let enabled = lc.enabled;
        *lc = LinearCropConfig {
            enabled,
            ..Default::default()
        };
        dirty = true;
    }

    if let Some(dag) = &app.proxy_dag
        && let Some(res) = dag.linear_crop_result()
    {
        ui.add_space(4.0);
        let [l, t, r, b] = res.trimmed_px;
        ui.label(
            RichText::new(format!(
                "Proxy frame: {}x{} (trimmed L {l}px, T {t}px, R {r}px, B {b}px)",
                res.image.width, res.image.height
            ))
            .small()
            .monospace()
            .color(if l + t + r + b > 0 { theme.success } else { theme.text_secondary }),
        );
    }
    dirty
}

pub(super) fn render_background(app: &mut AstroStudioApp, ui: &mut egui::Ui, tips: TipContext) -> ControlChange {
    let theme = app.theme();
    let mut dirty = false;
    let mut view_only = false;
    let bg = &mut app.params.background;

    let map_chk = tips.checkbox(
        ui,
        &mut bg.show_pollution_map,
        "Pollution & Signal Map Overlay",
        "bg_pollution_map",
    );
    app.ui_probe.record_rect("bg_pollution_map_chk", map_chk.rect);
    view_only |= map_chk.changed();

    view_only |= tips
        .checkbox(ui, &mut bg.show_model_only, "Show Sky Glow Model Only", "bg_model_only")
        .changed();

    ui.horizontal_wrapped(|ui| {
        ui.label("Mode:");
        for mode in BackgroundMode::ALL {
            if ui
                .selectable_label(bg.mode == mode, mode.label())
                .on_hover_text(control_hint("bg_mode"))
                .clicked()
            {
                bg.mode = mode;
                dirty = true;
            }
        }
    });
    if tips.show {
        control_hint_line(ui, control_hint("bg_mode"), theme);
    }

    let mut model = bg.model_kind;
    egui::ComboBox::from_label("Surface Model")
        .selected_text(model.label())
        .show_ui(ui, |ui| {
            for m in SurfaceModel::ALL {
                ui.selectable_value(&mut model, m, m.label());
            }
        })
        .response
        .on_hover_text(control_hint("bg_surface"));
    if tips.show {
        control_hint_line(ui, control_hint("bg_surface"), theme);
    }
    if model != bg.model_kind {
        bg.model_kind = model;
        dirty = true;
    }

    dirty |= tips.checkbox(ui, &mut bg.edge_boost, "Edge Ring (Side LP)", "bg_edge_boost").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut bg.center_protect, 0.0..=0.50).text("Protect Center").fixed_decimals(2), "bg_center_protect").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut bg.shadow_headroom, 0.005..=0.06).text("Shadow Floor").fixed_decimals(3), "bg_shadow_floor").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut bg.grid_cols, 4..=14).text("Grid Cols"), "bg_grid_cols").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut bg.grid_rows, 3..=12).text("Grid Rows"), "bg_grid_rows").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut bg.tolerance_sigma, 0.5..=4.0).text("Tolerance σ").fixed_decimals(2), "bg_tolerance").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut bg.smoothing, 0.0..=1.5).text("Smoothing").fixed_decimals(2), "bg_smoothing").changed();

    ui.horizontal(|ui| {
        if ui.button("Clear Manual").clicked() {
            bg.manual_samples.clear();
            bg.removed_auto_points.clear();
            dirty = true;
        }
        if ui.button("Reset BG").clicked() {
            let enabled = bg.enabled;
            *bg = BackgroundConfig {
                enabled,
                ..Default::default()
            };
            dirty = true;
        }
    });
    ui.label(
        RichText::new("Canvas: Left-click adds sample, Right-click removes nearest sample.")
            .small()
            .color(theme.accent),
    );

    if (bg.enabled || bg.show_pollution_map || bg.show_model_only)
        && let Some(dag) = &app.proxy_dag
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
        ui.label(
            RichText::new(format!(
                "Samples: {active_n} active, {rejected_n} rejected · Peak LP {:.0}%",
                res.pollution_mask.max_score * 100.0
            ))
            .small()
            .monospace(),
        );
        let red_lbl = if reduction >= 0.0 {
            format!("-{reduction:.0}%")
        } else {
            format!("+{:.0}%", -reduction)
        };
        ui.label(
            RichText::new(format!("Sky Gradient: {:.4} -> {:.4} ({red_lbl})", res.gradient_before, res.gradient_after))
                .small()
                .monospace()
                .color(theme.success),
        );
    }
    ControlChange::from(dirty).combine(if view_only {
        ControlChange::ViewOnly
    } else {
        ControlChange::None
    })
}

pub fn render_star_correction(app: &mut AstroStudioApp, ui: &mut egui::Ui, tips: TipContext) -> bool {
    let theme = app.theme();
    let mut dirty = false;
    let sc = &mut app.params.star_correction;

    dirty |= tips.slider(ui, egui::Slider::new(&mut sc.threshold_sigma, 3.0..=12.0).text("Detect σ").fixed_decimals(1), "star_thresh").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut sc.psf_radius, 0.8..=3.2).text("PSF Radius").fixed_decimals(2), "star_psf").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut sc.strength, 0.0..=1.0).text("Strength").fixed_decimals(2), "star_strength").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut sc.iterations, 1..=12).text("Iterations"), "star_iters").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut sc.elongation_fix, 0.0..=1.0).text("Elongation Fix").fixed_decimals(2), "star_elong").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut sc.star_reduction, 0.0..=0.50).text("Core Reduction").fixed_decimals(2), "star_reduce").changed();

    if ui.button("Reset Star PSF").clicked() {
        let enabled = sc.enabled;
        *sc = StarCorrectionConfig {
            enabled,
            ..Default::default()
        };
        dirty = true;
    }

    if sc.enabled
        && let Some(dag) = &app.proxy_dag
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
    dirty
}

pub fn render_color_cal(app: &mut AstroStudioApp, ui: &mut egui::Ui, tips: TipContext) -> bool {
    let theme = app.theme();
    let mut dirty = false;
    let cc = &mut app.params.color_cal;

    dirty |= tips.checkbox(ui, &mut cc.neutralize_background, "Background Neutralization", "cc_neutral_bg").changed();
    dirty |= tips.checkbox(ui, &mut cc.white_balance_stars, "Star White-Reference Balance", "cc_white_stars").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut cc.white_ref_sigma, 2.0..=10.0).text("Star Threshold σ").fixed_decimals(1), "cc_sigma").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut cc.saturation_ceiling, 0.5..=0.99).text("Max Sat Ceiling").fixed_decimals(2), "cc_sat_ceil").changed();
    ui.add_space(4.0);
    for (idx, label) in ["Red Gain", "Green Gain", "Blue Gain"].iter().enumerate() {
        let key = if idx == 2 { "cc_gain" } else { "" };
        let show_here = tips.show && idx == 2;
        dirty |= TipContext { show: show_here, ..tips }
            .slider(ui, egui::Slider::new(&mut cc.manual_gains[idx], 0.6..=1.4).text(*label).fixed_decimals(3), key)
            .changed();
    }
    if ui.button("Reset Calibration").clicked() {
        let enabled = cc.enabled;
        *cc = ColorCalConfig {
            enabled,
            ..Default::default()
        };
        dirty = true;
    }

    if cc.enabled
        && let Some(dag) = &app.proxy_dag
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
    dirty
}

pub fn render_deconvolution(app: &mut AstroStudioApp, ui: &mut egui::Ui, tips: TipContext) -> bool {
    let theme = app.theme();
    let mut dirty = false;
    let dec = &mut app.params.deconvolution;

    dirty |= tips.checkbox(ui, &mut dec.luminance_only, "Luminance Only", "dec_luma_only").changed();
    dirty |= tips.checkbox(ui, &mut dec.auto_psf, "Auto PSF from Stars", "dec_psf").changed();
    if tips.slider(ui, egui::Slider::new(&mut dec.psf_sigma, 0.6..=3.0).text("PSF Sigma").fixed_decimals(2), "dec_psf").changed() {
        dec.auto_psf = false;
        dirty = true;
    }
    dirty |= tips.slider(ui, egui::Slider::new(&mut dec.moffat_beta, 1.5..=5.5).text("Moffat β").fixed_decimals(2), "dec_beta").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut dec.iterations, 1..=25).text("Iterations"), "dec_iters").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut dec.regularization, 0.0..=0.80).text("Regularization").fixed_decimals(2), "dec_reg").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut dec.dering_threshold, 0.4..=5.0).text("Dering SNR σ").fixed_decimals(2), "dec_dering").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut dec.amount, 0.0..=1.0).text("Blend Amount").fixed_decimals(2), "dec_amount").changed();

    if ui.button("Reset Deconvolution").clicked() {
        let enabled = dec.enabled;
        *dec = DeconvolutionConfig {
            enabled,
            ..Default::default()
        };
        dirty = true;
    }

    if dec.enabled
        && let Some(dag) = &app.proxy_dag
        && let Some(res) = dag.deconvolution_result()
    {
        let gain = if res.sharpness_before > 1e-6 {
            (res.sharpness_after - res.sharpness_before) / res.sharpness_before * 100.0
        } else {
            0.0
        };
        ui.add_space(6.0);
        let sharp_lbl = if gain >= 0.0 {
            format!("Nebula Sharpness: +{gain:.1}% ({} RL iters)", res.iterations_run)
        } else {
            format!("Nebula Sharpness: {gain:.1}% ({} RL iters)", res.iterations_run)
        };
        ui.label(
            RichText::new(sharp_lbl)
                .small()
                .monospace()
                .color(theme.success),
        );
    }
    dirty
}
