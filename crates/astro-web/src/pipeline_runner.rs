//! Pipeline evaluation, live GPU finishing synchronization, cursor readout,
//! Bayer re-debayering, and lazy incremental background thumbnail/OPFS warmup.

use std::sync::Arc;

use astro_core::{
    BayerPattern, DagPipelineCache, PipelineStep, apply_stf_cpu, auto_tune_step_with_preset,
    compute_auto_stf, compute_stats, debayer_bilinear,
};
use astro_gpu::LiveFinishingConfig;
use astro_io::encode_fits_u16;

use crate::async_events::set_body_ready_flag;
use crate::opfs::save_checkpoint_async;
use crate::pipeline_job::{PipelineJob, PipelineJobKind};
use crate::state::{
    AstroStudioApp, CompareReference, MobileTab, StepThumbnail, WorkspaceMode,
};
use crate::upload_job::now_sec;

impl AstroStudioApp {
    pub fn ensure_auto_ghs_computed(&mut self) {
        if !self.pending_auto_ghs {
            return;
        }
        let prev_enabled = self.params.ghs.enabled;
        if let Some(dag) = &mut self.proxy_dag {
            dag.ensure_up_to(&self.params, PipelineStep::Denoise);
            let dn_img = dag.stage_output_for_step(PipelineStep::Denoise);
            let mask = dag.active_pollution_mask(&self.params);
            let guiding_preset = self
                .active_preset
                .filter(|&p| p != astro_core::PresetId::CleanStart);
            let summary = auto_tune_step_with_preset(
                PipelineStep::StretchGhs,
                guiding_preset,
                dn_img,
                None,
                mask,
                &mut self.params,
            );
            self.params.ghs.enabled = prev_enabled;
            if prev_enabled {
                self.auto_synced_steps[PipelineStep::StretchGhs.number() as usize] = true;
                self.step_auto_notes.insert(PipelineStep::StretchGhs, summary);
                self.ghs_initialized = true;
            }
        }
        self.pending_auto_ghs = false;
    }

    pub fn can_live_preview_vibrance(&self) -> bool {
        if !self.active_live_finishing {
            return false;
        }
        let step = self.effective_eval_step();
        if step != PipelineStep::Vibrance && step != PipelineStep::FinalAdjustment {
            return false;
        }
        let has_pollution_vib = self.params.background.enabled
            && self.params.vibrance.pollution_guard > 1e-4
            && self
                .proxy_dag
                .as_ref()
                .and_then(|d| d.active_pollution_mask(&self.params))
                .is_some_and(|m| m.is_active());
        !has_pollution_vib && self.params.final_adjust.crop_rotate.is_identity()
    }

    fn build_live_finishing_config(&self, step: PipelineStep) -> LiveFinishingConfig {
        let vib = &self.params.vibrance;
        let scnr = &self.params.scnr;
        let fa = &self.params.final_adjust;
        let is_final = step == PipelineStep::FinalAdjustment;
        LiveFinishingConfig {
            vibrance_enabled: (step == PipelineStep::Vibrance || is_final) && vib.enabled,
            vibrance: vib.vibrance,
            saturation: vib.saturation,
            cool_boost: vib.cool_boost,
            warm_boost: vib.warm_boost,
            protect_shadows: vib.protect_shadows,
            scnr_enabled: (step == PipelineStep::ColourNeutralization || is_final) && scnr.enabled,
            scnr_amount: scnr.amount,
            scnr_channel: scnr.channel.as_u32(),
            scnr_method: scnr.method.as_u32(),
            scnr_shadow_only: scnr.shadow_only,
            preserve_lightness: scnr.preserve_lightness,
            final_enabled: is_final && fa.enabled,
            black_clip: fa.black_clip,
            white_clip: fa.white_clip,
            gamma: fa.gamma,
            lut_active: true,
        }
    }

    pub fn live_finishing_config(&self) -> LiveFinishingConfig {
        if !self.active_live_finishing {
            return LiveFinishingConfig::default();
        }
        let step = self.effective_eval_step();
        if self.pipeline_job.is_some() || self.active_live_finishing_step != Some(step) {
            return self.synced_live_finishing_cfg;
        }
        self.build_live_finishing_config(step)
    }

    pub fn should_apply_stf_on_gpu(&self) -> bool {
        self.active_gpu_stf
    }

