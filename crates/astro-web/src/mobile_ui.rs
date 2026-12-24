use astro_core::PipelineStep;
use egui::RichText;

use crate::beginner_ui::{render_beginner_mobile_adjust, render_beginner_mobile_presets};
use crate::export::render_export_menu;
use crate::file_dialog::trigger_open_file_dialog;
use crate::inspector::{
    render_diagnostics_section, render_software_equivalents, render_step_controls,
};
use crate::state::{
    AstroStudioApp, CompareReference, EditorExperience, MobileTab, PipelineViewMode, WorkspaceMode,
};
use crate::theme::ThemePreset;
use crate::top_bar::navigate_home;
use crate::ui_common::{render_sample_picker_combo, render_step_list_rows};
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
            crate::gallery::render_journey_grid(app, ui);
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

                render_sample_picker_combo(app, ui, &ctx, "mobile_sample_picker", 96.0, true);

                let upload_btn = egui::Button::new(
                    RichText::new("Open").small().strong().color(theme.text_primary),
                )
                .fill(theme.bg_card)
                .stroke(egui::Stroke::new(1.0, theme.border_copper));
                let upload_resp = ui.add(upload_btn);
                app.ui_probe.record_rect("mobile_upload_btn", upload_resp.rect);
                if upload_resp.clicked() {
                    let load_id = app.next_file_load_id();
                    let tx = app.file_tx.clone();
                    trigger_open_file_dialog(load_id, tx, ctx.clone());
                }

                if app.available_saved_recipe.is_some()
                    && ui
                        .add_enabled(
                            !app.is_pipeline_busy(),
                            egui::Button::new(RichText::new("Restore").color(theme.success)).small(),
                        )
                        .clicked()
                {
                    app.restore_saved_recipe();
                    app.upload_banner = None;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    render_export_menu(app, ui, &ctx);
                    if !app.pending_thumbnails.is_empty() {
                        let done = PipelineStep::ACTIVE_CURRENT
                            .len()
                            .saturating_sub(app.pending_thumbnails.len());
                        ui.label(
                            RichText::new(format!("{done}/{}", PipelineStep::ACTIVE_CURRENT.len()))
                                .small()
                                .monospace()
                                .color(theme.info_amber),
                        );
                    }
                });
            });
        });
}

