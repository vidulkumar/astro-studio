use astro_core::PipelineStep;
use egui::RichText;

use crate::state::{AstroStudioApp, WorkspaceMode};

pub fn render_pipeline_sidebar(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();

    egui::Panel::left("pipeline_sidebar")
        .resizable(true)
        .default_size(238.0)
        .min_size(205.0)
        .max_size(320.0)
        .show(ui, |ui| {
            ui.add_space(4.0);
            let mut action: Option<u8> = None;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("STAGES")
                        .small()
                        .strong()
                        .color(theme.text_secondary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let off_resp = ui.small_button("Off");
                    app.ui_probe.record_rect("all_off", off_resp.rect);
                    if off_resp.clicked() {
                        action = Some(2);
                    }
                    let all_resp = ui.small_button("All");
                    app.ui_probe.record_rect("all_on", all_resp.rect);
                    if all_resp.clicked() {
                        action = Some(1);
                    }
                    let solo_resp = ui.small_button("Solo");
                    app.ui_probe.record_rect("solo", solo_resp.rect);
                    if solo_resp.clicked() {
                        action = Some(0);
                    }
                });
            });
            ui.separator();

            let mut clicked_step = None;
            let mut dirty = false;

            egui::ScrollArea::vertical().show(ui, |ui| {
                let mut last_group = "";
                for step in PipelineStep::ALL {
                    let group = match step.number() {
                        1..=6 => "LINEAR TRUNK",
                        7 => "DAG STAR FORK",
                        8..=11 => "STARLESS BRANCH",
                        12 => "MERGE",
                        _ => "FINISHING",
                    };
                    if group != last_group {
                        if !last_group.is_empty() {
                            ui.add_space(6.0);
                        }
                        ui.label(
                            RichText::new(group)
                                .small()
                                .strong()
                                .color(theme.text_muted),
                        );
                        last_group = group;
                    }

                    let selected = app.active_step == step;
                    let active = step.is_active_current();
                    let num_color = if selected {
                        theme.accent
                    } else if active {
                        theme.text_muted
                    } else {
                        theme.text_muted.linear_multiply(0.7)
                    };

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{:02}", step.number()))
                                .small()
                                .monospace()
                                .color(num_color),
                        );

                        let label_text = if active {
                            step.name().to_owned()
                        } else {
                            format!("{} (soon)", step.name())
                        };
                        let text = if selected {
                            RichText::new(label_text).strong().color(theme.text_primary)
                        } else if active {
                            RichText::new(label_text).color(theme.text_primary)
                        } else {
                            RichText::new(label_text).color(theme.text_muted)
                        };
                        let label_resp = ui.selectable_label(selected, text);
                        app.ui_probe
                            .record_rect(format!("sidebar_step_{}", step.number()), label_resp.rect);
                        if label_resp.clicked() {
                            clicked_step = Some(step);
                            app.workspace_mode = WorkspaceMode::Studio;
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let Some(flag) = step_enable_mut(&mut app.params, step) {
                                let chk_resp = ui.checkbox(flag, "");
                                app.ui_probe.record_rect(
                                    format!("sidebar_chk_{}", step.number()),
                                    chk_resp.rect,
                                );
                                if chk_resp.changed() {
                                    dirty = true;
                                }
                            }
                        });
                    });
                }
            });

            match action {
                Some(0) => app.solo_active_step(),
                Some(1) => app.enable_all_steps(),
                Some(2) => app.disable_all_steps(),
                _ => {
                    if let Some(step) = clicked_step {
                        app.select_step(step);
                    } else if dirty {
                        app.refresh_active_stage(true);
                    }
                }
            }
        });
}

pub(crate) fn step_enable_mut(
    params: &mut astro_core::PipelineParams,
    step: PipelineStep,
) -> Option<&mut bool> {
    match step {
        PipelineStep::AutoStretch => Some(&mut params.stf.enabled),
        PipelineStep::BackgroundExtraction => Some(&mut params.background.enabled),
        PipelineStep::StarCorrection => Some(&mut params.star_correction.enabled),
        PipelineStep::ColourCalibration => Some(&mut params.color_cal.enabled),
        PipelineStep::StarRemoval => Some(&mut params.star_removal.enabled),
        PipelineStep::Deconvolution => Some(&mut params.deconvolution.enabled),
        PipelineStep::Denoise => Some(&mut params.denoise.enabled),
        PipelineStep::StretchGhs => Some(&mut params.ghs.enabled),
        PipelineStep::LocalContrast => Some(&mut params.local_contrast.enabled),
        PipelineStep::StarRecomposition => Some(&mut params.star_recompose.enabled),
        PipelineStep::Vibrance => Some(&mut params.vibrance.enabled),
        PipelineStep::ColourNeutralization => Some(&mut params.scnr.enabled),
        PipelineStep::FinalAdjustment => Some(&mut params.final_adjust.enabled),
        _ => None,
    }
}
