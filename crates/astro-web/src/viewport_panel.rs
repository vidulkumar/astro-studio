use astro_core::PipelineStep;
use astro_gpu::{AstroViewportCallback, PendingCurveLut, PendingGpuImage};
use egui::{Pos2, Rect, RichText, Sense, Stroke, Vec2};

use crate::state::{AstroStudioApp, BannerKind, CompareReference, PipelineViewMode};
use crate::ui_common::render_active_chain_bar;
use crate::upload_ui::render_empty_or_upload_card;

pub fn render_viewport_panel(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    egui::CentralPanel::no_frame().show(ui, |ui| {
        let is_compact = ui.available_width() < 760.0;
        render_active_chain_bar(app, ui, is_compact);

        let avail = ui.available_size();
        let (rect, response) =
            ui.allocate_exact_size(avail.max(Vec2::splat(1.0)), Sense::click_and_drag());
        app.ui_probe.record_rect("viewport", rect);

        let ppp = ui.ctx().pixels_per_point();
        let canvas_px = [
            (rect.width() * ppp).max(1.0),
            (rect.height() * ppp).max(1.0),
        ];
        app.last_canvas_px = canvas_px;

        let eval_step = app.effective_eval_step();
        let tex_dims = app.active_dims;
        if app.full_image.is_some() && tex_dims[0] > 0 && tex_dims[1] > 0 {
            if app.viewport.fit_requested {
                app.viewport.fit_to_viewport(canvas_px, tex_dims);
            }

            if response.double_clicked() {
                app.viewport.fit_to_viewport(canvas_px, tex_dims);
            }

            // Handle Split-Screen Wipe handle dragging before pan dragging.
            let mut dragging_wipe = false;
            if app.compare.wipe_enabled {
                let divider_x = rect.left() + app.compare.wipe_x_uv * rect.width();
                let hover_tol = if rect.width() < 760.0 { 26.0 } else { 12.0 };
                let interact_tol = if rect.width() < 760.0 { 36.0 } else { 24.0 };
                let pointer_near = response
                    .hover_pos()
                    .is_some_and(|p| (p.x - divider_x).abs() < hover_tol)
                    || response
                        .interact_pointer_pos()
                        .is_some_and(|p| (p.x - divider_x).abs() < interact_tol);
                if pointer_near
                    && response.dragged_by(egui::PointerButton::Primary)
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    app.compare.wipe_x_uv =
                        ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.05, 0.95);
                    dragging_wipe = true;
                }
            }

            if !dragging_wipe
                && (response.dragged_by(egui::PointerButton::Primary)
                    || response.dragged_by(egui::PointerButton::Middle))
            {
                let delta = response.drag_delta();
                app.viewport
                    .pan_by_screen_delta([delta.x * ppp, delta.y * ppp]);
            }

            if app.active_step == PipelineStep::BackgroundExtraction
                && app.editor_mode == crate::state::EditorExperience::Advanced
            {
                handle_background_sample_clicks(app, &response, rect, canvas_px, tex_dims);
            }

            if response.hovered() || response.dragged() {
                let pinch_delta = ui.ctx().input(|i| i.zoom_delta());
                if (pinch_delta - 1.0).abs() > 1e-3 {
                    let uv = response
                        .hover_pos()
                        .or_else(|| response.interact_pointer_pos())
                        .map(|p| {
                            [
                                ((p.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0),
                                ((p.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0),
                            ]
                        })
                        .unwrap_or([0.5, 0.5]);
                    app.viewport.zoom_at_uv(pinch_delta, uv, canvas_px);
                }

                let scroll = ui.ctx().input(|i| i.smooth_scroll_delta.y);
                if scroll.abs() > 0.01 {
                    let factor = (1.0 + scroll * 0.0022).clamp(0.75, 1.35);
                    let uv = response
                        .hover_pos()
                        .map(|p| {
                            [
                                ((p.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0),
                                ((p.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0),
                            ]
                        })
                        .unwrap_or([0.5, 0.5]);
                    app.viewport.zoom_at_uv(factor, uv, canvas_px);
                }
            }

            app.cursor_full_pos = response.hover_pos().and_then(|pos| {
                let uv = [
                    (pos.x - rect.left()) / rect.width().max(1.0),
                    (pos.y - rect.top()) / rect.height().max(1.0),
                ];
                let (tx, ty) = app.viewport.uv_to_texture_pixel(uv, canvas_px, tex_dims)?;
                let full = app.full_image.as_ref()?;
                let fx = ((tx as f64 * full.width as f64) / tex_dims[0] as f64)
                    .floor()
                    .min((full.width - 1) as f64) as u32;
                let fy = ((ty as f64 * full.height as f64) / tex_dims[1] as f64)
                    .floor()
                    .min((full.height - 1) as f64) as u32;
                Some((fx, fy))
            });

            let pending_image = app.active_rgba_cache.as_ref().map(|rgba| PendingGpuImage {
                generation: app.active_upload_gen,
                width: tex_dims[0],
                height: tex_dims[1],
                rgba32f: std::sync::Arc::clone(rgba),
            });
            let pending_before_image =
                app.before_rgba_cache
                    .as_ref()
                    .map(|rgba| PendingGpuImage {
                        generation: app.before_upload_gen,
                        width: app.before_dims[0],
                        height: app.before_dims[1],
                        rgba32f: std::sync::Arc::clone(rgba),
                    });

            let mut compare = app.compare;
            compare.before_stf_enabled = app.before_stf_enabled;
            compare.before_stf_params = app.before_stf_params;

            let callback = egui_wgpu::Callback::new_paint_callback(
                rect,
                AstroViewportCallback {
                    viewport_px: canvas_px,
                    viewport_state: app.viewport,
                    stf_enabled: app.should_apply_stf_on_gpu(),
                    stf_params: app.active_stf_params,
                    compare,
                    finishing: app.live_finishing_config(),
                    pending_image,
                    pending_before_image,
                    pending_curve_lut: Some(PendingCurveLut {
                        generation: app.curve_lut_gen,
                        rgba32f: std::sync::Arc::clone(&app.curve_lut_rgba),
                    }),
                },
            );
            ui.painter().add(callback);

            let show_samples = app.active_step == PipelineStep::BackgroundExtraction
                && app.editor_mode == crate::state::EditorExperience::Advanced
                && (app.params.background.enabled
                    || app.params.background.show_model_only
                    || app.params.background.show_pollution_map);
            if app.params.background.show_pollution_map || show_samples {
                draw_background_sample_overlay(
                    app,
                    ui.painter_at(rect),
                    rect,
                    canvas_px,
                    tex_dims,
                    show_samples,
                );
            }

            if app.compare.side_by_side {
                draw_side_by_side_labels(app, eval_step, ui.painter_at(rect), rect);
            } else if app.compare.wipe_enabled {
                draw_wipe_labels(app, eval_step, ui.painter_at(rect), rect);
            }
        } else {
            ui.painter().rect_filled(rect, 0.0, theme.bg_app);
        }

        if app.full_image.is_some() && !is_compact && rect.height() > 260.0 {
            render_floating_canvas_hud(app, ui, rect);
        }
        render_upload_banner(app, ui, rect);
        render_empty_or_upload_card(app, ui, rect);

        let is_hovering_file = !ui.ctx().input(|i| i.raw.hovered_files.is_empty());
        if is_hovering_file {
            ui.painter()
                .rect_filled(rect, 0.0, theme.bg_app.linear_multiply(0.85));
            ui.painter().rect_stroke(
                rect.shrink(10.0),
                8.0,
                Stroke::new(2.0, theme.border_active),
                egui::StrokeKind::Inside,
            );
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Drop FITS, XISF, Camera RAW, TIFF, PNG, JPEG, or WebP to open locally",
                egui::FontId::proportional(15.0),
                theme.text_primary,
            );
        }
    });
}

fn render_upload_banner(app: &mut AstroStudioApp, ui: &egui::Ui, rect: Rect) {
    let ctx = ui.ctx();
    let theme = app.theme();
    let now = ctx.input(|i| i.time);

    if let Some(created) = app.upload_banner.as_ref().and_then(|b| b.created_at_sec)
        && now - created > 6.5
    {
        app.upload_banner = None;
    }

    let (text, border_color) = if let Some(banner) = &app.upload_banner {
        let col = match banner.kind {
            BannerKind::Error => theme.danger,
            BannerKind::Success => theme.success,
            BannerKind::Info => theme.border_active,
        };
        (banner.text.clone(), col)
    } else {
        return;
    };

    let has_saved = app.available_saved_recipe.is_some();
    let rec_action = (app.active_preset == Some(astro_core::PresetId::CleanStart))
        .then(|| app.recommended_preset.clone())
        .flatten();
    let max_w = (rect.width() - 28.0).clamp(180.0, 700.0);
    let mut reserve_btn = if rec_action.is_some() { 155.0 } else { 42.0 };
    if has_saved {
        reserve_btn += 120.0;
    }
    let label_max_w = (max_w - reserve_btn).max(110.0);
    let mut dismiss = false;
    let mut apply_recommended = false;
    let mut restore_saved = false;
    egui::Area::new(ui.scope_id().with("viewport_upload_banner"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(rect.left() + 12.0, rect.top() + 8.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(theme.bg_panel.linear_multiply(0.96))
                .stroke(Stroke::new(1.2, border_color))
                .corner_radius(egui::CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_max_width(max_w);
                    ui.horizontal(|ui| {
                        ui.scope(|ui| {
                            ui.set_max_width(label_max_w);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(text)
                                        .small()
                                        .color(theme.text_primary),
                                )
                                .wrap(),
                            );
                        });
                        let busy = app.is_pipeline_busy();
                        if has_saved
                            && ui
                                .add_enabled(
                                    !busy,
                                    egui::Button::new(
                                        RichText::new("Restore Edits")
                                            .small()
                                            .strong()
                                            .color(theme.success),
                                    )
                                    .fill(theme.bg_card)
                                    .stroke(Stroke::new(1.0, theme.success)),
                                )
                                .clicked()
                        {
                            restore_saved = true;
                        }
                        if let Some(rec) = &rec_action {
                            let btn_lbl = format!(
                                "Try ★ {}",
                                astro_core::preset_info(rec.preset).short_label
                            );
                            let r_btn = egui::Button::new(
                                RichText::new(btn_lbl)
                                    .small()
                                    .strong()
                                    .color(theme.accent),
                            )
                            .fill(theme.bg_card)
                            .stroke(Stroke::new(1.0, theme.border_active));
                            let b_resp = ui.add_enabled(!busy, r_btn).on_hover_text(&rec.reason);
                            app.ui_probe
                                .record_rect("banner_apply_recommended", b_resp.rect);
                            if b_resp.clicked() {
                                apply_recommended = true;
                            }
                        }
                        if ui.small_button("✕").clicked() {
                            dismiss = true;
                        }
                    });
                });
        });

    if restore_saved {
        app.restore_saved_recipe();
        app.upload_banner = None;
    } else if apply_recommended {
        app.apply_recommended_preset();
        app.upload_banner = None;
    } else if dismiss {
        app.upload_banner = None;
    }
}