    /// Zero-cost GPU-only STF parameter update: recomputes STF curves from cached stats
    /// without re-interleaving textures, uploading to GPU, or invalidating thumbnails.
    pub fn refresh_stf_only(&mut self) {
        let eval_step = self.effective_eval_step();
        let stf_cfg = DagPipelineCache::effective_stf_config(eval_step, &self.params);
        if let Some(stats) = &self.active_stats {
            self.active_stf_params = compute_auto_stf(stats, &stf_cfg);
        }
        self.active_gpu_stf = DagPipelineCache::should_apply_stf_view(eval_step, &self.params);
        if self.before_is_original {
            if let Some(src_stats) = &self.source_stats_cache {
                self.before_stf_params = compute_auto_stf(src_stats, &self.params.stf);
            }
            self.before_stf_enabled = self.params.stf.enabled;
        } else if let Some(dag) = &self.proxy_dag
            && eval_step.is_processing_stage()
        {
            let prev_step = self.params.previous_enabled_step(eval_step);
            let prev_img = dag.image_before_step_with_params(eval_step, &self.params);
            let prev_stats = compute_stats(prev_img);
            let prev_stf_cfg = DagPipelineCache::effective_stf_config(prev_step, &self.params);
            self.before_stf_params = compute_auto_stf(&prev_stats, &prev_stf_cfg);
            self.before_stf_enabled = if prev_step == PipelineStep::SingleExposure {
                self.params.stf.enabled
            } else {
                DagPipelineCache::should_apply_stf_view(prev_step, &self.params)
            };
        }
    }

    pub fn mark_thumbnails_dirty_from(&mut self, min_step: u8) {
        if min_step == 255 {
            return;
        }
        self.dirty_thumbnails_from_step = Some(
            self.dirty_thumbnails_from_step
                .map_or(min_step, |prev| prev.min(min_step)),
        );
        self.thumbnails_dirty = true;
    }

    /// Evaluates synchronously if clean/cached (or GPU-live finishing), or schedules a non-blocking
    /// `PipelineJob` with a loader when one or more *active* DAG stages are dirty.
    pub fn enqueue_or_sync_active_stage(
        &mut self,
        mark_thumbnails_dirty: bool,
        dirty_from_step: u8,
    ) {
        if self.pipeline_job.is_some() {
            return;
        }
        let eval_step = self.effective_eval_step();
        if self.proxy_dag.is_none() {
            return;
        }
        let dirty_active = self
            .proxy_dag
            .as_ref()
            .map(|d| d.dirty_active_steps_up_to(&self.params, eval_step))
            .unwrap_or_default();
        if dirty_active.is_empty()
            && !(eval_step.is_non_linear() && self.params.ghs.enabled && self.pending_auto_ghs)
        {
            if let Some(dag) = &mut self.proxy_dag
                && !dag.dirty_steps_up_to(&self.params, eval_step).is_empty()
            {
                dag.ensure_up_to(&self.params, eval_step);
            }
            self.sync_active_stage_from_cache(mark_thumbnails_dirty, dirty_from_step);
            return;
        }
        let has_pollution_vib = self.params.background.enabled
            && self.params.vibrance.pollution_guard > 1e-4
            && self
                .proxy_dag
                .as_ref()
                .and_then(|d| d.active_pollution_mask(&self.params))
                .is_some_and(|m| m.is_active());
        let still_live_finishing = match eval_step {
            PipelineStep::ColourNeutralization => true,
            PipelineStep::Vibrance | PipelineStep::FinalAdjustment => !has_pollution_vib,
            _ => false,
        };
        let gpu_live_only = self.active_live_finishing
            && self.active_live_finishing_step == Some(eval_step)
            && still_live_finishing
            && self.params.final_adjust.crop_rotate.is_identity()
            && !(eval_step.is_non_linear() && self.params.ghs.enabled && self.pending_auto_ghs)
            && dirty_active.iter().all(|s| {
                matches!(
                    s,
                    PipelineStep::ColourNeutralization
                        | PipelineStep::Vibrance
                        | PipelineStep::FinalAdjustment
                )
            });
        if gpu_live_only {
            if let Some(dag) = &mut self.proxy_dag {
                dag.ensure_up_to(&self.params, eval_step);
            }
            self.sync_active_stage_from_cache(mark_thumbnails_dirty, dirty_from_step);
            return;
        }
        let first = dirty_active.first().copied().unwrap_or(eval_step);
        let label = format!("Applying Step {}: {}…", first.number(), first.short_name());
        self.pipeline_job = Some(PipelineJob::new(
            PipelineJobKind::Refresh {
                target_step: eval_step,
                dirty_from_step,
                mark_thumbnails_dirty,
            },
            dirty_active.len().max(1),
            label,
        ));
    }

