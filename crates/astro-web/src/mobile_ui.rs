use astro_core::{PipelineStep, SampleTarget};
use astro_gpu::ChannelViewMode;
use egui::{RichText, Stroke, Vec2};

use crate::export::ExportFormat;
use crate::file_dialog::trigger_open_file_dialog;
use crate::gallery::render_journey_grid;
use crate::inspector::{
    render_diagnostics_section, render_software_equivalents, render_step_controls,
};
use crate::sidebar::step_enable_mut;
use crate::state::{AstroStudioApp, MobileTab, WorkspaceMode};
use crate::theme::ThemePreset;
use crate::top_bar::{compact_filename, navigate_home};
use crate::viewport_panel::render_viewport_panel;

pub fn render_mobile_studio(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    render_mobile_top_bar(app, ui);
    render_mobile_step_bar(app, ui);
    render_mobile_nav_bar(app, ui);

    match app.mobile_tab {
        MobileTab::Steps | MobileTab::Adjust | MobileTab::Compare => {
            render_mobile_drawer(app, ui);
            render_viewport_panel(app, ui);
        }
        MobileTab::Journey => {
            render_journey_grid(app, ui);
        }
        MobileTab::View => {
            render_viewport_panel(app, ui);
        }
    }
}

fn render_mobile_top_bar(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let theme = app.theme();

    egui::Panel::top("mobile_top_bar")
        .exact_size(40.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.horizontal_centered(|ui| {
                if ui.small_button("← Home").clicked() {
                    navigate_home();
                }

                let mut chosen_sample: Option<SampleTarget> = None;
                let doc_label = if app.is_custom_upload {
                    app.full_image
                        .as_ref()
                        .map(|img| compact_filename(&img.metadata.name, 12))
                        .unwrap_or_else(|| "Custom".to_owned())
                } else if let Some(s) = app.selected_sample {
                    match s {
                        SampleTarget::RhoOphiuchi => "Rho Oph".to_owned(),
                        SampleTarget::OrionM42 => "M42 Orion".to_owned(),
                        SampleTarget::AndromedaM31 => "M31 Gal".to_owned(),
                    }
                } else {
                    "Samples".to_owned()
                };
                egui::ComboBox::from_id_salt("mobile_sample_picker")
                    .selected_text(doc_label)
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        for t in SampleTarget::ALL {
                            let selected = !app.is_custom_upload && app.selected_sample == Some(t);
                            if ui.selectable_label(selected, t.label()).clicked() {
                                chosen_sample = Some(t);
                            }
                        }
                    });
                if let Some(target) = chosen_sample {
                    app.load_sample_target(target, &ctx);
                }

                let upload_btn = egui::Button::new(
                    RichText::new("Upload").small().strong().color(theme.text_primary),
                )
                .fill(theme.accent_fill)
                .stroke(Stroke::new(1.0, theme.border_active));
                let upload_resp = ui.add(upload_btn);
                app.ui_probe.record_rect("mobile_upload_btn", upload_resp.rect);
                if upload_resp.clicked() {
                    trigger_open_file_dialog(app.file_tx.clone(), ctx.clone());
                }

                ui.menu_button("Export", |ui| {
                    if ui.button("16-bit TIFF").clicked() {
                        app.export_current_full_res(ExportFormat::Tiff16, &ctx);
                        ui.close();
                    }
                    if ui.button("16-bit PNG").clicked() {
                        app.export_current_full_res(ExportFormat::Png16, &ctx);
                        ui.close();
                    }
                    if ui.button("32-bit Float XISF").clicked() {
                        app.export_current_full_res(ExportFormat::Xisf32, &ctx);
                        ui.close();
                    }
                    if ui.button("8-bit JPEG").clicked() {
                        app.export_current_full_res(ExportFormat::Jpeg8, &ctx);
                        ui.close();
                    }
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !app.pending_thumbnails.is_empty() {
                        let done = PipelineStep::ACTIVE_CURRENT
                            .len()
                            .saturating_sub(app.pending_thumbnails.len());
                        ui.label(
                            RichText::new(format!(
                                "{}/{}",
                                done,
                                PipelineStep::ACTIVE_CURRENT.len()
                            ))
                            .small()
                            .monospace()
                            .color(theme.accent),
                        );
                    }
                });
            });
        });
}

