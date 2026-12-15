//! Non-destructive incremental DAG cache and headless batch execution for all Phase 1–3 stages.

use serde::{Deserialize, Serialize};

use crate::background::{BackgroundConfig, BackgroundResult, extract_background};
use crate::color_cal::{ColorCalConfig, ColorCalResult, calibrate_colors};
use crate::deconvolution::{DeconvolutionConfig, DeconvolutionResult, deconvolve_rl};
use crate::final_adjust::{FinalAdjustConfig, apply_final_adjustment};
use crate::ghs::{GhsConfig, apply_ghs};
use crate::image::AstroImage;
use crate::local_contrast::{LocalContrastConfig, LocalContrastResult, apply_local_contrast};
use crate::pipeline::PipelineStep;
use crate::scnr::{ScnrConfig, ScnrResult, apply_scnr};
use crate::star_correction::{StarCorrectionConfig, StarCorrectionResult, correct_stars};
use crate::stats::{ImageStats, compute_stats};
use crate::stf::{StfConfig, StfParams, apply_stf_cpu, compute_auto_stf};
use crate::vibrance::{VibranceConfig, apply_vibrance};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PipelineParams {
    pub stf: StfConfig,
    pub background: BackgroundConfig,
    pub star_correction: StarCorrectionConfig,
    pub color_cal: ColorCalConfig,
    pub deconvolution: DeconvolutionConfig,
    pub ghs: GhsConfig,
    pub local_contrast: LocalContrastConfig,
    pub vibrance: VibranceConfig,
    pub scnr: ScnrConfig,
    pub final_adjust: FinalAdjustConfig,
}

#[derive(Debug, Clone)]
pub struct StageMetric {
    pub step: PipelineStep,
    pub badge: String,
}

struct CachedNode<C, R> {
    generation: u64,
    cfg: Option<C>,
    res: Option<R>,
}

impl<C, R> Default for CachedNode<C, R> {
    fn default() -> Self {
        Self {
            generation: 0,
            cfg: None,
            res: None,
        }
    }
}

impl<C: PartialEq + Clone, R> CachedNode<C, R> {
    fn invalidate(&mut self) {
        self.cfg = None;
    }

    fn update_if_needed<F>(&mut self, needed: bool, upstream_dirty: bool, src_gen: u64, cfg: &C, eval: F) -> bool
    where
        F: FnOnce() -> R,
    {
        if !needed {
            return false;
        }
        let stale = upstream_dirty
            || self.res.is_none()
            || self.generation != src_gen
            || self.cfg.as_ref() != Some(cfg);
        if stale {
            self.res = Some(eval());
            self.generation = src_gen;
            self.cfg = Some(cfg.clone());
            true
        } else {
            false
        }
    }
}

/// Non-destructive DAG cache storing the source image and lazily evaluated Phase 1–3 stages.
pub struct DagPipelineCache {
    source_gen: u64,
    source: AstroImage,

    bg: CachedNode<BackgroundConfig, BackgroundResult>,
    stars: CachedNode<StarCorrectionConfig, StarCorrectionResult>,
    cc: CachedNode<ColorCalConfig, ColorCalResult>,
    deconv: CachedNode<DeconvolutionConfig, DeconvolutionResult>,
    ghs: CachedNode<GhsConfig, AstroImage>,
    lc: CachedNode<LocalContrastConfig, LocalContrastResult>,
    vib: CachedNode<VibranceConfig, AstroImage>,
    scnr: CachedNode<ScnrConfig, ScnrResult>,
    final_adj: CachedNode<FinalAdjustConfig, AstroImage>,

    cached_stats_step: Option<PipelineStep>,
    cached_stats_gen: u64,
    cached_stats: Option<ImageStats>,
}

impl DagPipelineCache {
    pub fn new(source: AstroImage, source_gen: u64) -> Self {
        Self {
            source_gen,
            source,
            bg: CachedNode::default(),
            stars: CachedNode::default(),
            cc: CachedNode::default(),
            deconv: CachedNode::default(),
            ghs: CachedNode::default(),
            lc: CachedNode::default(),
            vib: CachedNode::default(),
            scnr: CachedNode::default(),
            final_adj: CachedNode::default(),
            cached_stats_step: None,
            cached_stats_gen: 0,
            cached_stats: None,
        }
    }

