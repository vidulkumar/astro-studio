use astro_core::{
    DenoiseConfig, DenoiseEngine, RecomposeBlendMode, RecomposePreview, StarRecomposeConfig,
    StarRemovalConfig, StarRemovalEngine, StarRemovalPreview,
};
use egui::RichText;

use crate::ai_bridge::{clear_cached_model, pick_and_cache_onnx_model};
use crate::state::AstroStudioApp;

pub fn render_star_removal(app: &mut AstroStudioApp, ui: &mut egui::Ui, ctx: &egui::Context) -> bool {
    let theme = app.theme();
    let mut dirty = false;

    {
        let cfg = &mut app.params.star_removal;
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
            let enabled = cfg.enabled;
            *cfg = StarRemovalConfig {
                enabled,
                ..Default::default()
            };
            dirty = true;
        }
    }

    if app.params.star_removal.enabled
        && let Some(res) = app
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
    dirty
}

pub fn render_denoise(app: &mut AstroStudioApp, ui: &mut egui::Ui, ctx: &egui::Context) -> bool {
    let theme = app.theme();
    let mut dirty = false;

    {
        let cfg = &mut app.params.denoise;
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
        dirty |= ui
            .checkbox(&mut cfg.chroma_coarse_scale, "5-Scale Color Blotch Pass")
            .changed();
        dirty |= ui
            .add(
                egui::Slider::new(&mut cfg.shadow_boost, 0.0..=1.0)
                    .text("Shadow Smoothing")
                    .fixed_decimals(2),
            )
            .changed();

        if ui.button("Reset Denoise").clicked() {
            let enabled = cfg.enabled;
            *cfg = DenoiseConfig {
                enabled,
                ..Default::default()
            };
            dirty = true;
        }
    }

    if app.params.denoise.enabled
        && let Some(res) = app.proxy_dag.as_ref().and_then(|d| d.denoise_result())
    {
        ui.add_space(4.0);
        let red = if res.noise_before > 1e-6 {
            ((res.noise_before - res.noise_after) / res.noise_before * 100.0).clamp(-99.0, 99.9)
        } else {
            0.0
        };
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(
                RichText::new(format!(
                    "Noise sigma: {:.5} -> {:.5} (-{red:.1}%)",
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
    dirty
}

pub fn render_star_recompose(app: &mut AstroStudioApp, ui: &mut egui::Ui) -> bool {
    let theme = app.theme();
    let mut dirty = false;

    let star_removal_enabled = app.params.star_removal.enabled;
    let cfg = &mut app.params.star_recompose;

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
        let enabled = cfg.enabled;
        *cfg = StarRecomposeConfig {
            enabled,
            ..Default::default()
        };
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
    dirty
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
