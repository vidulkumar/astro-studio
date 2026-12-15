use astro_core::{PipelineStep, SampleTarget};
use egui::{RichText, Sense, Vec2};

use crate::state::{AstroStudioApp, MobileTab, WorkspaceMode};

struct JourneyCardMeta {
    step: PipelineStep,
    subtitle: &'static str,
}

const JOURNEY_CARDS: [JourneyCardMeta; 14] = [
    JourneyCardMeta {
        step: PipelineStep::SingleExposure,
        subtitle: "Unstretched 16/32-bit linear sensor data — mostly near-black except star cores.",
    },
    JourneyCardMeta {
        step: PipelineStep::AutoStretch,
        subtitle: "Non-destructive GPU Screen Transfer Function revealing faint nebula & gradients.",
    },
    JourneyCardMeta {
        step: PipelineStep::BackgroundExtraction,
        subtitle: "Auto-sampled polynomial / Thin-Plate RBF surface flattens sky gradients.",
    },
    JourneyCardMeta {
        step: PipelineStep::StarCorrection,
        subtitle: "2D PSF measurement & masked directional RL correction tightening stars.",
    },
    JourneyCardMeta {
        step: PipelineStep::ColourCalibration,
        subtitle: "Equalizes sky medians and balances unsaturated star colors to natural white.",
    },
    JourneyCardMeta {
        step: PipelineStep::StarRemoval,
        subtitle: "512x512 Hann-feathered AI/wavelet starless fork into starless + stars_only branches.",
    },
    JourneyCardMeta {
        step: PipelineStep::Deconvolution,
        subtitle: "Regularized Richardson-Lucy with Moffat PSF & SNR deringing on the starless branch.",
    },
    JourneyCardMeta {
        step: PipelineStep::Denoise,
        subtitle: "4-scale À Trous wavelet shrinkage & ONNX denoise on starless luminance & chrominance.",
    },
    JourneyCardMeta {
        step: PipelineStep::StretchGhs,
        subtitle: "Generalized Hyperbolic Stretch permanently lifting linear starless data to display space.",
    },
    JourneyCardMeta {
        step: PipelineStep::LocalContrast,
        subtitle: "Multi-scale CIELAB L* CLAHE enhancing nebula filaments while guarding sky.",
    },
    JourneyCardMeta {
        step: PipelineStep::StarRecomposition,
        subtitle: "Independent Arcsinh star stretch & Screen Blend merge back into non-linear canvas.",
    },
    JourneyCardMeta {
        step: PipelineStep::Vibrance,
        subtitle: "Adaptive saturation & blue-reflection / warm-dust hue enhancement in HSL.",
    },
    JourneyCardMeta {
        step: PipelineStep::ColourNeutralization,
        subtitle: "Subtractive Chromatic Noise Reduction clamping excess residual green cast.",
    },
    JourneyCardMeta {
        step: PipelineStep::FinalAdjustment,
        subtitle: "Monotone cubic-spline RGB/L curves, levels, crop/rotate & 16-bit/JPEG export.",
    },
];

pub fn render_journey_grid(app: &mut AstroStudioApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let theme = app.theme();

    egui::CentralPanel::default().show(ui, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.heading("Astrophotography Step-by-Step Journey");
                ui.add_space(12.0);
                for target in SampleTarget::ALL {
                    let selected = !app.is_custom_upload && app.selected_sample == Some(target);
                    if ui.selectable_label(selected, target.label()).clicked() {
                        app.load_sample_target(target, &ctx);
                    }
                }
            });
            ui.label(
                RichText::new("Follow all active Phase 1-4 branching stages from raw linear FITS exposure to finished cubic-spline curves. Click any card to inspect live.")
                    .small()
                    .color(theme.text_secondary),
            );
            ui.separator();
            if app.full_image.is_none() {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("No image loaded yet — return to Studio to upload a file, or pick a built-in practice target above.")
                        .color(theme.warning),
                );
                ui.add_space(8.0);
            }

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
                app.mobile_tab = MobileTab::View;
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
    let theme = app.theme();
    let step = meta.step;
    let is_selected = app.active_step == step;
    let stroke_color = if is_selected { theme.border_active } else { theme.border_subtle };

    let mut opened = false;
    egui::Frame::group(ui.style())
        .fill(theme.bg_panel)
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
                            .color(theme.text_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(m) = app.stage_metrics.iter().find(|m| m.step == step) {
                            ui.label(
                                RichText::new(&m.badge)
                                    .small()
                                    .monospace()
                                    .color(theme.success),
                            );
                        }
                    });
                });

                ui.add_space(4.0);
                if let Some(thumb) = app.thumbnails.get(&step) {
                    let aspect = (thumb.height.max(1) as f32 / thumb.width.max(1) as f32).max(0.2);
                    let target_h = (inner_w * aspect).min(200.0);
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
                        RichText::new(meta.subtitle).small().color(theme.text_secondary),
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