    pub fn set_source(&mut self, source: AstroImage, source_gen: u64) {
        self.source = source;
        self.source_gen = source_gen;
        self.bg.invalidate();
        self.stars.invalidate();
        self.cc.invalidate();
        self.deconv.invalidate();
        self.ghs.invalidate();
        self.lc.invalidate();
        self.vib.invalidate();
        self.scnr.invalidate();
        self.final_adj.invalidate();
        self.cached_stats_step = None;
    }

    pub fn source(&self) -> &AstroImage {
        &self.source
    }

    /// Recomputes any dirty upstream DAG nodes needed to view `target_step`.
    pub fn ensure_up_to(&mut self, params: &PipelineParams, target_step: PipelineStep) {
        let step_num = target_step.number();
        let mut dirty = false;

        let src = &self.source;
        let bg_dirty = self.bg.update_if_needed(step_num >= 4, dirty, self.source_gen, &params.background, || {
            extract_background(src, &params.background)
        });
        dirty |= bg_dirty;

        let bg_img = self.bg.res.as_ref().map(|r| &r.image).unwrap_or(src);
        let star_dirty = self.stars.update_if_needed(
            step_num >= 5,
            dirty,
            self.source_gen,
            &params.star_correction,
            || correct_stars(bg_img, &params.star_correction),
        );
        dirty |= star_dirty;

        let star_img = self.stars.res.as_ref().map(|r| &r.image).unwrap_or(bg_img);
        let cc_dirty = self.cc.update_if_needed(step_num >= 6, dirty, self.source_gen, &params.color_cal, || {
            calibrate_colors(star_img, &params.color_cal)
        });
        dirty |= cc_dirty;

        let cc_img = self.cc.res.as_ref().map(|r| &r.image).unwrap_or(star_img);
        let deconv_dirty = self.deconv.update_if_needed(
            step_num >= 8,
            dirty,
            self.source_gen,
            &params.deconvolution,
            || deconvolve_rl(cc_img, &params.deconvolution),
        );
        dirty |= deconv_dirty;

        let deconv_img = self.deconv.res.as_ref().map(|r| &r.image).unwrap_or(cc_img);
        let ghs_dirty = self.ghs.update_if_needed(step_num >= 10, dirty, self.source_gen, &params.ghs, || {
            apply_ghs(deconv_img, &params.ghs)
        });
        dirty |= ghs_dirty;

        let ghs_img = self.ghs.res.as_ref().unwrap_or(deconv_img);
        let lc_dirty = self.lc.update_if_needed(
            step_num >= 11,
            dirty,
            self.source_gen,
            &params.local_contrast,
            || apply_local_contrast(ghs_img, &params.local_contrast),
        );
        dirty |= lc_dirty;

        let lc_img = self.lc.res.as_ref().map(|r| &r.image).unwrap_or(ghs_img);
        let vib_dirty = self.vib.update_if_needed(step_num >= 13, dirty, self.source_gen, &params.vibrance, || {
            apply_vibrance(lc_img, &params.vibrance)
        });
        dirty |= vib_dirty;

        let vib_img = self.vib.res.as_ref().unwrap_or(lc_img);
        let scnr_dirty = self.scnr.update_if_needed(step_num >= 14, dirty, self.source_gen, &params.scnr, || {
            apply_scnr(vib_img, &params.scnr)
        });
        dirty |= scnr_dirty;

        let scnr_img = self.scnr.res.as_ref().map(|r| &r.image).unwrap_or(vib_img);
        let final_dirty = self.final_adj.update_if_needed(
            step_num >= 15,
            dirty,
            self.source_gen,
            &params.final_adjust,
            || apply_final_adjustment(scnr_img, &params.final_adjust),
        );
        dirty |= final_dirty;

        if dirty {
            self.cached_stats_step = None;
        }
    }

    pub fn image_for_step(&self, step: PipelineStep, show_bg_model: bool) -> &AstroImage {
        match step.number() {
            1..=3 => &self.source,
            4 => self
                .bg
                .res
                .as_ref()
                .map(|r| if show_bg_model { &r.model_image } else { &r.image })
                .unwrap_or(&self.source),
            5 => self.stars.res.as_ref().map(|r| &r.image).unwrap_or(&self.source),
            6..=7 => self.cc.res.as_ref().map(|r| &r.image).unwrap_or(&self.source),
            8..=9 => self.deconv.res.as_ref().map(|r| &r.image).unwrap_or(&self.source),
            10 => self.ghs.res.as_ref().unwrap_or(&self.source),
            11..=12 => self.lc.res.as_ref().map(|r| &r.image).unwrap_or(&self.source),
            13 => self.vib.res.as_ref().unwrap_or(&self.source),
            14 => self.scnr.res.as_ref().map(|r| &r.image).unwrap_or(&self.source),
            _ => self.final_adj.res.as_ref().unwrap_or(&self.source),
        }
    }

