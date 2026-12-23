mod ai_steps;
mod finishing;
mod linear;
mod stretch;

use astro_core::{
    BayerPattern, DiagnosticSeverity, PipelineStep, PresetId, control_hint, preset_info,
    step_guide,
};
use egui::{RichText, Stroke};

use crate::state::{AstroStudioApp, EditorExperience, MobileTab, WorkspaceMode};
use crate::theme::ThemeTokens;

pub fn render_inspector(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let theme = app.theme();

    egui::Panel::right("inspector_panel")
        .resizable(true)
        .default_size(316.0)
        .min_size(275.0)
        .max_size(420.0)
        .show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(4.0);
                ui.heading(format!(
                    "{}. {}",
                    app.active_step.number(),
                    app.active_step.name()
                ));
                ui.label(
                    RichText::new(format!(
                        "{} | {}",
                        app.active_step.color_space().label(),
                        app.active_step.branch().label(),
                    ))
                    .small()
                    .color(theme.accent),
                );
                ui.label(
                    RichText::new(app.active_step.summary())
                        .small()
                        .color(theme.text_secondary),
                );

                ui.separator();
                render_step_controls(app, ui, &ctx);

                ui.separator();
                render_software_equivalents(app, ui);

                ui.add_space(4.0);
                render_diagnostics_section(app, ui);

                ui.separator();
                render_exposure_metadata(app, ui, &ctx);
            });
        });
}

