//! Beginner Darkroom Mode UI: guided 4-step workflow backed directly by `PipelineParams`
//! and synced Auto-tuning so switching to Advanced preserves every adjustment losslessly.

use astro_core::{PipelineStep, PresetId, preset_info};
use egui::{RichText, Stroke, Vec2};

use crate::export::render_export_buttons;
use crate::inspector::render_diagnostics_section;
use crate::state::{AstroStudioApp, EditorExperience};
use crate::ui_common::render_mode_segmented_toggle;
use crate::widgets::draw_histogram;

const BEGINNER_SCENES: [(PresetId, &str, &str); 6] = [
    (
        PresetId::BalancedDeepSky,
        "Nebula / Deep-Sky",
        "Dark or balanced sky stacks with rich dust and stars",
    ),
    (
        PresetId::BrightCoreHdr,
        "Galaxy / Bright Core",
        "Protects blown-out galaxy or nebula cores",
    ),
    (
        PresetId::WidefieldMilkyWay,
        "Milky Way Widefield",
        "Evens horizon glow without hollowing Milky Way clouds",
    ),
    (
        PresetId::HeavyLightPollution,
        "City Light Pollution",
        "Removes orange/magenta city gradients & color blotches",
    ),
    (
        PresetId::NoisyShortExposure,
        "Noisy / Phone Shot",
        "Calms high-ISO grain and blotches from short captures",
    ),
    (
        PresetId::PreStretchedPhoto,
        "Already Stretched",
        "Subtle polish for JPEGs, PNGs, or Phone Night Mode",
    ),
];

pub fn render_beginner_sidebar(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let busy = app.is_pipeline_busy();
    egui::Panel::left("beginner_sidebar")
        .resizable(true)
        .default_size(256.0)
        .min_size(226.0)
        .max_size(320.0)
        .show(ui, |ui| {
            ui.add_space(4.0);
            render_mode_segmented_toggle(app, ui, "");
            ui.separator();

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        render_beginner_scene_section(app, ui);
                        ui.add_space(8.0);
                        render_beginner_cleanup_section(app, ui);
                        ui.add_space(8.0);
                        render_beginner_sliders(app, ui, false);
                    });
                    ui.add_space(8.0);
                    render_beginner_compare_export(app, ui, &ctx);
                });
        });
}

pub fn render_beginner_inspector(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let mut switch_to_adv = false;

    egui::Panel::right("beginner_inspector")
        .resizable(true)
        .default_size(300.0)
        .min_size(265.0)
        .max_size(380.0)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("GUIDED DARKROOM")
                            .small()
                            .strong()
                            .color(theme.info_amber),
                    );
                    if let Some(rec) = &app.recommended_preset {
                        let rec_info = preset_info(rec.preset);
                        egui::Frame::NONE
                            .fill(theme.bg_card)
                            .stroke(Stroke::new(1.0, theme.border_copper))
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::same(10))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("Detected: {}", rec_info.name))
                                        .small()
                                        .strong()
                                        .color(theme.text_primary),
                                );
                                ui.label(
                                    RichText::new(&rec.reason)
                                        .small()
                                        .color(theme.text_secondary),
                                );
                            });
                        ui.add_space(6.0);
                    }

                    let active_preset_name = app
                        .active_preset
                        .map(|p| preset_info(p).name)
                        .unwrap_or("Custom Guided Recipe");
                    let active_n = app.params.enabled_processing_steps().len();
                    egui::Frame::NONE
                        .fill(theme.bg_card)
                        .stroke(Stroke::new(1.0, theme.border_subtle))
                        .corner_radius(egui::CornerRadius::same(6))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("Recipe: {active_preset_name}"))
                                    .strong()
                                    .color(theme.text_primary),
                            );
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(format!(
                                    "{active_n} processing tools active across cleanup, stretching, color, and contrast."
                                ))
                                .small()
                                .color(theme.text_secondary),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Tip: Pick a photo type or click Auto Match, then fine-tune the 6 sliders on the left.")
                                    .small()
                                    .color(theme.info_amber),
                            );
                        });

                    if let Some(stats) = &app.active_stats {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("Tonal Histogram")
                                .small()
                                .strong()
                                .color(theme.text_secondary),
                        );
                        draw_histogram(
                            ui,
                            stats,
                            &app.active_stf_params,
                            app.should_apply_stf_on_gpu(),
                            &theme,
                        );
                    }

                    ui.add_space(8.0);
                    render_diagnostics_section(app, ui);

                    ui.separator();
                    ui.label(
                        RichText::new("Want individual step parameters, curves, or PSF tuning?")
                            .small()
                            .color(theme.text_muted),
                    );
                    ui.add_space(4.0);
                    if ui
                        .add_enabled(
                            !app.is_pipeline_busy(),
                            egui::Button::new("Switch to Full 17-Step Advanced Mode →"),
                        )
                        .clicked()
                    {
                        switch_to_adv = true;
                    }
                });
        });

    if switch_to_adv {
        app.set_editor_mode(EditorExperience::Advanced, true);
    }
}

