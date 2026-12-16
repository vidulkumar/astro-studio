use std::collections::BTreeMap;

#[cfg(target_arch = "wasm32")]
use astro_core::PipelineStep;
#[cfg(target_arch = "wasm32")]
use astro_core::preset_info;

use crate::state::AstroStudioApp;
#[cfg(target_arch = "wasm32")]
use crate::state::{CompareReference, MobileTab, PipelineViewMode, WorkspaceMode};

/// Read-only layout and state probe exposed on `window.__astroUi` in WASM builds
/// so automated UI tests can locate real widgets without guessing fixed pixel offsets.
#[derive(Default)]
pub struct UiProbe {
    rects: BTreeMap<String, [f32; 4]>,
    #[cfg(target_arch = "wasm32")]
    last_json: String,
}

impl UiProbe {
    pub fn begin_frame(&mut self) {
        self.rects.clear();
    }

    pub fn record_rect(&mut self, key: impl Into<String>, rect: egui::Rect) {
        self.rects.insert(
            key.into(),
            [rect.min.x, rect.min.y, rect.width(), rect.height()],
        );
    }

    #[cfg(target_arch = "wasm32")]
    pub fn build_snapshot_json(&self, app: &AstroStudioApp, is_compact: bool) -> String {
        use std::fmt::Write;

        let mut out = String::with_capacity(2600);
        let ws = match app.workspace_mode {
            WorkspaceMode::Studio => "studio",
            WorkspaceMode::JourneyGrid => "journey",
        };
        let tab = match app.mobile_tab {
            MobileTab::View => "view",
            MobileTab::Steps => "steps",
            MobileTab::Adjust => "adjust",
            MobileTab::Compare => "compare",
            MobileTab::Journey => "journey",
        };
        let view_mode = match app.view_mode {
            PipelineViewMode::UpToSelected => "step",
            PipelineViewMode::FinalOutput => "final",
        };
        let compare_ref = match app.compare_ref {
            CompareReference::Original => "original",
            CompareReference::PreviousStep => "prev",
        };
        let active_preset = app
            .active_preset
            .map(|id| preset_info(id).slug)
            .unwrap_or("");
        let recommended_preset = app
            .recommended_preset
            .as_ref()
            .map(|r| preset_info(r.preset).slug)
            .unwrap_or("");
        let enabled_count = app.params.enabled_processing_steps().len();
        let auto_synced_count = PipelineStep::ACTIVE_CURRENT
            .iter()
            .filter(|&&s| s.number() >= 3 && app.is_step_auto_synced(s))
            .count();

        let upload_state = if app.upload_job.is_some() {
            "loading"
        } else if app.upload_error.is_some() && app.full_image.is_none() {
            "error"
        } else if app.full_image.is_some() {
            "ready"
        } else {
            "idle"
        };
        let (upload_pct, upload_stage, upload_exp, upload_rem) =
            if let Some(snap) = &app.last_upload_snapshot {
                (
                    (snap.fraction * 100.0).round() as u32,
                    snap.stage_label.as_str(),
                    snap.expected_sec,
                    snap.remaining_sec,
                )
            } else if app.full_image.is_some() {
                (100, "", 0.0, 0.0)
            } else {
                (0, "", 0.0, 0.0)
            };
        let loaded_name = app
            .full_image
            .as_ref()
            .map(|i| i.metadata.name.as_str())
            .unwrap_or("");
        let upload_err = app
            .upload_error
            .as_ref()
            .map(|e| e.message.as_str())
            .unwrap_or("");

        let _ = write!(
            out,
            "{{\"isCompact\":{},\"editorMode\":\"{}\",\"workspaceMode\":\"{}\",\"mobileTab\":\"{}\",\"viewMode\":\"{}\",\"compareRef\":\"{}\",\"canUndo\":{},\"canRedo\":{},\"historyLen\":{},\"sideBySide\":{},\"wipeEnabled\":{},\"saved\":{},\"activePreset\":\"{}\",\"recommendedPreset\":\"{}\",\"presetCustomized\":{},\"enabledCount\":{},\"autoSyncedCount\":{},\"hasImage\":{},\"loadedName\":\"{}\",\"uploadState\":\"{}\",\"uploadPct\":{},\"uploadStage\":\"{}\",\"uploadExpectedSec\":{:.2},\"uploadRemainingSec\":{:.2},\"uploadError\":\"{}\",\"activeStep\":{},\"activeStepSlug\":\"{}\",\"activeStepName\":\"{}\",\"totalSteps\":{},\"showControlTips\":{},\"pollutionMapOn\":{},\"bgMode\":\"{}\",\"scnrChannel\":\"{}\",\"linearCropLeft\":{:.4},\"ghsStretchFactor\":{:.4},\"ghsPollutionRolloff\":{:.4},\"stfEnabled\":{},\"stfLinked\":{},\"gpuStfActive\":{},\"liveFinishing\":{},\"ready\":{},\"enabled\":{{",
            is_compact,
            app.editor_mode.slug(),
            ws,
            tab,
            view_mode,
            compare_ref,
            app.history.can_undo(),
            app.history.can_redo(),
            app.history.undo_len(),
            app.compare.side_by_side,
            app.compare.wipe_enabled,
            app.recipe_saved_label.is_some(),
            json_escape(active_preset),
            json_escape(recommended_preset),
            app.preset_customized,
            enabled_count,
            auto_synced_count,
            app.full_image.is_some(),
            json_escape(loaded_name),
            upload_state,
            upload_pct,
            json_escape(upload_stage),
            upload_exp,
            upload_rem,
            json_escape(upload_err),
            app.active_step.number(),
            app.active_step.slug(),
            json_escape(app.active_step.name()),
            PipelineStep::ALL.len(),
            app.show_control_tips,
            app.params.background.show_pollution_map,
            json_escape(app.params.background.mode.label()),
            json_escape(app.params.scnr.channel.label()),
            app.params.linear_crop.left,
            app.params.ghs.stretch_factor,
            app.params.ghs.pollution_rolloff,
            app.params.stf.enabled,
            app.params.stf.linked,
            app.should_apply_stf_on_gpu(),
            app.is_live_gpu_finishing_active(),
            app.ready_notified,
        );

        let mut first = true;
        for step in PipelineStep::ACTIVE_CURRENT {
            if step.number() >= 3 {
                if !first {
                    out.push(',');
                }
                first = false;
                let _ = write!(
                    out,
                    "\"{}\":{}",
                    step.number(),
                    app.params.is_step_enabled(step)
                );
            }
        }

        out.push_str("},\"autoSynced\":{");
        let mut first_auto = true;
        for step in PipelineStep::ACTIVE_CURRENT {
            if step.number() >= 3 {
                if !first_auto {
                    out.push(',');
                }
                first_auto = false;
                let _ = write!(
                    out,
                    "\"{}\":{}",
                    step.number(),
                    app.is_step_auto_synced(step)
                );
            }
        }

        out.push_str("},\"rects\":{");
        for (idx, (k, r)) in self.rects.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "\"{}\":[{:.1},{:.1},{:.1},{:.1}]",
                json_escape(k),
                r[0],
                r[1],
                r[2],
                r[3]
            );
        }
        out.push_str("}}");
        out
    }

    pub fn publish_app(app: &mut AstroStudioApp, is_compact: bool) {
        #[cfg(target_arch = "wasm32")]
        {
            let json = app.ui_probe.build_snapshot_json(app, is_compact);
            if json == app.ui_probe.last_json {
                return;
            }
            if let Some(window) = web_sys::window()
                && let Ok(parsed) = js_sys::JSON::parse(&json)
                && js_sys::Reflect::set(&window, &"__astroUi".into(), &parsed).is_ok()
            {
                app.ui_probe.last_json = json;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (app, is_compact);
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn json_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}
