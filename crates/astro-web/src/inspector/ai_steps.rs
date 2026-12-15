use astro_core::{
    DenoiseConfig, DenoiseEngine, RecomposeBlendMode, RecomposePreview, StarRecomposeConfig,
    StarRemovalConfig, StarRemovalEngine, StarRemovalPreview,
};
use egui::RichText;

use crate::ai_bridge::{clear_cached_model, pick_and_cache_onnx_model};
use crate::state::AstroStudioApp;

pub fn render_star_removal(app: &mut AstroStudioApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    let theme = app.theme();
    let mut dirty = false;

    ui.label(
        RichText::new("STEP 7 — TILED STAR REMOVAL & DAG FORK")
            .small()
            .strong()
            .color(theme.text_secondary),
    );
    ui.add_space(4.0);

    {
        let cfg = &mut app.params.star_removal;
        let chk = ui.checkbox(&mut cfg.enabled, "Enable Step 7 Starless Fork");
        app.ui_probe.record_rect("step_enable_chk", chk.rect);
        dirty |= chk.changed();

        ui.label(RichText::new("Branch View").small().color(theme.text_secondary));
        ui.horizontal_wrapped(|ui| {
            for mode in StarRemovalPreview::ALL {
                dirty |= ui
                    .selectable_value(&mut cfg.preview, mode, mode.label())
                    .changed();
            }
        });

        egui::ComboBox::from_id_salt("star_rem_engine")
            .selected_text(cfg.engine.label())
            .show_ui(ui, |ui| {
                for eng in StarRemovalEngine::ALL {
                    dirty |= ui
                        .selectable_value(&mut cfg.engine, eng, eng.label())
                        .changed();
                }
            });

        dirty |= ui
            .add(
                egui::Slider::new(&mut cfg.sensitivity, 1.8..=6.0)
                    .text("Detection sigma")
                    .fixed_decimals(2),
            )
            .changed();
        dirty |= ui
            .add(egui::Slider::new(&mut cfg.star_radius, 2..=12).text("Core Radius px"))
            .changed();
        dirty |= ui
            .add(
                egui::Slider::new(&mut cfg.halo_suppression, 0.0..=1.0)
                    .text("Halo Suppress")
                    .fixed_decimals(2),
            )
            .changed();
        dirty |= ui
            .add(egui::Slider::new(&mut cfg.tile_overlap, 32..=128).text("Hann Overlap px"))
            .changed();

        if ui.button("Reset Star Removal").clicked() {
            *cfg = StarRemovalConfig::default();
            dirty = true;
        }
    }

    if let Some(res) = app
        .proxy_dag
        .as_ref()
        .and_then(|d| d.star_removal_result())
    {
        ui.add_space(4.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(
                RichText::new(format!(
                    "DAG Fork Active: Starless + Stars Only ({} tiles)",
                    res.tiles_processed
                ))
                .small()
                .monospace()
                .color(theme.success),
            );
            ui.label(
                RichText::new(format!(
                    "Masked star area: {:.2}% (Orig - Starless = Stars)",
                    res.star_pixel_ratio * 100.0
                ))
                .small()
                .color(theme.text_secondary),
            );
        });
    }

    ui.add_space(6.0);
    render_onnx_slot_box(
        app,
        ui,
        ctx,
        "starless",
        "StarNetv2 / Custom Starless ONNX",
        app.ai.starless_onnx_bytes,
    );

    if dirty {
        app.refresh_active_stage(true);
    }
}

pub fn render_denoise(app: &mut AstroStudioApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    let theme = app.theme();
    let mut dirty = false;

    ui.label(
        RichText::new("STEP 9 — STARLESS WAVELET / AI DENOISE")
            .small()
            .strong()
            .color(theme.text_secondary),
    );
    ui.add_space(4.0);

    {
        let cfg = &mut app.params.denoise;
        let chk = ui.checkbox(&mut cfg.enabled, "Enable Starless Denoise");
        app.ui_probe.record_rect("step_enable_chk", chk.rect);
        dirty |= chk.changed();

        egui::ComboBox::from_id_salt("denoise_engine")
            .selected_text(cfg.engine.label())
            .show_ui(ui, |ui| {
                for eng in DenoiseEngine::ALL {
                    dirty |= ui
                        .selectable_value(&mut cfg.engine, eng, eng.label())
                        .changed();
                }
            });

        dirty |= ui
            .add(
                egui::Slider::new(&mut cfg.strength, 0.0..=1.0)
                    .text("Strength")
                    .fixed_decimals(2),
            )
            .changed();
        dirty |= ui
            .add(
                egui::Slider::new(&mut cfg.luma_strength, 0.0..=1.5)
                    .text("Luminance Y")
                    .fixed_decimals(2),
            )
            .changed();
        dirty |= ui
            .add(
                egui::Slider::new(&mut cfg.chroma_strength, 0.0..=1.5)
                    .text("Chrominance UV")
                    .fixed_decimals(2),
            )
            .changed();
        dirty |= ui
            .add(
                egui::Slider::new(&mut cfg.detail_preserve, 0.0..=1.0)
                    .text("Nebula Preserve")
                    .fixed_decimals(2),
            )
            .changed();

        if ui.button("Reset Denoise").clicked() {
            *cfg = DenoiseConfig::default();
            dirty = true;
        }
    }

    if let Some(res) = app.proxy_dag.as_ref().and_then(|d| d.denoise_result()) {
        ui.add_space(4.0);
        let red = if res.noise_before > 1e-6 {
            ((res.noise_before - res.noise_after) / res.noise_before * 100.0).clamp(-99.0, 99.9)
        } else {
            0.0
        };
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(
                RichText::new(format!(
                    "MAD noise sigma: {:.5} -> {:.5} (-{red:.1}%)",
                    res.noise_before, res.noise_after
                ))
                .small()
                .monospace()
                .color(theme.success),
            );
        });
    }

    ui.add_space(6.0);
    render_onnx_slot_box(
        app,
        ui,
        ctx,
        "denoise",
        "GraXpert / Custom Denoise ONNX",
        app.ai.denoise_onnx_bytes,
    );

    if dirty {
        app.refresh_active_stage(true);
    }
}