pub fn render_beginner_mobile_presets(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    render_beginner_scene_section(app, ui);
    ui.add_space(6.0);
    render_beginner_cleanup_section(app, ui);
}

pub fn render_beginner_mobile_adjust(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    render_beginner_sliders(app, ui, true);
}

fn render_beginner_scene_section(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("1. CHOOSE PHOTO TYPE")
                .small()
                .strong()
                .color(theme.info_amber),
        );
        if app.is_pipeline_busy() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spinner();
            });
        }
    });
    ui.add_space(3.0);

    let am_btn = egui::Button::new(
        RichText::new("★ Auto Match My Photo")
            .strong()
            .color(theme.primary_cta_text),
    )
    .fill(theme.primary_cta)
    .stroke(Stroke::new(1.0, theme.primary_cta))
    .min_size(Vec2::new(ui.available_width().max(160.0), 30.0));
    let am_resp = ui.add(am_btn);
    app.ui_probe
        .record_rect("beginner_auto_match_btn", am_resp.rect);
    if am_resp.clicked() {
        app.apply_recommended_preset();
    }

    ui.add_space(4.0);
    let mut picked: Option<PresetId> = None;
    let rec_id = app.recommended_preset.as_ref().map(|r| r.preset);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for (pid, label, summary) in BEGINNER_SCENES {
            let active = app.active_preset == Some(pid);
            let txt = if rec_id == Some(pid) {
                format!("{label} ★")
            } else {
                label.to_owned()
            };
            let resp = ui
                .selectable_label(active, RichText::new(txt).small())
                .on_hover_text(summary);
            app.ui_probe.record_rect(
                format!("beginner_scene_{}", preset_info(pid).slug),
                resp.rect,
            );
            if resp.clicked() {
                picked = Some(pid);
            }
        }
    });

    if let Some(pid) = picked {
        app.apply_preset(pid);
    }
}

fn render_beginner_cleanup_section(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    ui.label(
        RichText::new("2. CLEAN SKY & COLOR")
            .small()
            .strong()
            .color(theme.info_amber),
    );
    ui.add_space(3.0);

    let mut toggle_step = None;
    let mut auto_step = None;
    let mut dirty_map = false;

    for (step, label, hint) in [
        (
            PipelineStep::LinearCrop,
            "Trim Dark Borders",
            "Crops off dark stacking borders around image edges",
        ),
        (
            PipelineStep::BackgroundExtraction,
            "Remove Sky Glow & Vignette",
            "Evens out streetlight haze and darkened corners",
        ),
        (
            PipelineStep::ColourCalibration,
            "Balance Sky & Star Colors",
            "Fixes green/orange sky washes and restores true star colors",
        ),
        (
            PipelineStep::ColourNeutralization,
            "Remove Green / Magenta Cast",
            "Suppresses residual green or purple background noise",
        ),
    ] {
        let mut on = app.params.is_step_enabled(step);
        ui.horizontal(|ui| {
            let chk = ui.checkbox(&mut on, label).on_hover_text(hint);
            if chk.changed() {
                toggle_step = Some(step);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Auto").clicked() {
                    auto_step = Some(step);
                }
            });
        });
    }

    let map_chk = ui
        .checkbox(
            &mut app.params.background.show_pollution_map,
            "Show Light Pollution Map",
        )
        .on_hover_text("Shows green clean sky, red sky glow, and blue protected nebula");
    app.ui_probe
        .record_rect("beginner_pollution_map", map_chk.rect);
    if map_chk.changed() {
        dirty_map = true;
    }

    if let Some(step) = toggle_step {
        app.toggle_step_enabled(step);
    } else if let Some(step) = auto_step {
        app.auto_tune_step_target(step);
    } else if dirty_map {
        app.enqueue_or_sync_active_stage(false, 255);
    }
}