fn render_mobile_step_bar(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();

    egui::Panel::top("mobile_step_bar")
        .exact_size(36.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.horizontal_centered(|ui| {
                let steps = &PipelineStep::ACTIVE_CURRENT;
                let idx = steps.iter().position(|&s| s == app.active_step).unwrap_or(0);

                let prev_resp = ui.add(egui::Button::new("◀").min_size(Vec2::new(32.0, 26.0)));
                app.ui_probe.record_rect("mobile_prev", prev_resp.rect);
                if prev_resp.clicked() {
                    let prev = steps[(idx + steps.len() - 1) % steps.len()];
                    app.select_step(prev);
                }

                let stage_text = format!(
                    "{:02} · {}",
                    app.active_step.number(),
                    app.active_step.short_name(),
                );
                let adjust_open = app.mobile_tab == MobileTab::Adjust;
                let stage_resp = ui.selectable_label(
                    adjust_open,
                    RichText::new(stage_text).strong().color(theme.accent),
                );
                app.ui_probe.record_rect("mobile_stage_btn", stage_resp.rect);
                if stage_resp.clicked() {
                    app.mobile_tab = if adjust_open {
                        MobileTab::View
                    } else {
                        MobileTab::Adjust
                    };
                }

                let next_resp = ui.add(egui::Button::new("▶").min_size(Vec2::new(32.0, 26.0)));
                app.ui_probe.record_rect("mobile_next", next_resp.rect);
                if next_resp.clicked() {
                    let next = steps[(idx + 1) % steps.len()];
                    app.select_step(next);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let fit_resp = ui.small_button("Fit");
                    app.ui_probe.record_rect("mobile_fit", fit_resp.rect);
                    if fit_resp.clicked() {
                        app.viewport
                            .fit_to_viewport(app.last_canvas_px, app.active_dims);
                    }
                    let stf_resp = ui.selectable_label(app.params.stf.enabled, "STF");
                    app.ui_probe.record_rect("mobile_stf", stf_resp.rect);
                    if stf_resp.clicked() {
                        app.params.stf.enabled = !app.params.stf.enabled;
                        app.refresh_active_stage(true);
                    }
                });
            });
        });
}

fn render_mobile_nav_bar(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();

    egui::Panel::bottom("mobile_nav_bar")
        .exact_size(54.0)
        .show(ui, |ui| {
            let tabs = [
                (MobileTab::View, "Canvas"),
                (MobileTab::Steps, "Steps"),
                (MobileTab::Adjust, "Adjust"),
                (MobileTab::Compare, "Compare"),
                (MobileTab::Journey, "Journey"),
            ];
            let btn_w = ((ui.available_width() - 24.0) / 5.0).max(58.0);
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (tab, label) in tabs {
                    let selected = app.mobile_tab == tab;
                    let text_color = if selected {
                        theme.accent
                    } else {
                        theme.text_primary
                    };
                    let btn = egui::Button::new(
                        RichText::new(label).small().strong().color(text_color),
                    )
                    .min_size(Vec2::new(btn_w, 40.0))
                    .selected(selected);
                    let tab_resp = ui.add(btn);
                    let probe_key = match tab {
                        MobileTab::View => "mobile_tab_view",
                        MobileTab::Steps => "mobile_tab_steps",
                        MobileTab::Adjust => "mobile_tab_adjust",
                        MobileTab::Compare => "mobile_tab_compare",
                        MobileTab::Journey => "mobile_tab_journey",
                    };
                    app.ui_probe.record_rect(probe_key, tab_resp.rect);
                    if tab_resp.clicked() {
                        app.mobile_tab = if selected && tab != MobileTab::View {
                            MobileTab::View
                        } else {
                            tab
                        };
                        app.workspace_mode = if app.mobile_tab == MobileTab::Journey {
                            WorkspaceMode::JourneyGrid
                        } else {
                            WorkspaceMode::Studio
                        };
                    }
                }
            });
        });
}

fn render_mobile_drawer(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let theme = app.theme();
    let screen_h = ctx.content_rect().height();
    let drawer_h = match app.mobile_tab {
        MobileTab::Compare => 210.0,
        _ => (screen_h * 0.41).clamp(230.0, 340.0),
    };

    egui::Panel::bottom("mobile_drawer")
        .exact_size(drawer_h)
        .show(ui, |ui| {
            ui.add_space(4.0);
            let mut action: Option<u8> = None;
            ui.horizontal(|ui| {
                let heading = match app.mobile_tab {
                    MobileTab::Steps => "STEPS",
                    MobileTab::Adjust => "ADJUST",
                    MobileTab::Compare => "COMPARE & THEME",
                    _ => "",
                };
                ui.label(
                    RichText::new(heading)
                        .small()
                        .strong()
                        .color(theme.accent),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let close_resp = ui.small_button("Close ✕");
                    app.ui_probe.record_rect("mobile_drawer_close", close_resp.rect);
                    if close_resp.clicked() {
                        app.mobile_tab = MobileTab::View;
                    }
                    if app.mobile_tab == MobileTab::Steps {
                        let off_resp = ui.small_button("Off");
                        app.ui_probe.record_rect("mobile_all_off", off_resp.rect);
                        if off_resp.clicked() {
                            action = Some(2);
                        }
                    }
                    if matches!(app.mobile_tab, MobileTab::Steps | MobileTab::Adjust) {
                        let all_resp = ui.small_button("All");
                        app.ui_probe.record_rect("mobile_all_on", all_resp.rect);
                        if all_resp.clicked() {
                            action = Some(1);
                        }
                        let solo_resp = ui.small_button("Solo");
                        app.ui_probe.record_rect("mobile_solo", solo_resp.rect);
                        if solo_resp.clicked() {
                            action = Some(0);
                        }
                    }
                });
            });
            match action {
                Some(0) => app.solo_active_step(),
                Some(1) => app.enable_all_steps(),
                Some(2) => app.disable_all_steps(),
                _ => {}
            }
            ui.separator();

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| match app.mobile_tab {
                    MobileTab::Steps => render_mobile_steps_list(app, ui),
                    MobileTab::Adjust => {
                        ui.label(
                            RichText::new(format!(
                                "Step {}: {} — {}",
                                app.active_step.number(),
                                app.active_step.name(),
                                app.active_step.color_space().label()
                            ))
                            .small()
                            .strong()
                            .color(theme.text_primary),
                        );
                        ui.add_space(4.0);
                        render_step_controls(app, ui, &ctx);
                        ui.add_space(6.0);
                        render_software_equivalents(app, ui);
                        ui.add_space(4.0);
                        render_diagnostics_section(app, ui);
                    }
                    MobileTab::Compare => render_mobile_compare_drawer(app, ui, &ctx),
                    _ => {}
                });
        });
}

