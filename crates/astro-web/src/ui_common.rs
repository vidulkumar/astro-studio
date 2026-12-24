//! Reusable desktop and mobile UI components: mode toggle, preset picker,
//! sample picker, active pipeline chain bar, and grouped step toggle rows.

use astro_core::{PRESETS, PipelineStep, PresetId, preset_info};
use egui::{RichText, Stroke, Vec2};

use crate::samples::StudioSample;
use crate::state::{
    AstroStudioApp, CompareReference, EditorExperience, PipelineViewMode, WorkspaceMode,
};

struct StageGroupSpec {
    title: &'static str,
    steps: &'static [PipelineStep],
}

const STAGE_GROUPS: [StageGroupSpec; 4] = [
    StageGroupSpec {
        title: "01. Import & Prepare",
        steps: &[
            PipelineStep::SingleExposure,
            PipelineStep::Stacking,
            PipelineStep::AutoStretch,
            PipelineStep::LinearCrop,
        ],
    },
    StageGroupSpec {
        title: "02. Clean Sky & Stars",
        steps: &[
            PipelineStep::BackgroundExtraction,
            PipelineStep::StarCorrection,
            PipelineStep::ColourCalibration,
        ],
    },
    StageGroupSpec {
        title: "03. Enhance & Stretch",
        steps: &[
            PipelineStep::Deconvolution,
            PipelineStep::StarRemoval,
            PipelineStep::Denoise,
            PipelineStep::StretchGhs,
            PipelineStep::ChromaCleanup,
            PipelineStep::LocalContrast,
        ],
    },
    StageGroupSpec {
        title: "04. Finish & Export",
        steps: &[
            PipelineStep::StarRecomposition,
            PipelineStep::ColourNeutralization,
            PipelineStep::Vibrance,
            PipelineStep::FinalAdjustment,
        ],
    },
];

pub fn render_mode_segmented_toggle(
    app: &mut AstroStudioApp,
    ui: &mut egui::Ui,
    probe_prefix: &str,
) {
    let theme = app.theme();
    let mut target_mode = None;
    let total_w = ui.available_width().max(150.0);
    let btn_w = ((total_w - 6.0) * 0.5).max(70.0);

    let busy = app.is_pipeline_busy();
    ui.add_enabled_ui(!busy, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (mode, label, suffix) in [
                (EditorExperience::Beginner, "Beginner", "mode_beginner"),
                (EditorExperience::Advanced, "Advanced", "mode_advanced"),
            ] {
                let active = app.editor_mode == mode;
                let (fill, txt, stroke) = if active {
                    (theme.primary_cta, theme.primary_cta_text, theme.primary_cta)
                } else {
                    (theme.bg_card, theme.text_secondary, theme.border_subtle)
                };
                let btn = egui::Button::new(RichText::new(label).small().strong().color(txt))
                    .fill(fill)
                    .stroke(Stroke::new(1.0, stroke))
                    .min_size(Vec2::new(btn_w, 24.0));
                let resp = ui.add(btn);
                let key = if probe_prefix.is_empty() {
                    format!("{suffix}_btn")
                } else {
                    format!("{probe_prefix}{suffix}")
                };
                app.ui_probe.record_rect(key, resp.rect);
                if resp.clicked() && !active {
                    target_mode = Some(mode);
                }
            }
        });
    });

    if let Some(m) = target_mode {
        app.set_editor_mode(m, true);
    }
}