fn render_beginner_sliders(app: &mut AstroStudioApp, ui: &mut egui::Ui, is_mobile: bool) {
    let ctx = ui.ctx().clone();
    let theme = app.theme();
    ui.label(
        RichText::new(if is_mobile {
            "QUICK ENHANCE SLIDERS"
        } else {
            "3. SHAPE LIGHT & DETAIL"
        })
        .small()
        .strong()
        .color(theme.info_amber),
    );
    ui.add_space(3.0);

    let mut edited_steps: Vec<PipelineStep> = Vec::new();
    let mut needs_ghs_init = false;
    let mut user_d: Option<f32> = None;
    let mut user_hp: Option<f32> = None;
    let mut vib_live_only = false;

    // 1. Sky Brightness (GHS Stretch D)
    let orig_sky_d = app.params.ghs.stretch_factor;
    let mut sky_d = orig_sky_d;
    if ui
        .add(
            egui::Slider::new(&mut sky_d, 0.0..=9.0)
                .text("Sky Brightness")
                .fixed_decimals(2)
                .clamping(egui::SliderClamping::Edits),
        )
        .on_hover_text("Lifts faint nebulae and galaxies out of dark sky shadows")
        .changed()
        && (sky_d - orig_sky_d).abs() > 1e-4
    {
        if !app.params.ghs.enabled && !app.ghs_initialized {
            needs_ghs_init = true;
        }
        app.params.ghs.stretch_factor = sky_d;
        user_d = Some(sky_d);
        edited_steps.push(PipelineStep::StretchGhs);
    }

    // 2. Protect Bright Cores (higher = lower GHS HP cutoff = stronger core protection)
    let min_hp = (app.params.ghs.symmetry_point + 0.02).clamp(0.05, 0.99);
    let max_protect = (1.0 - min_hp).clamp(0.0, 0.50);
    let orig_protect = (1.0 - app.params.ghs.highlight_protection).clamp(0.0, 0.50);
    let mut protect = orig_protect;
    let protect_resp = ui
        .add(
            egui::Slider::new(&mut protect, 0.0..=0.50)
                .text("Protect Cores")
                .fixed_decimals(2)
                .clamping(egui::SliderClamping::Edits),
        )
        .on_hover_text("Higher values pull back bright nebula and galaxy cores so they do not clip to pure white");
    app.ui_probe
        .record_rect("beginner_protect_cores", protect_resp.rect);
    if protect_resp.changed() && (protect - orig_protect).abs() > 1e-4 {
        if !app.params.ghs.enabled && !app.ghs_initialized {
            needs_ghs_init = true;
        }
        let hp = (1.0 - protect.min(max_protect)).clamp(min_hp, 1.0);
        app.params.ghs.highlight_protection = hp;
        user_hp = Some(hp);
        edited_steps.push(PipelineStep::StretchGhs);
    }

    // 3. Smooth Noise & Blotches (Denoise + Post-Stretch Chroma Cleanup)
    let orig_smooth = app.params.chroma_cleanup.strength.max(app.params.denoise.strength);
    let mut smooth = orig_smooth;
    if ui
        .add(
            egui::Slider::new(&mut smooth, 0.0..=1.0)
                .text("Smooth Noise")
                .fixed_decimals(2)
                .clamping(egui::SliderClamping::Edits),
        )
        .on_hover_text("Calms grainy background sky and purple/green color blotches")
        .changed()
        && (smooth - orig_smooth).abs() > 1e-4
    {
        app.params.denoise.strength = smooth;
        app.params.chroma_cleanup.strength = (smooth * 0.9).clamp(0.0, 1.0);
        edited_steps.push(PipelineStep::Denoise);
        edited_steps.push(PipelineStep::ChromaCleanup);
    }

    // 4. Dust & Cloud Depth (CLAHE Local Contrast)
    let orig_depth = app.params.local_contrast.amount;
    let mut depth = orig_depth;
    if ui
        .add(
            egui::Slider::new(&mut depth, 0.0..=0.80)
                .text("Dust Depth")
                .fixed_decimals(2)
                .clamping(egui::SliderClamping::Edits),
        )
        .on_hover_text("Separates dark dust lanes and bright cloud filaments")
        .changed()
        && (depth - orig_depth).abs() > 1e-4
    {
        app.params.local_contrast.amount = depth;
        edited_steps.push(PipelineStep::LocalContrast);
    }

    // 5. Star Presence (Star Recomposition opacity)
    let orig_stars = app.params.star_recompose.opacity;
    let mut stars = orig_stars;
    if ui
        .add(
            egui::Slider::new(&mut stars, 0.0..=1.0)
                .text("Star Presence")
                .fixed_decimals(2)
                .clamping(egui::SliderClamping::Edits),
        )
        .on_hover_text("Adjusts how bright stars sit in front of faint gas clouds")
        .changed()
        && (stars - orig_stars).abs() > 1e-4
    {
        app.params.star_recompose.opacity = stars;
        edited_steps.push(PipelineStep::StarRecomposition);
    }

    // 6. Color Vibrance (Adaptive Vibrance — GPU-live when possible!)
    let can_live_vib = app.can_live_preview_vibrance();
    let orig_vib = app.params.vibrance.vibrance;
    let mut vib = orig_vib;
    let vib_resp = ui
        .add(
            egui::Slider::new(&mut vib, -0.15..=0.85)
                .text("Color Vibrance")
                .fixed_decimals(2)
                .clamping(egui::SliderClamping::Edits),
        )
        .on_hover_text("Brings out blue reflection dust and hydrogen reds without oversaturating empty sky");
    if vib_resp.changed() && (vib - orig_vib).abs() > 1e-4 {
        app.params.vibrance.vibrance = vib;
        if can_live_vib {
            app.mark_step_edited(PipelineStep::Vibrance);
            vib_live_only = !vib_resp.drag_stopped() && ctx.input(|i| i.pointer.any_down());
            if !vib_live_only {
                edited_steps.push(PipelineStep::Vibrance);
            }
        } else {
            edited_steps.push(PipelineStep::Vibrance);
        }
    } else if vib_resp.drag_stopped() && can_live_vib {
        app.mark_step_edited(PipelineStep::Vibrance);
        edited_steps.push(PipelineStep::Vibrance);
    }

    if !edited_steps.is_empty() {
        let mut min_step = PipelineStep::FinalAdjustment;
        let prev_ghs_enabled = app.params.ghs.enabled;
        for s in edited_steps {
            if s.number() < min_step.number() {
                min_step = s;
            }
            app.mark_step_edited(s);
        }
        if needs_ghs_init {
            app.params.ghs.enabled = prev_ghs_enabled;
            app.ghs_initialized = false;
        }
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        let keyboard_edit = ctx.egui_wants_keyboard_input();
        let debounce = if keyboard_edit { 0.12 } else { 0.0 };
        app.schedule_debounced_commit_with_ghs_init(
            min_step,
            debounce,
            true,
            pointer_down,
            needs_ghs_init,
            user_d,
            user_hp,
        );
    } else if vib_live_only {
        ctx.request_repaint();
    }
}

fn render_beginner_compare_export(
    app: &mut AstroStudioApp,
    ui: &mut egui::Ui,
    ctx: &egui::Context,
) {
    let theme = app.theme();
    ui.label(
        RichText::new("4. COMPARE & SAVE")
            .small()
            .strong()
            .color(theme.info_amber),
    );
    ui.add_space(3.0);

    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(app.compare.wipe_enabled, "Split Wipe")
            .clicked()
        {
            app.toggle_wipe();
        }
        if ui
            .selectable_label(app.compare.side_by_side, "Side-by-Side")
            .clicked()
        {
            app.toggle_side_by_side();
        }
        if ui
            .selectable_label(app.compare.blink_before, "Original")
            .clicked()
        {
            app.compare.blink_before = !app.compare.blink_before;
        }
        if ui
            .add_enabled(!app.is_pipeline_busy(), egui::Button::new("Reset All"))
            .clicked()
        {
            app.restore_original();
        }
    });

    ui.add_space(5.0);
    render_export_buttons(app, ui, ctx);
}