    /// Synchronous refresh used by image load and export fallback paths.
    pub fn refresh_active_stage(&mut self, mark_thumbnails_dirty: bool) {
        let eval_step = self.effective_eval_step();
        if eval_step.is_non_linear() && self.params.ghs.enabled {
            self.ensure_auto_ghs_computed();
        }
        if let Some(dag) = &mut self.proxy_dag {
            dag.ensure_up_to(&self.params, eval_step);
        } else {
            return;
        }
        self.sync_active_stage_from_cache(mark_thumbnails_dirty, if mark_thumbnails_dirty { 1 } else { 255 });
    }

    /// Updates active/before GPU caches and stats strictly from already-cached DAG outputs,
    /// skipping RGBA interleaving and stats computation whenever generation tokens match.
    pub fn sync_active_stage_from_cache(
        &mut self,
        mark_thumbnails_dirty: bool,
        dirty_from_step: u8,
    ) {
        let eval_step = self.effective_eval_step();
        let Some(dag) = &mut self.proxy_dag else {
            return;
        };
        let (stats, stf_params) = dag.stats_and_stf_for_step(&self.params, eval_step);
        let stats_clone = stats.clone();
        let gpu_stf = DagPipelineCache::should_apply_stf_view(eval_step, &self.params);
        let has_pollution_vib = self.params.background.enabled
            && self.params.vibrance.pollution_guard > 1e-4
            && dag
                .active_pollution_mask(&self.params)
                .is_some_and(|m| m.is_active());
        let crop_identity = self.params.final_adjust.crop_rotate.is_identity();
        let live_finishing = !gpu_stf
            && crop_identity
            && match eval_step {
                PipelineStep::ColourNeutralization => true,
                PipelineStep::Vibrance | PipelineStep::FinalAdjustment => !has_pollution_vib,
                _ => false,
            };

        // Ensure cached source stats exist once per loaded image.
        if self.source_stats_cache.is_none() {
            self.source_stats_cache = Some(compute_stats(dag.source()));
        }

        // Update Before-reference texture/STF for Split Wipe and Blink comparisons.
        match self.compare_ref {
            CompareReference::PreviousStep if eval_step.is_processing_stage() => {
                let prev_step = self.params.previous_enabled_step(eval_step);
                let prev_gen = dag.stage_output_gen(prev_step, &self.params);
                let prev_img = dag.image_before_step_with_params(eval_step, &self.params);
                let need_upload = self.before_is_original || self.before_cached_gen != prev_gen;
                if need_upload {
                    let prev_stats = compute_stats(prev_img);
                    let prev_stf_cfg =
                        DagPipelineCache::effective_stf_config(prev_step, &self.params);
                    self.before_stf_params = compute_auto_stf(&prev_stats, &prev_stf_cfg);
                    self.before_dims = [prev_img.width, prev_img.height];
                    self.before_rgba_cache = Some(Arc::new(prev_img.to_rgba32f_interleaved()));
                    self.before_upload_gen = self.before_upload_gen.saturating_add(1);
                    self.before_cached_gen = prev_gen;
                    self.before_is_original = false;
                }
                self.before_stf_enabled = if prev_step == PipelineStep::SingleExposure {
                    self.params.stf.enabled
                } else {
                    DagPipelineCache::should_apply_stf_view(prev_step, &self.params)
                };
            }
            _ => {
                let src_gen = dag.stage_output_gen(PipelineStep::SingleExposure, &self.params);
                if !self.before_is_original || self.before_cached_gen != src_gen {
                    let src = dag.source();
                    self.before_dims = [src.width, src.height];
                    self.before_rgba_cache = Some(Arc::new(src.to_rgba32f_interleaved()));
                    self.before_upload_gen = self.before_upload_gen.saturating_add(1);
                    self.before_cached_gen = src_gen;
                    self.before_is_original = true;
                }
                if let Some(src_stats) = &self.source_stats_cache {
                    self.before_stf_params = compute_auto_stf(src_stats, &self.params.stf);
                }
                self.before_stf_enabled = self.params.stf.enabled;
            }
        }

        let (tex_gen, tex_img) = if live_finishing {
            let base_step = match eval_step {
                PipelineStep::ColourNeutralization | PipelineStep::FinalAdjustment => {
                    PipelineStep::StarRecomposition
                }
                _ => PipelineStep::ColourNeutralization,
            };
            (
                dag.stage_output_gen(base_step, &self.params),
                dag.stage_output_for_step(base_step),
            )
        } else {
            (
                dag.stage_output_gen(eval_step, &self.params),
                dag.image_for_step_with_params(eval_step, &self.params),
            )
        };

        if self.active_cached_gen != tex_gen || self.active_rgba_cache.is_none() {
            self.active_dims = [tex_img.width, tex_img.height];
            self.active_rgba_cache = Some(Arc::new(tex_img.to_rgba32f_interleaved()));
            self.active_upload_gen = self.active_upload_gen.saturating_add(1);
            self.active_cached_gen = tex_gen;
        }
        self.active_gpu_stf = gpu_stf;
        self.active_live_finishing = live_finishing;
        self.active_live_finishing_step = live_finishing.then_some(eval_step);
        self.synced_live_finishing_cfg = if live_finishing {
            self.build_live_finishing_config(eval_step)
        } else {
            LiveFinishingConfig::default()
        };
        self.active_stats = Some(stats_clone);
        self.active_stf_params = stf_params;
        if mark_thumbnails_dirty {
            self.mark_thumbnails_dirty_from(dirty_from_step);
        }
    }