fn handle_background_sample_clicks(
    app: &mut AstroStudioApp,
    response: &egui::Response,
    rect: Rect,
    canvas_px: [f32; 2],
    tex_dims: [u32; 2],
) {
    if app.is_pipeline_busy() {
        return;
    }
    let left_click = response.clicked();
    let right_click = response.secondary_clicked();
    if !left_click && !right_click {
        return;
    }
    let Some(pos) = response.interact_pointer_pos() else {
        return;
    };
    let uv = [
        (pos.x - rect.left()) / rect.width().max(1.0),
        (pos.y - rect.top()) / rect.height().max(1.0),
    ];
    let Some((tx, ty)) = app.viewport.uv_to_texture_pixel(uv, canvas_px, tex_dims) else {
        return;
    };
    let nx = (tx as f32 + 0.5) / tex_dims[0].max(1) as f32;
    let ny = (ty as f32 + 0.5) / tex_dims[1].max(1) as f32;

    if left_click {
        app.params.background.manual_samples.push([nx, ny]);
        app.mark_step_edited(PipelineStep::BackgroundExtraction);
        app.schedule_debounced_commit(PipelineStep::BackgroundExtraction, 0.0, true, false);
        app.status_message = format!("Added manual sky sample at ({nx:.2}, {ny:.2})");
    } else if right_click {
        if let Some((idx, _)) = app
            .params
            .background
            .manual_samples
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let da = (a[0] - nx).powi(2) + (a[1] - ny).powi(2);
                let db = (b[0] - nx).powi(2) + (b[1] - ny).powi(2);
                da.total_cmp(&db)
            })
            && ((app.params.background.manual_samples[idx][0] - nx).powi(2)
                + (app.params.background.manual_samples[idx][1] - ny).powi(2))
                < 0.04 * 0.04
        {
            app.params.background.manual_samples.remove(idx);
        } else {
            app.params.background.removed_auto_points.push([nx, ny]);
        }
        app.mark_step_edited(PipelineStep::BackgroundExtraction);
        app.schedule_debounced_commit(PipelineStep::BackgroundExtraction, 0.0, true, false);
    }
}

