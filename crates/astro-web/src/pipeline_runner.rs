//! Pipeline evaluation, live GPU finishing synchronization, cursor readout,
//! Bayer re-debayering, and incremental background thumbnail/OPFS warmup.

use std::sync::Arc;

use astro_core::{
    BayerPattern, DagPipelineCache, PipelineStep, apply_stf_cpu, auto_tune_step_with_preset,
    compute_auto_stf, compute_stats, debayer_bilinear,
};
use astro_gpu::LiveFinishingConfig;
use astro_io::encode_fits_u16;

use crate::async_events::set_body_ready_flag;
use crate::opfs::save_checkpoint_async;
use crate::state::{AstroStudioApp, CompareReference, StepThumbnail};
use crate::upload_job::now_sec;

impl AstroStudioApp {
    pub fn ensure_auto_ghs_computed(&mut self) {
        if !self.pending_auto_ghs {
            return;
        }
        let prev_enabled = self.params.ghs.enabled;
        if let Some(dag) = &mut self.proxy_dag {
            dag.ensure_up_to(&self.params, PipelineStep::Denoise);
            let dn_img = dag.image_for_step_with_params(PipelineStep::Denoise, &self.params);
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
            }
        }
        self.pending_auto_ghs = false;
    }

    fn has_active_pollution_vibrance(&self) -> bool {
        self.params.background.enabled
            && self.params.vibrance.pollution_guard > 1e-4
            && self
                .proxy_dag
                .as_ref()
                .and_then(|d| d.active_pollution_mask(&self.params))
                .is_some_and(|m| m.is_active())
    }

    pub fn is_live_gpu_finishing_active(&self) -> bool {
        let step = self.effective_eval_step();
        if !self.params.final_adjust.crop_rotate.is_identity() {
            return false;
        }
        match step {
            PipelineStep::ColourNeutralization | PipelineStep::FinalAdjustment => true,
            PipelineStep::Vibrance => !self.has_active_pollution_vibrance(),
            _ => false,
        }
    }

    pub fn live_finishing_config(&self) -> LiveFinishingConfig {
        if !self.is_live_gpu_finishing_active() {
            return LiveFinishingConfig::default();
        }
        let step = self.effective_eval_step();
        let vib = &self.params.vibrance;
        let scnr = &self.params.scnr;
        let fa = &self.params.final_adjust;
        LiveFinishingConfig {
            vibrance_enabled: step == PipelineStep::Vibrance && vib.enabled,
            vibrance: vib.vibrance,
            saturation: vib.saturation,
            cool_boost: vib.cool_boost,
            warm_boost: vib.warm_boost,
            protect_shadows: vib.protect_shadows,
            scnr_enabled: step == PipelineStep::ColourNeutralization && scnr.enabled,
            scnr_amount: scnr.amount,
            scnr_channel: scnr.channel.as_u32(),
            scnr_method: scnr.method.as_u32(),
            scnr_shadow_only: scnr.shadow_only,
            preserve_lightness: scnr.preserve_lightness,
            final_enabled: step == PipelineStep::FinalAdjustment && fa.enabled,
            black_clip: fa.black_clip,
            white_clip: fa.white_clip,
            gamma: fa.gamma,
            lut_active: true,
        }
    }

    pub fn should_apply_stf_on_gpu(&self) -> bool {
        DagPipelineCache::should_apply_stf_view(self.effective_eval_step(), &self.params)
    }

    pub fn refresh_active_stage(&mut self, mark_thumbnails_dirty: bool) {
        let eval_step = self.effective_eval_step();
        if eval_step.is_non_linear() && self.params.ghs.enabled {
            self.ensure_auto_ghs_computed();
        }
        let live_finishing = self.is_live_gpu_finishing_active();
        let Some(dag) = &mut self.proxy_dag else {
            return;
        };

        let (stats, mut stf_params) = dag.stats_and_stf_for_step(&self.params, eval_step);
        let stats_clone = stats.clone();

        // Update Before-reference texture/STF for Split Wipe and Blink comparisons.
        match self.compare_ref {
            CompareReference::PreviousStep if eval_step.is_processing_stage() => {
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
                self.before_dims = [prev_img.width, prev_img.height];
                self.before_rgba_cache = Some(Arc::new(prev_img.to_rgba32f_interleaved()));
                self.before_upload_gen = self.before_upload_gen.saturating_add(1);
                self.before_is_original = false;
            }
            _ => {
                let src = dag.source();
                if !self.before_is_original {
                    self.before_dims = [src.width, src.height];
                    self.before_rgba_cache = Some(Arc::new(src.to_rgba32f_interleaved()));
                    self.before_upload_gen = self.before_upload_gen.saturating_add(1);
                    self.before_is_original = true;
                }
                let src_stats = compute_stats(src);
                self.before_stf_params = compute_auto_stf(&src_stats, &self.params.stf);
                self.before_stf_enabled = self.params.stf.enabled;
            }
        }

        let tex_img = if live_finishing {
            let base = match eval_step {
                PipelineStep::ColourNeutralization => {
                    dag.image_for_step_with_params(PipelineStep::StarRecomposition, &self.params)
                }
                PipelineStep::Vibrance => {
                    dag.image_for_step_with_params(PipelineStep::ColourNeutralization, &self.params)
                }
                _ => dag.image_for_step_with_params(PipelineStep::Vibrance, &self.params),
            };
            let base_stats = compute_stats(base);
            stf_params = compute_auto_stf(&base_stats, &self.params.stf);
            base
        } else {
            dag.image_for_step_with_params(eval_step, &self.params)
        };
        self.active_dims = [tex_img.width, tex_img.height];
        self.active_rgba_cache = Some(Arc::new(tex_img.to_rgba32f_interleaved()));
        self.active_upload_gen = self.active_upload_gen.saturating_add(1);
        self.active_stats = Some(stats_clone);
        self.active_stf_params = stf_params;
        if mark_thumbnails_dirty {
            self.thumbnails_dirty = true;
        }
    }

    /// Incrementally warms up OPFS checkpoints and step thumbnails after initial paint
    /// so mobile devices render the canvas immediately instead of blocking during startup.
    pub fn step_background_warmup(&mut self, ctx: &egui::Context, is_compact: bool) {
        if self.full_image.is_none() || self.proxy_dag.is_none() {
            return;
        }
        if self.thumbnails_dirty {
            let mut queue = PipelineStep::ACTIVE_CURRENT.to_vec();
            queue.reverse();
            self.warmup_total_steps = queue.len();
            self.warmup_started_sec = Some(now_sec());
            self.pending_thumbnails = queue;
            self.thumbnails_dirty = false;
        }

        self.warmup_frames_seen = self.warmup_frames_seen.saturating_add(1);
        let work_left = !self.pending_thumbnails.is_empty() || self.pending_opfs_checkpoint;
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

        let thumb_edge = if is_compact { 220 } else { 300 };
        if let Some(step) = self.pending_thumbnails.pop() {
            if step.is_non_linear() && self.params.ghs.enabled {
                self.ensure_auto_ghs_computed();
            }
            if let Some(dag) = &mut self.proxy_dag {
                let (w, h, rgb) = dag.render_thumbnail_rgb8(&self.params, step, thumb_edge);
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
            if let Some(dag) = &mut self.proxy_dag {
                self.stage_metrics = dag.stage_metrics(&self.params);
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