    pub fn background_result(&self) -> Option<&BackgroundResult> {
        self.bg.res.as_ref()
    }

    pub fn star_correction_result(&self) -> Option<&StarCorrectionResult> {
        self.stars.res.as_ref()
    }

    pub fn color_cal_result(&self) -> Option<&ColorCalResult> {
        self.cc.res.as_ref()
    }

    pub fn deconvolution_result(&self) -> Option<&DeconvolutionResult> {
        self.deconv.res.as_ref()
    }

    pub fn local_contrast_result(&self) -> Option<&LocalContrastResult> {
        self.lc.res.as_ref()
    }

    pub fn scnr_result(&self) -> Option<&ScnrResult> {
        self.scnr.res.as_ref()
    }

    pub fn stats_and_stf_for_step(
        &mut self,
        params: &PipelineParams,
        step: PipelineStep,
    ) -> (&ImageStats, StfParams) {
        self.ensure_up_to(params, step);
        if self.cached_stats_step != Some(step) || self.cached_stats_gen != self.source_gen {
            let img = self.image_for_step(step, params.background.show_model_only);
            self.cached_stats = Some(compute_stats(img));
            self.cached_stats_step = Some(step);
            self.cached_stats_gen = self.source_gen;
        }
        let stats = self.cached_stats.as_ref().expect("stats computed");
        let stf = compute_auto_stf(stats, &params.stf);
        (stats, stf)
    }

    pub fn should_apply_stf_view(step: PipelineStep, params: &PipelineParams) -> bool {
        if step == PipelineStep::SingleExposure {
            return false;
        }
        if step == PipelineStep::BackgroundExtraction && params.background.show_model_only {
            return true;
        }
        if step.number() >= 10 && params.ghs.enabled {
            return false;
        }
        params.stf.enabled
    }

    /// Renders a compact RGB8 thumbnail for the Home Journey Grid & Step Progression Filmstrip.
    pub fn render_thumbnail_rgb8(
        &mut self,
        params: &PipelineParams,
        step: PipelineStep,
        max_long_edge: u32,
    ) -> (u32, u32, Vec<u8>) {
        self.ensure_up_to(params, step);
        let apply_stf =
            step != PipelineStep::SingleExposure && !(step.number() >= 10 && params.ghs.enabled);

        let full = self
            .image_for_step(step, false)
            .downscale_proxy(max_long_edge.max(16));
        let stf = if apply_stf {
            let stats = compute_stats(&full);
            Some(compute_auto_stf(&stats, &params.stf))
        } else {
            None
        };

        let mut rgb = Vec::with_capacity(full.pixel_count() * 3);
        for i in 0..full.pixel_count() {
            let p = match &stf {
                Some(p) => apply_stf_cpu([full.r[i], full.g[i], full.b[i]], p),
                None => [full.r[i], full.g[i], full.b[i]],
            };
            rgb.push((p[0].clamp(0.0, 1.0) * 255.0).round() as u8);
            rgb.push((p[1].clamp(0.0, 1.0) * 255.0).round() as u8);
            rgb.push((p[2].clamp(0.0, 1.0) * 255.0).round() as u8);
        }
        (full.width, full.height, rgb)
    }

