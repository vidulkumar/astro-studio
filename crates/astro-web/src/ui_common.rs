//! Reusable desktop and mobile UI components: preset picker, sample picker,
//! active pipeline chain bar, and step toggle rows.

use astro_core::{PRESETS, PipelineStep, PresetId, SampleTarget, preset_info};
use egui::{RichText, Stroke, Vec2};

use crate::state::{AstroStudioApp, CompareReference, PipelineViewMode, WorkspaceMode};

pub fn render_sample_picker_combo(
    app: &mut AstroStudioApp,
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    id_salt: &str,
    width: f32,
    compact: bool,
) {
    let mut chosen_sample: Option<SampleTarget> = None;
    let doc_label = if app.is_custom_upload {
        app.full_image
            .as_ref()
            .map(|img| compact_name(&img.metadata.name, if compact { 12 } else { 18 }))
            .unwrap_or_else(|| "Custom".to_owned())
    } else if let Some(t) = app.selected_sample {
        if compact {
            match t {
                SampleTarget::RhoOphiuchi => "Rho Oph".to_owned(),
                SampleTarget::OrionM42 => "M42 Orion".to_owned(),
                SampleTarget::AndromedaM31 => "M31 Gal".to_owned(),
            }
        } else {
            t.label().to_owned()
        }
    } else if compact {
        "Samples".to_owned()
    } else {
        "Samples…".to_owned()
    };

    egui::ComboBox::from_id_salt(id_salt)
        .selected_text(doc_label)
        .width(width)
        .show_ui(ui, |ui| {
            for t in SampleTarget::ALL {
                let selected = !app.is_custom_upload && app.selected_sample == Some(t);
                if ui.selectable_label(selected, t.label()).clicked() {
                    chosen_sample = Some(t);
                }
            }
        });
    if let Some(target) = chosen_sample {
        app.load_sample_target(target, ctx);
    }
}

pub fn render_preset_combo(
    app: &mut AstroStudioApp,
    ui: &mut egui::Ui,
    id_salt: &str,
    width: f32,
    probe_key: &str,
) {
    let label = app
        .active_preset
        .map(|id| preset_info(id).short_label)
        .unwrap_or("Custom Mix");
    let mut picked: Option<PresetId> = None;

    let combo_resp = egui::ComboBox::from_id_salt(id_salt)
        .selected_text(label)
        .width(width)
        .show_ui(ui, |ui| {
            ui.set_min_width(250.0);
            for preset in PRESETS {
                let selected = app.active_preset == Some(preset.id);
                let resp = ui.selectable_label(selected, preset.name);
                app.ui_probe
                    .record_rect(format!("preset_opt_{}", preset.slug), resp.rect);
                if resp.hovered() {
                    resp.clone().on_hover_text(preset.summary);
                }
                if resp.clicked() {
                    picked = Some(preset.id);
                }
            }
        });
    app.ui_probe.record_rect(probe_key, combo_resp.response.rect);

    if let Some(id) = picked {
        app.apply_preset(id);
    }
}

