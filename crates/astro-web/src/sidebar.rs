use astro_core::PipelineStep;
use egui::{ProgressBar, RichText};

use crate::state::AstroStudioApp;
use crate::ui_common::{render_mode_segmented_toggle, render_step_list_rows};

pub fn render_pipeline_sidebar(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();

    egui::Panel::left("pipeline_sidebar")
        .resizable(true)
        .default_size(244.0)
        .min_size(214.0)
        .max_size(320.0)
        .show(ui, |ui| {
            ui.add_space(4.0);
            render_mode_segmented_toggle(app, ui, "");
            ui.add_space(5.0);

            let mut action: Option<u8> = None;
            let enabled_n = app.params.enabled_processing_steps().len();
            let total_n = PipelineStep::ACTIVE_CURRENT
                .iter()
                .filter(|s| s.is_processing_stage())
                .count();
            let busy = app.is_pipeline_busy();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("PIPELINE ({enabled_n}/{total_n})"))
                        .small()
                        .strong()
                        .color(theme.text_secondary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!busy, |ui| {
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
            });

            let frac = (enabled_n as f32 / total_n.max(1) as f32).clamp(0.0, 1.0);
            ui.add(
                ProgressBar::new(frac)
                    .fill(theme.primary_cta)
                    .desired_height(3.0),
            );
            ui.separator();

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        render_step_list_rows(app, ui, false);
                    });
                });

            match action {
                Some(0) => app.solo_active_step(),
                Some(1) => app.enable_all_steps(),
                Some(2) => app.disable_all_steps(),
                _ => {}
            }
        });
}
