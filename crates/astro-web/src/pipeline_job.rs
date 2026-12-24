//! Non-blocking multi-frame pipeline evaluation, auto-tuning, and debounced control commits.
//! Yields back to `egui` between DAG stages and inside heavy stages (Deconvolution, Star Removal)
//! so the UI never freezes while showing an honest progress loader.

use std::collections::VecDeque;

use astro_core::{
    DagPipelineCache, DagStepProgress, HistoryEntry, PipelineParams, PipelineStep, PresetId,
    auto_tune_step_with_preset, preset_info, tune_step_from_cached_dag, upstream_ensure_target,
};

use crate::state::AstroStudioApp;
use crate::upload_job::now_sec;

const JOB_FRAME_BUDGET_SEC: f64 = 0.028;
const DECONV_ITERS_PER_TICK: u32 = 2;
const STAR_TILES_PER_TICK: usize = 1;

#[derive(Debug, Clone)]
pub struct PendingControlCommit {
    pub edited_from_step: u8,
    pub last_edit_sec: f64,
    pub debounce_sec: f64,
    pub saw_pointer_down: bool,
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
        work_params: PipelineParams,
        user_d: Option<f32>,
        user_hp: Option<f32>,
        target_step: PipelineStep,
        dirty_from_step: u8,
        mark_thumbnails_dirty: bool,
        ghs_tuned: bool,
        ghs_note: Option<String>,
    },
    Preset {
        work_params: PipelineParams,
        target_step: PipelineStep,
        next_active_step: PipelineStep,
        preset_id: PresetId,
        auto_trimmed: bool,
        pending_tune_steps: VecDeque<PipelineStep>,
        notes: Vec<(PipelineStep, String)>,
        before_snapshot: HistoryEntry,
        status_override: Option<String>,
    },
    AutoTuneAll {
        work_params: PipelineParams,
        target_step: PipelineStep,
        pending_tune_steps: VecDeque<PipelineStep>,
        notes: Vec<(PipelineStep, String)>,
        before_snapshot: HistoryEntry,
    },
    AutoTuneStep {
        work_params: PipelineParams,
        work_auto_synced: [bool; 18],
        target_step: PipelineStep,
        step: PipelineStep,
        tuned_primary: bool,
        primary_summary: String,
        resync_queue: VecDeque<PipelineStep>,
        notes: Vec<(PipelineStep, String)>,
        before_snapshot: HistoryEntry,
        next_pending_resync: Option<u8>,
    },
    ResyncDownstream {
        work_params: PipelineParams,
        after_step: u8,
        queue: VecDeque<PipelineStep>,
        notes: Vec<(PipelineStep, String)>,
        target_step: PipelineStep,
        next_pending_resync: Option<u8>,
    },
    ToggleOrReset {
        work_params: PipelineParams,
        target_step: PipelineStep,
        step: PipelineStep,
        resync_queue: VecDeque<PipelineStep>,
        notes: Vec<(PipelineStep, String)>,
        status_base: String,
        before_snapshot: HistoryEntry,
        is_toggle: bool,
        next_enabled: bool,
        ghs_needs_init: bool,
        ghs_tuned: bool,
        next_pending_resync: Option<u8>,
    },
    EnableAll {
        work_params: PipelineParams,
        target_step: PipelineStep,
        before_snapshot: HistoryEntry,
        ghs_tuned: bool,
        ghs_note: Option<String>,
    },
    SoloStep {
        work_params: PipelineParams,
        target_step: PipelineStep,
        step: PipelineStep,
        before_snapshot: HistoryEntry,
        ghs_tuned: bool,
        ghs_note: Option<String>,
    },
    RestoreHistory {
        work_entry: HistoryEntry,
        target_step: PipelineStep,
        label: String,
        prefix: String,
        next_active_step: Option<PipelineStep>,
        before_snapshot: Option<HistoryEntry>,
        status_override: Option<String>,
        mark_saved_recipe: bool,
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
    dag: &mut DagPipelineCache,
    work_params: &PipelineParams,
    progress: &mut JobProgress,
    step: PipelineStep,
    verb: &str,
) -> bool {
    let ensure_target = upstream_ensure_target(step);
    let prog = dag.step_towards(
        work_params,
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
                work_params,
                user_d,
                user_hp,
                target_step,
                ghs_tuned,
                ghs_note,
                ..
            } => {
                let target = *target_step;
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                if !*ghs_tuned {
                    if !step_dag_for_tune(dag, work_params, progress, PipelineStep::StretchGhs, "Preparing") {
                        return false;
                    }
                    let dn = dag.stage_output_for_step(PipelineStep::Denoise);
                    let mask = dag.active_pollution_mask(work_params);
                    let summary = auto_tune_step_with_preset(
                        PipelineStep::StretchGhs,
                        guiding_preset,
                        dn,
                        None,
                        mask,
                        work_params,
                    );
                    work_params.ghs.enabled = true;
                    if let Some(d) = *user_d {
                        work_params.ghs.stretch_factor = d.max(0.2);
                    }
                    if let Some(hp) = *user_hp {
                        let floor = (work_params.ghs.symmetry_point + 0.02).clamp(0.05, 0.99);
                        work_params.ghs.highlight_protection = hp.max(floor);
                    }
                    *ghs_note = Some(summary);
                    *ghs_tuned = true;
                    progress.bump_unit();
                    return false;
                }
                let prog = dag.step_towards(
                    work_params,
                    target,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::Preset {
                work_params,
                target_step,
                preset_id,
                pending_tune_steps,
                notes,
                ..
            } => {
                let pid = *preset_id;
                let target = *target_step;
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                if let Some(&next_step) = pending_tune_steps.front() {
                    if next_step.number() >= 5 {
                        progress.current_label = format!(
                            "Tuning Step {}: {}…",
                            next_step.number(),
                            next_step.short_name()
                        );
                        if !step_dag_for_tune(dag, work_params, progress, next_step, "Preparing") {
                            return false;
                        }
                    }
                    pending_tune_steps.pop_front();
                    let note = tune_step_from_cached_dag(dag, work_params, Some(pid), next_step);
                    notes.push((next_step, note));
                    progress.bump_unit();
                    return false;
                }
                let prog = dag.step_towards(
                    work_params,
                    target,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::AutoTuneAll {
                work_params,
                target_step,
                pending_tune_steps,
                notes,
                ..
            } => {
                let target = *target_step;
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                if let Some(&next_step) = pending_tune_steps.front() {
                    if next_step.number() >= 5 {
                        progress.current_label = format!(
                            "Auto-tuning Step {}: {}…",
                            next_step.number(),
                            next_step.short_name()
                        );
                        if !step_dag_for_tune(dag, work_params, progress, next_step, "Preparing") {
                            return false;
                        }
                    }
                    pending_tune_steps.pop_front();
                    let note =
                        tune_step_from_cached_dag(dag, work_params, guiding_preset, next_step);
                    notes.push((next_step, note));
                    progress.bump_unit();
                    return false;
                }
                let prog = dag.step_towards(
                    work_params,
                    target,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::AutoTuneStep {
                work_params,
                work_auto_synced,
                target_step,
                step,
                tuned_primary,
                primary_summary,
                resync_queue,
                notes,
                ..
            } => {
                let s = *step;
                let target = *target_step;
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                if !*tuned_primary {
                    progress.current_label =
                        format!("Auto-tuning Step {}: {}…", s.number(), s.short_name());
                    if s.number() >= 5
                        && !step_dag_for_tune(dag, work_params, progress, s, "Preparing")
                    {
                        return false;
                    }
                    let summary = tune_step_from_cached_dag(dag, work_params, guiding_preset, s);
                    work_auto_synced[s.number() as usize] = work_params.is_step_enabled(s);
                    *primary_summary = summary;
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
                    if !step_dag_for_tune(dag, work_params, progress, next_step, "Syncing") {
                        return false;
                    }
                    resync_queue.pop_front();
                    let note =
                        tune_step_from_cached_dag(dag, work_params, guiding_preset, next_step);
                    notes.push((next_step, note));
                    progress.bump_unit();
                    return false;
                }
                let prog = dag.step_towards(
                    work_params,
                    target,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::ResyncDownstream {
                work_params,
                queue,
                notes,
                target_step,
                ..
            } => {
                let target = *target_step;
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                if let Some(&next_step) = queue.front() {
                    progress.current_label = format!(
                        "Syncing Step {}: {}…",
                        next_step.number(),
                        next_step.short_name()
                    );
                    if !step_dag_for_tune(dag, work_params, progress, next_step, "Syncing") {
                        return false;
                    }
                    queue.pop_front();
                    let note =
                        tune_step_from_cached_dag(dag, work_params, guiding_preset, next_step);
                    notes.push((next_step, note));
                    progress.bump_unit();
                    return false;
                }
                let prog = dag.step_towards(
                    work_params,
                    target,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::ToggleOrReset {
                work_params,
                target_step,
                resync_queue,
                notes,
                ghs_needs_init,
                ghs_tuned,
                ..
            } => {
                let target = *target_step;
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                if *ghs_needs_init && !*ghs_tuned {
                    if !step_dag_for_tune(
                        dag,
                        work_params,
                        progress,
                        PipelineStep::StretchGhs,
                        "Preparing",
                    ) {
                        return false;
                    }
                    let dn = dag.stage_output_for_step(PipelineStep::Denoise);
                    let mask = dag.active_pollution_mask(work_params);
                    let summary = auto_tune_step_with_preset(
                        PipelineStep::StretchGhs,
                        guiding_preset,
                        dn,
                        None,
                        mask,
                        work_params,
                    );
                    work_params.ghs.enabled = true;
                    notes.push((PipelineStep::StretchGhs, summary));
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
                    if !step_dag_for_tune(dag, work_params, progress, next_step, "Syncing") {
                        return false;
                    }
                    resync_queue.pop_front();
                    let note =
                        tune_step_from_cached_dag(dag, work_params, guiding_preset, next_step);
                    notes.push((next_step, note));
                    progress.bump_unit();
                    return false;
                }
                let prog = dag.step_towards(
                    work_params,
                    target,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::EnableAll {
                work_params,
                target_step,
                ghs_tuned,
                ghs_note,
                ..
            } => {
                let target = *target_step;
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                if !*ghs_tuned {
                    if !step_dag_for_tune(
                        dag,
                        work_params,
                        progress,
                        PipelineStep::StretchGhs,
                        "Preparing",
                    ) {
                        return false;
                    }
                    let dn = dag.stage_output_for_step(PipelineStep::Denoise);
                    let mask = dag.active_pollution_mask(work_params);
                    let summary = auto_tune_step_with_preset(
                        PipelineStep::StretchGhs,
                        None,
                        dn,
                        None,
                        mask,
                        work_params,
                    );
                    work_params.ghs.enabled = true;
                    *ghs_note = Some(summary);
                    *ghs_tuned = true;
                    progress.bump_unit();
                    return false;
                }
                let prog = dag.step_towards(
                    work_params,
                    target,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::SoloStep {
                work_params,
                target_step,
                step,
                ghs_tuned,
                ghs_note,
                ..
            } => {
                let s = *step;
                let target = *target_step;
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                if s == PipelineStep::StretchGhs && !*ghs_tuned {
                    if !step_dag_for_tune(
                        dag,
                        work_params,
                        progress,
                        PipelineStep::StretchGhs,
                        "Preparing",
                    ) {
                        return false;
                    }
                    let dn = dag.stage_output_for_step(PipelineStep::Denoise);
                    let mask = dag.active_pollution_mask(work_params);
                    let summary = auto_tune_step_with_preset(
                        PipelineStep::StretchGhs,
                        None,
                        dn,
                        None,
                        mask,
                        work_params,
                    );
                    work_params.ghs.enabled = true;
                    *ghs_note = Some(summary);
                    *ghs_tuned = true;
                    progress.bump_unit();
                    return false;
                }
                let prog = dag.step_towards(
                    work_params,
                    target,
                    DECONV_ITERS_PER_TICK,
                    STAR_TILES_PER_TICK,
                );
                progress.record_dag_progress(prog, "Applying")
            }
            PipelineJobKind::RestoreHistory {
                work_entry,
                target_step,
                ..
            } => {
                let target = *target_step;
                let Some(dag) = &mut self.proxy_dag else {
                    return true;
                };
                let prog = dag.step_towards(
                    &work_entry.params,
                    target,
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
                work_params,
                dirty_from_step,
                mark_thumbnails_dirty,
                ghs_note,
                ..
            } => {
                self.params = work_params;
                if self.active_preset == Some(PresetId::CleanStart) {
                    self.active_preset = None;
                }
                self.auto_synced_steps[PipelineStep::StretchGhs.number() as usize] = false;
                if let Some(note) = ghs_note {
                    self.step_auto_notes.insert(PipelineStep::StretchGhs, note);
                }
                self.ghs_initialized = true;
                self.pending_auto_ghs = false;
                self.recompute_preset_customized();
                self.rebuild_curve_lut();
                self.sync_active_stage_from_cache(mark_thumbnails_dirty, dirty_from_step);
            }
            PipelineJobKind::Preset {
                work_params,
                next_active_step,
                preset_id,
                auto_trimmed,
                notes,
                before_snapshot,
                status_override,
                ..
            } => {
                let info = preset_info(preset_id);
                self.params = work_params;
                self.active_preset = Some(preset_id);
                self.preset_customized = false;
                self.auto_synced_steps = [false; 18];
                self.step_auto_notes.clear();
                self.pending_downstream_resync_after = None;
                self.apply_step_notes_pub(notes, true);
                if preset_id == PresetId::PreStretchedPhoto {
                    self.auto_synced_steps[PipelineStep::AutoStretch.number() as usize] = false;
                }
                self.pending_auto_ghs = false;
                self.ghs_initialized = preset_id != PresetId::CleanStart;
                self.active_step = next_active_step;
                let enabled = self.params.enabled_processing_steps();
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
                work_params,
                notes,
                before_snapshot,
                ..
            } => {
                self.params = work_params;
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
                work_params,
                work_auto_synced,
                step,
                primary_summary,
                notes,
                before_snapshot,
                next_pending_resync,
                ..
            } => {
                self.params = work_params;
                self.auto_synced_steps = work_auto_synced;
                if self.active_preset == Some(PresetId::CleanStart) && step.is_processing_stage() {
                    self.active_preset = None;
                }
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
                self.pending_downstream_resync_after = next_pending_resync;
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
                work_params,
                after_step,
                notes,
                next_pending_resync,
                ..
            } => {
                self.pending_downstream_resync_after = next_pending_resync;
                if !notes.is_empty() {
                    self.params = work_params;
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
                work_params,
                step,
                notes,
                status_base,
                before_snapshot,
                is_toggle,
                next_enabled,
                ghs_needs_init,
                next_pending_resync,
                ..
            } => {
                self.params = work_params;
                if is_toggle && self.active_preset == Some(PresetId::CleanStart) && next_enabled && step.is_processing_stage() {
                    self.active_preset = None;
                }
                self.auto_synced_steps[step.number() as usize] = false;
                self.step_auto_notes.remove(&step);
                if step == PipelineStep::StretchGhs {
                    if is_toggle && next_enabled {
                        self.pending_auto_ghs = false;
                        self.ghs_initialized = true;
                    } else if !is_toggle {
                        self.ghs_initialized = false;
                    }
                }
                let resync_count = notes
                    .iter()
                    .filter(|(s, _)| !(ghs_needs_init && *s == PipelineStep::StretchGhs))
                    .count();
                self.apply_step_notes_pub(notes, true);
                self.pending_downstream_resync_after = next_pending_resync;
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
            PipelineJobKind::EnableAll {
                work_params,
                before_snapshot,
                ghs_note,
                ..
            } => {
                self.params = work_params;
                self.active_preset = None;
                self.preset_customized = false;
                self.auto_synced_steps = [false; 18];
                self.step_auto_notes.clear();
                if let Some(note) = ghs_note {
                    self.step_auto_notes.insert(PipelineStep::StretchGhs, note);
                }
                self.pending_downstream_resync_after = None;
                self.ghs_initialized = true;
                self.pending_auto_ghs = false;
                self.sync_active_stage_from_cache(true, 3);
                if self.history.record_discrete(before_snapshot, &self.params) {
                    self.mark_recipe_dirty();
                }
                self.status_message = "Enabled all steps (03–17)".to_owned();
            }
            PipelineJobKind::SoloStep {
                work_params,
                step,
                before_snapshot,
                ghs_note,
                ..
            } => {
                self.params = work_params;
                self.active_preset = None;
                self.preset_customized = false;
                self.auto_synced_steps = [false; 18];
                self.step_auto_notes.clear();
                if let Some(note) = ghs_note {
                    self.step_auto_notes.insert(PipelineStep::StretchGhs, note);
                }
                self.pending_downstream_resync_after = None;
                if step == PipelineStep::StretchGhs {
                    self.ghs_initialized = true;
                    self.pending_auto_ghs = false;
                }
                self.sync_active_stage_from_cache(true, 3);
                if self.history.record_discrete(before_snapshot, &self.params) {
                    self.mark_recipe_dirty();
                }
                self.status_message =
                    format!("Only Step {} active: {}", step.number(), step.name());
            }
            PipelineJobKind::RestoreHistory {
                work_entry,
                label,
                prefix,
                next_active_step,
                before_snapshot,
                status_override,
                mark_saved_recipe,
                ..
            } => {
                self.params = work_entry.params;
                self.active_preset = work_entry.active_preset;
                self.auto_synced_steps = work_entry.auto_synced_steps;
                if let Some(step) = next_active_step {
                    self.active_step = step;
                }
                self.step_auto_notes.clear();
                self.pending_downstream_resync_after = None;
                self.pending_auto_ghs = false;
                self.ghs_initialized = self.params.ghs.enabled;
                self.recompute_preset_customized();
                self.rebuild_curve_lut();
                self.sync_active_stage_from_cache(true, 1);
                if let Some(before) = before_snapshot {
                    self.history.record_discrete(before, &self.params);
                }
                if mark_saved_recipe {
                    self.recipe_autosave_dirty = false;
                    self.recipe_saved_label = Some("Saved".to_owned());
                } else {
                    self.mark_recipe_dirty();
                }
                self.status_message = if let Some(msg) = status_override {
                    msg
                } else if label.is_empty() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::beginner_ui::render_beginner_sidebar;
    use crate::inspector::render_inspector;
    use crate::state::{EditorExperience, PipelineViewMode, WorkspaceMode};

    fn make_raw_input(pointer_pressed: Option<bool>) -> egui::RawInput {
        let mut events = Vec::new();
        if let Some(pressed) = pointer_pressed {
            events.push(egui::Event::PointerButton {
                pos: egui::pos2(10.0, 10.0),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440.0, 900.0),
            )),
            events,
            ..Default::default()
        }
    }

    fn run_frame(ctx: &egui::Context, pointer_pressed: Option<bool>, f: impl FnMut(&mut egui::Ui)) {
        let mut out = ctx.run_ui(make_raw_input(pointer_pressed), f);
        out.textures_delta.clear();
    }

    fn drain_job(app: &mut AstroStudioApp) {
        let mut ticks = 0_usize;
        while let Some(mut job) = app.pipeline_job.take() {
            ticks += 1;
            assert!(ticks < 500, "pipeline job did not terminate");
            if app.step_pipeline_job_once(&mut job) {
                app.finalize_pipeline_job(job);
            } else {
                app.pipeline_job = Some(job);
            }
        }
    }

    #[test]
    fn no_infinite_repaint_loop_on_deferred_downstream_resync() {
        let ctx = egui::Context::default();
        let mut app = AstroStudioApp::new_for_test(&ctx, 96, 64);
        app.apply_preset(PresetId::BalancedDeepSky);
        drain_job(&mut app);

        app.view_mode = PipelineViewMode::UpToSelected;
        app.select_step(PipelineStep::BackgroundExtraction);
        drain_job(&mut app);

        app.params.background.shadow_headroom += 0.015;
        app.mark_step_edited(PipelineStep::BackgroundExtraction);
        app.schedule_debounced_commit(PipelineStep::BackgroundExtraction, 0.0, true, false);
        app.flush_pending_commit_if_ready(&ctx);
        drain_job(&mut app);
        app.flush_pending_downstream_resync(&ctx);
        app.flush_autosave_and_continuous_history(&ctx);

        // Downstream Auto steps exist beyond Step 5, so flag stays deferred WITHOUT repaint spinning.
        assert!(app.pending_downstream_resync_after.is_some());
        assert!(!app.has_eligible_downstream_resync());
        assert!(!app.recipe_autosave_dirty);
        assert!(!app.needs_continuous_repaint(&ctx));
    }

    #[test]
    fn no_black_or_white_flash_and_atomic_staged_params() {
        let ctx = egui::Context::default();
        let mut app = AstroStudioApp::new_for_test(&ctx, 96, 64);
        assert!(app.should_apply_stf_on_gpu());
        assert_eq!(app.active_preset, Some(PresetId::CleanStart));
        assert!(!app.params.ghs.enabled);

        // 1. Applying BalancedDeepSky keeps STF & CleanStart intact until finalize.
        app.apply_preset(PresetId::BalancedDeepSky);
        assert!(app.is_pipeline_busy());
        let mut ticks = 0_usize;
        while let Some(mut job) = app.pipeline_job.take() {
            ticks += 1;
            assert!(app.should_apply_stf_on_gpu(), "STF flipped black mid-preset!");
            assert_eq!(app.active_preset, Some(PresetId::CleanStart));
            assert!(!app.params.ghs.enabled);
            if app.step_pipeline_job_once(&mut job) {
                app.finalize_pipeline_job(job);
                break;
            }
            app.pipeline_job = Some(job);
        }
        assert!(ticks > 1);
        assert_eq!(app.active_preset, Some(PresetId::BalancedDeepSky));
        assert!(app.params.ghs.enabled);
        assert!(!app.should_apply_stf_on_gpu());

        // 2. Toggling StretchGhs OFF keeps active_gpu_stf=false until unstretched frame is ready.
        app.toggle_step_enabled(PipelineStep::StretchGhs);
        assert!(app.is_pipeline_busy());
        while let Some(mut job) = app.pipeline_job.take() {
            assert!(!app.should_apply_stf_on_gpu(), "STF flashed white mid-toggle OFF!");
            assert!(app.params.ghs.enabled);
            if app.step_pipeline_job_once(&mut job) {
                app.finalize_pipeline_job(job);
                break;
            }
            app.pipeline_job = Some(job);
        }
        assert!(!app.params.ghs.enabled);
        assert!(app.should_apply_stf_on_gpu());

        // 3. Toggling StretchGhs back ON keeps active_gpu_stf=true until stretched frame is ready.
        app.toggle_step_enabled(PipelineStep::StretchGhs);
        assert!(app.is_pipeline_busy());
        while let Some(mut job) = app.pipeline_job.take() {
            assert!(app.should_apply_stf_on_gpu(), "STF flashed black mid-toggle ON!");
            assert!(!app.params.ghs.enabled);
            if app.step_pipeline_job_once(&mut job) {
                app.finalize_pipeline_job(job);
                break;
            }
            app.pipeline_job = Some(job);
        }
        assert!(app.params.ghs.enabled);
        assert!(!app.should_apply_stf_on_gpu());

        // 4. Beginner GhsInitAndRefresh from Clean Start stays linear until finalize.
        let mut beg = AstroStudioApp::new_for_test(&ctx, 96, 64);
        beg.editor_mode = EditorExperience::Beginner;
        beg.schedule_debounced_commit_with_ghs_init(
            PipelineStep::StretchGhs,
            0.0,
            true,
            true,
            true,
            Some(4.0),
            None,
        );
        assert!(beg.should_apply_stf_on_gpu());
        assert!(!beg.params.ghs.enabled);
        run_frame(&ctx, None, |_| {});
        beg.flush_pending_commit_if_ready(&ctx);
        assert!(beg.is_pipeline_busy());
        while let Some(mut job) = beg.pipeline_job.take() {
            assert!(beg.should_apply_stf_on_gpu());
            assert!(!beg.params.ghs.enabled);
            if beg.step_pipeline_job_once(&mut job) {
                beg.finalize_pipeline_job(job);
                break;
            }
            beg.pipeline_job = Some(job);
        }
        assert!(beg.params.ghs.enabled);
        assert!(!beg.should_apply_stf_on_gpu());
    }

    #[test]
    fn background_warmup_defers_heavy_downstream_stages_until_journey_grid() {
        let ctx = egui::Context::default();
        let mut app = AstroStudioApp::new_for_test(&ctx, 96, 64);
        app.filmstrip_collapsed = false;
        app.apply_preset(PresetId::BalancedDeepSky);
        drain_job(&mut app);

        app.view_mode = PipelineViewMode::UpToSelected;
        app.select_step(PipelineStep::BackgroundExtraction);
        drain_job(&mut app);

        app.params.background.shadow_headroom += 0.02;
        app.mark_step_edited(PipelineStep::BackgroundExtraction);
        app.schedule_debounced_commit(PipelineStep::BackgroundExtraction, 0.0, true, false);
        app.flush_pending_commit_if_ready(&ctx);
        drain_job(&mut app);

        for _ in 0..25 {
            app.step_background_warmup(&ctx, false);
        }
        assert!(app.deferred_thumbnails_from_step.is_some());
        assert!(
            !app.proxy_dag
                .as_ref()
                .unwrap()
                .dirty_active_steps_up_to(&app.params, PipelineStep::StarRemoval)
                .is_empty(),
            "warmup must not synchronously compute heavy downstream stages past viewed step"
        );

        app.workspace_mode = WorkspaceMode::JourneyGrid;
        let mut frames = 0_usize;
        loop {
            frames += 1;
            app.step_background_warmup(&ctx, false);
            if app.pending_thumbnails.is_empty() && app.deferred_thumbnails_from_step.is_none() {
                break;
            }
            assert!(frames < 400, "Journey Grid thumbnail warmup did not finish");
        }
        assert!(
            app.proxy_dag
                .as_ref()
                .unwrap()
                .dirty_active_steps_up_to(&app.params, PipelineStep::FinalAdjustment)
                .is_empty()
        );
    }

    #[test]
    fn disabled_pass_through_steps_do_not_lock_ui() {
        let ctx = egui::Context::default();
        let mut app = AstroStudioApp::new_for_test(&ctx, 96, 64);
        assert_eq!(app.active_preset, Some(PresetId::CleanStart));
        app.select_step(PipelineStep::StretchGhs);
        assert!(!app.is_pipeline_busy());
        app.select_step(PipelineStep::FinalAdjustment);
        assert!(!app.is_pipeline_busy());
    }

    #[test]
    fn drag_debounce_commits_immediately_on_release_and_never_clobbers_active_job() {
        let ctx = egui::Context::default();
        let mut app = AstroStudioApp::new_for_test(&ctx, 96, 64);
        app.active_step = PipelineStep::LinearCrop;

        // Hold pointer down: pending commit must wait without launching a job.
        run_frame(&ctx, Some(true), |_| {});
        app.params.linear_crop.enabled = true;
        app.params.linear_crop.left = 0.08;
        app.schedule_debounced_commit(PipelineStep::LinearCrop, 0.25, true, true);
        app.flush_pending_commit_if_ready(&ctx);
        assert!(app.pending_commit.is_some());
        assert!(!app.is_pipeline_busy());

        // Release pointer: must commit immediately (0ms post-release lag despite 0.25s debounce).
        run_frame(&ctx, Some(false), |_| {});
        app.flush_pending_commit_if_ready(&ctx);
        assert!(app.pending_commit.is_none());
        assert!(app.is_pipeline_busy());
        drain_job(&mut app);

        // Attempting to select/enqueue while a Preset job is active must NOT clobber the job.
        app.active_step = PipelineStep::AutoStretch;
        app.apply_preset(PresetId::BalancedDeepSky);
        assert!(matches!(
            app.pipeline_job.as_ref().map(|j| &j.kind),
            Some(PipelineJobKind::Preset { .. })
        ));
        app.select_step(PipelineStep::Denoise);
        app.enqueue_or_sync_active_stage(false, 255);
        assert_eq!(app.active_step, PipelineStep::AutoStretch);
        assert!(matches!(
            app.pipeline_job.as_ref().map(|j| &j.kind),
            Some(PipelineJobKind::Preset { .. })
        ));
        drain_job(&mut app);
    }

    #[test]
    fn zero_layout_shift_across_idle_pending_and_busy_states() {
        let ctx = egui::Context::default();
        let mut app = AstroStudioApp::new_for_test(&ctx, 96, 64);
        app.active_step = PipelineStep::LinearCrop;

        let capture_adv = |app: &mut AstroStudioApp| -> (f32, f32) {
            for _ in 0..2 {
                run_frame(&ctx, None, |ui| {
                    app.ui_probe.begin_frame();
                    render_inspector(app, ui);
                });
            }
            (
                app.ui_probe.rect("step_enable_chk").expect("chk")[1],
                app.ui_probe.rect("linear_crop_left").expect("crop")[1],
            )
        };

        let idle_adv = capture_adv(&mut app);
        app.pending_commit = Some(PendingControlCommit {
            edited_from_step: 4,
            last_edit_sec: now_sec(),
            debounce_sec: 0.15,
            saw_pointer_down: true,
            mark_thumbnails_dirty: true,
            needs_ghs_init: false,
            ghs_user_d: None,
            ghs_user_hp: None,
        });
        let pending_adv = capture_adv(&mut app);
        app.pending_commit = None;
        app.pipeline_job = Some(PipelineJob::new(
            PipelineJobKind::Refresh {
                target_step: PipelineStep::LinearCrop,
                dirty_from_step: 4,
                mark_thumbnails_dirty: true,
            },
            2,
            "Applying Step 4: Crop…",
        ));
        let busy_adv = capture_adv(&mut app);
        app.pipeline_job = None;

        assert!((idle_adv.0 - pending_adv.0).abs() < 0.01 && (idle_adv.0 - busy_adv.0).abs() < 0.01);
        assert!((idle_adv.1 - pending_adv.1).abs() < 0.01 && (idle_adv.1 - busy_adv.1).abs() < 0.01);

        // Beginner sidebar check across idle / pending / busy.
        let ctx_b = egui::Context::default();
        let mut beg = AstroStudioApp::new_for_test(&ctx_b, 96, 64);
        beg.editor_mode = EditorExperience::Beginner;

        let capture_beg = |app: &mut AstroStudioApp| -> (f32, f32, f32) {
            for _ in 0..2 {
                run_frame(&ctx_b, None, |ui| {
                    app.ui_probe.begin_frame();
                    render_beginner_sidebar(app, ui);
                });
            }
            (
                app.ui_probe.rect("beginner_auto_match_btn").expect("am")[1],
                app.ui_probe.rect("beginner_protect_cores").expect("pc")[1],
                app.ui_probe.rect("beginner_pollution_map").expect("pm")[1],
            )
        };

        let idle_b = capture_beg(&mut beg);
        beg.pending_commit = Some(PendingControlCommit {
            edited_from_step: 11,
            last_edit_sec: now_sec(),
            debounce_sec: 0.15,
            saw_pointer_down: true,
            mark_thumbnails_dirty: true,
            needs_ghs_init: false,
            ghs_user_d: None,
            ghs_user_hp: None,
        });
        let pending_b = capture_beg(&mut beg);
        beg.pending_commit = None;
        beg.pipeline_job = Some(PipelineJob::new(
            PipelineJobKind::Refresh {
                target_step: PipelineStep::FinalAdjustment,
                dirty_from_step: 11,
                mark_thumbnails_dirty: true,
            },
            3,
            "Applying Step 11: GHS…",
        ));
        let busy_b = capture_beg(&mut beg);
        beg.pipeline_job = None;

        assert!((idle_b.0 - pending_b.0).abs() < 0.01 && (idle_b.0 - busy_b.0).abs() < 0.01);
        assert!((idle_b.1 - pending_b.1).abs() < 0.01 && (idle_b.1 - busy_b.1).abs() < 0.01);
        assert!((idle_b.2 - pending_b.2).abs() < 0.01 && (idle_b.2 - busy_b.2).abs() < 0.01);
    }

    #[test]
    fn beginner_preset_does_not_trigger_spurious_slider_recompute() {
        let ctx = egui::Context::default();
        let mut app = AstroStudioApp::new_for_test(&ctx, 96, 64);
        app.editor_mode = EditorExperience::Beginner;
        app.apply_preset(PresetId::BalancedDeepSky);

        for _ in 0..200 {
            if !app.is_pipeline_busy() {
                break;
            }
            app.tick_pipeline_job(&ctx);
        }
        assert!(!app.is_pipeline_busy());
        assert_eq!(app.history.undo_len(), 1);
        assert!(!app.preset_customized);

        // Ensure fractional values beyond 2 decimal places cannot cause SliderClamping::Always rounding.
        app.params.ghs.stretch_factor += 0.004;
        app.params.denoise.strength = (app.params.denoise.strength + 0.004).min(0.994);
        app.params.local_contrast.amount = (app.params.local_contrast.amount + 0.004).min(0.794);
        app.params.vibrance.vibrance = (app.params.vibrance.vibrance + 0.004).min(0.844);

        for _ in 0..3 {
            run_frame(&ctx, None, |ui| {
                render_beginner_sidebar(&mut app, ui);
            });
            app.flush_pending_commit_if_ready(&ctx);
            app.flush_autosave_and_continuous_history(&ctx);
        }

        assert!(
            !app.is_pipeline_busy(),
            "untouched beginner sliders must not spawn a second PipelineJob"
        );
        assert!(
            app.pending_commit.is_none(),
            "untouched beginner sliders must not schedule a pending commit"
        );
        assert!(!app.preset_customized);
        assert_eq!(app.history.undo_len(), 1);
        for step in [
            PipelineStep::Denoise,
            PipelineStep::StretchGhs,
            PipelineStep::ChromaCleanup,
            PipelineStep::LocalContrast,
            PipelineStep::Vibrance,
        ] {
            assert!(
                app.is_step_auto_synced(step),
                "expected step {} to remain auto-synced after rendering untouched beginner sliders",
                step.number()
            );
        }
    }
}