/// Renders interactive step rows with clear `ON`/`OFF` pills and applied indicators.
pub fn render_step_list_rows(app: &mut AstroStudioApp, ui: &mut egui::Ui, is_mobile: bool) {
    let theme = app.theme();
    let mut clicked_step: Option<PipelineStep> = None;
    let mut toggle_step: Option<PipelineStep> = None;
    let mut last_group = "";

    for step in PipelineStep::ALL {
        if !is_mobile {
            let group = match step.number() {
                1..=7 => "LINEAR TRUNK",
                8 => "DAG STAR FORK",
                9..=13 => "STARLESS BRANCH",
                14 => "MERGE",
                _ => "FINISHING",
            };
            if group != last_group {
                if !last_group.is_empty() {
                    ui.add_space(5.0);
                }
                ui.label(
                    RichText::new(group)
                        .small()
                        .strong()
                        .color(theme.text_muted),
                );
                last_group = group;
            }
        }

        let selected = app.active_step == step;
        let available = step.is_active_current();
        let enabled = app.params.is_step_enabled(step);

        let num_color = if selected {
            theme.accent
        } else if !available {
            theme.text_muted.linear_multiply(0.65)
        } else if enabled {
            theme.text_primary
        } else {
            theme.text_muted
        };

        let dot = if !available {
            "○"
        } else if enabled {
            "●"
        } else {
            "○"
        };
        let dot_color = if enabled && available {
            theme.success
        } else {
            theme.text_muted.linear_multiply(0.6)
        };

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(dot).small().color(dot_color));
            ui.label(
                RichText::new(format!("{:02}", step.number()))
                    .small()
                    .monospace()
                    .color(num_color),
            );

            let label_text = if available {
                step.name().to_owned()
            } else {
                format!("{} (soon)", step.name())
            };
            let text_color = if selected || (available && enabled) {
                theme.text_primary
            } else {
                theme.text_muted
            };
            let text = if selected {
                RichText::new(label_text).strong().color(text_color)
            } else {
                RichText::new(label_text).color(text_color)
            };
            let label_resp = ui.selectable_label(selected, text);
            let step_key = if is_mobile {
                format!("mobile_step_{}", step.number())
            } else {
                format!("sidebar_step_{}", step.number())
            };
            app.ui_probe.record_rect(step_key, label_resp.rect);
            if label_resp.clicked() {
                clicked_step = Some(step);
                if !is_mobile {
                    app.workspace_mode = WorkspaceMode::Studio;
                }
            }

            if is_mobile
                && enabled
                && let Some(metric) = app
                    .stage_metrics
                    .iter()
                    .find(|m| m.step == step)
                    .map(|m| m.badge.as_str())
                    .filter(|b| !b.is_empty() && *b != "Off")
            {
                ui.label(RichText::new(metric).small().monospace().color(theme.accent));
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if is_mobile {
                    // Leave clearance for the vertical ScrollArea bar so mobile taps never miss.
                    ui.add_space(14.0);
                }
                if app.params.step_enabled_mut(step).is_some() {
                    let pill_w = if is_mobile { 38.0 } else { 32.0 };
                    let pill_h = if is_mobile { 21.0 } else { 18.0 };
                    let (fill, txt_col, stroke_col, lbl) = if enabled {
                        (theme.accent_fill, theme.text_primary, theme.border_active, "ON")
                    } else {
                        (
                            theme.bg_card,
                            theme.text_muted,
                            theme.border_subtle,
                            "OFF",
                        )
                    };
                    let btn = egui::Button::new(
                        RichText::new(lbl).small().strong().monospace().color(txt_col),
                    )
                    .fill(fill)
                    .stroke(Stroke::new(1.0, stroke_col))
                    .min_size(Vec2::new(pill_w, pill_h));
                    let resp = ui.add(btn);
                    let chk_key = if is_mobile {
                        format!("mobile_chk_{}", step.number())
                    } else {
                        format!("sidebar_chk_{}", step.number())
                    };
                    app.ui_probe.record_rect(chk_key, resp.rect);
                    if resp.clicked() {
                        toggle_step = Some(step);
                    }
                }
            });
        });
    }

    if let Some(step) = clicked_step {
        app.select_step(step);
    } else if let Some(step) = toggle_step {
        app.toggle_step_enabled(step);
    }
}

