use astro_core::{
    CropRotateConfig, FinalAdjustConfig, PipelineStep, ScnrChannel, ScnrConfig, ScnrMethod,
    VibranceConfig,
};
use egui::RichText;

use crate::curve_widget::draw_curve_editor;
use crate::export::render_export_buttons;
use crate::state::AstroStudioApp;

fn handle_gpu_slider(resp: &egui::Response, live_changed: &mut bool, commit_dag: &mut bool) {
    if resp.changed() {
        *live_changed = true;
    }
    if resp.drag_stopped() {
        *commit_dag = true;
    }
}

pub fn render_vibrance(app: &mut AstroStudioApp, ui: &mut egui::Ui) -> bool {
    let mut live_changed = false;
    let mut commit_dag = false;
    let vib = &mut app.params.vibrance;

    commit_dag |= ui.checkbox(&mut vib.protect_shadows, "Protect Dark Sky Shadows").changed();

    handle_gpu_slider(
        &ui.add(egui::Slider::new(&mut vib.vibrance, -0.5..=1.2).text("Vibrance").fixed_decimals(2)),
        &mut live_changed,
        &mut commit_dag,
    );
    handle_gpu_slider(
        &ui.add(egui::Slider::new(&mut vib.saturation, -0.5..=0.8).text("Saturation").fixed_decimals(2)),
        &mut live_changed,
        &mut commit_dag,
    );
    handle_gpu_slider(
        &ui.add(egui::Slider::new(&mut vib.cool_boost, -0.3..=0.8).text("Blue Reflection").fixed_decimals(2)),
        &mut live_changed,
        &mut commit_dag,
    );
    handle_gpu_slider(
        &ui.add(egui::Slider::new(&mut vib.warm_boost, -0.3..=0.8).text("Warm Dust").fixed_decimals(2)),
        &mut live_changed,
        &mut commit_dag,
    );

    if ui.button("Reset Vibrance").clicked() {
        let enabled = vib.enabled;
        *vib = VibranceConfig {
            enabled,
            ..Default::default()
        };
        commit_dag = true;
    }
    if live_changed {
        app.mark_step_edited(PipelineStep::Vibrance);
    }
    commit_dag
}

pub fn render_scnr(app: &mut AstroStudioApp, ui: &mut egui::Ui) -> bool {
    let theme = app.theme();
    let mut live_changed = false;
    let mut commit_dag = false;
    let scnr = &mut app.params.scnr;

    commit_dag |= ui.checkbox(&mut scnr.preserve_lightness, "Preserve Lightness").changed();

    let mut ch = scnr.channel;
    egui::ComboBox::from_label("Target Channel")
        .selected_text(ch.label())
        .show_ui(ui, |ui| {
            for c in ScnrChannel::ALL {
                ui.selectable_value(&mut ch, c, c.label());
            }
        });
    if ch != scnr.channel {
        scnr.channel = ch;
        commit_dag = true;
    }

    let mut meth = scnr.method;
    egui::ComboBox::from_label("Protection")
        .selected_text(meth.label())
        .show_ui(ui, |ui| {
            for m in ScnrMethod::ALL {
                ui.selectable_value(&mut meth, m, m.label());
            }
        });
    if meth != scnr.method {
        scnr.method = meth;
        commit_dag = true;
    }

    handle_gpu_slider(
        &ui.add(egui::Slider::new(&mut scnr.amount, 0.0..=1.0).text("Amount").fixed_decimals(2)),
        &mut live_changed,
        &mut commit_dag,
    );

    if ui.button("Reset SCNR").clicked() {
        let enabled = scnr.enabled;
        *scnr = ScnrConfig {
            enabled,
            ..Default::default()
        };
        commit_dag = true;
    }

    if scnr.enabled
        && let Some(dag) = &app.proxy_dag
        && let Some(res) = dag.scnr_result()
    {
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "Neutralized {} px (mean -{:.4})",
                res.pixels_affected, res.mean_reduction
            ))
            .small()
            .monospace()
            .color(theme.success),
        );
    }
    if live_changed {
        app.mark_step_edited(PipelineStep::ColourNeutralization);
    }
    commit_dag
}

pub fn render_final_adjust(app: &mut AstroStudioApp, ui: &mut egui::Ui, ctx: &egui::Context) -> bool {
    let theme = app.theme();
    let mut lut_dirty = false;
    let mut commit_dag = false;

    let stats_ref = app.active_stats.as_ref();
    if draw_curve_editor(
        ui,
        stats_ref,
        &mut app.params.final_adjust,
        &mut app.active_curve_channel,
        &theme,
    ) {
        lut_dirty = true;
        if !ctx.input(|i| i.pointer.any_down()) {
            commit_dag = true;
        }
    }

    let fa = &mut app.params.final_adjust;
    let mut live_levels = false;
    handle_gpu_slider(
        &ui.add(egui::Slider::new(&mut fa.black_clip, 0.0..=0.25).text("Black Clip").fixed_decimals(3)),
        &mut live_levels,
        &mut commit_dag,
    );
    handle_gpu_slider(
        &ui.add(egui::Slider::new(&mut fa.white_clip, 0.65..=1.0).text("White Clip").fixed_decimals(3)),
        &mut live_levels,
        &mut commit_dag,
    );
    handle_gpu_slider(
        &ui.add(egui::Slider::new(&mut fa.gamma, 0.60..=1.60).text("Mid Gamma").fixed_decimals(2)),
        &mut live_levels,
        &mut commit_dag,
    );

    ui.separator();
    ui.label(RichText::new("Crop & Rotate").small().strong().color(theme.text_secondary));
    commit_dag |= ui
        .add(egui::Slider::new(&mut fa.crop_rotate.rotation_deg, -15.0..=15.0).text("Rotate °").fixed_decimals(1))
        .changed();
    commit_dag |= ui
        .add(egui::Slider::new(&mut fa.crop_rotate.left, 0.0..=0.40).text("Crop Left").fixed_decimals(2))
        .changed();
    commit_dag |= ui
        .add(egui::Slider::new(&mut fa.crop_rotate.right, 0.60..=1.0).text("Crop Right").fixed_decimals(2))
        .changed();
    commit_dag |= ui
        .add(egui::Slider::new(&mut fa.crop_rotate.top, 0.0..=0.40).text("Crop Top").fixed_decimals(2))
        .changed();
    commit_dag |= ui
        .add(egui::Slider::new(&mut fa.crop_rotate.bottom, 0.60..=1.0).text("Crop Bottom").fixed_decimals(2))
        .changed();

    ui.horizontal(|ui| {
        if ui.button("Reset Crop").clicked() {
            fa.crop_rotate = CropRotateConfig::default();
            commit_dag = true;
        }
        if ui.button("Reset Final").clicked() {
            let enabled = fa.enabled;
            *fa = FinalAdjustConfig {
                enabled,
                ..Default::default()
            };
            lut_dirty = true;
            commit_dag = true;
        }
        let wipe_on = app.compare.wipe_enabled;
        if ui.selectable_label(wipe_on, "Wipe (W)").clicked() {
            app.compare.wipe_enabled = !app.compare.wipe_enabled;
        }
    });

    ui.separator();
    ui.label(RichText::new("Export Full Resolution").small().strong().color(theme.text_secondary));
    render_export_buttons(app, ui, ctx);

    if lut_dirty || live_levels {
        app.mark_step_edited(PipelineStep::FinalAdjustment);
    }
    if lut_dirty {
        app.rebuild_curve_lut();
    }
    commit_dag
}
