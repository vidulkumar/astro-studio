use astro_core::PipelineStep;
use egui::{Color32, RichText, Sense, Stroke, Vec2};

use crate::state::{AstroStudioApp, WorkspaceMode};

const CORE_JOURNEY_STEPS: [PipelineStep; 5] = [
    PipelineStep::SingleExposure,
    PipelineStep::AutoStretch,
    PipelineStep::BackgroundExtraction,
    PipelineStep::ColourCalibration,
    PipelineStep::StretchGhs,
];

pub fn render_progression_filmstrip(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let height = if app.filmstrip_collapsed { 26.0 } else { 126.0 };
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
                    ui.checkbox(&mut app.show_all_filmstrip_steps, "Show All 15 Steps");
                    ui.label(
                        RichText::new("Click any card to inspect that stage:")
                            .small()
                            .color(Color32::from_rgb(148, 163, 184)),
                    );
                }
            });

            if app.filmstrip_collapsed {
                return;
            }

            ui.add_space(2.0);
            let mut next_step = None;

            egui::ScrollArea::horizontal()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let steps: &[PipelineStep] = if app.show_all_filmstrip_steps {
                            &PipelineStep::ALL
                        } else {
                            &CORE_JOURNEY_STEPS
                        };

                        for (idx, &step) in steps.iter().enumerate() {
                            if idx > 0 {
                                ui.label(
                                    RichText::new("->")
                                        .small()
                                        .color(Color32::from_rgb(100, 116, 139)),
                                );
                            }
                            if draw_filmstrip_card(app, ui, step) {
                                next_step = Some(step);
                            }
                        }
                    });
                });

            if let Some(step) = next_step {
                app.workspace_mode = WorkspaceMode::Studio;
                app.select_step(step);
            }
        });
}

fn draw_filmstrip_card(app: &AstroStudioApp, ui: &mut egui::Ui, step: PipelineStep) -> bool {
    let selected = app.active_step == step;
    let border = if selected {
        Stroke::new(2.0, Color32::from_rgb(56, 189, 248))
    } else if step.is_active_current() {
        Stroke::new(1.0, Color32::from_rgb(51, 65, 85))
    } else {
        Stroke::new(1.0, Color32::from_rgb(30, 41, 59))
    };

    let bg = if selected {
        Color32::from_rgb(20, 32, 48)
    } else {
        Color32::from_rgb(13, 17, 26)
    };

    let card_size = Vec2::new(136.0, 90.0);
    let (rect, response) = ui.allocate_exact_size(card_size, Sense::click());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 5.0, bg);
    painter.rect_stroke(rect, 5.0, border, egui::StrokeKind::Inside);

    let thumb_rect = egui::Rect::from_min_max(
        egui::Pos2::new(rect.left() + 6.0, rect.top() + 5.0),
        egui::Pos2::new(rect.right() - 6.0, rect.top() + 57.0),
    );

    if let Some(thumb) = app.thumbnails.get(&step) {
        painter.image(
            thumb.texture.id(),
            thumb_rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.rect_filled(thumb_rect, 3.0, Color32::from_rgb(19, 24, 36));
        painter.text(
            thumb_rect.center(),
            egui::Align2::CENTER_CENTER,
            step.phase().badge(),
            egui::FontId::monospace(12.0),
            Color32::from_rgb(100, 116, 139),
        );
    }

    let title_color = if step.is_active_current() {
        Color32::from_rgb(226, 232, 240)
    } else {
        Color32::from_rgb(120, 134, 156)
    };
    painter.text(
        egui::Pos2::new(rect.left() + 6.0, rect.top() + 62.0),
        egui::Align2::LEFT_TOP,
        format!("{}. {}", step.number(), step.name()),
        egui::FontId::proportional(10.5),
        title_color,
    );

    let metric = app
        .stage_metrics
        .iter()
        .find(|m| m.step == step)
        .map(|m| m.badge.as_str())
        .unwrap_or(if step.is_active_current() {
            "Ready"
        } else {
            "Planned"
        });
    let metric_color = if step.is_active_current() {
        Color32::from_rgb(74, 222, 128)
    } else {
        Color32::from_rgb(100, 116, 139)
    };
    painter.text(
        egui::Pos2::new(rect.left() + 6.0, rect.top() + 75.0),
        egui::Align2::LEFT_TOP,
        metric,
        egui::FontId::monospace(9.5),
        metric_color,
    );

    response.clicked()
}
