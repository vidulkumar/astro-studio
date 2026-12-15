use astro_core::{
    BackgroundConfig, BackgroundMode, BayerPattern, ColorCalConfig, GhsConfig, PipelineStep,
    StfConfig, SurfaceModel, suggest_auto_ghs,
};
use egui::{Color32, RichText};

use crate::state::AstroStudioApp;
use crate::widgets::{draw_ghs_histogram, draw_histogram};

pub fn render_inspector(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    egui::Panel::right("inspector_panel")
        .resizable(true)
        .default_size(310.0)
        .min_size(270.0)
        .max_size(400.0)
        .show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(4.0);
                ui.heading(format!(
                    "{}. {}",
                    app.active_step.number(),
                    app.active_step.name()
                ));
                ui.label(
                    RichText::new(format!(
                        "{} | {} | {}",
                        app.active_step.color_space().label(),
                        app.active_step.branch().label(),
                        app.active_step.phase().badge()
                    ))
                    .small()
                    .color(Color32::from_rgb(125, 211, 252)),
                );
                ui.label(
                    RichText::new(app.active_step.summary())
                        .small()
                        .color(Color32::from_rgb(148, 163, 184)),
                );

                ui.separator();
                match app.active_step {
                    PipelineStep::BackgroundExtraction => render_background_inspector(app, ui),
                    PipelineStep::ColourCalibration => render_color_cal_inspector(app, ui),
                    PipelineStep::StretchGhs => render_ghs_inspector(app, ui),
                    _ => {
                        if !app.active_step.is_active_current() {
                            render_upcoming_step_card(app, ui);
                            ui.separator();
                        }
                        render_stf_section(app, ui);
                    }
                }

                ui.separator();
                render_exposure_metadata_section(app, ui, &ctx);
            });
        });
}

fn render_upcoming_step_card(app: &AstroStudioApp, ui: &mut egui::Ui) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.label(
            RichText::new(format!(
                "Scheduled for {} in the Astro Studio Master Plan.",
                app.active_step.phase().badge()
            ))
            .small()
            .color(Color32::from_rgb(251, 191, 36)),
        );
        if matches!(
            app.active_step,
            PipelineStep::StarRemoval | PipelineStep::Denoise
        ) && let Some(full) = &app.full_image
            && let Ok(tiles) = astro_ai::compute_tiles(full.width, full.height, 512, 64)
        {
            ui.label(
                RichText::new(format!(
                    "Planned 512x512 Hann tiles for {}x{}: {}",
                    full.width,
                    full.height,
                    tiles.len()
                ))
                .small()
                .monospace()
                .color(Color32::from_rgb(125, 211, 252)),
            );
        }
    });
}

fn render_stf_section(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    ui.label(
        RichText::new("STEP 3 — AUTO STRETCH (STF)")
            .small()
            .strong()
            .color(Color32::from_rgb(148, 163, 184)),
    );
    ui.add_space(4.0);

    let mut dirty = false;
    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut app.params.stf.enabled, "Enable STF (View Only)")
            .changed()
        {
            dirty = true;
        }
        if ui
            .checkbox(&mut app.params.stf.linked, "Linked RGB")
            .changed()
        {
            dirty = true;
        }
    });

    if ui
        .add(
            egui::Slider::new(&mut app.params.stf.target_background, 0.10..=0.40)
                .text("Target Bg")
                .fixed_decimals(3),
        )
        .changed()
    {
        dirty = true;
    }

    if ui
        .add(
            egui::Slider::new(&mut app.params.stf.shadows_clipping, -5.0..=-0.5)
                .text("Shadows Sigma")
                .fixed_decimals(2),
        )
        .changed()
    {
        dirty = true;
    }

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
            ui.label(
                RichText::new("RGB Histogram")
                    .small()
                    .color(Color32::from_rgb(148, 163, 184)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.checkbox(&mut app.histogram_stretched, "Stretched");
            });
        });
        draw_histogram(
            ui,
            stats,
            &app.active_stf_params,
            app.histogram_stretched && app.should_apply_stf_on_gpu(),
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
                .color(Color32::from_rgb(186, 200, 220)),
            );
        }
    }
}