pub fn render_star_recompose(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let mut dirty = false;

    ui.label(
        RichText::new("STEP 12 — STAR RECOMPOSITION (MERGE)")
            .small()
            .strong()
            .color(theme.text_secondary),
    );
    ui.add_space(4.0);

    let star_removal_enabled = app.params.star_removal.enabled;
    let cfg = &mut app.params.star_recompose;
    let chk = ui.checkbox(&mut cfg.enabled, "Merge Stretched Stars Back");
    app.ui_probe.record_rect("step_enable_chk", chk.rect);
    dirty |= chk.changed();

    ui.label(RichText::new("Blend Mode").small().color(theme.text_secondary));
    ui.horizontal_wrapped(|ui| {
        for mode in RecomposeBlendMode::ALL {
            dirty |= ui
                .selectable_value(&mut cfg.blend_mode, mode, mode.label())
                .changed();
        }
    });

    ui.label(RichText::new("Preview Stream").small().color(theme.text_secondary));
    ui.horizontal_wrapped(|ui| {
        for prev in RecomposePreview::ALL {
            dirty |= ui
                .selectable_value(&mut cfg.preview, prev, prev.label())
                .changed();
        }
    });

    dirty |= ui
        .add(
            egui::Slider::new(&mut cfg.star_stretch, 0.0..=12.0)
                .text("Arcsinh Stretch")
                .fixed_decimals(2),
        )
        .changed();
    dirty |= ui
        .add(
            egui::Slider::new(&mut cfg.star_saturation, -0.5..=1.5)
                .text("Star Saturation")
                .fixed_decimals(2),
        )
        .changed();
    dirty |= ui
        .add(
            egui::Slider::new(&mut cfg.star_size_reduction, 0.0..=0.8)
                .text("Size Reduction")
                .fixed_decimals(2),
        )
        .changed();
    dirty |= ui
        .add(
            egui::Slider::new(&mut cfg.opacity, 0.0..=1.0)
                .text("Blend Opacity")
                .fixed_decimals(2),
        )
        .changed();

    if ui.button("Reset Recomposition").clicked() {
        *cfg = StarRecomposeConfig::default();
        dirty = true;
    }

    if !star_removal_enabled {
        ui.add_space(4.0);
        ui.label(
            RichText::new("Step 7 off — using automatic local star mask.")
                .small()
                .color(theme.accent),
        );
    }

    if dirty {
        app.refresh_active_stage(true);
    }
}

fn render_onnx_slot_box(
    app: &AstroStudioApp,
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    slot: &'static str,
    title: &str,
    cached_bytes: u64,
) {
    let theme = app.theme();
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.label(RichText::new(title).small().strong().color(theme.accent));
        let ep = match (app.ai.webgpu_available, app.ai.available) {
            (true, true) => "WebGPU EP + OPFS Model Cache",
            (false, true) => "OPFS Model Cache (CPU Wavelet Fallback)",
            (_, false) => "CPU Wavelet Engine (OPFS Unavailable)",
        };
        ui.label(RichText::new(ep).small().color(theme.text_secondary));
        if let Some(msg) = &app.ai.last_message {
            ui.label(RichText::new(msg).small().color(theme.accent));
        }

        if cached_bytes > 0 {
            ui.label(
                RichText::new(format!(
                    "Cached in OPFS: {:.2} MB",
                    cached_bytes as f64 / (1024.0 * 1024.0)
                ))
                .small()
                .monospace()
                .color(theme.success),
            );
        } else {
            ui.label(
                RichText::new("Using built-in pure-Rust engine (no external download needed).")
                    .small()
                    .color(theme.text_muted),
            );
        }

        ui.horizontal_wrapped(|ui| {
            if ui.button("Load .onnx Model").clicked() {
                pick_and_cache_onnx_model(slot, app.ai_tx.clone(), ctx.clone());
            }
            if cached_bytes > 0 && ui.button("Clear Cache").clicked() {
                clear_cached_model(slot, app.ai_tx.clone(), ctx.clone());
            }
        });
    });
}