fn render_mobile_step_bar(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let busy = app.is_pipeline_busy();

    egui::Panel::top("mobile_step_bar")
        .exact_size(36.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.horizontal_centered(|ui| {
                let steps = &PipelineStep::ACTIVE_CURRENT;
                let idx = steps.iter().position(|&s| s == app.active_step).unwrap_or(0);

                let prev_resp = ui.add_enabled(
                    !busy,
                    egui::Button::new(RichText::new("‹").strong())
                        .min_size(egui::Vec2::new(28.0, 26.0)),
                );
                app.ui_probe.record_rect("mobile_prev", prev_resp.rect);
                if prev_resp.clicked() {
                    let prev = steps[(idx + steps.len() - 1) % steps.len()];
                    app.select_step(prev);
                }

                let stage_text = if app.editor_mode == EditorExperience::Beginner {
                    app.active_preset
                        .map(|p| format!("Guided · {}", astro_core::preset_info(p).short_label))
                        .unwrap_or_else(|| "Guided · Custom".to_owned())
                } else {
                    format!(
                        "{:02} · {}",
                        app.active_step.number(),
                        app.active_step.short_name(),
                    )
                };
                let adjust_open = app.mobile_tab == MobileTab::Adjust;
                let stage_resp = ui.selectable_label(
                    adjust_open,
                    RichText::new(stage_text).strong().color(theme.info_amber),
                );
                app.ui_probe.record_rect("mobile_stage_btn", stage_resp.rect);
                if stage_resp.clicked() {
                    app.mobile_tab = if adjust_open {
                        MobileTab::View
                    } else {
                        MobileTab::Adjust
                    };
                }

                if app.editor_mode == EditorExperience::Advanced
                    && app.params.step_enabled_mut(app.active_step).is_some()
                {
                    let on = app.params.is_step_enabled(app.active_step);
                    let toggle_btn = egui::Button::new(
                        RichText::new(if on { "ON" } else { "OFF" })
                            .small()
                            .strong()
                            .monospace()
                            .color(if on { theme.text_primary } else { theme.text_muted }),
                    )
                    .fill(if on { theme.accent_fill } else { theme.bg_card })
                    .stroke(egui::Stroke::new(
                        1.0,
                        if on { theme.border_active } else { theme.border_subtle },
                    ))
                    .min_size(egui::Vec2::new(36.0, 22.0));
                    let toggle_resp = ui.add_enabled(!busy, toggle_btn);
                    app.ui_probe
                        .record_rect("mobile_step_toggle", toggle_resp.rect);
                    if toggle_resp.clicked() {
                        app.toggle_step_enabled(app.active_step);
                    }
                }

                let next_resp = ui.add_enabled(
                    !busy,
                    egui::Button::new(RichText::new("›").strong())
                        .min_size(egui::Vec2::new(28.0, 26.0)),
                );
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
                    let stf_resp = ui
                        .add_enabled_ui(!busy, |ui| {
                            ui.selectable_label(app.params.stf.enabled, "STF")
                        })
                        .inner;
                    app.ui_probe.record_rect("mobile_stf", stf_resp.rect);
                    if stf_resp.clicked() {
                        app.toggle_step_enabled(PipelineStep::AutoStretch);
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
                    .min_size(egui::Vec2::new(btn_w, 40.0))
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
        MobileTab::Compare => 220.0,
        _ => (screen_h * 0.42).clamp(230.0, 344.0),
    };

    egui::Panel::bottom("mobile_drawer")
        .exact_size(drawer_h)
        .show(ui, |ui| {
            ui.add_space(4.0);
            let mut action: Option<u8> = None;
            let mut next_mode: Option<EditorExperience> = None;
            let busy = app.is_pipeline_busy();
            ui.horizontal(|ui| {
                if matches!(app.mobile_tab, MobileTab::Steps | MobileTab::Adjust) {
                    ui.add_enabled_ui(!busy, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (mode, label, probe_key) in [
                            (EditorExperience::Beginner, "Beginner", "mobile_mode_beginner"),
                            (EditorExperience::Advanced, "Advanced", "mobile_mode_advanced"),
                        ] {
                            let active = app.editor_mode == mode;
                            let (fill, txt, stroke) = if active {
                                (theme.primary_cta, theme.primary_cta_text, theme.primary_cta)
                            } else {
                                (theme.bg_card, theme.text_secondary, theme.border_subtle)
                            };
                            let pill = egui::Button::new(
                                RichText::new(label).small().strong().color(txt),
                            )
                            .fill(fill)
                            .stroke(egui::Stroke::new(1.0, stroke))
                            .min_size(egui::Vec2::new(66.0, 20.0));
                            let resp = ui.add(pill);
                            app.ui_probe.record_rect(probe_key, resp.rect);
                            if resp.clicked() && !active {
                                next_mode = Some(mode);
                            }
                        }
                    });
                } else {
                    ui.label(
                        RichText::new("COMPARE & HISTORY")
                            .small()
                            .strong()
                            .color(theme.info_amber),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let close_resp = ui.small_button("Close ✕");
                    app.ui_probe.record_rect("mobile_drawer_close", close_resp.rect);
                    if close_resp.clicked() {
                        app.mobile_tab = MobileTab::View;
                    }
                    if app.editor_mode == EditorExperience::Advanced {
                        ui.add_enabled_ui(!busy, |ui| {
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
                    }
                });
            });
            if let Some(m) = next_mode {
                app.set_editor_mode(m, true);
            }
            match action {
                Some(0) => app.solo_active_step(),
                Some(1) => app.enable_all_steps(),
                Some(2) => app.disable_all_steps(),
                _ => {}
            }
            ui.separator();

            egui::ScrollArea::vertical()
                .id_salt((
                    "mobile_drawer_scroll",
                    app.mobile_tab as u8,
                    app.editor_mode.slug(),
                    app.active_step.number(),
                ))
                .auto_shrink([false, false])
                .show(ui, |ui| match app.mobile_tab {
                    MobileTab::Steps => {
                        if app.editor_mode == EditorExperience::Beginner {
                            ui.add_enabled_ui(!busy, |ui| {
                                render_beginner_mobile_presets(app, ui);
                            });
                        } else {
                            render_mobile_presets_strip(app, ui);
                            ui.add_space(4.0);
                            ui.add_enabled_ui(!busy, |ui| {
                                render_step_list_rows(app, ui, true);
                            });
                        }
                    }
                    MobileTab::Adjust => {
                        if app.editor_mode == EditorExperience::Beginner {
                            ui.add_enabled_ui(!busy, |ui| {
                                render_beginner_mobile_adjust(app, ui);
                            });
                        } else {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "Step {}: {}",
                                        app.active_step.number(),
                                        app.active_step.name(),
                                    ))
                                    .small()
                                    .strong()
                                    .color(theme.text_primary),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.add_space(12.0);
                                    let lbl = match app.view_mode {
                                        PipelineViewMode::UpToSelected => "Through Step",
                                        PipelineViewMode::FinalOutput => "Final Output",
                                    };
                                    if ui
                                        .add_enabled_ui(!busy, |ui| {
                                            ui.selectable_label(app.view_mode == PipelineViewMode::FinalOutput, lbl)
                                        })
                                        .inner
                                        .clicked()
                                    {
                                        app.view_mode = match app.view_mode {
                                            PipelineViewMode::UpToSelected => PipelineViewMode::FinalOutput,
                                            PipelineViewMode::FinalOutput => PipelineViewMode::UpToSelected,
                                        };
                                        app.enqueue_or_sync_active_stage(false, 255);
                                    }
                                });
                            });
                            render_step_controls(app, ui, &ctx);
                            ui.add_space(6.0);
                            render_software_equivalents(app, ui);
                            ui.add_space(4.0);
                            render_diagnostics_section(app, ui);
                        }
                    }
                    MobileTab::Compare => render_mobile_compare_drawer(app, ui, &ctx),
                    _ => {}
                });
        });
}

