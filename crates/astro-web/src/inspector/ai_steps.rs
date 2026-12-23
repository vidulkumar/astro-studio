use astro_core::{
    ChromaCleanupConfig, DenoiseConfig, DenoiseEngine, RecomposeBlendMode, RecomposePreview,
    StarRecomposeConfig, StarRemovalConfig, StarRemovalEngine, StarRemovalPreview, control_hint,
};
use egui::RichText;

use crate::ai_bridge::{clear_cached_model, pick_and_cache_onnx_model};
use crate::state::AstroStudioApp;

use super::{ControlChange, TipContext, control_hint_line};

pub(super) fn render_star_removal(
    app: &mut AstroStudioApp,
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    tips: TipContext,
) -> ControlChange {
    let theme = app.theme();
    let mut dirty = false;
    let mut view_only = false;

    {
        let cfg = &mut app.params.star_removal;
        ui.label(RichText::new("Branch View").small().color(theme.text_secondary));
        ui.horizontal_wrapped(|ui| {
            for mode in StarRemovalPreview::ALL {
                view_only |= ui
                    .selectable_value(&mut cfg.preview, mode, mode.label())
                    .on_hover_text(control_hint("rem_preview"))
                    .changed();
            }
        });
        if tips.show {
            control_hint_line(ui, control_hint("rem_preview"), theme);
        }

        egui::ComboBox::from_id_salt("star_rem_engine")
            .selected_text(cfg.engine.label())
            .show_ui(ui, |ui| {
                for eng in StarRemovalEngine::ALL {
                    dirty |= ui
                        .selectable_value(&mut cfg.engine, eng, eng.label())
                        .changed();
                }
            })
            .response
            .on_hover_text(control_hint("rem_engine"));
        if tips.show {
            control_hint_line(ui, control_hint("rem_engine"), theme);
        }

        dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.sensitivity, 1.8..=6.0).text("Detection sigma").fixed_decimals(2), "rem_sigma").changed();
        dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.star_radius, 2..=12).text("Core Radius px"), "rem_radius").changed();
        dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.halo_suppression, 0.0..=1.0).text("Halo Suppress").fixed_decimals(2), "rem_halo").changed();
        dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.tile_overlap, 32..=128).text("Hann Overlap px"), "rem_overlap").changed();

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
    ControlChange::from(dirty).combine(if view_only {
        ControlChange::ViewOnly
    } else {
        ControlChange::None
    })
}

pub fn render_denoise(
    app: &mut AstroStudioApp,
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    tips: TipContext,
) -> bool {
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

        dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.strength, 0.0..=1.0).text("Strength").fixed_decimals(2), "dn_strength").changed();
        dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.luma_strength, 0.0..=1.5).text("Luminance Y").fixed_decimals(2), "dn_luma").changed();
        dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.chroma_strength, 0.0..=1.5).text("Chrominance UV").fixed_decimals(2), "dn_chroma").changed();
        dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.detail_preserve, 0.0..=1.0).text("Nebula Preserve").fixed_decimals(2), "dn_preserve").changed();
        dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.chroma_scales, 4..=6).text("Chroma Wavelet Scales"), "dn_scales").changed();
        dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.shadow_boost, 0.0..=1.0).text("Shadow Smoothing").fixed_decimals(2), "dn_shadow").changed();
        dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.pollution_boost, 0.0..=1.0).text("Polluted Edge Boost").fixed_decimals(2), "dn_pollution").changed();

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
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(
                RichText::new(format!(
                    "Noise sigma: {:.5} -> {:.5} ({})",
                    res.noise_before,
                    res.noise_after,
                    format_reduction_delta(res.noise_before, res.noise_after)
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

pub fn render_chroma_cleanup(app: &mut AstroStudioApp, ui: &mut egui::Ui, tips: TipContext) -> bool {
    let theme = app.theme();
    let mut dirty = false;
    let cfg = &mut app.params.chroma_cleanup;

    dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.strength, 0.0..=1.0).text("Chroma NR Strength").fixed_decimals(2), "chr_strength").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.luma_denoise, 0.0..=1.0).text("Sky Luma NR").fixed_decimals(2), "chr_luma").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.scales, 4..=6).text("Wavelet Scales"), "chr_scales").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.shadow_focus, 0.0..=1.0).text("Shadow Focus").fixed_decimals(2), "chr_shadow").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.pollution_boost, 0.0..=1.0).text("Polluted Edge Boost").fixed_decimals(2), "chr_pollution").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.protect_bright, 0.0..=1.0).text("Protect Bright Cores").fixed_decimals(2), "chr_bright").changed();

    if ui.button("Reset Chroma Cleanup").clicked() {
        let enabled = cfg.enabled;
        *cfg = ChromaCleanupConfig {
            enabled,
            ..Default::default()
        };
        dirty = true;
    }

    if cfg.enabled
        && let Some(res) = app.proxy_dag.as_ref().and_then(|d| d.chroma_cleanup_result())
    {
        ui.add_space(4.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(
                RichText::new(format!(
                    "Chroma blotch (a*/b*): {:.4} -> {:.4} ({})",
                    res.chroma_noise_before,
                    res.chroma_noise_after,
                    format_reduction_delta(res.chroma_noise_before, res.chroma_noise_after)
                ))
                .small()
                .monospace()
                .color(theme.success),
            );
        });
    }
    dirty
}