    /// Incrementally warms up OPFS checkpoints and visible step thumbnails after initial paint.
    /// Pauses while user interacts or while a `PipelineJob` / pending commit is active, never
    /// runs blocking `ensure_up_to`, and defers heavy downstream thumbnails beyond the viewed step
    /// until Journey Grid or Final Output is requested.
    pub fn step_background_warmup(&mut self, ctx: &egui::Context, is_compact: bool) {
        if self.full_image.is_none() || self.proxy_dag.is_none() || self.upload_job.is_some() {
            return;
        }
        if self.pipeline_job.is_some() || self.pending_commit.is_some() {
            return;
        }
        if self.stf_thumbnails_pending && !ctx.input(|i| i.pointer.any_down()) {
            self.stf_thumbnails_pending = false;
            self.mark_thumbnails_dirty_from(1);
        }

        let thumbs_visible = !self.filmstrip_collapsed
            || self.workspace_mode == WorkspaceMode::JourneyGrid
            || (is_compact && self.mobile_tab == MobileTab::Journey);
        let want_all_stages = self.workspace_mode == WorkspaceMode::JourneyGrid
            || (is_compact && self.mobile_tab == MobileTab::Journey)
            || self.view_mode == crate::state::PipelineViewMode::FinalOutput;
        let eval_num = self.effective_eval_step().number();

        if thumbs_visible
            && let Some(def_from) = self.deferred_thumbnails_from_step
            && (want_all_stages || def_from <= eval_num)
        {
            self.deferred_thumbnails_from_step = None;
            self.mark_thumbnails_dirty_from(def_from);
        }

        if self.thumbnails_dirty && thumbs_visible {
            let min_step = self.dirty_thumbnails_from_step.unwrap_or(1);
            let mut deferred_min: Option<u8> = None;
            let mut queue = Vec::new();
            for &s in &PipelineStep::ACTIVE_CURRENT {
                let n = s.number();
                if min_step > 3 && n < min_step {
                    continue;
                }
                if !want_all_stages && n > eval_num {
                    let has_dirty_active = self
                        .proxy_dag
                        .as_ref()
                        .is_some_and(|d| !d.dirty_active_steps_up_to(&self.params, s).is_empty());
                    if has_dirty_active {
                        deferred_min = Some(deferred_min.map_or(n, |prev| prev.min(n)));
                        continue;
                    }
                }
                queue.push(s);
            }
            if let Some(def) = deferred_min {
                self.deferred_thumbnails_from_step = Some(
                    self.deferred_thumbnails_from_step
                        .map_or(def, |prev| prev.min(def)),
                );
            }
            queue.reverse();
            self.warmup_total_steps = queue.len();
            self.warmup_started_sec = Some(now_sec());
            self.pending_thumbnails = queue;
            self.thumbnails_dirty = false;
            self.dirty_thumbnails_from_step = None;
        }

        self.warmup_frames_seen = self.warmup_frames_seen.saturating_add(1);
        let work_left =
            (thumbs_visible && !self.pending_thumbnails.is_empty()) || self.pending_opfs_checkpoint;
        if !work_left {
            if !self.ready_notified {
                self.ready_notified = true;
                set_body_ready_flag(true);
            }
            return;
        }

        if self.warmup_frames_seen == 1 {
            ctx.request_repaint();
            return;
        }

        if ctx.input(|i| i.pointer.any_down()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
            return;
        }

        if self.pending_opfs_checkpoint {
            if let Some(full) = &self.full_image {
                let bytes = encode_fits_u16(full);
                save_checkpoint_async(
                    format!("step1_{}.fits", full.metadata.name),
                    bytes,
                    self.opfs_tx.clone(),
                    ctx.clone(),
                );
            }
            self.pending_opfs_checkpoint = false;
            if is_compact {
                ctx.request_repaint();
                return;
            }
        }

        if !thumbs_visible {
            return;
        }

        let thumb_edge = if is_compact { 220 } else { 300 };
        let t0 = now_sec();
        if let Some(&step) = self.pending_thumbnails.last() {
            if step.is_non_linear() && self.params.ghs.enabled && self.pending_auto_ghs {
                let prog = self
                    .proxy_dag
                    .as_mut()
                    .map(|d| d.step_towards(&self.params, PipelineStep::Denoise, 1, 1))
                    .unwrap_or(astro_core::DagStepProgress::Done);
                if prog != astro_core::DagStepProgress::Done {
                    ctx.request_repaint();
                    return;
                }
                self.ensure_auto_ghs_computed();
                if (now_sec() - t0) >= 0.010 {
                    ctx.request_repaint();
                    return;
                }
            }

            let step_prog = self
                .proxy_dag
                .as_mut()
                .map(|d| d.step_towards(&self.params, step, 1, 1))
                .unwrap_or(astro_core::DagStepProgress::Done);
            if step_prog != astro_core::DagStepProgress::Done {
                ctx.request_repaint();
                return;
            }

            self.pending_thumbnails.pop();
            if let Some(dag) = &self.proxy_dag {
                let (w, h, rgb) = dag.render_thumbnail_cached_rgb8(&self.params, step, thumb_edge);
                let color_img = egui::ColorImage::from_rgb([w as usize, h as usize], &rgb);
                let name = format!("step_{}_thumb", step.number());
                if let Some(existing) = self.thumbnails.get_mut(&step) {
                    existing.texture.set(color_img, egui::TextureOptions::LINEAR);
                    existing.width = w;
                    existing.height = h;
                } else {
                    let texture = ctx.load_texture(name, color_img, egui::TextureOptions::LINEAR);
                    self.thumbnails.insert(
                        step,
                        StepThumbnail {
                            texture,
                            width: w,
                            height: h,
                        },
                    );
                }
            }
        }

        if self.pending_thumbnails.is_empty() {
            if let Some(dag) = &self.proxy_dag {
                self.stage_metrics =
                    dag.stage_metrics_cached(&self.params, self.source_stats_cache.as_ref());
            }
            if !self.pending_opfs_checkpoint && !self.ready_notified {
                self.ready_notified = true;
                set_body_ready_flag(true);
            }
        } else {
            ctx.request_repaint();
        }
    }

