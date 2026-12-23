//! Non-blocking multi-frame pipeline evaluation, auto-tuning, and debounced control commits.
//! Yields back to `egui` between DAG stages and inside heavy stages (Deconvolution, Star Removal)
//! so the UI never freezes while showing an honest progress loader.

use std::collections::VecDeque;

use astro_core::{
    DagStepProgress, HistoryEntry, PipelineStep, PresetId, auto_tune_step_with_preset,
    preset_info, tune_step_from_cached_dag, upstream_ensure_target,
};

use crate::state::AstroStudioApp;
use crate::upload_job::now_sec;

const JOB_FRAME_BUDGET_SEC: f64 = 0.014;
const DECONV_ITERS_PER_TICK: u32 = 2;
const STAR_TILES_PER_TICK: usize = 1;

#[derive(Debug, Clone)]
pub struct PendingControlCommit {
    pub edited_from_step: u8,
    pub last_edit_sec: f64,
    pub debounce_sec: f64,
    pub mark_thumbnails_dirty: bool,
    pub needs_ghs_init: bool,
    pub ghs_user_d: Option<f32>,
    pub ghs_user_hp: Option<f32>,
}

pub enum PipelineJobKind {
    Refresh {
        target_step: PipelineStep,
        dirty_from_step: u8,
        mark_thumbnails_dirty: bool,
    },
    GhsInitAndRefresh {
        user_d: Option<f32>,
        user_hp: Option<f32>,
        target_step: PipelineStep,
        dirty_from_step: u8,
        mark_thumbnails_dirty: bool,
        ghs_tuned: bool,
    },
    Preset {
        preset_id: PresetId,
        jump_if_early: bool,
        auto_trimmed: bool,
        pending_tune_steps: VecDeque<PipelineStep>,
        notes: Vec<(PipelineStep, String)>,
        before_snapshot: HistoryEntry,
        status_override: Option<String>,
    },
    AutoTuneAll {
        pending_tune_steps: VecDeque<PipelineStep>,
        notes: Vec<(PipelineStep, String)>,
        before_snapshot: HistoryEntry,
    },
    AutoTuneStep {
        step: PipelineStep,
        tuned_primary: bool,
        primary_summary: String,
        resync_queue: VecDeque<PipelineStep>,
        notes: Vec<(PipelineStep, String)>,
        before_snapshot: HistoryEntry,
    },
    ResyncDownstream {
        after_step: u8,
        queue: VecDeque<PipelineStep>,
        notes: Vec<(PipelineStep, String)>,
        target_step: PipelineStep,
    },
    ToggleOrReset {
        step: PipelineStep,
        resync_queue: VecDeque<PipelineStep>,
        notes: Vec<(PipelineStep, String)>,
        status_base: String,
        before_snapshot: HistoryEntry,
        is_toggle: bool,
        next_enabled: bool,
        ghs_needs_init: bool,
        ghs_tuned: bool,
    },
    EnableAll {
        before_snapshot: HistoryEntry,
        ghs_tuned: bool,
    },
    SoloStep {
        step: PipelineStep,
        before_snapshot: HistoryEntry,
        ghs_tuned: bool,
    },
    RestoreHistory {
        label: String,
        prefix: String,
    },
}

struct JobProgress {
    total_units: usize,
    completed_units: usize,
    current_label: String,
    sub_progress: Option<(u32, u32)>,
}

impl JobProgress {
    fn record_dag_progress(&mut self, prog: DagStepProgress, verb: &str) -> bool {
        match prog {
            DagStepProgress::Done => {
                self.sub_progress = None;
                self.completed_units = (self.completed_units + 1).min(self.total_units);
                true
            }
            DagStepProgress::InProgress {
                step,
                sub_done,
                sub_total,
            } => {
                self.current_label =
                    format!("{verb} Step {}: {}…", step.number(), step.short_name());
                if sub_total > 1 {
                    self.sub_progress = Some((sub_done, sub_total));
                } else {
                    self.sub_progress = None;
                    self.completed_units =
                        (self.completed_units + 1).min(self.total_units.saturating_sub(1));
                }
                false
            }
        }
    }

