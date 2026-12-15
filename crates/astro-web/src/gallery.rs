use astro_core::{PipelineStep, SampleTarget};
use egui::{Color32, RichText, Sense, Vec2};

use crate::state::{AstroStudioApp, WorkspaceMode};

struct JourneyCardMeta {
    step: PipelineStep,
    subtitle: &'static str,
}

const JOURNEY_CARDS: [JourneyCardMeta; 5] = [
    JourneyCardMeta {
        step: PipelineStep::SingleExposure,
        subtitle: "Unstretched 16-bit/32-bit linear sensor data — mostly near-black except bright star cores.",
    },
    JourneyCardMeta {
        step: PipelineStep::AutoStretch,
        subtitle: "Non-destructive Screen Transfer Function (MTF) view revealing faint dust & gradients.",
    },
    JourneyCardMeta {
        step: PipelineStep::BackgroundExtraction,
        subtitle: "Auto-sampled polynomial / Thin-Plate RBF surface removes corner light-pollution gradients.",
    },
    JourneyCardMeta {
        step: PipelineStep::ColourCalibration,
        subtitle: "Equalizes sky channel medians and balances unsaturated star colors to natural white.",
    },
    JourneyCardMeta {
        step: PipelineStep::StretchGhs,
        subtitle: "Generalized Hyperbolic Stretch permanently brings linear nebula structure into display space.",
    },
];

pub fn render_journey_grid(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    egui::CentralPanel::default().show(ui, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.heading("Astrophotography Step-by-Step Journey");
                ui.add_space(12.0);
                for target in SampleTarget::ALL {
                    let selected = app.selected_sample == target;
                    if ui.selectable_label(selected, target.label()).clicked() {
                        app.load_sample_target(target, &ctx);
                    }
                }
            });
            ui.label(
                RichText::new("See how your raw FITS/TIFF transforms at each stage from raw linear exposure to non-linear GHS stretch. Click any stage to inspect or edit it live in the Studio.")
                    .small()
                    .color(Color32::from_rgb(148, 163, 184)),
            );
            ui.separator();

            let mut open_step = None;
            let avail_w = ui.available_width().max(320.0);
            let cols = if avail_w > 980.0 {
                3
            } else if avail_w > 620.0 {
                2
            } else {
                1
            };
            let gap = 14.0;
            let card_outer_w = ((avail_w - (cols as f32 - 1.0) * gap) / cols as f32)
                .floor()
                .max(260.0);
            let inner_w = (card_outer_w - 24.0).max(220.0);

            for (row_idx, row) in JOURNEY_CARDS.chunks(cols).enumerate() {
                if row_idx > 0 {
                    ui.add_space(gap);
                }
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for meta in row {
                        if render_journey_card(app, ui, meta, inner_w) {
                            open_step = Some(meta.step);
                        }
                    }
                });
            }

            if let Some(step) = open_step {
                app.workspace_mode = WorkspaceMode::Studio;
                app.select_step(step);
            }
        });
    });
}

fn render_journey_card(
    app: &AstroStudioApp,
    ui: &mut egui::Ui,
    meta: &JourneyCardMeta,
    inner_w: f32,
) -> bool {
    let step = meta.step;
    let is_selected = app.active_step == step;
    let stroke_color = if is_selected {
        Color32::from_rgb(56, 189, 248)
    } else {
        Color32::from_rgb(38, 48, 68)
    };

    let mut opened = false;
    egui::Frame::group(ui.style())
        .fill(Color32::from_rgb(15, 20, 30))
        .stroke(egui::Stroke::new(1.2, stroke_color))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Step {}. {}", step.number(), step.name()))
                            .strong()
                            .color(Color32::from_rgb(226, 232, 240)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(m) = app.stage_metrics.iter().find(|m| m.step == step) {
                            ui.label(
                                RichText::new(&m.badge)
                                    .small()
                                    .monospace()
                                    .color(Color32::from_rgb(74, 222, 128)),
                            );
                        }
                    });
                });

                ui.add_space(4.0);
                if let Some(thumb) = app.thumbnails.get(&step) {
                    let aspect = (thumb.height.max(1) as f32 / thumb.width.max(1) as f32).max(0.2);
                    let target_h = (inner_w * aspect).min(210.0);
                    let target_w = (target_h / aspect).min(inner_w);
                    ui.vertical_centered(|ui| {
                        let resp = ui.add(
                            egui::Image::new((thumb.texture.id(), Vec2::new(target_w, target_h)))
                                .sense(Sense::click()),
                        );
                        if resp.clicked() {
                            opened = true;
                        }
                    });
                }

                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(meta.subtitle)
                            .small()
                            .color(Color32::from_rgb(148, 163, 184)),
                    )
                    .wrap(),
                );

                ui.add_space(4.0);
                if ui.button("Open in Studio ->").clicked() {
                    opened = true;
                }
            });
        });

    opened
}
