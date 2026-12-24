use std::collections::BTreeMap;

#[cfg(target_arch = "wasm32")]
use astro_core::PipelineStep;
#[cfg(target_arch = "wasm32")]
use astro_core::preset_info;

use crate::state::AstroStudioApp;
#[cfg(target_arch = "wasm32")]
use crate::state::{CompareReference, MobileTab, PipelineViewMode, WorkspaceMode};

#[cfg(target_arch = "wasm32")]
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ProbeSnapshot<'a> {
    is_compact: bool,
    editor_mode: &'static str,
    workspace_mode: &'static str,
    mobile_tab: &'static str,
    view_mode: &'static str,
    compare_ref: &'static str,
    can_undo: bool,
    can_redo: bool,
    history_len: usize,
    side_by_side: bool,
    wipe_enabled: bool,
    saved: bool,
    active_preset: &'a str,
    recommended_preset: &'a str,
    preset_customized: bool,
    enabled_count: usize,
    auto_synced_count: usize,
    has_image: bool,
    loaded_name: &'a str,
    upload_state: &'static str,
    upload_pct: u32,
    upload_stage: &'a str,
    upload_expected_sec: f64,
    upload_remaining_sec: f64,
    upload_error: &'a str,
    active_step: u8,
    active_step_slug: &'static str,
    active_step_name: &'static str,
    total_steps: usize,
    show_control_tips: bool,
    pollution_map_on: bool,
    bg_mode: &'static str,
    scnr_channel: &'static str,
    linear_crop_left: f32,
    ghs_stretch_factor: f32,
    ghs_highlight_protection: f32,
    ghs_pollution_rolloff: f32,
    stf_enabled: bool,
    stf_linked: bool,
    gpu_stf_active: bool,
    live_finishing: bool,
    active_live_finishing: bool,
    pipeline_busy: bool,
    pending_commit: bool,
    render_frame: u64,
    ready: bool,
    enabled: BTreeMap<String, bool>,
    auto_synced: BTreeMap<String, bool>,
    rects: BTreeMap<String, [f64; 4]>,
}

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

    #[cfg(test)]
    pub fn rect(&self, key: &str) -> Option<[f32; 4]> {
        self.rects.get(key).copied()
    }

    #[cfg(target_arch = "wasm32")]
    pub fn build_snapshot_json(&self, app: &AstroStudioApp, is_compact: bool) -> String {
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

        let mut enabled = BTreeMap::new();
        let mut auto_synced = BTreeMap::new();
        for step in PipelineStep::ACTIVE_CURRENT {
            if step.number() >= 3 {
                let key = step.number().to_string();
                enabled.insert(key.clone(), app.params.is_step_enabled(step));
                auto_synced.insert(key, app.is_step_auto_synced(step));
            }
        }

        let round1 = |v: f32| -> f64 { (f64::from(v) * 10.0).round() / 10.0 };
        let rects = self
            .rects
            .iter()
            .map(|(k, r)| (k.clone(), [round1(r[0]), round1(r[1]), round1(r[2]), round1(r[3])]))
            .collect();

        let snap = ProbeSnapshot {
            is_compact,
            editor_mode: app.editor_mode.slug(),
            workspace_mode: ws,
            mobile_tab: tab,
            view_mode,
            compare_ref,
            can_undo: app.history.can_undo(),
            can_redo: app.history.can_redo(),
            history_len: app.history.undo_len(),
            side_by_side: app.compare.side_by_side,
            wipe_enabled: app.compare.wipe_enabled,
            saved: app.recipe_saved_label.is_some(),
            active_preset,
            recommended_preset,
            preset_customized: app.preset_customized,
            enabled_count,
            auto_synced_count,
            has_image: app.full_image.is_some(),
            loaded_name,
            upload_state,
            upload_pct,
            upload_stage,
            upload_expected_sec: upload_exp,
            upload_remaining_sec: upload_rem,
            upload_error: upload_err,
            active_step: app.active_step.number(),
            active_step_slug: app.active_step.slug(),
            active_step_name: app.active_step.name(),
            total_steps: PipelineStep::ALL.len(),
            show_control_tips: app.show_control_tips,
            pollution_map_on: app.params.background.show_pollution_map,
            bg_mode: app.params.background.mode.label(),
            scnr_channel: app.params.scnr.channel.label(),
            linear_crop_left: app.params.linear_crop.left,
            ghs_stretch_factor: app.params.ghs.stretch_factor,
            ghs_highlight_protection: app.params.ghs.highlight_protection,
            ghs_pollution_rolloff: app.params.ghs.pollution_rolloff,
            stf_enabled: app.params.stf.enabled,
            stf_linked: app.params.stf.linked,
            gpu_stf_active: app.should_apply_stf_on_gpu(),
            live_finishing: app.active_live_finishing,
            active_live_finishing: app.active_live_finishing,
            pipeline_busy: app.is_pipeline_busy(),
            pending_commit: app.pending_commit.is_some(),
            render_frame: app.frame_counter,
            ready: app.ready_notified,
            enabled,
            auto_synced,
            rects,
        };
        serde_json::to_string(&snap).unwrap_or_default()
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