fn draw_background_sample_overlay(
    app: &AstroStudioApp,
    painter: egui::Painter,
    rect: Rect,
    canvas_px: [f32; 2],
    tex_dims: [u32; 2],
    show_samples: bool,
) {
    let theme = app.theme();
    let Some(dag) = &app.proxy_dag else {
        return;
    };
    let Some(bg_res) = dag.background_result() else {
        return;
    };

    if app.params.background.show_pollution_map {
        draw_pollution_heatmap(app, &bg_res.pollution_mask, &painter, rect, canvas_px, tex_dims);
    }

    if !show_samples {
        return;
    }

    for s in &bg_res.samples {
        let uv = app
            .viewport
            .image_norm_to_screen_uv([s.x, s.y], canvas_px, tex_dims);
        let center = Pos2::new(
            rect.left() + uv[0] * rect.width(),
            rect.top() + uv[1] * rect.height(),
        );
        if !rect.contains(center) {
            continue;
        }
        if s.rejected {
            let col = theme.danger.linear_multiply(0.65);
            painter.line_segment(
                [Pos2::new(center.x - 3.5, center.y - 3.5), Pos2::new(center.x + 3.5, center.y + 3.5)],
                Stroke::new(1.2, col),
            );
            painter.line_segment(
                [Pos2::new(center.x - 3.5, center.y + 3.5), Pos2::new(center.x + 3.5, center.y - 3.5)],
                Stroke::new(1.2, col),
            );
        } else {
            let col = if s.manual { theme.border_active } else { theme.success };
            painter.circle_stroke(center, 5.5, Stroke::new(1.5, col));
        }
    }
}