fn render_background_inspector(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let mut dirty = false;
    let bg = &mut app.params.background;

    ui.horizontal(|ui| {
        if ui.checkbox(&mut bg.enabled, "Enable Extraction").changed() {
            dirty = true;
        }
        if ui
            .checkbox(&mut bg.show_model_only, "Show Model")
            .changed()
        {
            dirty = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label("Mode:");
        if ui
            .selectable_label(bg.mode == BackgroundMode::Subtraction, "Subtract")
            .clicked()
        {
            bg.mode = BackgroundMode::Subtraction;
            dirty = true;
        }
        if ui
            .selectable_label(bg.mode == BackgroundMode::Division, "Divide")
            .clicked()
        {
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

    if ui
        .add(egui::Slider::new(&mut bg.grid_cols, 4..=14).text("Grid Cols"))
        .changed()
    {
        dirty = true;
    }
    if ui
        .add(egui::Slider::new(&mut bg.grid_rows, 3..=12).text("Grid Rows"))
        .changed()
    {
        dirty = true;
    }
    if ui
        .add(
            egui::Slider::new(&mut bg.tolerance_sigma, 0.5..=4.0)
                .text("Tolerance σ")
                .fixed_decimals(2),
        )
        .changed()
    {
        dirty = true;
    }
    if ui
        .add(
            egui::Slider::new(&mut bg.smoothing, 0.0..=1.5)
                .text("Smoothing")
                .fixed_decimals(2),
        )
        .changed()
    {
        dirty = true;
    }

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
            .color(Color32::from_rgb(125, 211, 252)),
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
            ((res.gradient_before - res.gradient_after) / res.gradient_before * 100.0)
                .clamp(-99.0, 99.9)
        } else {
            0.0
        };
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "Samples: {active_n} active, {rejected_n} rejected"
            ))
            .small()
            .monospace(),
        );
        ui.label(
            RichText::new(format!(
                "Sky Gradient: {:.4} -> {:.4} (-{reduction:.0}%)",
                res.gradient_before, res.gradient_after
            ))
            .small()
            .monospace()
            .color(Color32::from_rgb(74, 222, 128)),
        );
    }
}

fn render_color_cal_inspector(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let mut dirty = false;
    let cc = &mut app.params.color_cal;

    if ui.checkbox(&mut cc.enabled, "Enable Colour Calibration").changed() {
        dirty = true;
    }
    if ui
        .checkbox(&mut cc.neutralize_background, "Background Neutralization")
        .changed()
    {
        dirty = true;
    }
    if ui
        .checkbox(&mut cc.white_balance_stars, "Star White-Reference Balance")
        .changed()
    {
        dirty = true;
    }

    if ui
        .add(
            egui::Slider::new(&mut cc.white_ref_sigma, 2.0..=10.0)
                .text("Star Threshold σ")
                .fixed_decimals(1),
        )
        .changed()
    {
        dirty = true;
    }
    if ui
        .add(
            egui::Slider::new(&mut cc.saturation_ceiling, 0.5..=0.99)
                .text("Max Sat Ceiling")
                .fixed_decimals(2),
        )
        .changed()
    {
        dirty = true;
    }

    ui.add_space(4.0);
    for (idx, label) in ["Red Gain", "Green Gain", "Blue Gain"].iter().enumerate() {
        if ui
            .add(
                egui::Slider::new(&mut cc.manual_gains[idx], 0.6..=1.4)
                    .text(*label)
                    .fixed_decimals(3),
            )
            .changed()
        {
            dirty = true;
        }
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
        ui.label(
            RichText::new(format!("White-Ref Star Samples: {}", res.star_pixel_count))
                .small()
                .monospace(),
        );
        ui.label(
            RichText::new(format!(
                "Sky Before: [{:.4}, {:.4}, {:.4}]",
                res.bg_before[0], res.bg_before[1], res.bg_before[2]
            ))
            .small()
            .monospace()
            .color(Color32::from_rgb(148, 163, 184)),
        );
        ui.label(
            RichText::new(format!(
                "Sky After:  [{:.4}, {:.4}, {:.4}]",
                res.bg_after[0], res.bg_after[1], res.bg_after[2]
            ))
            .small()
            .monospace()
            .color(Color32::from_rgb(74, 222, 128)),
        );
        ui.label(
            RichText::new(format!(
                "Applied Gains: [{:.3}, {:.3}, {:.3}]",
                res.applied_gains[0], res.applied_gains[1], res.applied_gains[2]
            ))
            .small()
            .monospace()
            .color(Color32::from_rgb(125, 211, 252)),
        );
    }
}