fn render_mobile_presets_strip(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let busy = app.is_pipeline_busy();
    let mut picked = None;
    let mut apply_auto_match = false;
    let mut resync_all = false;
    let rec_id = app.recommended_preset.as_ref().map(|r| r.preset);
    let has_active_edits = !app.params.enabled_processing_steps().is_empty();

    ui.add_enabled_ui(!busy, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::new(4.0, 4.0);
            ui.label(RichText::new("Presets:").small().color(theme.text_secondary));

            let am_btn = egui::Button::new(
                RichText::new("★ Auto Match")
                    .small()
                    .strong()
                    .color(theme.accent),
            )
            .fill(theme.bg_card)
            .stroke(egui::Stroke::new(1.0, theme.border_active));
            let am_resp = ui.add(am_btn);
            app.ui_probe
                .record_rect("mobile_preset_auto_match", am_resp.rect);
            if am_resp.clicked() {
                apply_auto_match = true;
            }

            for p in astro_core::PRESETS {
                let selected = app.active_preset == Some(p.id);
                let lbl = if rec_id == Some(p.id) {
                    format!("{} ★", p.short_label)
                } else {
                    p.short_label.to_owned()
                };
                let resp = ui.selectable_label(selected, RichText::new(lbl).small());
                app.ui_probe
                    .record_rect(format!("mobile_preset_{}", p.slug), resp.rect);
                if resp.clicked() {
                    picked = Some(p.id);
                }
            }

            if has_active_edits {
                let all_resp = ui.small_button("↻ Auto All");
                app.ui_probe
                    .record_rect("mobile_resync_auto", all_resp.rect);
                if all_resp.clicked() {
                    resync_all = true;
                }
            }
        });
    });

    if apply_auto_match {
        app.apply_recommended_preset();
    } else if resync_all {
        app.auto_tune_all_enabled_steps();
    } else if let Some(id) = picked {
        app.apply_preset(id);
    }
}

fn render_mobile_compare_drawer(
    app: &mut AstroStudioApp,
    ui: &mut egui::Ui,
    ctx: &egui::Context,
) {
    let theme = app.theme();
    let busy = app.is_pipeline_busy();
    let mut refresh = false;
    let mut stf_only = false;

    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(!busy && app.history.can_undo(), egui::Button::new("↺ Undo"))
            .clicked()
        {
            app.undo();
        }
        if ui
            .add_enabled(!busy && app.history.can_redo(), egui::Button::new("↻ Redo"))
            .clicked()
        {
            app.redo();
        }
        if ui
            .selectable_label(app.compare.wipe_enabled, "Split Wipe")
            .clicked()
        {
            app.toggle_wipe();
        }
        let sbs_resp = ui.selectable_label(app.compare.side_by_side, "Side-by-Side");
        app.ui_probe.record_rect("mobile_sbs_btn", sbs_resp.rect);
        if sbs_resp.clicked() {
            app.toggle_side_by_side();
        }
        if ui
            .selectable_label(app.params.stf.enabled, "Auto STF")
            .clicked()
        {
            app.toggle_step_enabled(PipelineStep::AutoStretch);
        }
        if ui
            .selectable_label(app.params.stf.linked, "Linked RGB")
            .clicked()
        {
            app.params.stf.linked = !app.params.stf.linked;
            stf_only = true;
        }
        if ui
            .selectable_label(app.compare.blink_before, "Original")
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
        if ui.selectable_label(app.tour_playing, "Tour").clicked() {
            app.tour_playing = !app.tour_playing;
            app.tour_last_tick = ui.ctx().input(|i| i.time);
        }
    });

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Before:").small().color(theme.text_secondary));
        ui.add_enabled_ui(!busy, |ui| {
            if ui
                .selectable_label(app.compare_ref == CompareReference::Original, "Original Raw")
                .clicked()
            {
                app.compare_ref = CompareReference::Original;
                refresh = true;
            }
            if ui
                .selectable_label(app.compare_ref == CompareReference::PreviousStep, "Previous Step")
                .clicked()
            {
                app.compare_ref = CompareReference::PreviousStep;
                refresh = true;
            }
        });
    });

    if app.compare.wipe_enabled {
        ui.add_space(4.0);
        ui.add(
            egui::Slider::new(&mut app.compare.wipe_x_uv, 0.05..=0.95)
                .text("Before / After Split")
                .fixed_decimals(2)
                .clamping(egui::SliderClamping::Edits),
        );
    }

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Channel:").small().color(theme.text_secondary));
        for mode in astro_gpu::ChannelViewMode::ALL {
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

    if stf_only {
        app.refresh_stf_only();
        app.mark_thumbnails_dirty_from(1);
    }
    if refresh {
        app.enqueue_or_sync_active_stage(false, 255);
    }
}
