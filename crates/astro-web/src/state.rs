use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use astro_core::{
    AstroImage, BayerPattern, CurveChannel, DagPipelineCache, EditHistory, HistoryEntry,
    ImageDiagnostic, ImageStats, PipelineParams, PipelineStep, PresetId, PresetRecommendation,
    StfParams, build_combined_curve_lut_rgba, build_preset_params, compute_stats,
    detect_black_borders, preset_info, recommend_preset, resync_auto_steps,
};
use astro_gpu::{CompareOverlayConfig, ViewportState};

use crate::ai_bridge::{AiEvent, AiStatus, is_ai_available, refresh_cached_models_async};
use crate::async_events::{
    consume_staged_upload_if_present_wrap, initial_preset_from_url, initial_sample_from_url,
    set_body_ready_flag,
};
use crate::file_dialog::trigger_sample_fetch;
use crate::opfs::{OpfsEvent, OpfsStatus, is_opfs_available};
use crate::pipeline_job::{PendingControlCommit, PipelineJob, PipelineJobKind};
use crate::samples::StudioSample;
use crate::theme::{ThemePreset, ThemeTokens};
use crate::upload_job::{ExportJob, UploadError, UploadJob, UploadProgressSnapshot, now_sec};

#[derive(Debug, Clone, Copy)]
pub struct PendingUrlSampleSetup {
    pub preset: Option<PresetId>,
    pub step: Option<PipelineStep>,
    pub enable_step: bool,
}

pub const PROXY_MAX_LONG_EDGE: u32 = 2048;
pub const MOBILE_PROXY_MAX_LONG_EDGE: u32 = 960;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct UploadBanner {
    pub kind: BannerKind,
    pub text: String,
    pub created_at_sec: Option<f64>,
}

impl UploadBanner {
    pub fn info(text: impl Into<String>, now_sec: Option<f64>) -> Self {
        Self {
            kind: BannerKind::Info,
            text: text.into(),
            created_at_sec: now_sec,
        }
    }