fn render_ghs_inspector(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let mut dirty = false;

    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut app.params.ghs.enabled, "Enable GHS Stretch")
            .changed()
        {
            dirty = true;
        }
        if ui.button("Auto Preset").clicked()
            && let Some(dag) = &app.proxy_dag
        {
            let cc_stats = astro_core::compute_stats(
                dag.image_for_step(PipelineStep::ColourCalibration, false),
            );
            app.params.ghs = suggest_auto_ghs(&cc_stats);
            dirty = true;
        }
    });

    if let Some(stats) = &app.active_stats {
        ui.label(
            RichText::new("Drag yellow SP marker or adjust sliders:")
                .small()
                .color(Color32::from_rgb(250, 204, 21)),
        );
        if draw_ghs_histogram(ui, stats, &mut app.params.ghs) {
            dirty = true;
        }
    }

    let ghs = &mut app.params.ghs;
    if ui
        .add(
            egui::Slider::new(&mut ghs.stretch_factor, 0.0..=10.0)
                .text("Stretch (D)")
                .fixed_decimals(2),
        )
        .changed()
    {
        dirty = true;
    }
    if ui
        .add(
            egui::Slider::new(&mut ghs.local_intensity, -5.0..=12.0)
                .text("Local Intensity (b)")
                .fixed_decimals(2),
        )
        .changed()
    {
        dirty = true;
    }
    if ui
        .add(
            egui::Slider::new(&mut ghs.symmetry_point, 0.001..=0.80)
                .text("Symmetry Point (SP)")
                .fixed_decimals(3),
        )
        .changed()
    {
        ghs.shadow_protection = ghs.shadow_protection.min(ghs.symmetry_point);
        ghs.highlight_protection = ghs.highlight_protection.max(ghs.symmetry_point);
        dirty = true;
    }
    if ui
        .add(
            egui::Slider::new(&mut ghs.highlight_protection, 0.15..=1.0)
                .text("Highlight Prot (HP)")
                .fixed_decimals(3),
        )
        .changed()
    {
        ghs.highlight_protection = ghs.highlight_protection.max(ghs.symmetry_point);
        dirty = true;
    }
    if ui
        .add(
            egui::Slider::new(&mut ghs.black_point, 0.0..=0.15)
                .text("Black Point (BP)")
                .fixed_decimals(4),
        )
        .changed()
    {
        dirty = true;
    }
    if ui
        .add(
            egui::Slider::new(&mut ghs.color_blend, 0.0..=1.0)
                .text("Colour Preserve")
                .fixed_decimals(2),
        )
        .changed()
    {
        dirty = true;
    }

    if ui.button("Reset GHS").clicked() {
        *ghs = GhsConfig::default();
        dirty = true;
    }

    if dirty {
        app.refresh_active_stage(true);
    }
}

fn render_exposure_metadata_section(
    app: &mut AstroStudioApp,
    ui: &mut egui::Ui,
    ctx: &egui::Context,
) {
    ui.label(
        RichText::new("STEP 1 — EXPOSURE & MEMORY")
            .small()
            .strong()
            .color(Color32::from_rgb(148, 163, 184)),
    );
    ui.add_space(4.0);

    let Some(full) = &app.full_image else {
        ui.label("No image loaded.");
        return;
    };

    let proxy_dims = app
        .proxy_dag
        .as_ref()
        .map(|d| format!("{} x {}", d.source().width, d.source().height))
        .unwrap_or_else(|| "-".to_owned());
    let proxy_mb = app
        .proxy_dag
        .as_ref()
        .map(|d| d.source().memory_bytes() as f64 / (1024.0 * 1024.0))
        .unwrap_or(0.0);
    let full_mb = full.memory_bytes() as f64 / (1024.0 * 1024.0);

    ui.label(RichText::new(&full.metadata.name).strong());
    ui.label(
        RichText::new(format!(
            "Source: {} ({})",
            full.metadata.bit_depth_label,
            full.color_space.label()
        ))
        .small(),
    );
    ui.label(
        RichText::new(format!(
            "Full Res: {} x {} ({full_mb:.1} MB planar f32)",
            full.width, full.height
        ))
        .small()
        .monospace(),
    );
    ui.label(
        RichText::new(format!("GPU Proxy: {proxy_dims} ({proxy_mb:.1} MB)"))
            .small()
            .monospace(),
    );

    let mut bayer_to_apply: Option<BayerPattern> = None;
    if app.raw_mono_bayer.is_some() {
        ui.add_space(4.0);
        let mut next_bayer = app.selected_bayer;
        egui::ComboBox::from_label("Bayer CFA")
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

    if !full.metadata.fits_headers.is_empty() {
        ui.add_space(4.0);
        egui::CollapsingHeader::new("FITS Headers")
            .default_open(false)
            .show(ui, |ui| {
                for (k, v) in &full.metadata.fits_headers {
                    ui.label(
                        RichText::new(format!("{k:<8} = {v}"))
                            .small()
                            .monospace()
                            .color(Color32::from_rgb(148, 163, 184)),
                    );
                }
            });
    }

    if let Some(pattern) = bayer_to_apply {
        app.apply_bayer_change(pattern, ctx);
    }
}