fn draw_pollution_heatmap(
    app: &AstroStudioApp,
    mask: &astro_core::PollutionMask,
    painter: &egui::Painter,
    rect: Rect,
    canvas_px: [f32; 2],
    tex_dims: [u32; 2],
) {
    const COLS: usize = 24;
    const ROWS: usize = 18;
    for gy in 0..ROWS {
        let ny0 = gy as f32 / ROWS as f32;
        let ny1 = (gy + 1) as f32 / ROWS as f32;
        let nyc = 0.5 * (ny0 + ny1);
        for gx in 0..COLS {
            let nx0 = gx as f32 / COLS as f32;
            let nx1 = (gx + 1) as f32 / COLS as f32;
            let nxc = 0.5 * (nx0 + nx1);

            let uv0 = app
                .viewport
                .image_norm_to_screen_uv([nx0, ny0], canvas_px, tex_dims);
            let uv1 = app
                .viewport
                .image_norm_to_screen_uv([nx1, ny1], canvas_px, tex_dims);
            let cell = Rect::from_min_max(
                Pos2::new(rect.left() + uv0[0] * rect.width(), rect.top() + uv0[1] * rect.height()),
                Pos2::new(rect.left() + uv1[0] * rect.width(), rect.top() + uv1[1] * rect.height()),
            );
            if !rect.intersects(cell) {
                continue;
            }

            let score = mask.sample_score(nxc, nyc);
            let prot = mask.sample_protected(nxc, nyc);
            let color = if score > 0.25 && score >= prot * 0.75 {
                let a = ((score * 96.0).round() as u8).clamp(24, 112);
                egui::Color32::from_rgba_unmultiplied(245, 72, 72, a)
            } else if prot > 0.35 {
                let a = ((prot * 92.0).round() as u8).clamp(24, 108);
                egui::Color32::from_rgba_unmultiplied(64, 152, 255, a)
            } else {
                egui::Color32::from_rgba_unmultiplied(52, 210, 128, 30)
            };
            painter.rect_filled(cell.intersect(rect), 0.0, color);
        }
    }

    let legend_rect = Rect::from_min_size(
        Pos2::new(rect.left() + 10.0, (rect.bottom() - 28.0).max(rect.top() + 8.0)),
        Vec2::new((rect.width() - 20.0).clamp(200.0, 340.0), 20.0),
    );
    painter.rect_filled(
        legend_rect,
        4.0,
        egui::Color32::from_rgba_unmultiplied(12, 16, 26, 205),
    );
    painter.text(
        legend_rect.center(),
        egui::Align2::CENTER_CENTER,
        "Map: Green Clean · Red Pollution · Blue Protected Nebula/Stars",
        egui::FontId::proportional(10.5),
        egui::Color32::from_rgb(226, 232, 240),
    );
}

