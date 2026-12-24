use astro_core::PipelineStep;
use egui::{Color32, RichText, Sense, Stroke, Vec2};

use crate::state::{AstroStudioApp, WorkspaceMode};

pub fn render_progression_filmstrip(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let theme = app.theme();
    let height = if app.filmstrip_collapsed { 26.0 } else { 120.0 };

    egui::Panel::bottom("progression_filmstrip")
        .exact_size(height)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let toggle = if app.filmstrip_collapsed {
                    "▲ Show Step Progression Filmstrip"
                } else {
                    "▼ STEP PROGRESSION"
                };
                if ui.small_button(toggle).clicked() {
                    app.filmstrip_collapsed = !app.filmstrip_collapsed;
                }
                if !app.filmstrip_collapsed {
                    ui.separator();
                    ui.checkbox(&mut app.show_all_filmstrip_steps, "Show All 17 Steps");
                    ui.label(
                        RichText::new("Click any stage card to inspect live:")
                            .small()
                            .color(theme.text_secondary),
                    );
                }
                if !app.pending_thumbnails.is_empty() && app.warmup_total_steps > 0 {
                    let total = app.warmup_total_steps.max(1);
                    let done = total.saturating_sub(app.pending_thumbnails.len());
                    let pct = ((done as f32 / total as f32) * 100.0).clamp(5.0, 99.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("Previews {done}/{total} ({pct:.0}%)"))
                                .small()
                                .monospace()
                                .color(theme.info_amber),
                        );
                    });
                }
            });

            if app.filmstrip_collapsed {
                return;
            }

            ui.add_space(2.0);
            let mut next_step = None;
            let mut card_rects = Vec::new();

            egui::ScrollArea::horizontal()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let busy = app.is_pipeline_busy();
                    ui.add_enabled_ui(!busy, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let steps: &[PipelineStep] = if app.show_all_filmstrip_steps {
                                &PipelineStep::ALL
                            } else {
                                &PipelineStep::ACTIVE_CURRENT
                            };

                            for (idx, &step) in steps.iter().enumerate() {
                                if idx > 0 {
                                    ui.label(RichText::new("›").small().color(theme.text_muted));
                                }
                                let (clicked, card_rect) = draw_filmstrip_card(app, ui, step);
                                card_rects.push((step.number(), card_rect));
                                if clicked {
                                    next_step = Some(step);
                                }
                            }
                        });
                    });
                });

            for (num, r) in card_rects {
                app.ui_probe.record_rect(format!("filmstrip_step_{num}"), r);
            }

            if let Some(step) = next_step {
                app.workspace_mode = WorkspaceMode::Studio;
                app.select_step(step);
            }
        });
}

fn draw_filmstrip_card(app: &AstroStudioApp, ui: &mut egui::Ui, step: PipelineStep) -> (bool, egui::Rect) {
    let theme = app.theme();
    let selected = app.active_step == step;
    let border = if selected {
        Stroke::new(2.0, theme.border_active)
    } else if step.is_active_current() {
        Stroke::new(1.0, theme.border_subtle)
    } else {
        Stroke::new(1.0, theme.border_subtle.linear_multiply(0.55))
    };
    let bg = if selected { theme.bg_card_selected } else { theme.bg_card };

    let card_size = Vec2::new(88.0, 82.0);
    let (rect, response) = ui.allocate_exact_size(card_size, Sense::click());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 5.0, bg);
    painter.rect_stroke(rect, 5.0, border, egui::StrokeKind::Inside);

    let thumb_rect = egui::Rect::from_min_max(
        egui::Pos2::new(rect.left() + 5.0, rect.top() + 4.0),
        egui::Pos2::new(rect.right() - 5.0, rect.top() + 52.0),
    );

    if let Some(thumb) = app.thumbnails.get(&step) {
        painter.image(
            thumb.texture.id(),
            thumb_rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.rect_filled(thumb_rect, 3.0, theme.bg_canvas);
        painter.text(
            thumb_rect.center(),
            egui::Align2::CENTER_CENTER,
            step.phase().badge(),
            egui::FontId::monospace(12.0),
            theme.text_muted,
        );
    }

    let title_color = if step.is_active_current() {
        theme.text_primary
    } else {
        theme.text_muted
    };
    painter.text(
        egui::Pos2::new(rect.left() + 5.0, rect.top() + 56.0),
        egui::Align2::LEFT_TOP,
        format!("{}. {}", step.number(), step.short_name()),
        egui::FontId::proportional(10.0),
        title_color,
    );

    let metric = app
        .stage_metrics
        .iter()
        .find(|m| m.step == step)
        .map(|m| m.badge.as_str())
        .unwrap_or(if step.is_active_current() { "Ready" } else { "Planned" });
    let metric_color = if !step.is_active_current() || metric == "Off" {
        theme.text_muted
    } else {
        theme.success
    };
    painter.text(
        egui::Pos2::new(rect.left() + 5.0, rect.top() + 70.0),
        egui::Align2::LEFT_TOP,
        metric,
        egui::FontId::monospace(9.0),
        metric_color,
    );

    (response.clicked(), rect)
}