pub(super) fn render_star_recompose(app: &mut AstroStudioApp, ui: &mut egui::Ui, tips: TipContext) -> ControlChange {
    let theme = app.theme();
    let mut dirty = false;
    let mut view_only = false;

    let star_removal_enabled = app.params.star_removal.enabled;
    let cfg = &mut app.params.star_recompose;

    ui.label(RichText::new("Blend Mode").small().color(theme.text_secondary));
    ui.horizontal_wrapped(|ui| {
        for mode in RecomposeBlendMode::ALL {
            dirty |= ui
                .selectable_value(&mut cfg.blend_mode, mode, mode.label())
                .on_hover_text(control_hint("rec_mode"))
                .changed();
        }
    });
    if tips.show {
        control_hint_line(ui, control_hint("rec_mode"), theme);
    }

    ui.label(RichText::new("Preview Stream").small().color(theme.text_secondary));
    ui.horizontal_wrapped(|ui| {
        for prev in RecomposePreview::ALL {
            view_only |= ui
                .selectable_value(&mut cfg.preview, prev, prev.label())
                .on_hover_text(control_hint("rec_preview"))
                .changed();
        }
    });
    if tips.show {
        control_hint_line(ui, control_hint("rec_preview"), theme);
    }

    dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.star_stretch, 0.0..=7.0).text("Arcsinh Stretch").fixed_decimals(2), "rec_stretch").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.star_saturation, -0.5..=1.0).text("Star Saturation").fixed_decimals(2), "rec_sat").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.star_size_reduction, 0.0..=0.8).text("Size Reduction").fixed_decimals(2), "rec_size").changed();
    dirty |= tips.slider(ui, egui::Slider::new(&mut cfg.opacity, 0.0..=1.0).text("Blend Opacity").fixed_decimals(2), "rec_opacity").changed();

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
            RichText::new("Step 9 off — using automatic local star mask.")
                .small()
                .color(theme.accent),
        );
    }
    ControlChange::from(dirty).combine(if view_only {
        ControlChange::ViewOnly
    } else {
        ControlChange::None
    })
}

fn format_reduction_delta(before: f32, after: f32) -> String {
    let red = if before > 1e-6 {
        ((before - after) / before * 100.0).clamp(-99.0, 99.9)
    } else {
        0.0
    };
    if red >= 0.0 {
        format!("-{red:.1}%")
    } else {
        format!("+{:.1}%", -red)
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
        let ep = if app.ai.available {
            "Local OPFS ONNX Cache Slot (Built-in Wavelet Engine Active)"
        } else {
            "Built-in Wavelet Engine (OPFS Cache Unavailable)"
        };
        ui.label(RichText::new(ep).small().color(theme.text_secondary));
        if let Some(msg) = &app.ai.last_message {
            ui.label(RichText::new(msg).small().color(theme.accent));
        }

        if cached_bytes > 0 {
            ui.label(
                RichText::new(format!(
                    "Cached in OPFS: {:.2} MB (local wavelet engine active unless supplied via external buffer)",
                    cached_bytes as f64 / (1024.0 * 1024.0)
                ))
                .small()
                .monospace()
                .color(theme.success),
            );
        } else {
            ui.label(
                RichText::new("Built-in pure-Rust engine executes offline (no external model required).")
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
