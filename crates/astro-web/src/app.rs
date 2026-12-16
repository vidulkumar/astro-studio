use astro_core::PipelineStep;
use astro_gpu::init_gpu_resources;
use egui::RichText;

use crate::file_dialog::process_dropped_file;
use crate::filmstrip::render_progression_filmstrip;
use crate::gallery::render_journey_grid;
use crate::inspector::render_inspector;
use crate::mobile_ui::render_mobile_studio;
use crate::sidebar::render_pipeline_sidebar;
use crate::state::{AstroStudioApp, WorkspaceMode};
use crate::top_bar::render_top_bar;
use crate::viewport_panel::render_viewport_panel;

impl AstroStudioApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let gpu_backend_label = cc
            .wgpu_render_state
            .as_ref()
            .map(init_gpu_resources)
            .unwrap_or_else(|| "Unavailable".to_owned());

        Self::init(cc, gpu_backend_label)
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let mut refresh = false;
        let mut cycle_theme = false;
        ctx.input(|i| {
            if i.key_pressed(egui::Key::A) {
                self.params.stf.enabled = !self.params.stf.enabled;
                refresh = true;
            }
            if i.key_pressed(egui::Key::L) {
                self.params.stf.linked = !self.params.stf.linked;
                refresh = true;
            }
            if i.key_pressed(egui::Key::F) {
                self.viewport
                    .fit_to_viewport(self.last_canvas_px, self.active_dims);
            }
            if i.key_pressed(egui::Key::Num1) {
                self.viewport.zoom = 1.0;
                self.viewport.pan = [0.0, 0.0];
            }
            if i.key_pressed(egui::Key::W) {
                self.compare.wipe_enabled = !self.compare.wipe_enabled;
            }
            if i.key_pressed(egui::Key::Backslash) {
                self.compare.blink_before = !self.compare.blink_before;
            }
            if i.key_pressed(egui::Key::C) {
                self.compare.clipping_overlay = !self.compare.clipping_overlay;
            }
            if i.key_pressed(egui::Key::G) {
                self.workspace_mode = match self.workspace_mode {
                    WorkspaceMode::Studio => WorkspaceMode::JourneyGrid,
                    WorkspaceMode::JourneyGrid => WorkspaceMode::Studio,
                };
            }
            if i.key_pressed(egui::Key::T) {
                cycle_theme = true;
            }
        });
        if cycle_theme {
            self.set_theme(self.theme_preset.next(), ctx);
        }
        if refresh {
            self.refresh_active_stage(true);
        }
    }

    fn advance_tour(&mut self, ctx: &egui::Context) {
        if !self.tour_playing {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now - self.tour_last_tick >= 1.8 {
            self.tour_last_tick = now;
            let steps = &PipelineStep::ACTIVE_CURRENT;
            let cur_idx = steps
                .iter()
                .position(|&s| s == self.active_step)
                .unwrap_or(0);
            let next = steps[(cur_idx + 1) % steps.len()];
            self.select_step(next);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }

    fn render_status_bar(&self, ui: &mut egui::Ui) {
        let theme = self.theme();
        egui::Panel::bottom("status_bar")
            .exact_size(26.0)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new(&self.status_message)
                            .small()
                            .color(theme.text_primary),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some((fx, fy)) = self.cursor_full_pos
                            && let Some((val, disp)) = self.sample_cursor_display(fx, fy)
                        {
                            ui.label(
                                RichText::new(format!(
                                    "({fx:>4}, {fy:>4})  Stage [{:.4}, {:.4}, {:.4}]  View [{:.3}, {:.3}, {:.3}]",
                                    val[0], val[1], val[2], disp[0], disp[1], disp[2]
                                ))
                                .small()
                                .monospace()
                                .color(theme.accent),
                            );
                        } else {
                            ui.label(
                                RichText::new("A: STF | W: Wipe | \\: Blink | C: Clip | G: Journey | T: Theme")
                                    .small()
                                    .color(theme.text_muted),
                            );
                        }
                    });
                });
            });
    }
}

impl eframe::App for AstroStudioApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_async_events(&ctx);
        self.flush_pending_downstream_resync(&ctx);

        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for handle in dropped {
            let name = handle
                .path()
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "dropped_file".to_owned());
            self.upload_error = None;
            self.upload_banner = None;
            self.upload_job = Some(crate::upload_job::UploadJob::new_reading(name.clone(), 0));
            self.last_upload_snapshot = self.upload_job.as_mut().map(crate::upload_job::UploadJob::snapshot);
            self.status_message = format!("Reading {name}...");
            process_dropped_file(handle, self.file_tx.clone(), ctx.clone());
        }

        self.handle_shortcuts(&ctx);
        self.advance_tour(&ctx);
        self.ui_probe.begin_frame();
        let is_compact = ctx.content_rect().width() < 780.0;
        self.step_background_warmup(&ctx, is_compact);

        if is_compact {
            render_mobile_studio(self, ui);
            crate::ui_probe::UiProbe::publish_app(self, is_compact);
            return;
        }

        render_top_bar(self, ui);
        self.render_status_bar(ui);

        match self.workspace_mode {
            WorkspaceMode::Studio => {
                render_progression_filmstrip(self, ui);
                render_pipeline_sidebar(self, ui);
                render_inspector(self, ui);
                render_viewport_panel(self, ui);
            }
            WorkspaceMode::JourneyGrid => {
                render_journey_grid(self, ui);
            }
        }
        crate::ui_probe::UiProbe::publish_app(self, is_compact);
        if self.pending_downstream_resync_after.is_some() {
            ctx.request_repaint();
        }
    }
}
