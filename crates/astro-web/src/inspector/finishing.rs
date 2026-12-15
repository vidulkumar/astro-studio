use astro_core::{CropRotateConfig, FinalAdjustConfig, ScnrChannel, ScnrConfig, ScnrMethod, VibranceConfig};
use egui::RichText;

use crate::curve_widget::draw_curve_editor;
use crate::export::ExportFormat;
use crate::state::AstroStudioApp;

fn handle_gpu_slider(resp: &egui::Response, live_changed: &mut bool, commit_dag: &mut bool) {
    if resp.changed() {
        *live_changed = true;
    }
    if resp.drag_stopped() {
        *commit_dag = true;
    }
}

pub fn render_vibrance(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let mut live_changed = false;
    let mut commit_dag = false;
    let vib = &mut app.params.vibrance;

    let chk = ui.checkbox(&mut vib.enabled, "Enable Adaptive Vibrance");
    app.ui_probe.record_rect("step_enable_chk", chk.rect);
    commit_dag |= chk.changed();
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
        *vib = VibranceConfig::default();
        commit_dag = true;
    }
    if commit_dag {
        app.refresh_active_stage(true);
    }
    let _ = live_changed;
}

pub fn render_scnr(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let mut live_changed = false;
    let mut commit_dag = false;
    let scnr = &mut app.params.scnr;

    let chk = ui.checkbox(&mut scnr.enabled, "Enable SCNR");
    app.ui_probe.record_rect("step_enable_chk", chk.rect);
    commit_dag |= chk.changed();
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
        *scnr = ScnrConfig::default();
        commit_dag = true;
    }
    if commit_dag {
        app.refresh_active_stage(true);
    }

    if let Some(dag) = &app.proxy_dag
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
}

pub fn render_final_adjust(app: &mut AstroStudioApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    let theme = app.theme();
    let mut lut_dirty = false;
    let mut commit_dag = false;

    let fa_chk = ui.checkbox(&mut app.params.final_adjust.enabled, "Enable Curves & Levels");
    app.ui_probe.record_rect("step_enable_chk", fa_chk.rect);
    commit_dag |= fa_chk.changed();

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
            *fa = FinalAdjustConfig::default();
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
    ui.horizontal_wrapped(|ui| {
        if ui.button("16-bit TIFF").clicked() {
            app.export_current_full_res(ExportFormat::Tiff16, ctx);
        }
        if ui.button("16-bit PNG").clicked() {
            app.export_current_full_res(ExportFormat::Png16, ctx);
        }
        if ui.button("32-bit XISF").clicked() {
            app.export_current_full_res(ExportFormat::Xisf32, ctx);
        }
        if ui.button("JPEG 95%").clicked() {
            app.export_current_full_res(ExportFormat::Jpeg8, ctx);
        }
    });

    if lut_dirty {
        app.rebuild_curve_lut();
    }
    if commit_dag {
        app.refresh_active_stage(true);
    }
    let _ = live_levels;
}