pub fn render_sample_picker_combo(
    app: &mut AstroStudioApp,
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    id_salt: &str,
    width: f32,
    compact: bool,
) {
    let mut chosen_sample: Option<StudioSample> = None;
    let doc_label = if app.is_custom_upload {
        app.full_image
            .as_ref()
            .map(|img| compact_name(&img.metadata.name, if compact { 12 } else { 18 }))
            .unwrap_or_else(|| "Custom".to_owned())
    } else if let Some(t) = app.selected_sample {
        if compact {
            t.short_label().to_owned()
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
            for t in StudioSample::ALL {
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
    let theme = app.theme();
    let label = match app.active_preset {
        Some(id) if app.preset_customized => format!("{} · Custom", preset_info(id).short_label),
        Some(id) => preset_info(id).short_label.to_owned(),
        None => "Custom Mix".to_owned(),
    };
    let rec_info = app.recommended_preset.clone();
    let has_active_edits = !app.params.enabled_processing_steps().is_empty();
    let mut picked: Option<PresetId> = None;
    let mut pick_auto_match = false;
    let mut resync_all = false;

    let combo_resp = egui::ComboBox::from_id_salt(id_salt)
        .selected_text(label)
        .width(width)
        .show_ui(ui, |ui| {
            ui.set_min_width(265.0);
            let match_lbl = rec_info
                .as_ref()
                .map(|r| format!("★ Auto Match ({})", preset_info(r.preset).short_label))
                .unwrap_or_else(|| "★ Auto Match Best Preset".to_owned());
            let match_tip = rec_info
                .as_ref()
                .map(|r| r.reason.as_str())
                .unwrap_or("Inspect this frame and apply the best matching preset with Auto-tuning");
            let m_resp = ui
                .selectable_label(false, RichText::new(match_lbl).strong().color(theme.accent))
                .on_hover_text(match_tip);
            app.ui_probe.record_rect("preset_opt_auto_match", m_resp.rect);
            if m_resp.clicked() {
                pick_auto_match = true;
            }

            if has_active_edits {
                let r_resp = ui
                    .selectable_label(false, "↻ Auto-Tune All Active Steps")
                    .on_hover_text(
                        "Re-run Auto sequentially across all currently enabled editing steps",
                    );
                app.ui_probe
                    .record_rect("preset_opt_resync_all", r_resp.rect);
                if r_resp.clicked() {
                    resync_all = true;
                }
            }
            ui.separator();

            for preset in PRESETS {
                let selected = app.active_preset == Some(preset.id);
                let is_rec = rec_info.as_ref().is_some_and(|r| r.preset == preset.id);
                let opt_text = if is_rec {
                    format!("{} ★", preset.name)
                } else {
                    preset.name.to_owned()
                };
                let resp = ui.selectable_label(selected, opt_text);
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

    if pick_auto_match {
        app.apply_recommended_preset();
    } else if resync_all {
        app.auto_tune_all_enabled_steps();
    } else if let Some(id) = picked {
        app.apply_preset(id);
    }
}

/// Renders interactive step rows grouped into 4 collapsible darkroom chapters on desktop,
/// or a compact touch list on mobile.
pub fn render_step_list_rows(app: &mut AstroStudioApp, ui: &mut egui::Ui, is_mobile: bool) {
    let mut clicked_step: Option<PipelineStep> = None;
    let mut toggle_step: Option<PipelineStep> = None;

    if is_mobile {
        for step in PipelineStep::ALL {
            draw_step_row(app, ui, step, true, &mut clicked_step, &mut toggle_step);
        }
    } else {
        let theme = app.theme();
        ui.spacing_mut().item_spacing.y = 2.0;
        for (idx, group) in STAGE_GROUPS.iter().enumerate() {
            let collapsed = app.collapsed_groups[idx];
            let active_in_group = group
                .steps
                .iter()
                .filter(|s| s.is_active_current() && app.params.is_step_enabled(**s))
                .count();
            let toggle_glyph = if collapsed { "▸" } else { "▾" };
            let contains_selected = group.steps.contains(&app.active_step);
            let hdr_col = if contains_selected {
                theme.info_amber
            } else {
                theme.text_secondary
            };

            ui.horizontal(|ui| {
                let hdr_resp = ui.selectable_label(
                    false,
                    RichText::new(format!("{toggle_glyph} {}", group.title))
                        .small()
                        .strong()
                        .color(hdr_col),
                );
                app.ui_probe
                    .record_rect(format!("sidebar_group_{idx}"), hdr_resp.rect);
                if hdr_resp.clicked() {
                    app.collapsed_groups[idx] = !app.collapsed_groups[idx];
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{active_in_group}/{}", group.steps.len()))
                            .small()
                            .monospace()
                            .color(theme.text_muted),
                    );
                });
            });

            if !app.collapsed_groups[idx] {
                for &step in group.steps {
                    draw_step_row(app, ui, step, false, &mut clicked_step, &mut toggle_step);
                }
            }
            if idx + 1 < STAGE_GROUPS.len() {
                ui.add_space(2.0);
            }
        }
    }

    if let Some(step) = clicked_step {
        app.select_step(step);
    } else if let Some(step) = toggle_step {
        app.toggle_step_enabled(step);
    }
}

fn draw_step_row(
    app: &mut AstroStudioApp,
    ui: &mut egui::Ui,
    step: PipelineStep,
    is_mobile: bool,
    clicked_step: &mut Option<PipelineStep>,
    toggle_step: &mut Option<PipelineStep>,
) {
    let theme = app.theme();
    let selected = app.active_step == step;
    let available = step.is_active_current();
    let enabled = app.params.is_step_enabled(step);

    let num_color = if selected {
        theme.info_amber
    } else if !available {
        theme.text_muted.linear_multiply(0.65)
    } else if enabled {
        theme.text_primary
    } else {
        theme.text_muted
    };

    let (status_glyph, glyph_col) = if !available {
        ("·", theme.text_muted.linear_multiply(0.6))
    } else if enabled {
        ("✓", theme.success)
    } else {
        ("○", theme.text_muted.linear_multiply(0.75))
    };

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(RichText::new(status_glyph).small().strong().color(glyph_col));
        ui.label(
            RichText::new(format!("{:02}", step.number()))
                .small()
                .monospace()
                .color(num_color),
        );

        let label_text = if available {
            step.short_name().to_owned()
        } else {
            format!("{} (soon)", step.short_name())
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
            *clicked_step = Some(step);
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
            ui.label(
                RichText::new(metric)
                    .small()
                    .monospace()
                    .color(theme.info_amber),
            );
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if is_mobile {
                // Leave clearance for the vertical ScrollArea bar so mobile taps never miss.
                ui.add_space(14.0);
            }
            if app.params.step_enabled_mut(step).is_some() {
                let pill_w = if is_mobile { 38.0 } else { 32.0 };
                let pill_h = if is_mobile { 21.0 } else { 16.0 };
                let (fill, txt_col, stroke_col, lbl) = if enabled {
                    (
                        theme.accent_fill,
                        theme.text_primary,
                        theme.border_active,
                        "ON",
                    )
                } else {
                    (theme.bg_card, theme.text_muted, theme.border_subtle, "OFF")
                };
                let btn = egui::Button::new(
                    RichText::new(lbl)
                        .small()
                        .strong()
                        .monospace()
                        .color(txt_col),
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
                    *toggle_step = Some(step);
                }
            }
        });
    });
}

/// Renders the slim darkroom chain bar above the canvas with presets, active step trail, and View/Compare controls.
pub fn render_active_chain_bar(app: &mut AstroStudioApp, ui: &mut egui::Ui, is_compact: bool) {
    if app.full_image.is_none() {
        return;
    }
    let theme = app.theme();
    let enabled_steps = app.params.enabled_processing_steps();
    let mut jump_to: Option<PipelineStep> = None;
    let mut apply_auto_match = false;
    let mut refresh = false;

    egui::Frame::NONE
        .fill(theme.bg_panel)
        .stroke(Stroke::new(1.0, theme.border_subtle))
        .inner_margin(egui::Margin::symmetric(8, if is_compact { 3 } else { 4 }))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if !is_compact {
                    let busy = app.is_pipeline_busy();
                    let preset_lbl = if app.editor_mode == EditorExperience::Beginner {
                        "Recipe:"
                    } else {
                        "Preset:"
                    };
                    ui.label(
                        RichText::new(preset_lbl)
                            .small()
                            .strong()
                            .color(theme.text_secondary),
                    );
                    ui.add_enabled_ui(!busy, |ui| {
                        render_preset_combo(app, ui, "chain_preset_combo", 136.0, "preset_picker");
                        let match_tip = app
                            .recommended_preset
                            .as_ref()
                            .map(|r| {
                                format!(
                                    "Recommended: {} — {}",
                                    preset_info(r.preset).name,
                                    r.reason
                                )
                            })
                            .unwrap_or_else(|| {
                                "Auto-pick the best preset and auto-tune all its active steps"
                                    .to_owned()
                            });
                        let am_btn = egui::Button::new(
                            RichText::new("★ Auto Match")
                                .small()
                                .strong()
                                .color(theme.info_amber),
                        )
                        .fill(theme.bg_card)
                        .stroke(Stroke::new(1.0, theme.border_copper));
                        let am_resp = ui.add(am_btn).on_hover_text(match_tip);
                        app.ui_probe
                            .record_rect("auto_match_preset_btn", am_resp.rect);
                        if am_resp.clicked() {
                            apply_auto_match = true;
                        }
                    });
                    ui.separator();
                }

                let busy = app.is_pipeline_busy();
                let active_label = if enabled_steps.is_empty() {
                    if app.params.stf.enabled {
                        "Preview only (Steps 04–17 OFF)".to_owned()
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
                } else if app.editor_mode == EditorExperience::Beginner && !is_compact {
                    ui.label(
                        RichText::new(format!(
                            "✓ {} enhancements active",
                            enabled_steps.len()
                        ))
                        .small()
                        .color(theme.success),
                    );
                } else {
                    let prefix = if is_compact { "Active:" } else { "Applied:" };
                    ui.label(
                        RichText::new(prefix)
                            .small()
                            .color(theme.text_secondary),
                    );
                    let eval_num = app.effective_eval_step().number();
                    let show_max = if is_compact {
                        3
                    } else {
                        ((ui.available_width() - 540.0) / 102.0)
                            .floor()
                            .clamp(2.0, 5.0) as usize
                    };
                    ui.add_enabled_ui(!busy, |ui| {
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
                                theme.info_amber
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
                    });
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
                    ui.add_enabled_ui(!busy, |ui| {
                        if !is_compact {
                            let cmp_lbl = match app.compare_ref {
                                CompareReference::Original => "Before: Raw",
                                CompareReference::PreviousStep => "Before: Prev Step",
                            };
                            let cmp_resp = ui.selectable_label(
                                app.compare_ref == CompareReference::PreviousStep,
                                RichText::new(cmp_lbl).small(),
                            );
                            app.ui_probe
                                .record_rect("compare_ref_toggle", cmp_resp.rect);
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
                        app.ui_probe
                            .record_rect("view_mode_toggle", view_resp.rect);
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
        });

    if apply_auto_match {
        app.apply_recommended_preset();
    } else if let Some(step) = jump_to {
        app.select_step(step);
    } else if refresh {
        app.enqueue_or_sync_active_stage(false, 255);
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
