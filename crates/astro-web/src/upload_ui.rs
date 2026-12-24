//! Upload-First empty dropzone, multi-stage progress bar with `%` + expected/left time (ETA),
//! error recovery card, and background export/thumbnail progress bar.

use egui::{Align2, Color32, Pos2, ProgressBar, Rect, RichText, Stroke, Vec2};

use crate::file_dialog::trigger_open_file_dialog;
use crate::samples::StudioSample;
use crate::state::{AstroStudioApp, EditorExperience, MobileTab, WorkspaceMode};
use crate::upload_job::{UploadError, UploadProgressSnapshot};

pub fn format_eta_secs(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "calculating...".to_owned();
    }
    if secs < 10.0 {
        format!("{secs:.1}s")
    } else if secs < 60.0 {
        format!("{}s", secs.round() as u32)
    } else {
        let total = secs.round() as u32;
        format!("{}m {:02}s", total / 60, total % 60)
    }
}

pub fn render_empty_or_upload_card(app: &mut AstroStudioApp, ui: &mut egui::Ui, rect: Rect) {
    let theme = app.theme();

    if app.upload_job.is_some()
        && let Some(snap) = app.last_upload_snapshot.clone()
    {
        if app.full_image.is_some() {
            render_floating_progress_bar(app, &snap, ui, rect);
        } else {
            render_centered_progress_card(app, &snap, ui, rect);
        }
        return;
    }

    if app.full_image.is_some() {
        render_background_task_pill(app, ui, rect);
        return;
    }

    if let Some(err) = app.upload_error.clone() {
        render_centered_error_card(app, &err, ui, rect);
        return;
    }

    render_upload_first_empty_card(app, ui, rect, theme);
}

fn render_upload_first_empty_card(
    app: &mut AstroStudioApp,
    ui: &egui::Ui,
    rect: Rect,
    theme: crate::theme::ThemeTokens,
) {
    let ctx = ui.ctx();
    let is_compact = rect.width() < 460.0;
    let card_w = (rect.width() - if is_compact { 20.0 } else { 32.0 }).clamp(250.0, 520.0);
    let margin = if is_compact { 14 } else { 20 };
    let mut load_sample: Option<StudioSample> = None;
    let mut trigger_upload = false;

    egui::Area::new(ui.scope_id().with("empty_upload_card_area"))
        .order(egui::Order::Foreground)
        .pivot(Align2::CENTER_CENTER)
        .fixed_pos(rect.center())
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(theme.bg_panel.linear_multiply(0.98))
                .stroke(Stroke::new(1.2, theme.border_copper))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(margin))
                .show(ui, |ui| {
                    ui.set_width(card_w);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("DIGITAL ASTROPHOTOGRAPHY DARKROOM")
                                .small()
                                .strong()
                                .color(theme.info_amber),
                        );
                        ui.add_space(6.0);
                        ui.heading("Open a night-sky photo to start");
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(
                                "Everything runs locally on your device — photos are never uploaded to a server.",
                            )
                            .small()
                            .color(theme.text_secondary),
                        );
                        ui.add_space(14.0);

                        let upload_btn = egui::Button::new(
                            RichText::new("Open Photo from Device")
                                .strong()
                                .size(14.5)
                                .color(theme.primary_cta_text),
                        )
                        .fill(theme.primary_cta)
                        .stroke(Stroke::new(1.2, theme.primary_cta))
                        .min_size(Vec2::new((card_w - 20.0).min(300.0), 40.0));
                        let resp = ui.add(upload_btn);
                        app.ui_probe.record_rect("empty_upload_btn", resp.rect);
                        if resp.clicked() {
                            trigger_upload = true;
                        }

                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(
                                "Accepts DNG, FITS, FITS.GZ, XISF, CR2/NEF/ARW, 16-bit TIFF, PNG, JPEG, or WebP. You can also drag & drop anywhere onto the canvas.",
                            )
                            .small()
                            .color(theme.text_muted),
                        );

                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("Don't have a file handy? Practice with a built-in target:")
                                .small()
                                .color(theme.text_secondary),
                        );
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            for (target, probe_key, label) in [
                                (StudioSample::WhirlpoolM51, "empty_sample_m51", "Whirlpool M51"),
                                (StudioSample::VeilNgc6960, "empty_sample_veil", "Veil NGC 6960"),
                                (StudioSample::EagleM16, "empty_sample_m16", "Eagle M16"),
                            ] {
                                let r = ui.button(label);
                                app.ui_probe.record_rect(probe_key, r.rect);
                                if r.clicked() {
                                    load_sample = Some(target);
                                }
                            }
                        });
                        ui.add_space(6.0);
                        let mode_hint = match app.editor_mode {
                            EditorExperience::Beginner => "Mode: Beginner Guided (Switch to Advanced)",
                            EditorExperience::Advanced => "New to astrophotography? Switch to Beginner Mode",
                        };
                        if ui.small_button(mode_hint).clicked() {
                            let next = match app.editor_mode {
                                EditorExperience::Beginner => EditorExperience::Advanced,
                                EditorExperience::Advanced => EditorExperience::Beginner,
                            };
                            app.set_editor_mode(next, true);
                        }
                    });
                });
        });

    if trigger_upload {
        let load_id = app.next_file_load_id();
        let tx = app.file_tx.clone();
        trigger_open_file_dialog(load_id, tx, ctx.clone());
    } else if let Some(target) = load_sample {
        app.load_sample_target(target, ctx);
    }
}

