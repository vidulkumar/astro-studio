use astro_core::PipelineStep;
use egui::{Color32, RichText};

use crate::state::{AstroStudioApp, WorkspaceMode};

pub fn render_pipeline_sidebar(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    egui::Panel::left("pipeline_sidebar")
        .resizable(true)
        .default_size(238.0)
        .min_size(205.0)
        .max_size(320.0)
        .show(ui, |ui| {
            ui.add_space(4.0);
            ui.label(
                RichText::new("15-STEP DAG PIPELINE")
                    .small()
                    .strong()
                    .color(Color32::from_rgb(148, 163, 184)),
            );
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
                        _ => "NON-LINEAR FINISHING",
                    };
                    if group != last_group {
                        if !last_group.is_empty() {
                            ui.add_space(6.0);
                        }
                        ui.label(
                            RichText::new(group)
                                .small()
                                .strong()
                                .color(Color32::from_rgb(100, 116, 139)),
                        );
                        last_group = group;
                    }

                    let selected = app.active_step == step;
                    let active = step.is_active_current();
                    let badge_color = if active {
                        Color32::from_rgb(74, 222, 128)
                    } else {
                        Color32::from_rgb(100, 116, 139)
                    };

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(step.phase().badge())
                                .small()
                                .monospace()
                                .color(badge_color),
                        );

                        let label_text = format!("{:>2}. {}", step.number(), step.name());
                        let text = if active {
                            RichText::new(label_text).color(Color32::from_rgb(226, 232, 240))
                        } else {
                            RichText::new(label_text).color(Color32::from_rgb(120, 134, 156))
                        };
                        if ui.selectable_label(selected, text).clicked() {
                            clicked_step = Some(step);
                            app.workspace_mode = WorkspaceMode::Studio;
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            match step {
                                PipelineStep::BackgroundExtraction => {
                                    if ui
                                        .checkbox(&mut app.params.background.enabled, "")
                                        .changed()
                                    {
                                        dirty = true;
                                    }
                                }
                                PipelineStep::ColourCalibration => {
                                    if ui
                                        .checkbox(&mut app.params.color_cal.enabled, "")
                                        .changed()
                                    {
                                        dirty = true;
                                    }
                                }
                                PipelineStep::StretchGhs
                                    if ui.checkbox(&mut app.params.ghs.enabled, "").changed() =>
                                {
                                    dirty = true;
                                }
                                _ => {}
                            }
                        });
                    });
                }
            });

            if let Some(step) = clicked_step {
                app.select_step(step);
            } else if dirty {
                app.refresh_active_stage(true);
            }
        });
}