/// Renders a slim active-chain bar above the canvas showing enabled steps, presets, and View/Compare modes.
pub fn render_active_chain_bar(app: &mut AstroStudioApp, ui: &mut egui::Ui, is_compact: bool) {
    if app.full_image.is_none() {
        return;
    }
    let theme = app.theme();
    let enabled_steps = app.params.enabled_processing_steps();
    let mut jump_to: Option<PipelineStep> = None;
    let mut refresh = false;

    egui::Frame::NONE
        .fill(theme.bg_panel)
        .stroke(Stroke::new(1.0, theme.border_subtle))
        .inner_margin(egui::Margin::symmetric(8, if is_compact { 3 } else { 4 }))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if !is_compact {
                    ui.label(
                        RichText::new("Preset:")
                            .small()
                            .strong()
                            .color(theme.text_secondary),
                    );
                    render_preset_combo(app, ui, "chain_preset_combo", 128.0, "preset_picker");
                    ui.separator();
                }

                let active_label = if enabled_steps.is_empty() {
                    if app.params.stf.enabled {
                        "Preview only (Steps 04–15 OFF)".to_owned()
                    } else {
                        "No edits active".to_owned()
                    }
                } else {
                    String::new()
                };

                if !active_label.is_empty() {
                    ui.label(
                        RichText::new(active_label)
                            .small()
                            .color(theme.text_muted),
                    );
                } else {
                    let prefix = if is_compact { "Active:" } else { "Applied:" };
                    ui.label(
                        RichText::new(prefix)
                            .small()
                            .color(theme.text_secondary),
                    );
                    let eval_num = app.effective_eval_step().number();
                    let show_max = if is_compact { 4 } else { 8 };
                    for (idx, &step) in enabled_steps.iter().take(show_max).enumerate() {
                        if idx > 0 {
                            ui.label(RichText::new("›").small().color(theme.text_muted));
                        }
                        let applied_here = step.number() <= eval_num;
                        let selected = step == app.active_step;
                        let tag = if is_compact {
                            format!("{:02}", step.number())
                        } else {
                            format!("{:02} {}", step.number(), step.short_name())
                        };
                        let col = if selected {
                            theme.accent
                        } else if applied_here {
                            theme.text_primary
                        } else {
                            theme.text_muted
                        };
                        if ui
                            .selectable_label(selected, RichText::new(tag).small().color(col))
                            .clicked()
                        {
                            jump_to = Some(step);
                        }
                    }
                    if enabled_steps.len() > show_max {
                        ui.label(
                            RichText::new(format!("+{}", enabled_steps.len() - show_max))
                                .small()
                                .color(theme.text_muted),
                        );
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if !is_compact {
                        let cmp_lbl = match app.compare_ref {
                            CompareReference::Original => "Before: Raw",
                            CompareReference::PreviousStep => "Before: Prev Step",
                        };
                        let cmp_resp = ui.selectable_label(
                            app.compare_ref == CompareReference::PreviousStep,
                            RichText::new(cmp_lbl).small(),
                        );
                        app.ui_probe.record_rect("compare_ref_toggle", cmp_resp.rect);
                        if cmp_resp.clicked() {
                            app.compare_ref = match app.compare_ref {
                                CompareReference::Original => CompareReference::PreviousStep,
                                CompareReference::PreviousStep => CompareReference::Original,
                            };
                            refresh = true;
                        }
                    }

                    let view_lbl = match app.view_mode {
                        PipelineViewMode::UpToSelected => "View: Through Step",
                        PipelineViewMode::FinalOutput => "View: Final Output",
                    };
                    let view_resp = ui.selectable_label(
                        app.view_mode == PipelineViewMode::FinalOutput,
                        RichText::new(view_lbl).small(),
                    );
                    app.ui_probe.record_rect("view_mode_toggle", view_resp.rect);
                    if view_resp.clicked() {
                        app.view_mode = match app.view_mode {
                            PipelineViewMode::UpToSelected => PipelineViewMode::FinalOutput,
                            PipelineViewMode::FinalOutput => PipelineViewMode::UpToSelected,
                        };
                        refresh = true;
                    }
                });
            });
        });

    if let Some(step) = jump_to {
        app.select_step(step);
    } else if refresh {
        app.refresh_active_stage(false);
    }
}

pub fn compact_name(name: &str, max_chars: usize) -> String {
    let count = name.chars().count();
    if count <= max_chars {
        return name.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let prefix: String = name.chars().take(keep).collect();
    format!("{prefix}…")
}