fn render_centered_progress_card(
    app: &mut AstroStudioApp,
    snap: &UploadProgressSnapshot,
    ui: &egui::Ui,
    rect: Rect,
) {
    let ctx = ui.ctx();
    let theme = app.theme();
    let card_w = (rect.width() - 32.0).clamp(260.0, 480.0);
    let pct = (snap.fraction * 100.0).clamp(0.0, 100.0);
    let mut cancel = false;

    egui::Area::new(ui.scope_id().with("centered_upload_progress_area"))
        .order(egui::Order::Foreground)
        .pivot(Align2::CENTER_CENTER)
        .fixed_pos(rect.center())
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(theme.bg_panel.linear_multiply(0.98))
                .stroke(Stroke::new(1.2, theme.border_active))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(card_w);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("LOADING IMAGE")
                                .small()
                                .strong()
                                .color(theme.accent),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{pct:.0}%"))
                                    .size(16.0)
                                    .strong()
                                    .monospace()
                                    .color(theme.accent),
                            );
                        });
                    });
                    ui.add_space(4.0);
                    let title = if snap.total_bytes > 0 {
                        format!(
                            "{} ({:.1} MB)",
                            snap.filename,
                            snap.total_bytes as f64 / (1024.0 * 1024.0)
                        )
                    } else {
                        snap.filename.clone()
                    };
                    ui.label(RichText::new(title).strong().color(theme.text_primary));
                    ui.add_space(8.0);
                    ui.add(
                        ProgressBar::new(snap.fraction.clamp(0.0, 1.0))
                            .fill(theme.accent)
                            .animate(true)
                            .desired_width(card_w),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(&snap.stage_label)
                            .small()
                            .color(theme.text_primary),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "Elapsed {}  |  Expected ~{}  |  ~{} left",
                            format_eta_secs(snap.elapsed_sec),
                            format_eta_secs(snap.expected_sec),
                            format_eta_secs(snap.remaining_sec),
                        ))
                        .small()
                        .monospace()
                        .color(theme.text_secondary),
                    );
                    ui.add_space(10.0);
                    let cancel_resp = ui.small_button("Cancel");
                    app.ui_probe.record_rect("upload_cancel_btn", cancel_resp.rect);
                    if cancel_resp.clicked() {
                        cancel = true;
                    }
                });
        });

    if cancel {
        app.cancel_active_upload();
    }
}

fn render_floating_progress_bar(
    app: &mut AstroStudioApp,
    snap: &UploadProgressSnapshot,
    ui: &egui::Ui,
    rect: Rect,
) {
    let ctx = ui.ctx();
    let theme = app.theme();
    let bar_w = (rect.width() - 28.0).clamp(240.0, 520.0);
    let pct = (snap.fraction * 100.0).clamp(0.0, 100.0);
    let mut cancel = false;

    egui::Area::new(ui.scope_id().with("floating_upload_progress"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(rect.left() + 14.0, rect.top() + 10.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(theme.bg_panel.linear_multiply(0.97))
                .stroke(Stroke::new(1.2, theme.border_active))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(bar_w);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} — {pct:.0}%",
                                snap.filename
                            ))
                            .small()
                            .strong()
                            .color(theme.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let c = ui.small_button("Cancel");
                            app.ui_probe.record_rect("upload_cancel_btn", c.rect);
                            if c.clicked() {
                                cancel = true;
                            }
                            ui.label(
                                RichText::new(format!(
                                    "~{} left (of ~{})",
                                    format_eta_secs(snap.remaining_sec),
                                    format_eta_secs(snap.expected_sec),
                                ))
                                .small()
                                .monospace()
                                .color(theme.accent),
                            );
                        });
                    });
                    ui.add_space(4.0);
                    ui.add(
                        ProgressBar::new(snap.fraction.clamp(0.0, 1.0))
                            .fill(theme.accent)
                            .animate(true)
                            .desired_width(bar_w),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(&snap.stage_label)
                            .small()
                            .color(theme.text_secondary),
                    );
                });
        });

    if cancel {
        app.cancel_active_upload();
    }
}