/// Shared step controls renderer used by desktop inspector and mobile Adjust drawer.
/// Renders the unified Apply checkbox bar + Auto + Tips toggle, "Aim for" target box,
/// and auto-enables a skipped step when its controls are edited.
pub fn render_step_controls(app: &mut AstroStudioApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    let theme = app.theme();
    let step = app.active_step;
    let busy = app.is_pipeline_busy();

    if let Some(job) = &app.pipeline_job {
        let (_frac, lbl, _elapsed) = job.progress_info();
        egui::Frame::NONE
            .fill(theme.bg_card)
            .stroke(Stroke::new(1.0, theme.border_active))
            .corner_radius(egui::CornerRadius::same(5))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(lbl).small().strong().color(theme.info_amber));
                });
            });
        ui.add_space(4.0);
    } else if app.pending_commit.is_some() {
        let msg = if ctx.input(|i| i.pointer.any_down()) {
            "Release slider to apply changes…"
        } else {
            "Pending update…"
        };
        ui.label(RichText::new(msg).small().color(theme.info_amber));
        ui.add_space(2.0);
    }

    if !step.is_active_current() {
        render_upcoming_step_card(app, ui);
        ui.separator();
        let stf_changed = ui
            .add_enabled_ui(!busy, |ui| {
                linear::render_stf(
                    app,
                    ui,
                    TipContext {
                        show: app.show_control_tips,
                        theme,
                    },
                )
            })
            .inner;
        if stf_changed {
            app.refresh_stf_only();
            if !ctx.input(|i| i.pointer.any_down()) {
                app.mark_thumbnails_dirty_from(1);
            }
        }
        return;
    }

    let mut auto_clicked = false;
    let mut reset_clicked = false;
    let mut toggled = false;
    ui.add_enabled_ui(!busy, |ui| {
        ui.horizontal(|ui| {
            if step.number() >= 3 {
                let mut enabled = app.params.is_step_enabled(step);
                let label = format!("Apply Step {}", step.number());
                let chk = ui.checkbox(&mut enabled, label);
                app.ui_probe.record_rect("step_enable_chk", chk.rect);
                toggled = chk.changed();
            } else {
                ui.label(
                    RichText::new("Step 1 Source")
                        .small()
                        .strong()
                        .color(theme.text_secondary),
                );
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let tips_btn = ui
                    .selectable_label(app.show_control_tips, RichText::new("Tips").small())
                    .on_hover_text("Show plain-English notes directly beneath every control");
                app.ui_probe.record_rect("control_tips_toggle", tips_btn.rect);
                if tips_btn.clicked() {
                    app.show_control_tips = !app.show_control_tips;
                }

                if step.number() >= 3 {
                    let reset_resp = ui
                        .small_button("Reset")
                        .on_hover_text("Reset parameters for this step back to defaults");
                    app.ui_probe.record_rect("step_reset_btn", reset_resp.rect);
                    if reset_resp.clicked() {
                        reset_clicked = true;
                    }

                    let is_synced = app.is_step_auto_synced(step);
                    let auto_lbl = if is_synced { "Auto ✓" } else { "Auto" };
                    let mut auto_btn_widget = egui::Button::new(
                        RichText::new(auto_lbl)
                            .small()
                            .strong()
                            .color(if is_synced {
                                theme.text_primary
                            } else {
                                theme.info_amber
                            }),
                    )
                    .min_size(egui::Vec2::new(46.0, 20.0));
                    if is_synced {
                        auto_btn_widget = auto_btn_widget
                            .fill(theme.accent_fill)
                            .stroke(Stroke::new(1.0, theme.border_active));
                    }
                    let hover_tip = match app.active_preset.filter(|&p| p != PresetId::CleanStart) {
                        Some(pid) => format!(
                            "Measure upstream image & auto-tune using '{}' preset (and sync downstream Auto steps)",
                            preset_info(pid).short_label
                        ),
                        None => {
                            "Measure this frame and apply recommended settings for this step".to_owned()
                        }
                    };
                    let auto_btn = ui.add(auto_btn_widget).on_hover_text(hover_tip);
                    app.ui_probe.record_rect("step_auto_btn", auto_btn.rect);
                    if auto_btn.clicked() {
                        auto_clicked = true;
                    }
                }
            });
        });
    });

    if toggled {
        app.toggle_step_enabled(step);
    }

    let guide = step_guide(step);
    ui.add_space(3.0);
    egui::Frame::NONE
        .fill(theme.bg_card)
        .stroke(Stroke::new(1.0, theme.border_copper))
        .corner_radius(egui::CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Aim for:").small().strong().color(theme.info_amber));
                ui.label(RichText::new(guide.aim_for).small().color(theme.text_primary));
            });
        });
    ui.add_space(4.0);

    let tips = TipContext {
        show: app.show_control_tips,
        theme,
    };

    let dirty = ui
        .add_enabled_ui(!busy, |ui| match step {
            PipelineStep::SingleExposure => {
                ControlChange::from(linear::render_single_exposure(app, ui, ctx, tips))
            }
            PipelineStep::LinearCrop => {
                ControlChange::from(linear::render_linear_crop(app, ui, tips))
            }
            PipelineStep::BackgroundExtraction => linear::render_background(app, ui, tips),
            PipelineStep::StarCorrection => {
                ControlChange::from(linear::render_star_correction(app, ui, tips))
            }
            PipelineStep::ColourCalibration => {
                ControlChange::from(linear::render_color_cal(app, ui, tips))
            }
            PipelineStep::StarRemoval => ai_steps::render_star_removal(app, ui, ctx, tips),
            PipelineStep::Deconvolution => {
                ControlChange::from(linear::render_deconvolution(app, ui, tips))
            }
            PipelineStep::Denoise => {
                ControlChange::from(ai_steps::render_denoise(app, ui, ctx, tips))
            }
            PipelineStep::StretchGhs => ControlChange::from(stretch::render_ghs(app, ui, tips)),
            PipelineStep::ChromaCleanup => {
                ControlChange::from(ai_steps::render_chroma_cleanup(app, ui, tips))
            }
            PipelineStep::LocalContrast => {
                ControlChange::from(stretch::render_local_contrast(app, ui, tips))
            }
            PipelineStep::StarRecomposition => ai_steps::render_star_recompose(app, ui, tips),
            PipelineStep::ColourNeutralization => {
                ControlChange::from(finishing::render_scnr(app, ui, tips))
            }
            PipelineStep::Vibrance => ControlChange::from(finishing::render_vibrance(app, ui, tips)),
            PipelineStep::FinalAdjustment => {
                ControlChange::from(finishing::render_final_adjust(app, ui, ctx, tips))
            }
            _ => ControlChange::from(linear::render_stf(app, ui, tips)),
        })
        .inner;

    if let Some(note) = app.step_auto_notes.get(&step) {
        ui.add_space(4.0);
        ui.label(
            RichText::new(note)
                .small()
                .monospace()
                .color(theme.accent),
        );
    }

    if auto_clicked {
        app.auto_tune_active_step();
    } else if reset_clicked {
        app.reset_active_step();
    } else {
        match dirty {
            ControlChange::None => {}
            ControlChange::ViewOnly => {
                app.enqueue_or_sync_active_stage(false, 255);
            }
            ControlChange::ParamsEdited => {
                if step == PipelineStep::AutoStretch || step == PipelineStep::SingleExposure {
                    app.refresh_stf_only();
                    if !ctx.input(|i| i.pointer.any_down()) {
                        app.mark_thumbnails_dirty_from(1);
                    }
                } else {
                    app.mark_step_edited(step);
                    let debounce = if matches!(
                        step,
                        PipelineStep::ColourNeutralization
                            | PipelineStep::Vibrance
                            | PipelineStep::FinalAdjustment
                    ) && app.live_finishing_enabled_for_current_view()
                    {
                        0.0
                    } else {
                        0.15
                    };
                    app.schedule_debounced_commit(step, debounce, true);
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ControlChange {
    None,
    ViewOnly,
    ParamsEdited,
}

impl ControlChange {
    pub(super) fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::ParamsEdited, _) | (_, Self::ParamsEdited) => Self::ParamsEdited,
            (Self::ViewOnly, _) | (_, Self::ViewOnly) => Self::ViewOnly,
            (Self::None, Self::None) => Self::None,
        }
    }
}

impl From<bool> for ControlChange {
    fn from(edited: bool) -> Self {
        if edited {
            Self::ParamsEdited
        } else {
            Self::None
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct TipContext {
    pub show: bool,
    pub theme: ThemeTokens,
}

impl TipContext {
    pub(super) fn slider(
        self,
        ui: &mut egui::Ui,
        slider: egui::Slider<'_>,
        hint_key: &str,
    ) -> egui::Response {
        let hint = control_hint(hint_key);
        let resp = ui.add(slider.clamping(egui::SliderClamping::Edits));
        let resp = if hint.is_empty() {
            resp
        } else {
            resp.on_hover_text(hint)
        };
        if self.show && !hint.is_empty() {
            control_hint_line(ui, hint, self.theme);
        }
        resp
    }

    pub(super) fn checkbox(
        self,
        ui: &mut egui::Ui,
        checked: &mut bool,
        label: &str,
        hint_key: &str,
    ) -> egui::Response {
        let hint = control_hint(hint_key);
        let resp = ui.checkbox(checked, label);
        let resp = if hint.is_empty() {
            resp
        } else {
            resp.on_hover_text(hint)
        };
        if self.show && !hint.is_empty() {
            control_hint_line(ui, hint, self.theme);
        }
        resp
    }
}

pub(super) fn control_hint_line(ui: &mut egui::Ui, hint: &str, theme: ThemeTokens) {
    if hint.is_empty() {
        return;
    }
    ui.label(RichText::new(hint).small().color(theme.text_muted));
}

pub fn render_software_equivalents(app: &AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let guide = step_guide(app.active_step);

    egui::CollapsingHeader::new("Same Step in Other Apps")
        .default_open(false)
        .show(ui, |ui| {
            egui::Frame::group(ui.style())
                .fill(theme.bg_card)
                .stroke(Stroke::new(1.0, theme.border_subtle))
                .show(ui, |ui| {
                    ui.label(RichText::new(guide.goal).small().strong().color(theme.text_primary));
                    ui.add_space(4.0);
                    software_row(ui, "PixInsight", guide.pixinsight, theme);
                    software_row(ui, "Siril", guide.siril, theme);
                    software_row(ui, "PS / GIMP", guide.photoshop_gimp, theme);
                    software_row(ui, "Other", guide.other_tools, theme);
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("When: {}", guide.when_to_use))
                            .small()
                            .color(theme.text_secondary),
                    );
                    ui.label(
                        RichText::new(format!("Tip: {}", guide.watch_out))
                            .small()
                            .color(theme.warning),
                    );
                });
        });
}

fn software_row(
    ui: &mut egui::Ui,
    name: &str,
    tool: &str,
    theme: ThemeTokens,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("{name}:"))
                .small()
                .strong()
                .color(theme.accent),
        );
        ui.label(RichText::new(tool).small().color(theme.text_primary));
    });
}