    pub fn success(text: impl Into<String>, now_sec: Option<f64>) -> Self {
        Self {
            kind: BannerKind::Success,
            text: text.into(),
            created_at_sec: now_sec,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            kind: BannerKind::Error,
            text: text.into(),
            created_at_sec: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorExperience {
    Beginner,
    #[default]
    Advanced,
}

impl EditorExperience {
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Beginner => "beginner",
            Self::Advanced => "advanced",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkspaceMode {
    #[default]
    Studio,
    JourneyGrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MobileTab {
    #[default]
    View,
    Steps,
    Adjust,
    Compare,
    Journey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PipelineViewMode {
    /// Shows cumulative edits strictly up through `active_step` using only enabled steps.
    #[default]
    UpToSelected,
    /// Shows the full chain through Step 15 using all currently enabled steps.
    FinalOutput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompareReference {
    #[default]
    Original,
    PreviousStep,
}

pub struct StepThumbnail {
    pub texture: egui::TextureHandle,
    pub width: u32,
    pub height: u32,
}

pub struct AstroStudioApp {
    pub editor_mode: EditorExperience,
    pub collapsed_groups: [bool; 4],
    pub workspace_mode: WorkspaceMode,
    pub mobile_tab: MobileTab,
    pub theme_preset: ThemePreset,
    pub selected_sample: Option<StudioSample>,
    pub pending_sample_target: Option<(u64, StudioSample)>,
    pub pending_url_sample_setup: Option<PendingUrlSampleSetup>,
    pub active_preset: Option<PresetId>,
    pub recommended_preset: Option<PresetRecommendation>,
    pub preset_customized: bool,
    pub auto_synced_steps: [bool; 18],
    pub step_auto_notes: HashMap<PipelineStep, String>,
    pub pending_downstream_resync_after: Option<u8>,
    pub history: EditHistory,
    pub frame_pre_edit_snapshot: Option<HistoryEntry>,
    pub pending_edit_label: Option<String>,
    pub recipe_autosave_dirty: bool,
    pub recipe_saved_label: Option<String>,
    pub available_saved_recipe: Option<crate::storage::SavedRecipe>,
    pub view_mode: PipelineViewMode,
    pub compare_ref: CompareReference,
    pub is_custom_upload: bool,
    pub is_source_linear_dark: bool,
    pub active_load_id: u64,
    pub upload_job: Option<UploadJob>,
    pub last_upload_snapshot: Option<UploadProgressSnapshot>,
    pub upload_error: Option<UploadError>,
    pub export_job: Option<ExportJob>,
    pub upload_banner: Option<UploadBanner>,
    pub diagnostics: Vec<ImageDiagnostic>,

    pub full_image: Option<AstroImage>,
    pub raw_mono_bayer: Option<Vec<f32>>,
    pub proxy_dag: Option<DagPipelineCache>,
    pub proxy_source_gen: u64,

    pub active_rgba_cache: Option<Arc<Vec<f32>>>,
    pub active_dims: [u32; 2],
    pub active_upload_gen: u64,
    pub active_cached_gen: u64,

    pub before_rgba_cache: Option<Arc<Vec<f32>>>,
    pub before_dims: [u32; 2],
    pub before_upload_gen: u64,
    pub before_cached_gen: u64,
    pub before_stf_params: StfParams,
    pub before_stf_enabled: bool,
    pub before_is_original: bool,
    pub source_stats_cache: Option<ImageStats>,

    pub curve_lut_rgba: Arc<Vec<f32>>,
    pub curve_lut_gen: u64,
    pub active_curve_channel: CurveChannel,

    pub params: PipelineParams,
    pub active_stats: Option<ImageStats>,
    pub active_stf_params: StfParams,
    pub histogram_stretched: bool,

    pub viewport: ViewportState,
    pub compare: CompareOverlayConfig,
    pub last_canvas_px: [f32; 2],
    pub cursor_full_pos: Option<(u32, u32)>,

    pub active_step: PipelineStep,
    pub selected_bayer: BayerPattern,
    pub show_all_filmstrip_steps: bool,
    pub filmstrip_collapsed: bool,
    pub show_control_tips: bool,

    pub tour_playing: bool,
    pub tour_last_tick: f64,

    pub thumbnails: HashMap<PipelineStep, StepThumbnail>,
    pub thumbnails_dirty: bool,
    pub dirty_thumbnails_from_step: Option<u8>,
    pub deferred_thumbnails_from_step: Option<u8>,
    pub stf_thumbnails_pending: bool,
    pub pending_thumbnails: Vec<PipelineStep>,
    pub warmup_total_steps: usize,
    pub warmup_started_sec: Option<f64>,
    pub pending_auto_ghs: bool,
    pub ghs_initialized: bool,
    pub active_gpu_stf: bool,
    pub active_live_finishing: bool,
    pub active_live_finishing_step: Option<PipelineStep>,
    pub synced_live_finishing_cfg: astro_gpu::LiveFinishingConfig,
    pub pipeline_job: Option<PipelineJob>,
    pub pending_commit: Option<PendingControlCommit>,
    pub frame_counter: u64,
    pub pending_opfs_checkpoint: bool,
    pub warmup_frames_seen: u32,
    pub ready_notified: bool,
    pub stage_metrics: Vec<astro_core::StageMetric>,
    pub ui_probe: crate::ui_probe::UiProbe,

    pub status_message: String,
    pub gpu_backend_label: String,
    pub opfs: OpfsStatus,
    pub ai: AiStatus,

    pub file_tx: Sender<crate::file_dialog::PendingFileLoad>,
    pub file_rx: Receiver<crate::file_dialog::PendingFileLoad>,
    pub opfs_tx: Sender<OpfsEvent>,
    pub opfs_rx: Receiver<OpfsEvent>,
    pub ai_tx: Sender<AiEvent>,
    pub ai_rx: Receiver<AiEvent>,
}

impl AstroStudioApp {
    pub fn init(cc: &eframe::CreationContext<'_>, gpu_backend_label: String) -> Self {
        let (file_tx, file_rx) = channel();
        let (opfs_tx, opfs_rx) = channel();
        let (ai_tx, ai_rx) = channel();
        let default_params = PipelineParams::clean_start(true);
        let default_stf_enabled = default_params.stf.enabled;
        let curve_lut_rgba = Arc::new(build_combined_curve_lut_rgba(&default_params.final_adjust));

        let initial_mode = crate::async_events::initial_mode_from_url()
            .or_else(crate::storage::load_mode_pref)
            .unwrap_or(EditorExperience::Advanced);
        let collapse_filmstrip = matches!(initial_mode, EditorExperience::Beginner);

        let mut app = Self {
            editor_mode: initial_mode,
            collapsed_groups: [false; 4],
            workspace_mode: WorkspaceMode::Studio,
            mobile_tab: MobileTab::View,
            theme_preset: crate::storage::load_theme_pref().unwrap_or_default(),
            selected_sample: None,
            pending_sample_target: None,
            pending_url_sample_setup: None,
            active_preset: Some(PresetId::CleanStart),
            recommended_preset: None,
            preset_customized: false,
            auto_synced_steps: [false; 18],
            step_auto_notes: HashMap::new(),
            pending_downstream_resync_after: None,
            history: EditHistory::default(),
            frame_pre_edit_snapshot: None,
            pending_edit_label: None,
            recipe_autosave_dirty: false,
            recipe_saved_label: None,
            available_saved_recipe: None,
            view_mode: PipelineViewMode::UpToSelected,
            compare_ref: CompareReference::Original,
            is_custom_upload: false,
            is_source_linear_dark: true,
            active_load_id: 1,
            upload_job: None,
            last_upload_snapshot: None,
            upload_error: None,
            export_job: None,
            upload_banner: None,
            diagnostics: Vec::new(),
            full_image: None,
            raw_mono_bayer: None,
            proxy_dag: None,
            proxy_source_gen: 0,
            active_rgba_cache: None,
            active_dims: [1, 1],
            active_upload_gen: 0,
            active_cached_gen: 0,
            before_rgba_cache: None,
            before_dims: [1, 1],
            before_upload_gen: 0,
            before_cached_gen: 0,
            before_stf_params: StfParams::default(),
            before_stf_enabled: true,
            before_is_original: true,
            source_stats_cache: None,
            curve_lut_rgba,
            curve_lut_gen: 1,
            active_curve_channel: CurveChannel::Master,
            params: default_params,
            active_stats: None,
            active_stf_params: StfParams::default(),
            histogram_stretched: true,
            viewport: ViewportState::default(),
            compare: CompareOverlayConfig::default(),
            last_canvas_px: [960.0, 680.0],
            cursor_full_pos: None,
            active_step: PipelineStep::AutoStretch,
            selected_bayer: BayerPattern::None,
            show_all_filmstrip_steps: false,
            filmstrip_collapsed: collapse_filmstrip,
            show_control_tips: false,
            tour_playing: false,
            tour_last_tick: 0.0,
            thumbnails: HashMap::new(),
            thumbnails_dirty: false,
            dirty_thumbnails_from_step: None,
            deferred_thumbnails_from_step: None,
            stf_thumbnails_pending: false,
            pending_thumbnails: Vec::new(),
            warmup_total_steps: 0,
            warmup_started_sec: None,
            pending_auto_ghs: false,
            ghs_initialized: false,
            active_gpu_stf: default_stf_enabled,
            active_live_finishing: false,
            active_live_finishing_step: None,
            synced_live_finishing_cfg: astro_gpu::LiveFinishingConfig::default(),
            pipeline_job: None,
            pending_commit: None,
            frame_counter: 0,
            pending_opfs_checkpoint: false,
            warmup_frames_seen: 0,
            ready_notified: false,
            stage_metrics: Vec::new(),
            ui_probe: crate::ui_probe::UiProbe::default(),
            status_message: "Ready — upload an image or pick a sample".to_owned(),
            gpu_backend_label,
            opfs: OpfsStatus {
                available: is_opfs_available(),
                ..Default::default()
            },
            ai: AiStatus {
                available: is_ai_available(),
                ..Default::default()
            },
            file_tx,
            file_rx,
            opfs_tx,
            opfs_rx,
            ai_tx,
            ai_rx,
        };

        app.theme().apply(&cc.egui_ctx);
        refresh_cached_models_async(app.ai_tx.clone(), cc.egui_ctx.clone());
        let staged_id = app.next_file_load_id();
        if consume_staged_upload_if_present_wrap(&app, staged_id, &cc.egui_ctx) {
            app.upload_job = Some(UploadJob::new_reading("uploaded image".to_owned(), 0));
            app.last_upload_snapshot = app.upload_job.as_mut().map(UploadJob::snapshot);
            app.status_message = "Loading uploaded image...".to_owned();
            set_body_ready_flag(false);
        } else if let Some(target) = initial_sample_from_url() {
            app.load_sample_target(target, &cc.egui_ctx);
            app.pending_url_sample_setup = Some(PendingUrlSampleSetup {
                preset: initial_preset_from_url(),
                step: crate::async_events::initial_step_from_url(),
                enable_step: crate::async_events::initial_enable_from_url(),
            });
        } else {
            app.ready_notified = true;
            set_body_ready_flag(true);
        }
        app
    }

    pub fn theme(&self) -> ThemeTokens {
        ThemeTokens::from_preset(self.theme_preset)
    }

    pub fn is_pipeline_busy(&self) -> bool {
        self.pipeline_job.is_some()
    }

    pub fn has_eligible_downstream_resync(&self) -> bool {
        let Some(after) = self.pending_downstream_resync_after else {
            return false;
        };
        let eval_num = self.effective_eval_step().number();
        PipelineStep::ACTIVE_CURRENT.iter().any(|&s| {
            let n = s.number();
            n > after && n <= eval_num && self.is_step_auto_synced(s)
        })
    }

    /// Returns `true` only while real frame-by-frame work can progress (never spins on deferred work).
    pub fn needs_continuous_repaint(&self, ctx: &egui::Context) -> bool {
        if self.pipeline_job.is_some() {
            return true;
        }
        if ctx.input(|i| i.pointer.any_down()) {
            return false;
        }
        self.has_eligible_downstream_resync()
            || self.stf_thumbnails_pending
            || (self.recipe_autosave_dirty && self.full_image.is_some())
            || self.pending_commit.as_ref().is_some_and(|c| {
                c.saw_pointer_down || (now_sec() - c.last_edit_sec) >= c.debounce_sec
            })
    }

    pub fn schedule_debounced_commit(
        &mut self,
        step: PipelineStep,
        debounce_sec: f64,
        mark_thumbnails_dirty: bool,
        pointer_down: bool,
    ) {
        self.schedule_debounced_commit_with_ghs_init(
            step,
            debounce_sec,
            mark_thumbnails_dirty,
            pointer_down,
            false,
            None,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn schedule_debounced_commit_with_ghs_init(
        &mut self,
        step: PipelineStep,
        debounce_sec: f64,
        mark_thumbnails_dirty: bool,
        pointer_down: bool,
        needs_ghs_init: bool,
        user_d: Option<f32>,
        user_hp: Option<f32>,
    ) {
        let now = now_sec();
        let num = step.number();
        if let Some(existing) = &mut self.pending_commit {
            existing.edited_from_step = existing.edited_from_step.min(num);
            existing.last_edit_sec = now;
            existing.debounce_sec = existing.debounce_sec.min(debounce_sec);
            existing.saw_pointer_down |= pointer_down;
            existing.mark_thumbnails_dirty |= mark_thumbnails_dirty;
            if needs_ghs_init {
                existing.needs_ghs_init = true;
            }
            if user_d.is_some() {
                existing.ghs_user_d = user_d;
            }
            if user_hp.is_some() {
                existing.ghs_user_hp = user_hp;
            }
        } else {
            self.pending_commit = Some(PendingControlCommit {
                edited_from_step: num,
                last_edit_sec: now,
                debounce_sec,
                saw_pointer_down: pointer_down,
                mark_thumbnails_dirty,
                needs_ghs_init,
                ghs_user_d: user_d,
                ghs_user_hp: user_hp,
            });
        }
    }

    /// Launches a `PipelineJob` for any debounced edit once pointer drag ends (0ms post-release lag)
    /// or once keyboard/wheel debounce elapses.
    pub fn flush_pending_commit_if_ready(&mut self, ctx: &egui::Context) {
        if self.pipeline_job.is_some() {
            return;
        }
        let Some(commit) = self.pending_commit.as_ref() else {
            return;
        };
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let elapsed = now_sec() - commit.last_edit_sec;
        if !commit.saw_pointer_down && elapsed < commit.debounce_sec {
            let wait_ms = ((commit.debounce_sec - elapsed) * 1000.0).ceil().clamp(16.0, 250.0) as u64;
            ctx.request_repaint_after(std::time::Duration::from_millis(wait_ms));
            return;
        }
        let commit = self.pending_commit.take().expect("checked");
        let eval_step = self.effective_eval_step();
        if commit.needs_ghs_init && self.proxy_dag.is_some() {
            let mut work_params = self.params.clone();
            work_params.ghs.enabled = true;
            let dirty_len = self
                .proxy_dag
                .as_ref()
                .map(|d| d.dirty_active_steps_up_to(&work_params, eval_step).len())
                .unwrap_or(1)
                .max(1);
            self.pipeline_job = Some(PipelineJob::new(
                PipelineJobKind::GhsInitAndRefresh {
                    work_params,
                    user_d: commit.ghs_user_d,
                    user_hp: commit.ghs_user_hp,
                    target_step: eval_step,
                    dirty_from_step: commit.edited_from_step,
                    mark_thumbnails_dirty: commit.mark_thumbnails_dirty,
                    ghs_tuned: false,
                    ghs_note: None,
                },
                dirty_len + 1,
                "Preparing Stretch…",
            ));
            ctx.request_repaint();
            return;
        }
        self.enqueue_or_sync_active_stage(commit.mark_thumbnails_dirty, commit.edited_from_step);
        if self.pipeline_job.is_some() {
            ctx.request_repaint();
        }
    }

    pub fn set_editor_mode(&mut self, mode: EditorExperience, persist: bool) {
        if self.is_pipeline_busy() {
            return;
        }
        if self.editor_mode != mode {
            self.editor_mode = mode;
            self.filmstrip_collapsed = matches!(mode, EditorExperience::Beginner);
            self.enqueue_or_sync_active_stage(false, 255);
            self.status_message = match mode {
                EditorExperience::Beginner => {
                    "Switched to Beginner Mode — guided darkroom & smart presets".to_owned()
                }
                EditorExperience::Advanced => {
                    "Switched to Advanced Mode — full 17-step pipeline".to_owned()
                }
            };
        }
        if persist {
            crate::storage::save_mode_pref(mode);
        }
    }

    pub fn snapshot_entry(&self, label: impl Into<String>) -> HistoryEntry {
        HistoryEntry::new(
            label,
            self.params.clone(),
            self.active_step,
            self.active_preset,
            self.auto_synced_steps,
        )
    }

    pub fn mark_recipe_dirty(&mut self) {
        self.recipe_autosave_dirty = true;
        self.recipe_saved_label = None;
    }

    fn apply_history_entry(&mut self, entry: HistoryEntry, prefix: &str) {
        let label = entry.label.clone();
        self.pending_commit = None;
        let eval_step = self.effective_eval_step();
        let dirty_active = self
            .proxy_dag
            .as_ref()
            .map(|d| d.dirty_active_steps_up_to(&entry.params, eval_step))
            .unwrap_or_default();
        if dirty_active.is_empty() {
            self.params = entry.params;
            self.active_preset = entry.active_preset;
            self.auto_synced_steps = entry.auto_synced_steps;
            self.step_auto_notes.clear();
            self.pending_downstream_resync_after = None;
            self.pending_auto_ghs = false;
            self.ghs_initialized = self.params.ghs.enabled;
            self.recompute_preset_customized();
            self.rebuild_curve_lut();
            if let Some(dag) = &mut self.proxy_dag
                && !dag.dirty_steps_up_to(&self.params, eval_step).is_empty()
            {
                dag.ensure_up_to(&self.params, eval_step);
            }
            self.sync_active_stage_from_cache(true, 1);
            self.mark_recipe_dirty();
            self.status_message = if label.is_empty() {
                prefix.to_owned()
            } else {
                format!("{prefix}: {label}")
            };
        } else {
            self.pipeline_job = Some(PipelineJob::new(
                PipelineJobKind::RestoreHistory {
                    work_entry: entry,
                    target_step: eval_step,
                    label,
                    prefix: prefix.to_owned(),
                    next_active_step: None,
                    before_snapshot: None,
                    status_override: None,
                    mark_saved_recipe: false,
                },
                dirty_active.len(),
                format!("Restoring Step {}…", dirty_active[0].number()),
            ));
        }
    }

    pub fn undo(&mut self) {
        if self.is_pipeline_busy() {
            return;
        }
        let cur = self.snapshot_entry("Current");
        if let Some(prev) = self.history.undo(cur) {
            self.apply_history_entry(prev, "Undid");
        }
    }

    pub fn redo(&mut self) {
        if self.is_pipeline_busy() {
            return;
        }
        let cur = self.snapshot_entry("Current");
        if let Some(next) = self.history.redo(cur) {
            self.apply_history_entry(next, "Redid");
        }
    }

    pub fn jump_to_history(&mut self, idx: usize) {
        if self.is_pipeline_busy() {
            return;
        }
        let cur = self.snapshot_entry("Current");
        if let Some(target) = self.history.jump_to_undo_index(idx, cur) {
            self.apply_history_entry(target, "Reverted before");
        }
    }

    pub fn toggle_wipe(&mut self) {
        self.compare.wipe_enabled = !self.compare.wipe_enabled;
        if self.compare.wipe_enabled {
            self.compare.side_by_side = false;
        }
    }

    pub fn toggle_side_by_side(&mut self) {
        self.compare.side_by_side = !self.compare.side_by_side;
        if self.compare.side_by_side {
            self.compare.wipe_enabled = false;
        }
    }

    pub fn flush_autosave_and_continuous_history(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.pointer.any_down()) || self.is_pipeline_busy() {
            return;
        }
        if self.history.has_pending_continuous() {
            let lbl = self
                .pending_edit_label
                .take()
                .unwrap_or_else(|| format!("Adjust Step {}", self.active_step.number()));
            if self.history.commit_continuous(&self.params, lbl) {
                self.mark_recipe_dirty();
            }
        }
        if self.recipe_autosave_dirty
            && let Some(full) = &self.full_image
        {
            let recipe = crate::storage::SavedRecipe {
                schema_version: crate::storage::RECIPE_SCHEMA_VERSION,
                image_name: full.metadata.name.clone(),
                image_dims: [full.width, full.height],
                params: self.params.clone(),
                active_preset: self.active_preset,
                active_step: self.active_step,
                auto_synced_steps_list: crate::storage::SavedRecipe::from_bools(&self.auto_synced_steps),
                auto_synced_steps: self.auto_synced_steps,
            };
            self.recipe_autosave_dirty = false;
            self.recipe_saved_label = Some(match crate::storage::save_recipe(&recipe) {
                Ok(()) => "Saved".to_owned(),
                Err(_) => "Not saved (storage full)".to_owned(),
            });
        }
    }

    pub fn restore_saved_recipe(&mut self) {
        if self.is_pipeline_busy() {
            return;
        }
        let Some(recipe) = self.available_saved_recipe.take() else {
            return;
        };
        let before = self.snapshot_entry("Restore Saved Edits");
        let target_step = self.target_eval_step_for(recipe.active_step);
        let status_msg = format!("Restored previous edits for {}", recipe.image_name);
        self.pending_commit = None;
        let dirty_active = self
            .proxy_dag
            .as_ref()
            .map(|d| d.dirty_active_steps_up_to(&recipe.params, target_step))
            .unwrap_or_default();
        if !dirty_active.is_empty() {
            let entry = HistoryEntry::new(
                "Restore Saved Edits",
                recipe.params,
                recipe.active_step,
                recipe.active_preset,
                recipe.auto_synced_steps,
            );
            self.pipeline_job = Some(PipelineJob::new(
                PipelineJobKind::RestoreHistory {
                    work_entry: entry,
                    target_step,
                    label: recipe.image_name,
                    prefix: "Restored".to_owned(),
                    next_active_step: Some(recipe.active_step),
                    before_snapshot: Some(before),
                    status_override: Some(status_msg),
                    mark_saved_recipe: true,
                },
                dirty_active.len(),
                "Restoring saved edits…",
            ));
            return;
        }
        self.params = recipe.params;
        self.active_preset = recipe.active_preset;
        self.active_step = recipe.active_step;
        self.auto_synced_steps = recipe.auto_synced_steps;
        self.step_auto_notes.clear();
        self.pending_downstream_resync_after = None;
        self.ghs_initialized = self.params.ghs.enabled;
        self.recompute_preset_customized();
        self.rebuild_curve_lut();
        if let Some(dag) = &mut self.proxy_dag
            && !dag.dirty_steps_up_to(&self.params, target_step).is_empty()
        {
            dag.ensure_up_to(&self.params, target_step);
        }
        self.sync_active_stage_from_cache(true, 1);
        self.history.record_discrete(before, &self.params);
        self.recipe_autosave_dirty = false;
        self.recipe_saved_label = Some("Saved".to_owned());
        self.status_message = status_msg;
    }

    pub fn reset_active_step(&mut self) {
        if self.is_pipeline_busy() {
            return;
        }
        let step = self.active_step;
        let before = self.snapshot_entry(format!("Reset Step {}", step.number()));
        let mut work_params = self.params.clone();
        work_params.reset_step_defaults(step);
        self.pending_commit = None;
        let eval_step = self.effective_eval_step();
        let eval_num = eval_step.number();
        let resync_queue: VecDeque<PipelineStep> = if step.is_processing_stage() {
            PipelineStep::ACTIVE_CURRENT
                .iter()
                .copied()
                .filter(|&s| {
                    let n = s.number();
                    n > step.number() && n <= eval_num && self.is_step_auto_synced(s)
                })
                .collect()
        } else {
            VecDeque::new()
        };
        let next_pending_resync = if step.is_processing_stage()
            && Self::has_auto_steps_after_in(&self.auto_synced_steps, &work_params, eval_num)
        {
            Some(eval_num)
        } else {
            None
        };
        let status_base = format!("Reset Step {}: {}", step.number(), step.name());
        if self.proxy_dag.is_some() {
            let dirty_len = self
                .proxy_dag
                .as_ref()
                .map(|d| d.dirty_active_steps_up_to(&work_params, eval_step).len())
                .unwrap_or(0);
            if dirty_len > 0 || !resync_queue.is_empty() {
                let total = (resync_queue.len() + dirty_len).max(1);
                self.pipeline_job = Some(PipelineJob::new(
                    PipelineJobKind::ToggleOrReset {
                        work_params,
                        target_step: eval_step,
                        step,
                        resync_queue,
                        notes: Vec::new(),
                        status_base,
                        before_snapshot: before,
                        is_toggle: false,
                        next_enabled: false,
                        ghs_needs_init: false,
                        ghs_tuned: false,
                        next_pending_resync,
                    },
                    total,
                    format!("Resetting Step {}: {}…", step.number(), step.short_name()),
                ));
                return;
            }
        }
        self.params = work_params;
        self.auto_synced_steps[step.number() as usize] = false;
        self.step_auto_notes.remove(&step);
        if step == PipelineStep::StretchGhs {
            self.ghs_initialized = false;
        }
        self.pending_downstream_resync_after = next_pending_resync;
        if let Some(dag) = &mut self.proxy_dag
            && !dag.dirty_steps_up_to(&self.params, eval_step).is_empty()
        {
            dag.ensure_up_to(&self.params, eval_step);
        }
        if self.history.record_discrete(before, &self.params) {
            self.mark_recipe_dirty();
        }
        self.recompute_preset_customized();
        self.rebuild_curve_lut();
        self.sync_active_stage_from_cache(true, step.number());
        self.status_message = status_base;
    }

    pub fn restore_original(&mut self) {
        self.apply_preset_with_step_jump(PresetId::CleanStart, false);
        if let Some(full) = &self.full_image {
            crate::storage::clear_recipe(&full.metadata.name);
        }
        self.available_saved_recipe = None;
        self.recipe_autosave_dirty = false;
        self.recipe_saved_label = None;
        self.status_message = "Restored original unprocessed image (Clean Start)".to_owned();
    }

    pub fn set_theme(&mut self, preset: ThemePreset, ctx: &egui::Context) {
        self.theme_preset = preset;
        crate::storage::save_theme_pref(preset);
        self.theme().apply(ctx);
        self.status_message = format!("Theme skin: {}", preset.label());
    }

    pub fn rebuild_curve_lut(&mut self) {
        self.curve_lut_rgba = Arc::new(build_combined_curve_lut_rgba(&self.params.final_adjust));
        self.curve_lut_gen = self.curve_lut_gen.saturating_add(1);
    }

    pub fn target_eval_step_for(&self, active_step: PipelineStep) -> PipelineStep {
        match self.editor_mode {
            EditorExperience::Beginner => PipelineStep::FinalAdjustment,
            EditorExperience::Advanced => match self.view_mode {
                PipelineViewMode::UpToSelected => active_step,
                PipelineViewMode::FinalOutput => PipelineStep::FinalAdjustment,
            },
        }
    }

    pub fn effective_eval_step(&self) -> PipelineStep {
        self.target_eval_step_for(self.active_step)
    }

    pub fn next_file_load_id(&mut self) -> u64 {
        self.active_load_id = self.active_load_id.wrapping_add(1).max(1);
        self.active_load_id
    }

    pub fn load_sample_target(&mut self, target: StudioSample, ctx: &egui::Context) {
        let load_id = self.next_file_load_id();
        self.pending_sample_target = Some((load_id, target));
        self.pending_url_sample_setup = None;
        self.upload_job = Some(UploadJob::new_reading(target.filename().to_owned(), 0));
        self.last_upload_snapshot = self.upload_job.as_mut().map(UploadJob::snapshot);
        self.upload_error = None;
        self.upload_banner = None;
        self.ready_notified = false;
        set_body_ready_flag(false);
        self.status_message = format!("Fetching {} FITS...", target.label());
        trigger_sample_fetch(
            load_id,
            target.asset_path().to_owned(),
            target.filename().to_owned(),
            self.file_tx.clone(),
            ctx.clone(),
        );
    }

    pub fn cancel_active_upload(&mut self) {
        self.next_file_load_id();
        self.upload_job = None;
        self.last_upload_snapshot = None;
        self.pending_sample_target = None;
        self.pending_url_sample_setup = None;
        if self.full_image.is_none() {
            self.ready_notified = true;
            set_body_ready_flag(true);
        }
        self.status_message = "Upload cancelled".to_owned();
    }

    pub fn is_step_auto_synced(&self, step: PipelineStep) -> bool {
        self.params.is_step_enabled(step) && self.auto_synced_steps[step.number() as usize]
    }

    pub fn has_auto_steps_after_in(
        auto_synced: &[bool; 18],
        params: &PipelineParams,
        step_num: u8,
    ) -> bool {
        PipelineStep::ACTIVE_CURRENT.iter().any(|&s| {
            let n = s.number();
            n > step_num && params.is_step_enabled(s) && auto_synced[n as usize]
        })
    }

    pub fn has_auto_steps_after(&self, step_num: u8) -> bool {
        Self::has_auto_steps_after_in(&self.auto_synced_steps, &self.params, step_num)
    }

    pub fn apply_step_notes_pub(&mut self, notes: Vec<(PipelineStep, String)>, mark_synced: bool) {
        self.apply_step_notes(notes, mark_synced);
    }

    fn apply_step_notes(&mut self, notes: Vec<(PipelineStep, String)>, mark_synced: bool) {
        for (s, note) in notes {
            if mark_synced && self.params.is_step_enabled(s) {
                self.auto_synced_steps[s.number() as usize] = true;
            }
            self.step_auto_notes.insert(s, note);
        }
    }

    pub fn recompute_preset_customized(&mut self) {
        self.preset_customized = match self.active_preset {
            None | Some(PresetId::CleanStart) => false,
            Some(id) => {
                let expected = preset_info(id).enabled_steps;
                let structure_matches = PipelineStep::ACTIVE_CURRENT
                    .iter()
                    .filter(|s| s.is_processing_stage() && **s != PipelineStep::LinearCrop)
                    .all(|&s| self.params.is_step_enabled(s) == expected.contains(&s));
                let all_synced = self
                    .params
                    .enabled_processing_steps()
                    .into_iter()
                    .all(|s| self.auto_synced_steps[s.number() as usize]);
                !(structure_matches && all_synced)
            }
        };
    }

    pub fn apply_preset(&mut self, preset_id: PresetId) {
        self.apply_preset_with_step_jump(preset_id, true);
    }

    pub fn apply_preset_with_step_jump(&mut self, preset_id: PresetId, jump_if_early: bool) {
        self.apply_preset_internal(preset_id, jump_if_early, None);
    }

    fn apply_preset_internal(
        &mut self,
        preset_id: PresetId,
        jump_if_early: bool,
        status_override: Option<String>,
    ) {
        if self.is_pipeline_busy() {
            return;
        }
        let info = preset_info(preset_id);
        let before = self.snapshot_entry(format!("Preset: {}", info.short_label));
        self.pending_commit = None;

        if preset_id == PresetId::CleanStart {
            self.active_preset = Some(preset_id);
            self.preset_customized = false;
            self.auto_synced_steps = [false; 18];
            self.step_auto_notes.clear();
            self.pending_downstream_resync_after = None;
            self.params = PipelineParams::clean_start(self.is_source_linear_dark);
            self.pending_auto_ghs = false;
            self.ghs_initialized = false;
            self.recompute_preset_customized();
            self.rebuild_curve_lut();
            self.enqueue_or_sync_active_stage(true, 1);
            if self.history.record_discrete(before, &self.params) {
                self.mark_recipe_dirty();
            }
            self.status_message = status_override
                .unwrap_or_else(|| format!("Applied {} — all editing steps OFF", info.name));
            return;
        }

        if let Some(dag) = &self.proxy_dag {
            let mut work_params = build_preset_params(preset_id, None, self.is_source_linear_dark);
            let border_det = detect_black_borders(dag.source());
            let mut auto_trimmed = false;
            let mut notes = Vec::new();
            if border_det.enabled {
                let lp = (border_det.left * 100.0).round();
                let tp = (border_det.top * 100.0).round();
                let rp = ((1.0 - border_det.right) * 100.0).round();
                let bp = ((1.0 - border_det.bottom) * 100.0).round();
                work_params.linear_crop = border_det;
                auto_trimmed = true;
                notes.push((
                    PipelineStep::LinearCrop,
                    format!(
                        "Auto-trimmed dark stacking borders (L {lp:.0}% T {tp:.0}% R {rp:.0}% B {bp:.0}%)."
                    ),
                ));
            }
            let enabled = work_params.enabled_processing_steps();
            let next_active_step = if jump_if_early
                && self.active_step.number() <= 3
                && let Some(&last_step) = enabled.last()
            {
                last_step
            } else {
                self.active_step
            };
            let target_step = self.target_eval_step_for(next_active_step);
            let mut pending_tune_steps = VecDeque::new();
            pending_tune_steps.push_back(PipelineStep::AutoStretch);
            for step in PipelineStep::ACTIVE_CURRENT {
                if step.number() >= 5 && work_params.is_step_enabled(step) {
                    pending_tune_steps.push_back(step);
                }
            }
            let total = (pending_tune_steps.len() + 1).max(1);
            self.pipeline_job = Some(PipelineJob::new(
                PipelineJobKind::Preset {
                    work_params,
                    target_step,
                    next_active_step,
                    preset_id,
                    auto_trimmed,
                    pending_tune_steps,
                    notes,
                    before_snapshot: before,
                    status_override,
                },
                total,
                format!("Applying {}…", info.short_label),
            ));
            return;
        }

        self.active_preset = Some(preset_id);
        self.preset_customized = false;
        self.auto_synced_steps = [false; 18];
        self.step_auto_notes.clear();
        self.pending_downstream_resync_after = None;
        self.params = build_preset_params(preset_id, None, self.is_source_linear_dark);
        self.pending_auto_ghs =
            self.params.ghs.enabled && preset_id != PresetId::PreStretchedPhoto;
        self.ghs_initialized = self.params.ghs.enabled;
        let enabled = self.params.enabled_processing_steps();
        if jump_if_early
            && self.active_step.number() <= 3
            && let Some(&last_step) = enabled.last()
        {
            self.active_step = last_step;
        }
        self.recompute_preset_customized();
        self.rebuild_curve_lut();
        if self.history.record_discrete(before, &self.params) {
            self.mark_recipe_dirty();
        }
        self.status_message = status_override.unwrap_or_else(|| format!("Applied {}", info.name));
    }

    pub fn apply_recommended_preset(&mut self) {
        if self.is_pipeline_busy() {
            return;
        }
        let rec = if let Some(existing) = self.recommended_preset.clone() {
            existing
        } else if let Some(dag) = &self.proxy_dag {
            let src = dag.source();
            let stats = self
                .source_stats_cache
                .clone()
                .unwrap_or_else(|| compute_stats(src));
            let r = recommend_preset(src, &stats);
            self.recommended_preset = Some(r.clone());
            r
        } else {
            self.apply_preset(PresetId::BalancedDeepSky);
            return;
        };
        let pid = rec.preset;
        let msg = format!(
            "★ Auto Match ({}): {}",
            preset_info(pid).short_label,
            rec.reason
        );
        self.apply_preset_internal(pid, true, Some(msg));
    }

    pub fn auto_tune_all_enabled_steps(&mut self) {
        if self.is_pipeline_busy() {
            return;
        }
        let before = self.snapshot_entry("Auto-Tune All Active");
        if self.proxy_dag.is_none() {
            self.status_message = "Load an image first to Auto-tune active steps.".to_owned();
            return;
        }
        self.pending_commit = None;
        let work_params = self.params.clone();
        let target_step = self.effective_eval_step();
        let pending_tune_steps: VecDeque<PipelineStep> = PipelineStep::ACTIVE_CURRENT
            .iter()
            .copied()
            .filter(|&s| s.number() >= 3 && work_params.is_step_enabled(s))
            .collect();
        let total = (pending_tune_steps.len() + 1).max(1);
        self.pipeline_job = Some(PipelineJob::new(
            PipelineJobKind::AutoTuneAll {
                work_params,
                target_step,
                pending_tune_steps,
                notes: Vec::new(),
                before_snapshot: before,
            },
            total,
            "Auto-tuning active steps…",
        ));
    }

    pub fn toggle_step_enabled(&mut self, step: PipelineStep) {
        if self.is_pipeline_busy() {
            return;
        }
        let Some(cur_enabled) = self.params.step_enabled_mut(step).map(|b| *b) else {
            return;
        };
        let next = !cur_enabled;
        let action_verb = if next { "Enable" } else { "Disable" };
        let before = self.snapshot_entry(format!("{action_verb} Step {}", step.number()));
        self.pending_commit = None;

        // Fast GPU-only path for Step 3 Auto-STF toggle.
        if step == PipelineStep::AutoStretch {
            if let Some(slot) = self.params.step_enabled_mut(step) {
                *slot = next;
            }
            self.auto_synced_steps[step.number() as usize] = false;
            self.step_auto_notes.remove(&step);
            self.recompute_preset_customized();
            self.refresh_stf_only();
            self.mark_thumbnails_dirty_from(1);
            if self.history.record_discrete(before, &self.params) {
                self.mark_recipe_dirty();
            }
            self.status_message = if next {
                "Enabled Auto-STF preview".to_owned()
            } else {
                "Disabled Auto-STF preview".to_owned()
            };
            return;
        }

        let mut work_params = self.params.clone();
        if let Some(slot) = work_params.step_enabled_mut(step) {
            *slot = next;
        }
        let ghs_needs_init = step == PipelineStep::StretchGhs && next && !self.ghs_initialized;
        let eval_step = self.effective_eval_step();
        let eval_num = eval_step.number();
        let resync_queue: VecDeque<PipelineStep> = if step.is_processing_stage() {
            PipelineStep::ACTIVE_CURRENT
                .iter()
                .copied()
                .filter(|&s| {
                    let n = s.number();
                    n > step.number() && n <= eval_num && self.is_step_auto_synced(s)
                })
                .collect()
        } else {
            VecDeque::new()
        };
        let next_pending_resync = if step.is_processing_stage()
            && Self::has_auto_steps_after_in(&self.auto_synced_steps, &work_params, eval_num)
        {
            Some(eval_num)
        } else {
            None
        };

        if self.proxy_dag.is_some() {
            let dirty_len = self
                .proxy_dag
                .as_ref()
                .map(|d| d.dirty_active_steps_up_to(&work_params, eval_step).len())
                .unwrap_or(0);
            if ghs_needs_init || !resync_queue.is_empty() || dirty_len > 0 {
                let total = (resync_queue.len() + dirty_len + usize::from(ghs_needs_init)).max(1);
                self.pipeline_job = Some(PipelineJob::new(
                    PipelineJobKind::ToggleOrReset {
                        work_params,
                        target_step: eval_step,
                        step,
                        resync_queue,
                        notes: Vec::new(),
                        status_base: String::new(),
                        before_snapshot: before,
                        is_toggle: true,
                        next_enabled: next,
                        ghs_needs_init,
                        ghs_tuned: false,
                        next_pending_resync,
                    },
                    total,
                    format!("{action_verb} Step {}: {}…", step.number(), step.short_name()),
                ));
                return;
            }
        }

        self.params = work_params;
        if self.active_preset == Some(PresetId::CleanStart) && next && step.is_processing_stage() {
            self.active_preset = None;
        }
        self.auto_synced_steps[step.number() as usize] = false;
        self.step_auto_notes.remove(&step);
        if step == PipelineStep::StretchGhs && next && self.ghs_initialized {
            self.pending_auto_ghs = false;
        }
        self.pending_downstream_resync_after = next_pending_resync;
        if let Some(dag) = &mut self.proxy_dag
            && !dag.dirty_steps_up_to(&self.params, eval_step).is_empty()
        {
            dag.ensure_up_to(&self.params, eval_step);
        }
        self.recompute_preset_customized();
        self.rebuild_curve_lut();
        self.sync_active_stage_from_cache(true, step.number());
        if self.history.record_discrete(before, &self.params) {
            self.mark_recipe_dirty();
        }
        self.status_message = if next {
            format!("Enabled Step {}: {}", step.number(), step.name())
        } else {
            format!("Disabled Step {}: {} (skipped)", step.number(), step.name())
        };
    }

    /// Automatically enables a processing step (`4..=17`) when the user edits any of its sliders
    /// while it was turned off, preserves any guiding preset, records coalesced history, and queues downstream Auto re-sync.
    pub fn mark_step_edited(&mut self, step: PipelineStep) {
        if let Some(pre) = self.frame_pre_edit_snapshot.clone() {
            self.history.begin_continuous(pre);
            self.pending_edit_label = Some(format!(
                "Adjust Step {} ({})",
                step.number(),
                step.short_name()
            ));
        }
        if !step.is_processing_stage() {
            self.mark_recipe_dirty();
            return;
        }
        if self.active_preset == Some(PresetId::CleanStart) {
            self.active_preset = None;
        }
        if !self.params.is_step_enabled(step) {
            self.params.set_step_enabled(step, true);
            if step == PipelineStep::StretchGhs {
                self.pending_auto_ghs = false;
                self.ghs_initialized = true;
            }
            self.status_message = format!("Enabled Step {}: {}", step.number(), step.name());
        } else if step == PipelineStep::StretchGhs {
            self.ghs_initialized = true;
        }
        let num = step.number();
        self.auto_synced_steps[num as usize] = false;
        self.step_auto_notes.remove(&step);
        if self.has_auto_steps_after(num) {
            self.pending_downstream_resync_after = Some(
                self.pending_downstream_resync_after
                    .map_or(num, |prev| prev.min(num)),
            );
        }
        self.recompute_preset_customized();
    }

    /// Lazily enqueues downstream Auto re-sync ONLY for Auto steps up through the currently
    /// viewed step (`effective_eval_step`). Later Auto steps stay deferred until visited or exported.
    pub fn flush_pending_downstream_resync(&mut self, ctx: &egui::Context) {
        let Some(after_step) = self.pending_downstream_resync_after else {
            return;
        };
        if self.pipeline_job.is_some()
            || self.pending_commit.is_some()
            || ctx.input(|i| i.pointer.any_down())
        {
            return;
        }
        let eval_step = self.effective_eval_step();
        let eval_num = eval_step.number();
        let queue: VecDeque<PipelineStep> = PipelineStep::ACTIVE_CURRENT
            .iter()
            .copied()
            .filter(|&s| {
                let n = s.number();
                n > after_step && n <= eval_num && self.is_step_auto_synced(s)
            })
            .collect();
        if queue.is_empty() {
            // Keep deferred flag if Auto steps still exist beyond the currently viewed step.
            if !self.has_auto_steps_after(eval_num) {
                self.pending_downstream_resync_after = None;
            }
            return;
        }
        let next_pending_resync = if self.has_auto_steps_after(eval_num) {
            Some(eval_num)
        } else {
            None
        };
        if self.proxy_dag.is_some() {
            let total = (queue.len() + 1).max(1);
            let first = queue[0];
            let work_params = self.params.clone();
            self.pipeline_job = Some(PipelineJob::new(
                PipelineJobKind::ResyncDownstream {
                    work_params,
                    after_step,
                    queue,
                    notes: Vec::new(),
                    target_step: eval_step,
                    next_pending_resync,
                },
                total,
                format!("Syncing Step {}: {}…", first.number(), first.short_name()),
            ));
            ctx.request_repaint();
        }
    }

    /// Synchronously flushes ALL deferred downstream Auto steps (used before full-res export).
    pub fn flush_pending_downstream_resync_full_sync(&mut self) {
        let Some(after_step) = self.pending_downstream_resync_after.take() else {
            return;
        };
        let guiding_preset = self.active_preset.filter(|&p| p != PresetId::CleanStart);
        let resynced = if let Some(dag) = &mut self.proxy_dag {
            resync_auto_steps(
                dag,
                &mut self.params,
                guiding_preset,
                &self.auto_synced_steps,
                after_step,
            )
        } else {
            Vec::new()
        };
        if !resynced.is_empty() {
            self.apply_step_notes(resynced, true);
            self.recompute_preset_customized();
            self.rebuild_curve_lut();
            self.sync_active_stage_from_cache(true, after_step);
            self.mark_recipe_dirty();
        }
    }

    /// Runs deterministic image-driven Auto tuning for `self.active_step`,
    /// preserving any active preset intent and re-syncing downstream Auto steps.
    pub fn auto_tune_active_step(&mut self) {
        self.auto_tune_step_target(self.active_step);
    }

    /// Runs deterministic image-driven Auto tuning for `step` without disturbing `self.active_step`.
    pub fn auto_tune_step_target(&mut self, step: PipelineStep) {
        if self.is_pipeline_busy() {
            return;
        }
        let before = self.snapshot_entry(format!("Auto Step {}", step.number()));
        if self.proxy_dag.is_none() {
            self.status_message = "Load an image first to Auto-tune this step.".to_owned();
            return;
        }
        self.pending_commit = None;
        let work_params = self.params.clone();
        let work_auto_synced = self.auto_synced_steps;
        let target_step = self.effective_eval_step();
        let eval_num = target_step.number();
        let resync_queue: VecDeque<PipelineStep> = if step.is_processing_stage() {
            PipelineStep::ACTIVE_CURRENT
                .iter()
                .copied()
                .filter(|&s| {
                    let n = s.number();
                    n > step.number() && n <= eval_num && self.is_step_auto_synced(s)
                })
                .collect()
        } else {
            VecDeque::new()
        };
        let next_pending_resync = if step.is_processing_stage()
            && Self::has_auto_steps_after_in(&work_auto_synced, &work_params, eval_num)
        {
            Some(eval_num)
        } else {
            None
        };
        let total = (resync_queue.len() + 2).max(1);
        self.pipeline_job = Some(PipelineJob::new(
            PipelineJobKind::AutoTuneStep {
                work_params,
                work_auto_synced,
                target_step,
                step,
                tuned_primary: false,
                primary_summary: String::new(),
                resync_queue,
                notes: Vec::new(),
                before_snapshot: before,
                next_pending_resync,
            },
            total,
            format!("Auto-tuning Step {}: {}…", step.number(), step.short_name()),
        ));
    }

    pub fn enable_all_steps(&mut self) {
        if self.is_pipeline_busy() {
            return;
        }
        let before = self.snapshot_entry("Enable All Steps");
        let mut work_params = self.params.clone();
        for step in PipelineStep::ACTIVE_CURRENT {
            if step.number() >= 3 {
                work_params.set_step_enabled(step, true);
            }
        }
        self.pending_commit = None;
        if self.proxy_dag.is_some() {
            let target_step = self.effective_eval_step();
            let dirty_len = self
                .proxy_dag
                .as_ref()
                .map(|d| d.dirty_active_steps_up_to(&work_params, target_step).len())
                .unwrap_or(1);
            self.pipeline_job = Some(PipelineJob::new(
                PipelineJobKind::EnableAll {
                    work_params,
                    target_step,
                    before_snapshot: before,
                    ghs_tuned: false,
                    ghs_note: None,
                },
                dirty_len + 1,
                "Enabling all steps…",
            ));
            return;
        }
        self.params = work_params;
        self.active_preset = None;
        self.preset_customized = false;
        self.auto_synced_steps = [false; 18];
        self.step_auto_notes.clear();
        self.pending_downstream_resync_after = None;
        self.ghs_initialized = true;
        if self.history.record_discrete(before, &self.params) {
            self.mark_recipe_dirty();
        }
        self.status_message = "Enabled all steps (03–17)".to_owned();
    }

    pub fn disable_all_steps(&mut self) {
        self.apply_preset(PresetId::CleanStart);
    }

    pub fn solo_active_step(&mut self) {
        if self.is_pipeline_busy() {
            return;
        }
        let step = self.active_step;
        let before = self.snapshot_entry(format!("Solo Step {}", step.number()));
        let mut work_params = self.params.clone();
        for s in PipelineStep::ACTIVE_CURRENT {
            if s.is_processing_stage() {
                work_params.set_step_enabled(s, s == step);
            }
        }
        work_params.stf.enabled = step != PipelineStep::SingleExposure && self.is_source_linear_dark;
        self.pending_commit = None;
        if self.proxy_dag.is_some() {
            let target_step = self.effective_eval_step();
            let dirty_len = self
                .proxy_dag
                .as_ref()
                .map(|d| d.dirty_active_steps_up_to(&work_params, target_step).len())
                .unwrap_or(0);
            if dirty_len > 0 || step == PipelineStep::StretchGhs {
                self.pipeline_job = Some(PipelineJob::new(
                    PipelineJobKind::SoloStep {
                        work_params,
                        target_step,
                        step,
                        before_snapshot: before,
                        ghs_tuned: false,
                        ghs_note: None,
                    },
                    (dirty_len + usize::from(step == PipelineStep::StretchGhs)).max(1),
                    format!("Solo Step {}: {}…", step.number(), step.short_name()),
                ));
                return;
            }
        }
        self.params = work_params;
        self.active_preset = None;
        self.preset_customized = false;
        self.auto_synced_steps = [false; 18];
        self.step_auto_notes.clear();
        self.pending_downstream_resync_after = None;
        if self.proxy_dag.is_some() {
            let target_step = self.effective_eval_step();
            if let Some(dag) = &mut self.proxy_dag
                && !dag.dirty_steps_up_to(&self.params, target_step).is_empty()
            {
                dag.ensure_up_to(&self.params, target_step);
            }
            self.sync_active_stage_from_cache(true, 3);
        }
        if self.history.record_discrete(before, &self.params) {
            self.mark_recipe_dirty();
        }
        self.status_message = format!("Only Step {} active: {}", step.number(), step.name());
    }

    pub fn select_step(&mut self, step: PipelineStep) {
        if self.active_step != step {
            if self.is_pipeline_busy() {
                return;
            }
            self.active_step = step;
            self.enqueue_or_sync_active_stage(false, 255);
        }
    }

    #[cfg(test)]
    pub fn new_for_test(ctx: &egui::Context, width: u32, height: u32) -> Self {
        let (file_tx, file_rx) = channel();
        let (opfs_tx, opfs_rx) = channel();
        let (ai_tx, ai_rx) = channel();
        let default_params = PipelineParams::clean_start(true);
        let default_stf_enabled = default_params.stf.enabled;
        let curve_lut_rgba = Arc::new(build_combined_curve_lut_rgba(&default_params.final_adjust));

        let mut app = Self {
            editor_mode: EditorExperience::Advanced,
            collapsed_groups: [false; 4],
            workspace_mode: WorkspaceMode::Studio,
            mobile_tab: MobileTab::View,
            theme_preset: ThemePreset::default(),
            selected_sample: None,
            pending_sample_target: None,
            pending_url_sample_setup: None,
            active_preset: Some(PresetId::CleanStart),
            recommended_preset: None,
            preset_customized: false,
            auto_synced_steps: [false; 18],
            step_auto_notes: HashMap::new(),
            pending_downstream_resync_after: None,
            history: EditHistory::default(),
            frame_pre_edit_snapshot: None,
            pending_edit_label: None,
            recipe_autosave_dirty: false,
            recipe_saved_label: None,
            available_saved_recipe: None,
            view_mode: PipelineViewMode::UpToSelected,
            compare_ref: CompareReference::Original,
            is_custom_upload: false,
            is_source_linear_dark: true,
            active_load_id: 1,
            upload_job: None,
            last_upload_snapshot: None,
            upload_error: None,
            export_job: None,
            upload_banner: None,
            diagnostics: Vec::new(),
            full_image: None,
            raw_mono_bayer: None,
            proxy_dag: None,
            proxy_source_gen: 0,
            active_rgba_cache: None,
            active_dims: [1, 1],
            active_upload_gen: 0,
            active_cached_gen: 0,
            before_rgba_cache: None,
            before_dims: [1, 1],
            before_upload_gen: 0,
            before_cached_gen: 0,
            before_stf_params: StfParams::default(),
            before_stf_enabled: true,
            before_is_original: true,
            source_stats_cache: None,
            curve_lut_rgba,
            curve_lut_gen: 1,
            active_curve_channel: CurveChannel::Master,
            params: default_params,
            active_stats: None,
            active_stf_params: StfParams::default(),
            histogram_stretched: true,
            viewport: ViewportState::default(),
            compare: CompareOverlayConfig::default(),
            last_canvas_px: [960.0, 680.0],
            cursor_full_pos: None,
            active_step: PipelineStep::AutoStretch,
            selected_bayer: BayerPattern::None,
            show_all_filmstrip_steps: false,
            filmstrip_collapsed: false,
            show_control_tips: false,
            tour_playing: false,
            tour_last_tick: 0.0,
            thumbnails: HashMap::new(),
            thumbnails_dirty: false,
            dirty_thumbnails_from_step: None,
            deferred_thumbnails_from_step: None,
            stf_thumbnails_pending: false,
            pending_thumbnails: Vec::new(),
            warmup_total_steps: 0,
            warmup_started_sec: None,
            pending_auto_ghs: false,
            ghs_initialized: false,
            active_gpu_stf: default_stf_enabled,
            active_live_finishing: false,
            active_live_finishing_step: None,
            synced_live_finishing_cfg: astro_gpu::LiveFinishingConfig::default(),
            pipeline_job: None,
            pending_commit: None,
            frame_counter: 0,
            pending_opfs_checkpoint: false,
            warmup_frames_seen: 0,
            ready_notified: true,
            stage_metrics: Vec::new(),
            ui_probe: crate::ui_probe::UiProbe::default(),
            status_message: String::new(),
            gpu_backend_label: "Test".to_owned(),
            opfs: OpfsStatus::default(),
            ai: AiStatus::default(),
            file_tx,
            file_rx,
            opfs_tx,
            opfs_rx,
            ai_tx,
            ai_rx,
        };
        let img = astro_core::generate_sample_target(
            astro_core::SampleTarget::RhoOphiuchi,
            width,
            height,
        );
        app.set_loaded_image(img, None, true, false, ctx);
        app
    }
}