fn render_centered_error_card(
    app: &mut AstroStudioApp,
    err: &UploadError,
    ui: &egui::Ui,
    rect: Rect,
) {
    let ctx = ui.ctx();
    let theme = app.theme();
    let card_w = (rect.width() - 32.0).clamp(260.0, 500.0);
    let mut try_another = false;
    let mut dismiss = false;
    let mut load_rho = false;

    egui::Area::new(ui.scope_id().with("centered_upload_error_area"))
        .order(egui::Order::Foreground)
        .pivot(Align2::CENTER_CENTER)
        .fixed_pos(rect.center())
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(theme.bg_panel.linear_multiply(0.98))
                .stroke(Stroke::new(1.5, theme.danger))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(card_w);
                    ui.label(
                        RichText::new(format!("UPLOAD FAILED — {}", err.filename))
                            .small()
                            .strong()
                            .color(theme.danger),
                    );
                    ui.add_space(6.0);
                    ui.label(RichText::new(&err.message).color(theme.text_primary));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("How to fix: {}", err.hint))
                            .small()
                            .color(theme.text_secondary),
                    );
                    ui.add_space(12.0);
                    ui.horizontal_wrapped(|ui| {
                        let up_btn = egui::Button::new(
                            RichText::new("Upload Another Image")
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(theme.accent_fill)
                        .stroke(Stroke::new(1.0, theme.border_active));
                        let resp = ui.add(up_btn);
                        app.ui_probe.record_rect("empty_upload_btn", resp.rect);
                        if resp.clicked() {
                            try_another = true;
                        }
                        if ui.button("Try Whirlpool M51 FITS").clicked() {
                            load_rho = true;
                        }
                        if ui.button("Dismiss").clicked() {
                            dismiss = true;
                        }
                    });
                });
        });

    if try_another {
        app.upload_error = None;
        let load_id = app.next_file_load_id();
        let tx = app.file_tx.clone();
        trigger_open_file_dialog(load_id, tx, ctx.clone());
    } else if load_rho {
        app.upload_error = None;
        app.workspace_mode = WorkspaceMode::Studio;
        app.mobile_tab = MobileTab::View;
        app.load_sample_target(StudioSample::WhirlpoolM51, ctx);
    } else if dismiss {
        app.upload_error = None;
    }
}

fn render_background_task_pill(app: &mut AstroStudioApp, ui: &egui::Ui, rect: Rect) {
    let ctx = ui.ctx();
    let theme = app.theme();

    let pill_content = if let Some((frac, label, expected, remaining)) =
        app.export_job.as_mut().map(|export| export.progress_info())
    {
        let pct = (frac * 100.0).clamp(0.0, 100.0);
        let right = format!(
            "~{} left (of ~{})",
            format_eta_secs(remaining),
            format_eta_secs(expected),
        );
        Some((frac, format!("{label} ({pct:.0}%)"), Some(right), true, true))
    } else if let Some(job) = &app.pipeline_job {
        let (frac, label, elapsed) = job.progress_info();
        let right = if elapsed >= 0.4 {
            Some(format!("{elapsed:.1}s"))
        } else {
            None
        };
        Some((frac, label, right, true, true))
    } else if app.pending_commit.is_some() {
        let label = if ctx.input(|i| i.pointer.any_down()) {
            "Release slider to apply changes…".to_owned()
        } else {
            "Applying changes…".to_owned()
        };
        Some((0.0, label, None, false, false))
    } else {
        None
    };

    let Some((frac, label, right_label, show_bar, spin)) = pill_content else {
        return;
    };

    let bar_w = (rect.width() - 28.0).clamp(220.0, 340.0);
    let y_offset = if rect.width() >= 780.0 && rect.height() > 260.0 {
        92.0
    } else {
        56.0
    };
    egui::Area::new(ui.scope_id().with("bg_task_progress_pill"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(
            rect.left() + 12.0,
            (rect.bottom() - y_offset).max(rect.top() + 8.0),
        ))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(theme.bg_panel.linear_multiply(0.95))
                .stroke(Stroke::new(1.0, theme.border_active))
                .corner_radius(egui::CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(bar_w);
                    ui.horizontal(|ui| {
                        if spin {
                            ui.spinner();
                        } else {
                            ui.label(RichText::new("●").small().color(theme.info_amber));
                        }
                        ui.label(
                            RichText::new(label)
                                .small()
                                .color(theme.text_primary),
                        );
                        if let Some(right) = right_label {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(right)
                                            .small()
                                            .monospace()
                                            .color(theme.accent),
                                    );
                                },
                            );
                        }
                    });
                    if show_bar {
                        ui.add(
                            ProgressBar::new(frac)
                                .fill(theme.accent)
                                .desired_width(bar_w)
                                .desired_height(4.0),
                        );
                    }
                });
        });
}
