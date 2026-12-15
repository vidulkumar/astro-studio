use astro_core::SampleTarget;
use astro_gpu::ChannelViewMode;
use egui::{RichText, Stroke};

use crate::export::ExportFormat;
use crate::file_dialog::trigger_open_file_dialog;
use crate::state::{AstroStudioApp, WorkspaceMode};
use crate::theme::ThemePreset;

pub fn render_top_bar(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let theme = app.theme();

    egui::Panel::top("top_bar")
        .exact_size(42.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.horizontal_centered(|ui| {
                if ui.small_button("← Home").clicked() {
                    navigate_home();
                }
                ui.label(
                    RichText::new("ASTRO STUDIO")
                        .strong()
                        .size(13.5)
                        .color(theme.text_primary),
                );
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
                let mut chosen_sample: Option<SampleTarget> = None;
                let doc_label = if app.is_custom_upload {
                    app.full_image
                        .as_ref()
                        .map(|img| compact_filename(&img.metadata.name, 18))
                        .unwrap_or_else(|| "Custom Upload".to_owned())
                } else if let Some(t) = app.selected_sample {
                    t.label().to_owned()
                } else {
                    "Samples…".to_owned()
                };
                egui::ComboBox::from_id_salt("sample_picker")
                    .selected_text(doc_label)
                    .width(122.0)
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
                    RichText::new("Upload Image")
                        .strong()
                        .color(theme.text_primary),
                )
                .fill(theme.accent_fill)
                .stroke(Stroke::new(1.0, theme.border_active));
                let upload_resp = ui.add(upload_btn);
                app.ui_probe.record_rect("top_upload_btn", upload_resp.rect);
                if upload_resp.clicked() {
                    trigger_open_file_dialog(app.file_tx.clone(), ctx.clone());
                }

                ui.menu_button("Export", |ui| {
                    if ui.button("16-bit TIFF (Full Res)").clicked() {
                        app.export_current_full_res(ExportFormat::Tiff16, &ctx);
                        ui.close();
                    }
                    if ui.button("16-bit PNG (Full Res)").clicked() {
                        app.export_current_full_res(ExportFormat::Png16, &ctx);
                        ui.close();
                    }
                    if ui.button("32-bit Float XISF").clicked() {
                        app.export_current_full_res(ExportFormat::Xisf32, &ctx);
                        ui.close();
                    }
                    if ui.button("8-bit JPEG (95%)").clicked() {
                        app.export_current_full_res(ExportFormat::Jpeg8, &ctx);
                        ui.close();
                    }
                });

                ui.separator();
                if ui.button("Fit").clicked() {
                    app.viewport
                        .fit_to_viewport(app.last_canvas_px, app.active_dims);
                }
                if ui.button("1:1").clicked() {
                    app.viewport.zoom = 1.0;
                    app.viewport.pan = [0.0, 0.0];
                }
                ui.label(
                    RichText::new(format!("{:.0}%", app.viewport.zoom * 100.0))
                        .monospace()
                        .small()
                        .color(theme.text_secondary),
                );

                ui.separator();
                let stf_label = if app.params.stf.enabled { "STF" } else { "STF OFF" };
                if ui.selectable_label(app.params.stf.enabled, stf_label).clicked() {
                    app.params.stf.enabled = !app.params.stf.enabled;
                    app.refresh_active_stage(true);
                }
                if ui.selectable_label(app.compare.wipe_enabled, "Wipe").clicked() {
                    app.compare.wipe_enabled = !app.compare.wipe_enabled;
                }
                if ui.selectable_label(app.compare.blink_before, "Blink").clicked() {
                    app.compare.blink_before = !app.compare.blink_before;
                }
                if ui.selectable_label(app.compare.clipping_overlay, "Clip").clicked() {
                    app.compare.clipping_overlay = !app.compare.clipping_overlay;
                }

                egui::ComboBox::from_id_salt("chan_mode")
                    .selected_text(app.compare.channel_mode.label())
                    .width(60.0)
                    .show_ui(ui, |ui| {
                        for mode in ChannelViewMode::ALL {
                            ui.selectable_value(&mut app.compare.channel_mode, mode, mode.label());
                        }
                    });

                let tour_label = if app.tour_playing { "Stop" } else { "Tour" };
                if ui.selectable_label(app.tour_playing, tour_label).clicked() {
                    app.tour_playing = !app.tour_playing;
                    if app.tour_playing {
                        app.workspace_mode = WorkspaceMode::Studio;
                        app.tour_last_tick = ui.ctx().input(|i| i.time);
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

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let opfs_mb = app.opfs.total_bytes as f64 / (1024.0 * 1024.0);
                    ui.label(
                        RichText::new(format!("Cache {opfs_mb:.1} MB"))
                            .small()
                            .color(theme.text_muted),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(&app.gpu_backend_label)
                            .small()
                            .color(theme.text_muted),
                    );
                });
            });
        });
}

pub fn compact_filename(name: &str, max_chars: usize) -> String {
    let count = name.chars().count();
    if count <= max_chars {
        return name.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let prefix: String = name.chars().take(keep).collect();
    format!("{prefix}…")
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