    pub fn apply_bayer_change(&mut self, new_pattern: BayerPattern, ctx: &egui::Context) {
        self.selected_bayer = new_pattern;
        let Some(raw) = self.raw_mono_bayer.clone() else {
            return;
        };
        let Some(prev) = &self.full_image else {
            return;
        };
        match debayer_bilinear(&raw, prev.width, prev.height, new_pattern, prev.metadata.clone()) {
            Ok(debayered) => {
                let is_custom = self.is_custom_upload;
                self.set_loaded_image(debayered, Some(raw), false, is_custom, ctx);
                self.status_message = format!("Re-debayered with {}", new_pattern.label());
            }
            Err(err) => {
                self.status_message = format!("Debayer failed: {err}");
            }
        }
    }

    pub fn sample_cursor_display(&self, fx: u32, fy: u32) -> Option<([f32; 3], [f32; 3])> {
        let full = self.full_image.as_ref()?;
        let dag = self.proxy_dag.as_ref()?;
        let active = dag.image_for_step_with_params(self.effective_eval_step(), &self.params);
        let px = ((fx as f64 * active.width as f64) / full.width as f64)
            .floor()
            .min((active.width - 1) as f64) as u32;
        let py = ((fy as f64 * active.height as f64) / full.height as f64)
            .floor()
            .min((active.height - 1) as f64) as u32;
        let val = active.sample_pixel(px, py)?;
        let disp = if self.should_apply_stf_on_gpu() {
            apply_stf_cpu(val, &self.active_stf_params)
        } else {
            val
        };
        Some((val, disp))
    }
}