fn render_mobile_steps_list(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let mut clicked_step = None;
    let mut dirty = false;

    for step in PipelineStep::ALL {
        let selected = app.active_step == step;
        let active = step.is_active_current();
        let metric = app
            .stage_metrics
            .iter()
            .find(|m| m.step == step)
            .map(|m| m.badge.as_str())
            .unwrap_or("");

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{:02}", step.number()))
                    .small()
                    .monospace()
                    .color(if selected { theme.accent } else { theme.text_muted }),
            );
            let label = if active {
                step.name().to_owned()
            } else {
                format!("{} (soon)", step.name())
            };
            let label_resp = ui.selectable_label(
                selected,
                RichText::new(label).color(if active {
                    theme.text_primary
                } else {
                    theme.text_muted
                }),
            );
            app.ui_probe
                .record_rect(format!("mobile_step_{}", step.number()), label_resp.rect);
            if label_resp.clicked() {
                clicked_step = Some(step);
            }

            if !metric.is_empty() {
                ui.label(RichText::new(metric).small().monospace().color(theme.accent));
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Leave clearance for the vertical ScrollArea bar so mobile touch taps never hit the scrollbar.
                ui.add_space(14.0);
                if let Some(flag) = step_enable_mut(&mut app.params, step) {
                    let chk_resp = ui.checkbox(flag, "");
                    app.ui_probe.record_rect(
                        format!("mobile_chk_{}", step.number()),
                        chk_resp.rect,
                    );
                    if chk_resp.changed() {
                        dirty = true;
                    }
                }
            });
        });
    }

    if let Some(step) = clicked_step {
        app.select_step(step);
    } else if dirty {
        app.refresh_active_stage(true);
    }
}

fn render_mobile_compare_drawer(
    app: &mut AstroStudioApp,
    ui: &mut egui::Ui,
    ctx: &egui::Context,
) {
    let theme = app.theme();
    let mut refresh = false;

    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(app.params.stf.enabled, "Auto STF (A)")
            .clicked()
        {
            app.params.stf.enabled = !app.params.stf.enabled;
            refresh = true;
        }
        if ui
            .selectable_label(app.params.stf.linked, "Linked RGB (L)")
            .clicked()
        {
            app.params.stf.linked = !app.params.stf.linked;
            refresh = true;
        }
        if ui
            .selectable_label(app.compare.wipe_enabled, "Split Wipe (W)")
            .clicked()
        {
            app.compare.wipe_enabled = !app.compare.wipe_enabled;
        }
        if ui
            .selectable_label(app.compare.blink_before, "Blink Step 1")
            .clicked()
        {
            app.compare.blink_before = !app.compare.blink_before;
        }
        if ui
            .selectable_label(app.compare.clipping_overlay, "Clip Mask")
            .clicked()
        {
            app.compare.clipping_overlay = !app.compare.clipping_overlay;
        }
        if ui.button("1:1 Zoom").clicked() {
            app.viewport.zoom = 1.0;
            app.viewport.pan = [0.0, 0.0];
        }
        if ui.button("Fit").clicked() {
            app.viewport
                .fit_to_viewport(app.last_canvas_px, app.active_dims);
        }
        if ui
            .selectable_label(app.tour_playing, "Tour")
            .clicked()
        {
            app.tour_playing = !app.tour_playing;
            app.tour_last_tick = ui.ctx().input(|i| i.time);
        }
    });

    if app.compare.wipe_enabled {
        ui.add_space(4.0);
        ui.add(
            egui::Slider::new(&mut app.compare.wipe_x_uv, 0.05..=0.95)
                .text("Before / After Split")
                .fixed_decimals(2),
        );
    }

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Channel:").small().color(theme.text_secondary));
        for mode in ChannelViewMode::ALL {
            ui.selectable_value(&mut app.compare.channel_mode, mode, mode.label());
        }
    });

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Theme:").small().color(theme.text_secondary));
        for preset in ThemePreset::ALL {
            if ui
                .selectable_label(app.theme_preset == preset, preset.label())
                .clicked()
            {
                app.set_theme(preset, ctx);
            }
        }
    });

    if refresh {
        app.refresh_active_stage(true);
    }
}