pub fn render_diagnostics_section(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let count = app.diagnostics.len();
    let title = format!("Photo Check ({count})");
    let mut jump_to: Option<PipelineStep> = None;
    let mut apply_preset: Option<PresetId> = None;

    egui::CollapsingHeader::new(title)
        .default_open(false)
        .show(ui, |ui| {
            if app.diagnostics.is_empty() {
                ui.label(
                    RichText::new("Checks run automatically once an image loads.")
                        .small()
                        .color(theme.text_muted),
                );
                return;
            }
            for diag in &app.diagnostics {
                let sev_color = match diag.severity {
                    DiagnosticSeverity::Action => theme.danger,
                    DiagnosticSeverity::Warning => theme.warning,
                    DiagnosticSeverity::Info => theme.success,
                };
                egui::Frame::group(ui.style())
                    .fill(theme.bg_card)
                    .stroke(Stroke::new(1.0, theme.border_subtle))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(diag.severity.badge())
                                    .small()
                                    .strong()
                                    .monospace()
                                    .color(sev_color),
                            );
                            ui.label(
                                RichText::new(&diag.title)
                                    .small()
                                    .strong()
                                    .color(theme.text_primary),
                            );
                        });
                        ui.label(
                            RichText::new(&diag.measured)
                                .small()
                                .monospace()
                                .color(theme.text_muted),
                        );
                        ui.label(
                            RichText::new(format!("Why: {}", diag.cause))
                                .small()
                                .color(theme.text_secondary),
                        );
                        ui.label(
                            RichText::new(format!("Fix: {}", diag.fix_action))
                                .small()
                                .color(theme.text_primary),
                        );
                        ui.label(
                            RichText::new(format!("Field tip: {}", diag.capture_tip))
                                .small()
                                .color(theme.accent),
                        );
                        ui.horizontal_wrapped(|ui| {
                            if let Some(pid) = diag.recommended_preset {
                                let label = format!("Apply '{}' Preset", preset_info(pid).short_label);
                                if ui.small_button(label).clicked() {
                                    apply_preset = Some(pid);
                                }
                            }
                            if let Some(step) = diag.fix_step
                                && step != app.active_step
                                && ui
                                    .small_button(format!(
                                        "Open Step {} ({}) →",
                                        step.number(),
                                        step.short_name()
                                    ))
                                    .clicked()
                            {
                                jump_to = Some(step);
                            }
                        });
                    });
                ui.add_space(3.0);
            }
        });

    if let Some(pid) = apply_preset {
        app.workspace_mode = WorkspaceMode::Studio;
        app.mobile_tab = MobileTab::View;
        app.apply_preset(pid);
        if let Some(step) = jump_to {
            app.set_editor_mode(EditorExperience::Advanced, false);
            app.select_step(step);
        }
    } else if let Some(step) = jump_to {
        app.workspace_mode = WorkspaceMode::Studio;
        app.mobile_tab = MobileTab::View;
        app.set_editor_mode(EditorExperience::Advanced, false);
        app.select_step(step);
    }
}