    fn bump_unit(&mut self) {
        self.completed_units = (self.completed_units + 1).min(self.total_units.saturating_sub(1));
    }
}

pub struct PipelineJob {
    pub kind: PipelineJobKind,
    pub started_sec: f64,
    progress: JobProgress,
}

impl PipelineJob {
    pub fn new(kind: PipelineJobKind, total_units: usize, initial_label: impl Into<String>) -> Self {
        Self {
            kind,
            started_sec: now_sec(),
            progress: JobProgress {
                total_units: total_units.max(1),
                completed_units: 0,
                current_label: initial_label.into(),
                sub_progress: None,
            },
        }
    }

    /// Returns `(fraction_0_to_1, status_label, elapsed_sec)` for the loader pill and inspector badge.
    pub fn progress_info(&self) -> (f32, String, f64) {
        let total = self.progress.total_units.max(1) as f32;
        let sub_frac = self
            .progress
            .sub_progress
            .filter(|&(_, t)| t > 0)
            .map(|(d, t)| (d as f32 / t as f32).clamp(0.0, 1.0))
            .unwrap_or(0.0);
        let frac = ((self.progress.completed_units as f32 + sub_frac) / total).clamp(0.05, 0.99);
        let elapsed = (now_sec() - self.started_sec).max(0.0);
        let label = match self.progress.sub_progress {
            Some((d, t)) if t > 1 => format!("{} ({d}/{t})", self.progress.current_label),
            _ => self.progress.current_label.clone(),
        };
        (frac, label, elapsed)
    }
}

fn step_dag_for_tune(
    app: &mut AstroStudioApp,
    progress: &mut JobProgress,
    step: PipelineStep,
    verb: &str,
) -> bool {
    let ensure_target = upstream_ensure_target(step);
    let Some(dag) = &mut app.proxy_dag else {
        return true;
    };
    let prog = dag.step_towards(
        &app.params,
        ensure_target,
        DECONV_ITERS_PER_TICK,
        STAR_TILES_PER_TICK,
    );
    match prog {
        DagStepProgress::Done => {
            progress.sub_progress = None;
            true
        }
        other => {
            progress.record_dag_progress(other, verb);
            false
        }
    }
}

impl AstroStudioApp {
    /// Steps the active `PipelineJob` within a single frame budget so UI remains responsive.
    pub fn tick_pipeline_job(&mut self, ctx: &egui::Context) {
        if self.pipeline_job.is_none() {
            return;
        }
        let t0 = now_sec();
        let mut units_run = 0_usize;

        while self.pipeline_job.is_some() {
            let mut job = self.pipeline_job.take().expect("checked");
            let finished = self.step_pipeline_job_once(&mut job);
            units_run += 1;

            if finished {
                self.finalize_pipeline_job(job);
                break;
            }
            self.pipeline_job = Some(job);
            if units_run >= 1 && (now_sec() - t0) >= JOB_FRAME_BUDGET_SEC {
                break;
            }
        }

        if self.pipeline_job.is_some() {
            ctx.request_repaint();
        }
    }

    /// Synchronously drains any active `PipelineJob` (used before full-res export).
    pub fn finish_pipeline_job_sync(&mut self) {
        while let Some(mut job) = self.pipeline_job.take() {
            if self.step_pipeline_job_once(&mut job) {
                self.finalize_pipeline_job(job);
            } else {
                self.pipeline_job = Some(job);
            }
        }
    }

