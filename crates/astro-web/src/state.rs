use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use astro_core::{
    AstroImage, BayerPattern, CurveChannel, DagPipelineCache, EditHistory, HistoryEntry,
    ImageDiagnostic, ImageStats, PipelineParams, PipelineStep, PresetId, PresetRecommendation,
    SampleTarget, StfParams, apply_preset_adaptive, auto_tune_all_enabled,
    auto_tune_step_with_preset, build_combined_curve_lut_rgba, build_preset_params, compute_stats,
    generate_sample_target, preset_info, recommend_preset, resync_auto_steps,
};
use astro_gpu::{CompareOverlayConfig, ViewportState};

use crate::ai_bridge::{AiEvent, AiStatus, is_ai_available, refresh_cached_models_async};
use crate::async_events::{
    consume_staged_upload_if_present_wrap, initial_preset_from_url, initial_sample_from_url,
    set_body_ready_flag,
};
use crate::opfs::{OpfsEvent, OpfsStatus, is_opfs_available};
use crate::theme::{ThemePreset, ThemeTokens};
use crate::upload_job::{ExportJob, UploadError, UploadJob, UploadProgressSnapshot};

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
    pub selected_sample: Option<SampleTarget>,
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

    pub before_rgba_cache: Option<Arc<Vec<f32>>>,
    pub before_dims: [u32; 2],
    pub before_upload_gen: u64,
    pub before_stf_params: StfParams,
    pub before_stf_enabled: bool,
    pub before_is_original: bool,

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
    pub pending_thumbnails: Vec<PipelineStep>,
    pub warmup_total_steps: usize,
    pub warmup_started_sec: Option<f64>,
    pub pending_auto_ghs: bool,
    pub ghs_initialized: bool,
    pub active_live_finishing: bool,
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
            before_rgba_cache: None,
            before_dims: [1, 1],
            before_upload_gen: 0,
            before_stf_params: StfParams::default(),
            before_stf_enabled: true,
            before_is_original: true,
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
            pending_thumbnails: Vec::new(),
            warmup_total_steps: 0,
            warmup_started_sec: None,
            pending_auto_ghs: false,
            ghs_initialized: false,
            active_live_finishing: false,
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
            if let Some(preset) = initial_preset_from_url() {
                app.apply_preset_with_step_jump(preset, false);
                app.available_saved_recipe = None;
            }
            if let Some(step) = crate::async_events::initial_step_from_url() {
                app.select_step(step);
                if crate::async_events::initial_enable_from_url()
                    && step.is_processing_stage()
                    && !app.params.is_step_enabled(step)
                {
                    app.toggle_step_enabled(step);
                    app.auto_tune_active_step();
                }
            }
            app.history.clear();
            app.recipe_autosave_dirty = false;
            app.recipe_saved_label = None;
        } else {
            app.ready_notified = true;
            set_body_ready_flag(true);
        }
        app
    }

    pub fn theme(&self) -> ThemeTokens {
        ThemeTokens::from_preset(self.theme_preset)
    }

    pub fn set_editor_mode(&mut self, mode: EditorExperience, persist: bool) {
        if self.editor_mode != mode {
            self.editor_mode = mode;
            self.filmstrip_collapsed = matches!(mode, EditorExperience::Beginner);
            self.refresh_active_stage(false);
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
        self.params = entry.params;
        self.active_preset = entry.active_preset;
        self.auto_synced_steps = entry.auto_synced_steps;
        self.step_auto_notes.clear();
        self.pending_downstream_resync_after = None;
        self.pending_auto_ghs = false;
        self.ghs_initialized = self.params.ghs.enabled;
        self.recompute_preset_customized();
        self.rebuild_curve_lut();
        self.refresh_active_stage(true);
        self.mark_recipe_dirty();
        self.status_message = if label.is_empty() {
            prefix.to_owned()
        } else {
            format!("{prefix}: {label}")
        };
    }

    pub fn undo(&mut self) {
        let cur = self.snapshot_entry("Current");
        if let Some(prev) = self.history.undo(cur) {
            self.apply_history_entry(prev, "Undid");
        }
    }

    pub fn redo(&mut self) {
        let cur = self.snapshot_entry("Current");
        if let Some(next) = self.history.redo(cur) {
            self.apply_history_entry(next, "Redid");
        }
    }

    pub fn jump_to_history(&mut self, idx: usize) {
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
        if ctx.input(|i| i.pointer.any_down()) {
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
        let Some(recipe) = self.available_saved_recipe.take() else {
            return;
        };
        let before = self.snapshot_entry("Restore Saved Edits");
        self.params = recipe.params;
        self.active_preset = recipe.active_preset;
        self.active_step = recipe.active_step;
        self.auto_synced_steps = recipe.auto_synced_steps;
        self.step_auto_notes.clear();
        self.pending_downstream_resync_after = None;
        self.ghs_initialized = self.params.ghs.enabled;
        self.recompute_preset_customized();
        self.rebuild_curve_lut();
        self.refresh_active_stage(true);
        self.history.record_discrete(before, &self.params);
        self.recipe_autosave_dirty = false;
        self.recipe_saved_label = Some("Saved".to_owned());
        self.status_message = format!("Restored previous edits for {}", recipe.image_name);
    }

    pub fn reset_active_step(&mut self) {
        let step = self.active_step;
        let before = self.snapshot_entry(format!("Reset Step {}", step.number()));
        self.params.reset_step_defaults(step);
        self.auto_synced_steps[step.number() as usize] = false;
        self.step_auto_notes.remove(&step);
        if step == PipelineStep::StretchGhs {
            self.ghs_initialized = false;
        }
        let guiding_preset = self.active_preset.filter(|&p| p != PresetId::CleanStart);
        let resynced = if step.is_processing_stage()
            && let Some(dag) = &mut self.proxy_dag
        {
            resync_auto_steps(
                dag,
                &mut self.params,
                guiding_preset,
                &self.auto_synced_steps,
                step.number(),
            )
        } else {
            Vec::new()
        };
        let resync_count = resynced.len();
        self.apply_step_notes(resynced, true);
        if self.history.record_discrete(before, &self.params) {
            self.mark_recipe_dirty();
        }
        self.recompute_preset_customized();
        self.rebuild_curve_lut();
        self.refresh_active_stage(true);
        self.status_message = if resync_count > 0 {
            format!(
                "Reset Step {}: {} (re-synced {resync_count} downstream Auto steps)",
                step.number(),
                step.name()
            )
        } else {
            format!("Reset Step {}: {}", step.number(), step.name())
        };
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

    pub fn effective_eval_step(&self) -> PipelineStep {
        match self.editor_mode {
            EditorExperience::Beginner => PipelineStep::FinalAdjustment,
            EditorExperience::Advanced => match self.view_mode {
                PipelineViewMode::UpToSelected => self.active_step,
                PipelineViewMode::FinalOutput => PipelineStep::FinalAdjustment,
            },
        }
    }

    pub fn next_file_load_id(&mut self) -> u64 {
        self.active_load_id = self.active_load_id.wrapping_add(1).max(1);
        self.active_load_id
    }

    pub fn load_sample_target(&mut self, target: SampleTarget, ctx: &egui::Context) {
        self.next_file_load_id();
        self.selected_sample = Some(target);
        self.upload_job = None;
        self.last_upload_snapshot = None;
        self.upload_error = None;
        let (w, h) = if crate::async_events::is_compact_viewport() {
            (720, 480)
        } else {
            (1280, 854)
        };
        let mut synthetic = generate_sample_target(target, w, h);
        synthetic.metadata.name = target.filename().to_owned();
        synthetic.metadata.bit_depth_label = "16-bit FITS (Sample)".to_owned();
        self.upload_banner = None;
        self.set_loaded_image(synthetic, None, true, false, ctx);
        self.status_message = format!(
            "Loaded sample: {} (Clean Start — pick a Preset or enable steps to edit)",
            target.label()
        );
    }

    pub fn cancel_active_upload(&mut self) {
        self.next_file_load_id();
        self.upload_job = None;
        self.last_upload_snapshot = None;
        if self.full_image.is_none() {
            self.ready_notified = true;
            set_body_ready_flag(true);
        }
        self.status_message = "Upload cancelled".to_owned();
    }

    pub fn is_step_auto_synced(&self, step: PipelineStep) -> bool {
        self.params.is_step_enabled(step) && self.auto_synced_steps[step.number() as usize]
    }

    fn apply_step_notes(&mut self, notes: Vec<(PipelineStep, String)>, mark_synced: bool) {
        for (s, note) in notes {
            if mark_synced && self.params.is_step_enabled(s) {
                self.auto_synced_steps[s.number() as usize] = true;
            }
            self.step_auto_notes.insert(s, note);
        }
    }

    fn recompute_preset_customized(&mut self) {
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
        let info = preset_info(preset_id);
        let before = self.snapshot_entry(format!("Preset: {}", info.short_label));
        self.active_preset = Some(preset_id);
        self.preset_customized = false;
        self.auto_synced_steps = [false; 18];
        self.step_auto_notes.clear();
        self.pending_downstream_resync_after = None;
        let mut auto_trimmed = false;

        if let Some(dag) = &mut self.proxy_dag {
            let (params, report) =
                apply_preset_adaptive(dag, preset_id, self.is_source_linear_dark);
            self.params = params;
            auto_trimmed = report.auto_trimmed_borders;
            self.apply_step_notes(report.step_notes, true);
            if preset_id == PresetId::PreStretchedPhoto {
                self.auto_synced_steps[PipelineStep::AutoStretch.number() as usize] = false;
            }
            self.pending_auto_ghs = false;
            self.ghs_initialized = preset_id != PresetId::CleanStart;
        } else {
            self.params = build_preset_params(preset_id, None, self.is_source_linear_dark);
            self.pending_auto_ghs =
                self.params.ghs.enabled && preset_id != PresetId::PreStretchedPhoto;
            self.ghs_initialized = self.params.ghs.enabled;
        }

        let enabled = self.params.enabled_processing_steps();
        if jump_if_early
            && preset_id != PresetId::CleanStart
            && self.active_step.number() <= 3
            && let Some(&last_step) = enabled.last()
        {
            self.active_step = last_step;
        }

        self.recompute_preset_customized();
        self.rebuild_curve_lut();
        self.refresh_active_stage(true);
        if self.history.record_discrete(before, &self.params) {
            self.mark_recipe_dirty();
        }

        self.status_message = if enabled.is_empty() {
            format!("Applied {} — all editing steps OFF", info.name)
        } else {
            let nums: Vec<String> = enabled.iter().map(|s| format!("{:02}", s.number())).collect();
            let trim_note = if auto_trimmed {
                " + Auto-trimmed borders"
            } else {
                ""
            };
            format!(
                "Applied {} (Auto-synced Steps {}{})",
                info.name,
                nums.join(", "),
                trim_note
            )
        };
    }

    pub fn apply_recommended_preset(&mut self) {
        let rec = if let Some(existing) = self.recommended_preset.clone() {
            existing
        } else if let Some(dag) = &self.proxy_dag {
            let src = dag.source();
            let r = recommend_preset(src, &compute_stats(src));
            self.recommended_preset = Some(r.clone());
            r
        } else {
            self.apply_preset(PresetId::BalancedDeepSky);
            return;
        };
        let pid = rec.preset;
        self.apply_preset(pid);
        self.status_message =
            format!("★ Auto Match ({}): {}", preset_info(pid).short_label, rec.reason);
    }

    pub fn auto_tune_all_enabled_steps(&mut self) {
        let before = self.snapshot_entry("Auto-Tune All Active");
        let notes = {
            let Some(dag) = &mut self.proxy_dag else {
                self.status_message = "Load an image first to Auto-tune active steps.".to_owned();
                return;
            };
            auto_tune_all_enabled(dag, &mut self.params, self.active_preset)
        };
        self.auto_synced_steps = [false; 18];
        self.step_auto_notes.clear();
        self.apply_step_notes(notes, true);
        self.pending_auto_ghs = false;
        self.ghs_initialized = self.params.ghs.enabled;
        self.pending_downstream_resync_after = None;
        self.recompute_preset_customized();
        self.rebuild_curve_lut();
        self.refresh_active_stage(true);
        if self.history.record_discrete(before, &self.params) {
            self.mark_recipe_dirty();
        }
        let cnt = self
            .params
            .enabled_processing_steps()
            .iter()
            .filter(|s| self.is_step_auto_synced(**s))
            .count();
        self.status_message = format!("Auto-synced all {cnt} enabled editing steps.");
    }

    pub fn toggle_step_enabled(&mut self, step: PipelineStep) {
        let Some(cur_enabled) = self.params.step_enabled_mut(step).map(|b| *b) else {
            return;
        };
        let next = !cur_enabled;
        let action_verb = if next { "Enable" } else { "Disable" };
        let before = self.snapshot_entry(format!("{action_verb} Step {}", step.number()));
        if let Some(slot) = self.params.step_enabled_mut(step) {
            *slot = next;
        }
        if self.active_preset == Some(PresetId::CleanStart) && next && step.is_processing_stage()
        {
            self.active_preset = None;
        }
        self.auto_synced_steps[step.number() as usize] = false;
        self.step_auto_notes.remove(&step);
        if step == PipelineStep::StretchGhs && next {
            if !self.ghs_initialized {
                self.pending_auto_ghs = true;
                self.ensure_auto_ghs_computed();
                self.params.ghs.enabled = true;
                self.ghs_initialized = true;
            } else {
                self.pending_auto_ghs = false;
            }
        }

        let guiding_preset = self.active_preset.filter(|&p| p != PresetId::CleanStart);
        let resynced = if step.is_processing_stage()
            && let Some(dag) = &mut self.proxy_dag
        {
            resync_auto_steps(
                dag,
                &mut self.params,
                guiding_preset,
                &self.auto_synced_steps,
                step.number(),
            )
        } else {
            Vec::new()
        };
        let resync_count = resynced.len();
        self.apply_step_notes(resynced, true);
        self.recompute_preset_customized();
        self.rebuild_curve_lut();
        self.refresh_active_stage(true);
        if self.history.record_discrete(before, &self.params) {
            self.mark_recipe_dirty();
        }
        self.status_message = if next {
            format!("Enabled Step {}: {}", step.number(), step.name())
        } else if resync_count > 0 {
            format!(
                "Disabled Step {}: {} (re-synced {resync_count} downstream Auto steps)",
                step.number(),
                step.name()
            )
        } else {
            format!("Disabled Step {}: {} (skipped)", step.number(), step.name())
        };
    }

    /// Automatically enables a processing step (`4..=17`) when the user edits any of its sliders
    /// while it was turned off, preserves any guiding preset, records coalesced history, and queues downstream Auto re-sync.
    pub fn mark_step_edited(&mut self, step: PipelineStep) {
        if let Some(pre) = self.frame_pre_edit_snapshot.clone() {
            self.history.begin_continuous(pre);
            self.pending_edit_label = Some(format!("Adjust Step {} ({})", step.number(), step.short_name()));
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
        if PipelineStep::ACTIVE_CURRENT
            .iter()
            .any(|&s| s.number() > num && self.is_step_auto_synced(s))
        {
            self.pending_downstream_resync_after = Some(
                self.pending_downstream_resync_after
                    .map_or(num, |prev| prev.min(num)),
            );
        }
        self.recompute_preset_customized();
    }

    /// Flushes queued downstream Auto re-sync once the user releases any active slider/canvas drag.
    pub fn flush_pending_downstream_resync(&mut self, ctx: &egui::Context) {
        let Some(after_step) = self.pending_downstream_resync_after else {
            return;
        };
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        self.pending_downstream_resync_after = None;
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
            self.refresh_active_stage(true);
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
        let before = self.snapshot_entry(format!("Auto Step {}", step.number()));
        if self.active_preset == Some(PresetId::CleanStart) && step.is_processing_stage() {
            self.active_preset = None;
        }
        let guiding_preset = self.active_preset.filter(|&p| p != PresetId::CleanStart);
        let prev_num = step.number().saturating_sub(1);
        let upstream_step = PipelineStep::ACTIVE_CURRENT
            .iter()
            .rev()
            .copied()
            .find(|&s| s.number() <= prev_num)
            .unwrap_or(PipelineStep::SingleExposure);

        let (summary, resynced) = {
            let Some(dag) = &mut self.proxy_dag else {
                self.status_message = "Load an image first to Auto-tune this step.".to_owned();
                return;
            };
            let ensure_target = if step == PipelineStep::StarRecomposition {
                PipelineStep::LocalContrast
            } else {
                upstream_step
            };
            dag.ensure_up_to(&self.params, ensure_target);
            let summary = {
                let upstream = dag.stage_output_for_step(upstream_step);
                let stars_only = dag.star_removal_result().map(|r| &r.stars_only);
                let mask = dag.active_pollution_mask(&self.params);
                auto_tune_step_with_preset(
                    step,
                    guiding_preset,
                    upstream,
                    stars_only,
                    mask,
                    &mut self.params,
                )
            };
            self.auto_synced_steps[step.number() as usize] = self.params.is_step_enabled(step);
            let resynced = if step.is_processing_stage() {
                resync_auto_steps(
                    dag,
                    &mut self.params,
                    guiding_preset,
                    &self.auto_synced_steps,
                    step.number(),
                )
            } else {
                Vec::new()
            };
            (summary, resynced)
        };

        if self.params.is_step_enabled(step) {
            self.step_auto_notes.insert(step, summary.clone());
        } else {
            self.step_auto_notes.remove(&step);
        }
        let resync_n = resynced.len();
        self.apply_step_notes(resynced, true);
        if step == PipelineStep::StretchGhs {
            self.pending_auto_ghs = false;
            if self.params.is_step_enabled(step) {
                self.ghs_initialized = true;
            }
        }
        self.pending_downstream_resync_after = None;
        self.recompute_preset_customized();
        self.rebuild_curve_lut();
        self.refresh_active_stage(true);
        if self.history.record_discrete(before, &self.params) {
            self.mark_recipe_dirty();
        }
        self.status_message = if resync_n > 0 {
            format!("{summary} (+{resync_n} downstream synced)")
        } else {
            summary
        };
    }

    pub fn enable_all_steps(&mut self) {
        let before = self.snapshot_entry("Enable All Steps");
        for step in PipelineStep::ACTIVE_CURRENT {
            if step.number() >= 3 {
                self.params.set_step_enabled(step, true);
            }
        }
        self.active_preset = None;
        self.preset_customized = false;
        self.auto_synced_steps = [false; 18];
        self.step_auto_notes.clear();
        self.pending_downstream_resync_after = None;
        self.pending_auto_ghs = true;
        self.ensure_auto_ghs_computed();
        self.ghs_initialized = true;
        self.refresh_active_stage(true);
        if self.history.record_discrete(before, &self.params) {
            self.mark_recipe_dirty();
        }
        self.status_message = "Enabled all steps (03–17)".to_owned();
    }

    pub fn disable_all_steps(&mut self) {
        self.apply_preset(PresetId::CleanStart);
    }

    pub fn solo_active_step(&mut self) {
        let step = self.active_step;
        let before = self.snapshot_entry(format!("Solo Step {}", step.number()));
        for s in PipelineStep::ACTIVE_CURRENT {
            if s.is_processing_stage() {
                self.params.set_step_enabled(s, s == step);
            }
        }
        self.params.stf.enabled = step != PipelineStep::SingleExposure && self.is_source_linear_dark;
        self.active_preset = None;
        self.preset_customized = false;
        self.auto_synced_steps = [false; 18];
        self.step_auto_notes.clear();
        self.pending_downstream_resync_after = None;
        if step == PipelineStep::StretchGhs {
            self.pending_auto_ghs = true;
            self.ensure_auto_ghs_computed();
            self.params.ghs.enabled = true;
            self.ghs_initialized = true;
        }
        self.refresh_active_stage(true);
        if self.history.record_discrete(before, &self.params) {
            self.mark_recipe_dirty();
        }
        self.status_message = format!("Only Step {} active: {}", step.number(), step.name());
    }

    pub fn select_step(&mut self, step: PipelineStep) {
        if self.active_step != step {
            self.active_step = step;
            self.refresh_active_stage(false);
        }
    }
}