fn draw_wipe_labels(
    app: &AstroStudioApp,
    eval_step: PipelineStep,
    painter: egui::Painter,
    rect: Rect,
) {
    let theme = app.theme();
    let div_x = rect.left() + app.compare.wipe_x_uv * rect.width();
    let label_y = rect.top() + 12.0;

    // Centered Nebula Orange pill handle along the wipe line.
    let knob = Pos2::new(div_x, rect.center().y);
    painter.circle_filled(knob, 13.0, theme.bg_panel);
    painter.circle_stroke(knob, 13.0, Stroke::new(1.8, theme.primary_cta));
    painter.text(
        knob,
        egui::Align2::CENTER_CENTER,
        "‹ ›",
        egui::FontId::proportional(11.0),
        theme.text_primary,
    );

    let before_label = match app.compare_ref {
        CompareReference::Original => "BEFORE (Original)",
        CompareReference::PreviousStep => "BEFORE (Previous Step)",
    };
    let before_pos = Pos2::new((div_x - 10.0).max(rect.left() + 120.0), label_y);
    painter.text(
        before_pos,
        egui::Align2::RIGHT_TOP,
        before_label,
        egui::FontId::proportional(11.5),
        theme.text_primary,
    );

    let after_label = match app.view_mode {
        PipelineViewMode::UpToSelected => format!("AFTER (Step {}. {})", eval_step.number(), eval_step.name()),
        PipelineViewMode::FinalOutput => "AFTER (Final Output)".to_owned(),
    };
    let after_pos = Pos2::new((div_x + 10.0).min(rect.right() - 140.0), label_y);
    painter.text(
        after_pos,
        egui::Align2::LEFT_TOP,
        after_label,
        egui::FontId::proportional(11.5),
        theme.info_amber,
    );
}

