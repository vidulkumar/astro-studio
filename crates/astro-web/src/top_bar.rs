use egui::{RichText, Stroke, Vec2};

use crate::export::render_export_menu;
use crate::file_dialog::trigger_open_file_dialog;
use crate::state::{AstroStudioApp, EditorExperience, WorkspaceMode};
use crate::theme::ThemePreset;
use crate::ui_common::render_sample_picker_combo;

pub fn render_top_bar(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let theme = app.theme();

    egui::Panel::top("top_bar")
        .exact_size(44.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.horizontal_centered(|ui| {
                if ui.small_button("← Home").clicked() {
                    navigate_home();
                }

                // Miniature vector aperture mark in warm Nebula Orange & Amber.
                let (mark_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
                let painter = ui.painter_at(mark_rect);
                painter.circle_stroke(mark_rect.center(), 6.5, Stroke::new(1.5, theme.primary_cta));
                painter.circle_filled(mark_rect.center(), 2.2, theme.info_amber);

                ui.label(
                    RichText::new("ASTROPHOTO STUDIO")
                        .strong()
                        .size(13.5)
                        .color(theme.text_primary),
                );
                ui.separator();

                render_sample_picker_combo(app, ui, &ctx, "sample_picker", 136.0, false);

                if let Some(saved_lbl) = &app.recipe_saved_label {
                    ui.label(
                        RichText::new(format!("✓ {saved_lbl}"))
                            .small()
                            .color(theme.success),
                    );
                }

                ui.separator();
                if ui
                    .selectable_label(app.workspace_mode == WorkspaceMode::Studio, "Studio")
                    .clicked()
                {
                    app.workspace_mode = WorkspaceMode::Studio;
                }
                if ui
                    .selectable_label(app.workspace_mode == WorkspaceMode::JourneyGrid, "Journey")
                    .clicked()
                {
                    app.workspace_mode = WorkspaceMode::JourneyGrid;
                }

                ui.separator();
                let mut do_undo = false;
                let mut do_redo = false;
                let mut jump_idx = None;
                let mut do_restore = false;

                let busy = app.is_pipeline_busy();
                let undo_resp = ui
                    .add_enabled(!busy && app.history.can_undo(), egui::Button::new("↺ Undo").small())
                    .on_hover_text("Undo last edit (Ctrl+Z)");
                app.ui_probe.record_rect("top_undo_btn", undo_resp.rect);
                if undo_resp.clicked() {
                    do_undo = true;
                }

                let redo_resp = ui
                    .add_enabled(!busy && app.history.can_redo(), egui::Button::new("↻ Redo").small())
                    .on_hover_text("Redo undone edit (Ctrl+Shift+Z)");
                app.ui_probe.record_rect("top_redo_btn", redo_resp.rect);
                if redo_resp.clicked() {
                    do_redo = true;
                }

                ui.add_enabled_ui(!busy, |ui| {
                    ui.menu_button("History ▾", |ui| {
                        ui.set_min_width(210.0);
                        ui.label(
                            RichText::new(format!("History ({} steps)", app.history.undo_len()))
                                .small()
                                .strong()
                                .color(theme.info_amber),
                        );
                        ui.separator();
                        let entries: Vec<(usize, String)> = app
                            .history
                            .undo_entries()
                            .iter()
                            .enumerate()
                            .rev()
                            .map(|(i, e)| (i, e.label.clone()))
                            .collect();
                        if entries.is_empty() {
                            ui.label(
                                RichText::new("No edits recorded yet.")
                                    .small()
                                    .color(theme.text_muted),
                            );
                        } else {
                            for (idx, lbl) in entries.into_iter().take(12) {
                                if ui.button(format!("Revert: {lbl}")).clicked() {
                                    jump_idx = Some(idx);
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if ui.button("Restore Original (Clean Start)").clicked() {
                                do_restore = true;
                                ui.close();
                            }
                        }
                    });
                });

                if do_undo {
                    app.undo();
                } else if do_redo {
                    app.redo();
                } else if let Some(idx) = jump_idx {
                    app.jump_to_history(idx);
                } else if do_restore {
                    app.restore_original();
                }

                ui.menu_button("Compare ▾", |ui| {
                    ui.set_min_width(195.0);
                    if ui
                        .selectable_label(app.compare.wipe_enabled, "Split Wipe (W)")
                        .clicked()
                    {
                        app.toggle_wipe();
                        ui.close();
                    }
                    if ui
                        .selectable_label(app.compare.side_by_side, "Side-by-Side (S)")
                        .clicked()
                    {
                        app.toggle_side_by_side();
                        ui.close();
                    }
                    if ui
                        .selectable_label(app.compare.blink_before, "Hold Original (\\)")
                        .clicked()
                    {
                        app.compare.blink_before = !app.compare.blink_before;
                        ui.close();
                    }
                    if ui
                        .selectable_label(app.compare.clipping_overlay, "Clipping Warnings (C)")
                        .clicked()
                    {
                        app.compare.clipping_overlay = !app.compare.clipping_overlay;
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .selectable_label(app.params.stf.enabled, "Auto-STF Screen Preview (A)")
                        .clicked()
                    {
                        app.params.stf.enabled = !app.params.stf.enabled;
                        app.refresh_stf_only();
                        app.mark_thumbnails_dirty_from(1);
                        ui.close();
                    }
                    if app.editor_mode == EditorExperience::Advanced {
                        ui.menu_button("Channels", |ui| {
                            for mode in astro_gpu::ChannelViewMode::ALL {
                                ui.selectable_value(
                                    &mut app.compare.channel_mode,
                                    mode,
                                    mode.label(),
                                );
                            }
                        });
                    }
                    let tour_lbl = if app.tour_playing {
                        "Stop Step Tour"
                    } else {
                        "Play Step Tour"
                    };
                    if ui.selectable_label(app.tour_playing, tour_lbl).clicked() {
                        app.tour_playing = !app.tour_playing;
                        if app.tour_playing {
                            app.workspace_mode = WorkspaceMode::Studio;
                            app.tour_last_tick = ui.ctx().input(|i| i.time);
                        }
                        ui.close();
                    }
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;

                    render_export_menu(app, ui, &ctx);

                    let upload_btn = egui::Button::new(
                        RichText::new("Open Photo")
                            .small()
                            .strong()
                            .color(theme.text_primary),
                    )
                    .fill(theme.bg_card)
                    .stroke(Stroke::new(1.0, theme.border_copper));
                    let upload_resp = ui.add(upload_btn);
                    app.ui_probe.record_rect("top_upload_btn", upload_resp.rect);
                    if upload_resp.clicked() {
                        let load_id = app.next_file_load_id();
                        let tx = app.file_tx.clone();
                        trigger_open_file_dialog(load_id, tx, ctx.clone());
                    }

                    if app.available_saved_recipe.is_some() {
                        let restore_resp = ui.add_enabled(
                            !busy,
                            egui::Button::new(
                                RichText::new("Restore Edits")
                                    .small()
                                    .strong()
                                    .color(theme.success),
                            )
                            .fill(theme.bg_card)
                            .stroke(Stroke::new(1.0, theme.success)),
                        );
                        app.ui_probe
                            .record_rect("top_restore_edits_btn", restore_resp.rect);
                        if restore_resp.clicked() {
                            app.restore_saved_recipe();
                            app.upload_banner = None;
                        }
                    }

                    ui.menu_button("Theme", |ui| {
                        for preset in ThemePreset::ALL {
                            let active = app.theme_preset == preset;
                            if ui.selectable_label(active, preset.label()).clicked() {
                                app.set_theme(preset, &ctx);
                                ui.close();
                            }
                        }
                    });
                });
            });
        });

}

pub fn navigate_home() {
    navigate_to_path("/");
}

pub fn navigate_to_path(path: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window() {
        let _ = window.location().set_href(path);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = path;
}
