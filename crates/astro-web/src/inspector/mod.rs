mod ai_steps;
mod finishing;
mod linear;
mod stretch;

use astro_core::{BayerPattern, PipelineStep};
use egui::RichText;

use crate::state::AstroStudioApp;

pub fn render_inspector(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let theme = app.theme();

    egui::Panel::right("inspector_panel")
        .resizable(true)
        .default_size(316.0)
        .min_size(275.0)
        .max_size(420.0)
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
                    .color(theme.accent),
                );
                ui.label(
                    RichText::new(app.active_step.summary())
                        .small()
                        .color(theme.text_secondary),
                );

                ui.separator();
                render_step_controls(app, ui, &ctx);

                ui.separator();
                render_exposure_metadata(app, ui, &ctx);
            });
        });
}

/// Shared step controls renderer used by desktop inspector and mobile Adjust drawer.
pub fn render_step_controls(app: &mut AstroStudioApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    match app.active_step {
        PipelineStep::BackgroundExtraction => linear::render_background(app, ui),
        PipelineStep::StarCorrection => linear::render_star_correction(app, ui),
        PipelineStep::ColourCalibration => linear::render_color_cal(app, ui),
        PipelineStep::StarRemoval => ai_steps::render_star_removal(app, ui, ctx),
        PipelineStep::Deconvolution => linear::render_deconvolution(app, ui),
        PipelineStep::Denoise => ai_steps::render_denoise(app, ui, ctx),
        PipelineStep::StretchGhs => stretch::render_ghs(app, ui),
        PipelineStep::LocalContrast => stretch::render_local_contrast(app, ui),
        PipelineStep::StarRecomposition => ai_steps::render_star_recompose(app, ui),
        PipelineStep::Vibrance => finishing::render_vibrance(app, ui),
        PipelineStep::ColourNeutralization => finishing::render_scnr(app, ui),
        PipelineStep::FinalAdjustment => finishing::render_final_adjust(app, ui, ctx),
        _ => {
            if !app.active_step.is_active_current() {
                render_upcoming_step_card(app, ui);
                ui.separator();
            }
            linear::render_stf(app, ui);
        }
    }
}

fn render_upcoming_step_card(app: &AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.label(
            RichText::new(format!(
                "Scheduled for {} in the Astro Studio Master Plan.",
                app.active_step.phase().badge()
            ))
            .small()
            .color(theme.warning),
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
                .color(theme.accent),
            );
        }
    });
}

fn render_exposure_metadata(app: &mut AstroStudioApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    let theme = app.theme();
    ui.label(
        RichText::new("STEP 1 — EXPOSURE & MEMORY")
            .small()
            .strong()
            .color(theme.text_secondary),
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
        egui::CollapsingHeader::new("FITS / Sensor Metadata")
            .default_open(false)
            .show(ui, |ui| {
                for (k, v) in &full.metadata.fits_headers {
                    ui.label(
                        RichText::new(format!("{k:<8} = {v}"))
                            .small()
                            .monospace()
                            .color(theme.text_secondary),
                    );
                }
            });
    }

    ui.add_space(4.0);
    egui::CollapsingHeader::new("Supported Formats & Free Data")
        .default_open(false)
        .show(ui, |ui| {
            for info in astro_io::FORMAT_CATALOG {
                ui.label(
                    RichText::new(format!("{} — {}", info.label, info.notes))
                        .small()
                        .color(theme.text_secondary),
                );
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Filter Guide ↗").clicked() {
                    crate::top_bar::navigate_to_path("/#filters");
                }
                if ui.small_button("Free Raw Data ↗").clicked() {
                    crate::top_bar::navigate_to_path("/#datasets");
                }
            });
        });

    if let Some(pattern) = bayer_to_apply {
        app.apply_bayer_change(pattern, ctx);
    }
}