    pub fn stage_metrics(&mut self, params: &PipelineParams) -> Vec<StageMetric> {
        self.ensure_up_to(params, PipelineStep::FinalAdjustment);
        let raw_stats = compute_stats(&self.source);
        let bg_badge = self
            .bg
            .res
            .as_ref()
            .map(|r| {
                let pct = if r.gradient_before > 1e-6 {
                    ((r.gradient_before - r.gradient_after) / r.gradient_before * 100.0)
                        .clamp(-99.0, 99.9)
                } else {
                    0.0
                };
                format!("-{pct:.0}% grad")
            })
            .unwrap_or_default();
        let star_badge = self
            .stars
            .res
            .as_ref()
            .map(|r| format!("FWHM {:.2}", r.fwhm_after))
            .unwrap_or_default();
        let cc_badge = self
            .cc
            .res
            .as_ref()
            .map(|r| format!("{} stars", r.star_pixel_count))
            .unwrap_or_default();
        let dec_badge = self
            .deconv
            .res
            .as_ref()
            .map(|r| {
                let gain = if r.sharpness_before > 1e-6 {
                    ((r.sharpness_after - r.sharpness_before) / r.sharpness_before * 100.0)
                        .clamp(-99.0, 999.0)
                } else {
                    0.0
                };
                format!("+{gain:.0}% sharp")
            })
            .unwrap_or_default();
        let lc_badge = self
            .lc
            .res
            .as_ref()
            .map(|r| {
                let gain = if r.local_contrast_before > 1e-6 {
                    ((r.local_contrast_after - r.local_contrast_before)
                        / r.local_contrast_before
                        * 100.0)
                        .clamp(-99.0, 999.0)
                } else {
                    0.0
                };
                format!("+{gain:.0}% LCE")
            })
            .unwrap_or_default();

        vec![
            StageMetric {
                step: PipelineStep::SingleExposure,
                badge: format!("med {:.3}", raw_stats.channels[0].median),
            },
            StageMetric {
                step: PipelineStep::AutoStretch,
                badge: if params.stf.linked { "Linked" } else { "Unlinked" }.to_owned(),
            },
            StageMetric {
                step: PipelineStep::BackgroundExtraction,
                badge: bg_badge,
            },
            StageMetric {
                step: PipelineStep::StarCorrection,
                badge: star_badge,
            },
            StageMetric {
                step: PipelineStep::ColourCalibration,
                badge: cc_badge,
            },
            StageMetric {
                step: PipelineStep::Deconvolution,
                badge: dec_badge,
            },
            StageMetric {
                step: PipelineStep::StretchGhs,
                badge: format!("D={:.1} b={:.1}", params.ghs.stretch_factor, params.ghs.local_intensity),
            },
            StageMetric {
                step: PipelineStep::LocalContrast,
                badge: lc_badge,
            },
            StageMetric {
                step: PipelineStep::Vibrance,
                badge: format!("+{:.0}% vib", params.vibrance.vibrance * 100.0),
            },
            StageMetric {
                step: PipelineStep::ColourNeutralization,
                badge: format!("{:.0}% SCNR", params.scnr.amount * 100.0),
            },
            StageMetric {
                step: PipelineStep::FinalAdjustment,
                badge: if params.final_adjust.crop_rotate.is_identity() {
                    "Curves".to_owned()
                } else {
                    "Cropped".to_owned()
                },
            },
        ]
    }
}

/// Stateless pure-Rust pipeline entry point for native desktop, Linux CLI, or batch workers.
pub fn process_pipeline(
    source: &AstroImage,
    params: &PipelineParams,
    target_step: PipelineStep,
) -> AstroImage {
    let mut cache = DagPipelineCache::new(source.clone(), 1);
    cache.ensure_up_to(params, target_step);
    cache.image_for_step(target_step, false).clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::{SampleTarget, generate_sample_target};

    #[test]
    fn dag_cache_evaluates_all_phase3_stages_and_thumbnails() {
        let img = generate_sample_target(SampleTarget::AndromedaM31, 160, 108);
        let params = PipelineParams::default();
        let mut dag = DagPipelineCache::new(img.clone(), 1);
        dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);

        assert!(dag.background_result().is_some());
        assert!(dag.star_correction_result().is_some());
        assert!(dag.color_cal_result().is_some());
        assert!(dag.deconvolution_result().is_some());
        assert!(dag.local_contrast_result().is_some());
        assert!(dag.scnr_result().is_some());
        assert_eq!(
            dag.image_for_step(PipelineStep::FinalAdjustment, false).color_space,
            crate::image::ColorSpace::NonLinear
        );

        let batch = process_pipeline(&img, &params, PipelineStep::FinalAdjustment);
        assert_eq!(batch.width, 160);
        assert_eq!(batch.height, 108);

        let (tw, th, bytes) = dag.render_thumbnail_rgb8(&params, PipelineStep::FinalAdjustment, 96);
        assert_eq!(tw, 96);
        assert_eq!(bytes.len(), (tw * th * 3) as usize);
    }
}