fn draw_side_by_side_labels(
    app: &AstroStudioApp,
    eval_step: PipelineStep,
    painter: egui::Painter,
    rect: Rect,
) {
    let theme = app.theme();
    let before_label = match app.compare_ref {
        CompareReference::Original => "BEFORE · Original",
        CompareReference::PreviousStep => "BEFORE · Prev Step",
    };
    let after_label = match app.view_mode {
        PipelineViewMode::UpToSelected => format!("AFTER · Step {}. {}", eval_step.number(), eval_step.short_name()),
        PipelineViewMode::FinalOutput => "AFTER · Final Output".to_owned(),
    };
    let mid_x = rect.center().x;
    for (x, text, col) in [
        (rect.left() + 12.0, before_label, theme.text_primary),
        (mid_x + 12.0, after_label.as_str(), theme.info_amber),
    ] {
        painter.text(
            Pos2::new(x, rect.top() + 10.0),
            egui::Align2::LEFT_TOP,
            text,
            egui::FontId::proportional(11.5),
            col,
        );
    }
}

fn render_floating_canvas_hud(app: &mut AstroStudioApp, ui: &egui::Ui, rect: Rect) {
    let ctx = ui.ctx();
    let theme = app.theme();

    egui::Area::new(ui.scope_id().with("canvas_floating_hud"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(Pos2::new(rect.center().x, rect.bottom() - 12.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(theme.bg_panel.linear_multiply(0.94))
                .stroke(Stroke::new(1.0, theme.border_copper))
                .corner_radius(egui::CornerRadius::same(16))
                .inner_margin(egui::Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if ui.small_button("−").on_hover_text("Zoom out").clicked() {
                            app.viewport.zoom = (app.viewport.zoom * 0.8).clamp(0.05, 32.0);
                        }
                        if ui
                            .small_button(format!("{:.0}%", app.viewport.zoom * 100.0))
                            .on_hover_text("Reset to 1:1 (100%) pixel zoom")
                            .clicked()
                        {
                            app.viewport.zoom = 1.0;
                            app.viewport.pan = [0.0, 0.0];
                        }
                        if ui.small_button("+").on_hover_text("Zoom in").clicked() {
                            app.viewport.zoom = (app.viewport.zoom * 1.25).clamp(0.05, 32.0);
                        }
                        if ui.small_button("Fit").on_hover_text("Fit image to canvas (F)").clicked() {
                            app.viewport
                                .fit_to_viewport(app.last_canvas_px, app.active_dims);
                        }

                        ui.separator();

                        let wipe_r = ui
                            .selectable_label(app.compare.wipe_enabled, "Wipe")
                            .on_hover_text("Split wipe before/after (W)");
                        app.ui_probe.record_rect("hud_wipe_btn", wipe_r.rect);
                        if wipe_r.clicked() {
                            app.toggle_wipe();
                        }

                        let sbs_r = ui
                            .selectable_label(app.compare.side_by_side, "Side-by-Side")
                            .on_hover_text("Synchronized side-by-side comparison (S)");
                        app.ui_probe.record_rect("hud_sbs_btn", sbs_r.rect);
                        if sbs_r.clicked() {
                            app.toggle_side_by_side();
                        }

                        if ui
                            .selectable_label(app.compare.blink_before, "Blink")
                            .on_hover_text("Toggle original image preview (\\)")
                            .clicked()
                        {
                            app.compare.blink_before = !app.compare.blink_before;
                        }
                        if ui
                            .selectable_label(app.compare.clipping_overlay, "Clip")
                            .on_hover_text("Highlight clipped whites/blacks (C)")
                            .clicked()
                        {
                            app.compare.clipping_overlay = !app.compare.clipping_overlay;
                        }
                    });
                });
        });
}