    fn step_pipeline_job_once(&mut self, job: &mut PipelineJob) -> bool {
        let guiding_preset = self.active_preset.filter(|&p| p != PresetId::CleanStart);
        let eval_step = self.effective_eval_step();
        let progress = &mut job.progress;

        match &mut job.kind {
            PipelineJobKind::Refresh { target_step, .. } => {
                let target = *target_step;
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                let prog = dag.step_towards(
                    &self.params,
                    target,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::GhsInitAndRefresh {
                user_d,
                user_hp,
                target_step,
                ghs_tuned,
                ..
            } => {
                let target = *target_step;
                if !*ghs_tuned {
                    let ud = *user_d;
                    let uhp = *user_hp;
                    if !step_dag_for_tune(self, progress, PipelineStep::StretchGhs, "Preparing") {
                        return false;
                    }
                    if let Some(dag) = &self.proxy_dag {
                        let dn = dag.stage_output_for_step(PipelineStep::Denoise);
                        let mask = dag.active_pollution_mask(&self.params);
                        let summary = auto_tune_step_with_preset(
                            PipelineStep::StretchGhs,
                            guiding_preset,
                            dn,
                            None,
                            mask,
                            &mut self.params,
                        );
                        self.params.ghs.enabled = true;
                        if let Some(d) = ud {
                            self.params.ghs.stretch_factor = d.max(0.2);
                        }
                        if let Some(hp) = uhp {
                            let floor = (self.params.ghs.symmetry_point + 0.02).clamp(0.05, 0.99);
                            self.params.ghs.highlight_protection = hp.max(floor);
                        }
                        self.step_auto_notes.insert(PipelineStep::StretchGhs, summary);
                        self.ghs_initialized = true;
                        self.pending_auto_ghs = false;
                    }
                    *ghs_tuned = true;
                    progress.bump_unit();
                    return false;
                }
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                let prog = dag.step_towards(
                    &self.params,
                    target,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::Preset {
                preset_id,
                pending_tune_steps,
                notes,
                ..
            } => {
                let pid = *preset_id;
                if let Some(&next_step) = pending_tune_steps.front() {
                    if next_step.number() >= 5 {
                        progress.current_label = format!(
                            "Tuning Step {}: {}…",
                            next_step.number(),
                            next_step.short_name()
                        );
                        if !step_dag_for_tune(self, progress, next_step, "Preparing") {
                            return false;
                        }
                    }
                    pending_tune_steps.pop_front();
                    if let Some(dag) = &self.proxy_dag {
                        let note =
                            tune_step_from_cached_dag(dag, &mut self.params, Some(pid), next_step);
                        notes.push((next_step, note));
                    }
                    progress.bump_unit();
                    return false;
                }
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                let prog = dag.step_towards(
                    &self.params,
                    eval_step,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::AutoTuneAll {
                pending_tune_steps,
                notes,
                ..
            } => {
                if let Some(&next_step) = pending_tune_steps.front() {
                    if next_step.number() >= 5 {
                        progress.current_label = format!(
                            "Auto-tuning Step {}: {}…",
                            next_step.number(),
                            next_step.short_name()
                        );
                        if !step_dag_for_tune(self, progress, next_step, "Preparing") {
                            return false;
                        }
                    }
                    pending_tune_steps.pop_front();
                    if let Some(dag) = &self.proxy_dag {
                        let note = tune_step_from_cached_dag(
                            dag,
                            &mut self.params,
                            guiding_preset,
                            next_step,
                        );
                        notes.push((next_step, note));
                    }
                    progress.bump_unit();
                    return false;
                }
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                let prog = dag.step_towards(
                    &self.params,
                    eval_step,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::AutoTuneStep {
                step,
                tuned_primary,
                primary_summary,
                resync_queue,
                notes,
                ..
            } => {
                let s = *step;
                if !*tuned_primary {
                    progress.current_label =
                        format!("Auto-tuning Step {}: {}…", s.number(), s.short_name());
                    if s.number() >= 5 && !step_dag_for_tune(self, progress, s, "Preparing") {
                        return false;
                    }
                    if let Some(dag) = &self.proxy_dag {
                        let summary =
                            tune_step_from_cached_dag(dag, &mut self.params, guiding_preset, s);
                        self.auto_synced_steps[s.number() as usize] =
                            self.params.is_step_enabled(s);
                        *primary_summary = summary;
                    }
                    *tuned_primary = true;
                    progress.bump_unit();
                    return false;
                }
                if let Some(&next_step) = resync_queue.front() {
                    progress.current_label = format!(
                        "Syncing Step {}: {}…",
                        next_step.number(),
                        next_step.short_name()
                    );
                    if !step_dag_for_tune(self, progress, next_step, "Syncing") {
                        return false;
                    }
                    resync_queue.pop_front();
                    if let Some(dag) = &self.proxy_dag {
                        let note = tune_step_from_cached_dag(
                            dag,
                            &mut self.params,
                            guiding_preset,
                            next_step,
                        );
                        notes.push((next_step, note));
                    }
                    progress.bump_unit();
                    return false;
                }
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                let prog = dag.step_towards(
                    &self.params,
                    eval_step,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::ResyncDownstream {
                queue,
                notes,
                target_step,
                ..
            } => {
                let target = *target_step;
                if let Some(&next_step) = queue.front() {
                    progress.current_label = format!(
                        "Syncing Step {}: {}…",
                        next_step.number(),
                        next_step.short_name()
                    );
                    if !step_dag_for_tune(self, progress, next_step, "Syncing") {
                        return false;
                    }
                    queue.pop_front();
                    if let Some(dag) = &self.proxy_dag {
                        let note = tune_step_from_cached_dag(
                            dag,
                            &mut self.params,
                            guiding_preset,
                            next_step,
                        );
                        notes.push((next_step, note));
                    }
                    progress.bump_unit();
                    return false;
                }
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                let prog = dag.step_towards(
                    &self.params,
                    target,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::ToggleOrReset {
                resync_queue,
                notes,
                ghs_needs_init,
                ghs_tuned,
                ..
            } => {
                if *ghs_needs_init && !*ghs_tuned {
                    if !step_dag_for_tune(self, progress, PipelineStep::StretchGhs, "Preparing") {
                        return false;
                    }
                    if let Some(dag) = &self.proxy_dag {
                        let dn = dag.stage_output_for_step(PipelineStep::Denoise);
                        let mask = dag.active_pollution_mask(&self.params);
                        let summary = auto_tune_step_with_preset(
                            PipelineStep::StretchGhs,
                            guiding_preset,
                            dn,
                            None,
                            mask,
                            &mut self.params,
                        );
                        self.params.ghs.enabled = true;
                        self.auto_synced_steps[PipelineStep::StretchGhs.number() as usize] = true;
                        self.step_auto_notes.insert(PipelineStep::StretchGhs, summary);
                        self.ghs_initialized = true;
                        self.pending_auto_ghs = false;
                    }
                    *ghs_tuned = true;
                    progress.bump_unit();
                    return false;
                }
                if let Some(&next_step) = resync_queue.front() {
                    progress.current_label = format!(
                        "Syncing Step {}: {}…",
                        next_step.number(),
                        next_step.short_name()
                    );
                    if !step_dag_for_tune(self, progress, next_step, "Syncing") {
                        return false;
                    }
                    resync_queue.pop_front();
                    if let Some(dag) = &self.proxy_dag {
                        let note = tune_step_from_cached_dag(
                            dag,
                            &mut self.params,
                            guiding_preset,
                            next_step,
                        );
                        notes.push((next_step, note));
                    }
                    progress.bump_unit();
                    return false;
                }
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                let prog = dag.step_towards(
                    &self.params,
                    eval_step,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::EnableAll { ghs_tuned, .. } => {
                if !*ghs_tuned {
                    if !step_dag_for_tune(self, progress, PipelineStep::StretchGhs, "Preparing") {
                        return false;
                    }
                    if let Some(dag) = &self.proxy_dag {
                        let dn = dag.stage_output_for_step(PipelineStep::Denoise);
                        let mask = dag.active_pollution_mask(&self.params);
                        let summary = auto_tune_step_with_preset(
                            PipelineStep::StretchGhs,
                            None,
                            dn,
                            None,
                            mask,
                            &mut self.params,
                        );
                        self.params.ghs.enabled = true;
                        self.step_auto_notes.insert(PipelineStep::StretchGhs, summary);
                        self.ghs_initialized = true;
                        self.pending_auto_ghs = false;
                    }
                    *ghs_tuned = true;
                    progress.bump_unit();
                    return false;
                }
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                let prog = dag.step_towards(
                    &self.params,
                    eval_step,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::SoloStep {
                step, ghs_tuned, ..
            } => {
                let s = *step;
                if s == PipelineStep::StretchGhs && !*ghs_tuned {
                    if !step_dag_for_tune(self, progress, PipelineStep::StretchGhs, "Preparing") {
                        return false;
                    }
                    if let Some(dag) = &self.proxy_dag {
                        let dn = dag.stage_output_for_step(PipelineStep::Denoise);
                        let mask = dag.active_pollution_mask(&self.params);
                        let summary = auto_tune_step_with_preset(
                            PipelineStep::StretchGhs,
                            None,
                            dn,
                            None,
                            mask,
                            &mut self.params,
                        );
                        self.params.ghs.enabled = true;
                        self.step_auto_notes.insert(PipelineStep::StretchGhs, summary);
                        self.ghs_initialized = true;
                        self.pending_auto_ghs = false;
                    }
                    *ghs_tuned = true;
                    progress.bump_unit();
                    return false;
                }
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                let prog = dag.step_towards(
                    &self.params,
                    eval_step,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::RestoreHistory { .. } => {
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                let prog = dag.step_towards(
                    &self.params,
                    eval_step,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Restoring")
            }
        }
    }

    fn finalize_pipeline_job(&mut self, job: PipelineJob) {
        match job.kind {
            PipelineJobKind::Refresh {
                dirty_from_step,
                mark_thumbnails_dirty,
                ..
            } => {
                self.sync_active_stage_from_cache(mark_thumbnails_dirty, dirty_from_step);
            }
            PipelineJobKind::GhsInitAndRefresh {
                dirty_from_step,
                mark_thumbnails_dirty,
                ..
            } => {
                self.recompute_preset_customized();
                self.rebuild_curve_lut();
                self.sync_active_stage_from_cache(mark_thumbnails_dirty, dirty_from_step);
            }
            PipelineJobKind::Preset {
                preset_id,
                jump_if_early,
                auto_trimmed,
                notes,
                before_snapshot,
                status_override,
                ..
            } => {
                let info = preset_info(preset_id);
                self.apply_step_notes_pub(notes, true);
                if preset_id == PresetId::PreStretchedPhoto {
                    self.auto_synced_steps[PipelineStep::AutoStretch.number() as usize] = false;
                }
                self.pending_auto_ghs = false;
                self.ghs_initialized = preset_id != PresetId::CleanStart;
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
                self.sync_active_stage_from_cache(true, 1);
                if self.history.record_discrete(before_snapshot, &self.params) {
                    self.mark_recipe_dirty();
                }
                self.status_message = if let Some(msg) = status_override {
                    msg
                } else if enabled.is_empty() {
                    format!("Applied {} — all editing steps OFF", info.name)
                } else {
                    let nums: Vec<String> =
                        enabled.iter().map(|s| format!("{:02}", s.number())).collect();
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
            PipelineJobKind::AutoTuneAll {
                notes,
                before_snapshot,
                ..
            } => {
                self.auto_synced_steps = [false; 18];
                self.step_auto_notes.clear();
                self.apply_step_notes_pub(notes, true);
                self.pending_auto_ghs = false;
                self.ghs_initialized = self.params.ghs.enabled;
                self.pending_downstream_resync_after = None;
                self.recompute_preset_customized();
                self.rebuild_curve_lut();
                self.sync_active_stage_from_cache(true, 1);
                if self.history.record_discrete(before_snapshot, &self.params) {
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
            PipelineJobKind::AutoTuneStep {
                step,
                primary_summary,
                notes,
                before_snapshot,
                ..
            } => {
                if self.params.is_step_enabled(step) {
                    self.step_auto_notes.insert(step, primary_summary.clone());
                } else {
                    self.step_auto_notes.remove(&step);
                }
                let resync_n = notes.len();
                self.apply_step_notes_pub(notes, true);
                if step == PipelineStep::StretchGhs {
                    self.pending_auto_ghs = false;
                    if self.params.is_step_enabled(step) {
                        self.ghs_initialized = true;
                    }
                }
                self.recompute_preset_customized();
                self.rebuild_curve_lut();
                self.sync_active_stage_from_cache(true, step.number());
                if self.history.record_discrete(before_snapshot, &self.params) {
                    self.mark_recipe_dirty();
                }
                self.status_message = if resync_n > 0 {
                    format!("{primary_summary} (+{resync_n} downstream synced)")
                } else {
                    primary_summary
                };
            }
            PipelineJobKind::ResyncDownstream {
                after_step, notes, ..
            } => {
                if !notes.is_empty() {
                    self.apply_step_notes_pub(notes, true);
                    self.recompute_preset_customized();
                    self.rebuild_curve_lut();
                    self.sync_active_stage_from_cache(true, after_step);
                    self.mark_recipe_dirty();
                } else {
                    self.sync_active_stage_from_cache(false, 255);
                }
            }
            PipelineJobKind::ToggleOrReset {
                step,
                notes,
                status_base,
                before_snapshot,
                is_toggle,
                next_enabled,
                ..
            } => {
                let resync_count = notes.len();
                self.apply_step_notes_pub(notes, true);
                self.recompute_preset_customized();
                self.rebuild_curve_lut();
                self.sync_active_stage_from_cache(true, step.number());
                if self.history.record_discrete(before_snapshot, &self.params) {
                    self.mark_recipe_dirty();
                }
                self.status_message = if is_toggle {
                    if next_enabled {
                        format!("Enabled Step {}: {}", step.number(), step.name())
                    } else if resync_count > 0 {
                        format!(
                            "Disabled Step {}: {} (re-synced {resync_count} downstream Auto steps)",
                            step.number(),
                            step.name()
                        )
                    } else {
                        format!("Disabled Step {}: {} (skipped)", step.number(), step.name())
                    }
                } else if resync_count > 0 {
                    format!("{status_base} (re-synced {resync_count} downstream Auto steps)")
                } else {
                    status_base
                };
            }
            PipelineJobKind::EnableAll { before_snapshot, .. } => {
                self.sync_active_stage_from_cache(true, 3);
                if self.history.record_discrete(before_snapshot, &self.params) {
                    self.mark_recipe_dirty();
                }
                self.status_message = "Enabled all steps (03–17)".to_owned();
            }
            PipelineJobKind::SoloStep {
                step,
                before_snapshot,
                ..
            } => {
                self.sync_active_stage_from_cache(true, 3);
                if self.history.record_discrete(before_snapshot, &self.params) {
                    self.mark_recipe_dirty();
                }
                self.status_message =
                    format!("Only Step {} active: {}", step.number(), step.name());
            }
            PipelineJobKind::RestoreHistory { label, prefix } => {
                self.recompute_preset_customized();
                self.rebuild_curve_lut();
                self.sync_active_stage_from_cache(true, 1);
                self.mark_recipe_dirty();
                self.status_message = if label.is_empty() {
                    prefix
                } else {
                    format!("{prefix}: {label}")
                };
            }
        }

        if let Some(dag) = &self.proxy_dag {
            self.stage_metrics =
                dag.stage_metrics_cached(&self.params, self.source_stats_cache.as_ref());
        }
    }
}