fn render_upcoming_step_card(app: &AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.label(
            RichText::new(format!(
                "Step {} ({}) is coming next in the multi-frame stacking update.",
                app.active_step.number(),
                app.active_step.name()
            ))
            .small()
            .color(theme.warning),
        );
    });
}

fn render_exposure_metadata(app: &mut AstroStudioApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    let theme = app.theme();
    ui.label(
        RichText::new("FILE & MEMORY")
            .small()
            .strong()
            .color(theme.text_secondary),
    );
    ui.add_space(4.0);

    let Some(full) = &app.full_image else {
        ui.label("No image loaded.");
        return;
    };

    let proxy_dims = app
        .proxy_dag
        .as_ref()
        .map(|d| format!("{} x {}", d.source().width, d.source().height))
        .unwrap_or_else(|| "-".to_owned());
    let proxy_mb = app
        .proxy_dag
        .as_ref()
        .map(|d| d.source().memory_bytes() as f64 / (1024.0 * 1024.0))
        .unwrap_or(0.0);
    let full_mb = full.memory_bytes() as f64 / (1024.0 * 1024.0);

    ui.label(RichText::new(&full.metadata.name).strong());
    ui.label(
        RichText::new(format!(
            "Source: {} ({})",
            full.metadata.bit_depth_label,
            full.color_space.label()
        ))
        .small(),
    );
    ui.label(
        RichText::new(format!(
            "Full Res: {} x {} ({full_mb:.1} MB planar f32)",
            full.width, full.height
        ))
        .small()
        .monospace(),
    );
    ui.label(
        RichText::new(format!("GPU Proxy: {proxy_dims} ({proxy_mb:.1} MB)"))
            .small()
            .monospace(),
    );

    let mut bayer_to_apply: Option<BayerPattern> = None;
    if app.raw_mono_bayer.is_some() {
        ui.add_space(4.0);
        let mut next_bayer = app.selected_bayer;
        egui::ComboBox::from_label("Bayer CFA")
            .selected_text(next_bayer.label())
            .show_ui(ui, |ui| {
                for pattern in BayerPattern::ALL {
                    ui.selectable_value(&mut next_bayer, pattern, pattern.label());
                }
            });
        if next_bayer != app.selected_bayer {
            bayer_to_apply = Some(next_bayer);
        }
    }

    if !full.metadata.fits_headers.is_empty() {
        ui.add_space(4.0);
        egui::CollapsingHeader::new("FITS / Sensor Metadata")
            .default_open(false)
            .show(ui, |ui| {
                for (k, v) in &full.metadata.fits_headers {
                    ui.label(
                        RichText::new(format!("{k:<8} = {v}"))
                            .small()
                            .monospace()
                            .color(theme.text_secondary),
                    );
                }
            });
    }

    ui.add_space(4.0);
    egui::CollapsingHeader::new("Formats & Guides")
        .default_open(false)
        .show(ui, |ui| {
            for info in astro_io::FORMAT_CATALOG {
                ui.label(
                    RichText::new(format!("{} — {}", info.label, info.notes))
                        .small()
                        .color(theme.text_secondary),
                );
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Common Issues ↗").clicked() {
                    crate::top_bar::navigate_to_path("/learn#troubleshoot");
                }
                if ui.small_button("Filters ↗").clicked() {
                    crate::top_bar::navigate_to_path("/learn#filters");
                }
                if ui.small_button("Practice Files ↗").clicked() {
                    crate::top_bar::navigate_to_path("/learn#datasets");
                }
                if ui.small_button("Sky Tools ↗").clicked() {
                    crate::top_bar::navigate_to_path("/learn#resources");
                }
            });
        });

    if let Some(pattern) = bayer_to_apply {
        app.apply_bayer_change(pattern, ctx);
    }
}
