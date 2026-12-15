//! Non-destructive branching DAG cache and headless execution for all Phase 1–4 stages (14/15 steps).

use serde::{Deserialize, Serialize};

use crate::background::{BackgroundConfig, BackgroundResult, extract_background};
use crate::color_cal::{ColorCalConfig, ColorCalResult, calibrate_colors};
use crate::deconvolution::{DeconvolutionConfig, DeconvolutionResult, deconvolve_rl};
use crate::denoise::{DenoiseConfig, DenoiseEngine, DenoiseResult, denoise_wavelets};
use crate::final_adjust::{FinalAdjustConfig, apply_final_adjustment};
use crate::ghs::{GhsConfig, apply_ghs};
use crate::image::AstroImage;
use crate::local_contrast::{LocalContrastConfig, LocalContrastResult, apply_local_contrast};
use crate::pipeline::PipelineStep;
use crate::scnr::{ScnrConfig, ScnrResult, apply_scnr};
use crate::star_correction::{StarCorrectionConfig, StarCorrectionResult, correct_stars};
use crate::star_recompose::{
    RecomposePreview, StarRecomposeConfig, StarRecomposeResult, recompose_stars,
};
use crate::star_removal::{
    StarRemovalConfig, StarRemovalEngine, StarRemovalPreview, StarRemovalResult, remove_stars,
};
use crate::stats::{ImageStats, compute_stats};
use crate::stf::{StfConfig, StfParams, apply_stf_cpu, compute_auto_stf};
use crate::vibrance::{VibranceConfig, apply_vibrance};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PipelineParams {
    pub stf: StfConfig,
    pub background: BackgroundConfig,
    pub star_correction: StarCorrectionConfig,
    pub color_cal: ColorCalConfig,
    pub star_removal: StarRemovalConfig,
    pub deconvolution: DeconvolutionConfig,
    pub denoise: DenoiseConfig,
    pub ghs: GhsConfig,
    pub local_contrast: LocalContrastConfig,
    pub star_recompose: StarRecomposeConfig,
    pub vibrance: VibranceConfig,
    pub scnr: ScnrConfig,
    pub final_adjust: FinalAdjustConfig,
}

impl PipelineParams {
    /// Returns default parameters with all toggleable processing stages (Steps 4–15) disabled
    /// and Step 3 Auto-STF enabled so individual stages can be evaluated cleanly in isolation.
    pub fn all_disabled() -> Self {
        let mut p = Self::default();
        for step in PipelineStep::ACTIVE_CURRENT {
            if step.number() >= 4 {
                p.set_step_enabled(step, false);
            }
        }
        p.stf.enabled = true;
        p
    }

    pub fn is_step_enabled(&self, step: PipelineStep) -> bool {
        match step {
            PipelineStep::SingleExposure => true,
            PipelineStep::Stacking => false,
            PipelineStep::AutoStretch => self.stf.enabled,
            PipelineStep::BackgroundExtraction => self.background.enabled,
            PipelineStep::StarCorrection => self.star_correction.enabled,
            PipelineStep::ColourCalibration => self.color_cal.enabled,
            PipelineStep::StarRemoval => self.star_removal.enabled,
            PipelineStep::Deconvolution => self.deconvolution.enabled,
            PipelineStep::Denoise => self.denoise.enabled,
            PipelineStep::StretchGhs => self.ghs.enabled,
            PipelineStep::LocalContrast => self.local_contrast.enabled,
            PipelineStep::StarRecomposition => self.star_recompose.enabled,
            PipelineStep::Vibrance => self.vibrance.enabled,
            PipelineStep::ColourNeutralization => self.scnr.enabled,
            PipelineStep::FinalAdjustment => self.final_adjust.enabled,
        }
    }

    pub fn set_step_enabled(&mut self, step: PipelineStep, enabled: bool) {
        match step {
            PipelineStep::AutoStretch => self.stf.enabled = enabled,
            PipelineStep::BackgroundExtraction => self.background.enabled = enabled,
            PipelineStep::StarCorrection => self.star_correction.enabled = enabled,
            PipelineStep::ColourCalibration => self.color_cal.enabled = enabled,
            PipelineStep::StarRemoval => self.star_removal.enabled = enabled,
            PipelineStep::Deconvolution => self.deconvolution.enabled = enabled,
            PipelineStep::Denoise => self.denoise.enabled = enabled,
            PipelineStep::StretchGhs => self.ghs.enabled = enabled,
            PipelineStep::LocalContrast => self.local_contrast.enabled = enabled,
            PipelineStep::StarRecomposition => self.star_recompose.enabled = enabled,
            PipelineStep::Vibrance => self.vibrance.enabled = enabled,
            PipelineStep::ColourNeutralization => self.scnr.enabled = enabled,
            PipelineStep::FinalAdjustment => self.final_adjust.enabled = enabled,
            PipelineStep::SingleExposure | PipelineStep::Stacking => {}
        }
    }

    /// Configures the pipeline so only `step` executes while Steps 4–15 other than `step` stay disabled.
    pub fn only_step(step: PipelineStep) -> Self {
        let mut p = Self::all_disabled();
        p.set_step_enabled(step, true);
        p.stf.enabled = step != PipelineStep::SingleExposure;
        p
    }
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

/// Non-destructive branching DAG cache:
/// `1..6 -> 7 (Star Removal Fork: starless + stars_only) -> 8..11 (Starless) -> 12 (Merge) -> 13..15`
pub struct DagPipelineCache {
    source_gen: u64,
    source: AstroImage,

    external_starless: Option<AstroImage>,
    external_denoised: Option<AstroImage>,
    external_gen: u64,

    bg: CachedNode<BackgroundConfig, BackgroundResult>,
    stars: CachedNode<StarCorrectionConfig, StarCorrectionResult>,
    cc: CachedNode<ColorCalConfig, ColorCalResult>,
    removal: CachedNode<(StarRemovalConfig, u64), StarRemovalResult>,
    deconv: CachedNode<DeconvolutionConfig, DeconvolutionResult>,
    denoise: CachedNode<(DenoiseConfig, u64), DenoiseResult>,
    ghs: CachedNode<GhsConfig, AstroImage>,
    lc: CachedNode<LocalContrastConfig, LocalContrastResult>,
    recompose: CachedNode<(StarRecomposeConfig, bool), StarRecomposeResult>,
    recompose_local_starless: Option<AstroImage>,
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
            external_starless: None,
            external_denoised: None,
            external_gen: 0,
            bg: CachedNode::default(),
            stars: CachedNode::default(),
            cc: CachedNode::default(),
            removal: CachedNode::default(),
            deconv: CachedNode::default(),
            denoise: CachedNode::default(),
            ghs: CachedNode::default(),
            lc: CachedNode::default(),
            recompose: CachedNode::default(),
            recompose_local_starless: None,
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
        self.external_starless = None;
        self.external_denoised = None;
        self.external_gen = self.external_gen.saturating_add(1);
        self.bg.invalidate();
        self.stars.invalidate();
        self.cc.invalidate();
        self.removal.invalidate();
        self.deconv.invalidate();
        self.denoise.invalidate();
        self.ghs.invalidate();
        self.lc.invalidate();
        self.recompose.invalidate();
        self.recompose_local_starless = None;
        self.vib.invalidate();
        self.scnr.invalidate();
        self.final_adj.invalidate();
        self.cached_stats_step = None;
    }

    /// Injects an external ONNX-inferred starless output into Step 7 while preserving `stars_only = Orig - Starless`.
    pub fn set_external_starless(&mut self, starless: Option<AstroImage>) {
        self.external_starless = starless;
        self.external_gen = self.external_gen.saturating_add(1);
        self.removal.invalidate();
        self.cached_stats_step = None;
    }

    /// Injects an external ONNX-inferred denoised output into Step 9 on the starless branch.
    pub fn set_external_denoised(&mut self, denoised: Option<AstroImage>) {
        self.external_denoised = denoised;
        self.external_gen = self.external_gen.saturating_add(1);
        self.denoise.invalidate();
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
        dirty |= self.bg.update_if_needed(step_num >= 4, dirty, self.source_gen, &params.background, || {
            extract_background(src, &params.background)
        });

        let bg_img = self.bg.res.as_ref().map(|r| &r.image).unwrap_or(src);
        dirty |= self.stars.update_if_needed(
            step_num >= 5,
            dirty,
            self.source_gen,
            &params.star_correction,
            || correct_stars(bg_img, &params.star_correction),
        );

        let star_img = self.stars.res.as_ref().map(|r| &r.image).unwrap_or(bg_img);
        dirty |= self.cc.update_if_needed(step_num >= 6, dirty, self.source_gen, &params.color_cal, || {
            calibrate_colors(star_img, &params.color_cal)
        });

        let cc_img = self.cc.res.as_ref().map(|r| &r.image).unwrap_or(star_img);
        let rem_key = (params.star_removal.clone(), self.external_gen);
        let ext_starless = &self.external_starless;
        dirty |= self.removal.update_if_needed(step_num >= 7, dirty, self.source_gen, &rem_key, || {
            if params.star_removal.enabled
                && params.star_removal.engine == StarRemovalEngine::CustomOnnx
                && let Some(ext) = ext_starless
                && ext.width == cc_img.width
                && ext.height == cc_img.height
            {
                let n = cc_img.pixel_count();
                let mut sr = Vec::with_capacity(n);
                let mut sg = Vec::with_capacity(n);
                let mut sb = Vec::with_capacity(n);
                for i in 0..n {
                    sr.push((cc_img.r[i] - ext.r[i]).clamp(0.0, 1.0));
                    sg.push((cc_img.g[i] - ext.g[i]).clamp(0.0, 1.0));
                    sb.push((cc_img.b[i] - ext.b[i]).clamp(0.0, 1.0));
                }
                let stars_only = AstroImage::from_planes(
                    cc_img.width,
                    cc_img.height,
                    sr,
                    sg,
                    sb,
                    cc_img.color_space,
                    cc_img.metadata.clone(),
                )
                .expect("external stars_only valid");
                return StarRemovalResult {
                    starless: ext.clone(),
                    stars_only,
                    star_pixel_ratio: 0.05,
                    tiles_processed: 1,
                };
            }
            remove_stars(cc_img, &params.star_removal)
        });

        // Starless branch (Steps 8-11)
        let starless_linear = self.removal.res.as_ref().map(|r| &r.starless).unwrap_or(cc_img);
        dirty |= self.deconv.update_if_needed(
            step_num >= 8,
            dirty,
            self.source_gen,
            &params.deconvolution,
            || deconvolve_rl(starless_linear, &params.deconvolution),
        );

        let deconv_img = self.deconv.res.as_ref().map(|r| &r.image).unwrap_or(starless_linear);
        let dn_key = (params.denoise.clone(), self.external_gen);
        let ext_denoised = &self.external_denoised;
        dirty |= self.denoise.update_if_needed(step_num >= 9, dirty, self.source_gen, &dn_key, || {
            if params.denoise.enabled
                && params.denoise.engine == DenoiseEngine::CustomOnnx
                && let Some(ext) = ext_denoised
                && ext.width == deconv_img.width
                && ext.height == deconv_img.height
            {
                return DenoiseResult {
                    image: ext.clone(),
                    noise_before: 0.0,
                    noise_after: 0.0,
                };
            }
            denoise_wavelets(deconv_img, &params.denoise)
        });

        let dn_img = self.denoise.res.as_ref().map(|r| &r.image).unwrap_or(deconv_img);
        dirty |= self.ghs.update_if_needed(step_num >= 10, dirty, self.source_gen, &params.ghs, || {
            apply_ghs(dn_img, &params.ghs)
        });

        let ghs_img = self.ghs.res.as_ref().unwrap_or(dn_img);
        dirty |= self.lc.update_if_needed(
            step_num >= 11,
            dirty,
            self.source_gen,
            &params.local_contrast,
            || apply_local_contrast(ghs_img, &params.local_contrast),
        );

        // Merge Step 12 + Non-linear finishing (Steps 13-15)
        let lc_img = self.lc.res.as_ref().map(|r| &r.image).unwrap_or(ghs_img);
        let stars_only_ref = self.removal.res.as_ref().map(|r| &r.stars_only).unwrap_or(cc_img);
        let recompose_key = (params.star_recompose.clone(), params.star_removal.enabled);
        let recompose_local_starless = &mut self.recompose_local_starless;
        dirty |= self.recompose.update_if_needed(
            step_num >= 12,
            dirty,
            self.source_gen,
            &recompose_key,
            || {
                if params.star_recompose.enabled && !params.star_removal.enabled {
                    // When Step 7 is disabled, compute a local morphological star split so Step 12 still
                    // stretches and recomposes stars cleanly instead of receiving empty zeros.
                    let local_cfg = StarRemovalConfig {
                        enabled: true,
                        ..params.star_removal.clone()
                    };
                    let local_split = remove_stars(lc_img, &local_cfg);
                    *recompose_local_starless = Some(local_split.starless.clone());
                    recompose_stars(
                        &local_split.starless,
                        &local_split.stars_only,
                        &params.star_recompose,
                    )
                } else {
                    *recompose_local_starless = None;
                    recompose_stars(lc_img, stars_only_ref, &params.star_recompose)
                }
            },
        );

        let merged_img = self.recompose.res.as_ref().map(|r| &r.image).unwrap_or(lc_img);
        dirty |= self.vib.update_if_needed(step_num >= 13, dirty, self.source_gen, &params.vibrance, || {
            apply_vibrance(merged_img, &params.vibrance)
        });

        let vib_img = self.vib.res.as_ref().unwrap_or(merged_img);
        dirty |= self.scnr.update_if_needed(step_num >= 14, dirty, self.source_gen, &params.scnr, || {
            apply_scnr(vib_img, &params.scnr)
        });

        let scnr_img = self.scnr.res.as_ref().map(|r| &r.image).unwrap_or(vib_img);
        dirty |= self.final_adj.update_if_needed(
            step_num >= 15,
            dirty,
            self.source_gen,
            &params.final_adjust,
            || apply_final_adjustment(scnr_img, &params.final_adjust),
        );

        if dirty {
            self.cached_stats_step = None;
        }
    }

    pub fn image_for_step_with_params(&self, step: PipelineStep, params: &PipelineParams) -> &AstroImage {
        match step.number() {
            1..=3 => &self.source,
            4 => self
                .bg
                .res
                .as_ref()
                .map(|r| if params.background.show_model_only { &r.model_image } else { &r.image })
                .unwrap_or(&self.source),
            5 => self.stars.res.as_ref().map(|r| &r.image).unwrap_or(&self.source),
            6 => self.cc.res.as_ref().map(|r| &r.image).unwrap_or(&self.source),
            7 => match params.star_removal.preview {
                StarRemovalPreview::Starless => self.removal.res.as_ref().map(|r| &r.starless),
                StarRemovalPreview::StarsOnly => self.removal.res.as_ref().map(|r| &r.stars_only),
                StarRemovalPreview::Original => self.cc.res.as_ref().map(|r| &r.image),
            }
            .unwrap_or(&self.source),
            8 => self.deconv.res.as_ref().map(|r| &r.image).unwrap_or(&self.source),
            9 => self.denoise.res.as_ref().map(|r| &r.image).unwrap_or(&self.source),
            10 => self.ghs.res.as_ref().unwrap_or(&self.source),
            11 => self.lc.res.as_ref().map(|r| &r.image).unwrap_or(&self.source),
            12 => match params.star_recompose.preview {
                RecomposePreview::Merged => self.recompose.res.as_ref().map(|r| &r.image),
                RecomposePreview::StarlessOnly => {
                    if !params.star_removal.enabled {
                        self.recompose_local_starless
                            .as_ref()
                            .or_else(|| self.lc.res.as_ref().map(|r| &r.image))
                    } else {
                        self.lc.res.as_ref().map(|r| &r.image)
                    }
                }
                RecomposePreview::StretchedStarsOnly => {
                    self.recompose.res.as_ref().map(|r| &r.stretched_stars)
                }
            }
            .unwrap_or(&self.source),
            13 => self.vib.res.as_ref().unwrap_or(&self.source),
            14 => self.scnr.res.as_ref().map(|r| &r.image).unwrap_or(&self.source),
            _ => self.final_adj.res.as_ref().unwrap_or(&self.source),
        }
    }

    pub fn image_for_step(&self, step: PipelineStep, show_bg_model: bool) -> &AstroImage {
        let mut p = PipelineParams::default();
        p.background.show_model_only = show_bg_model;
        self.image_for_step_with_params(step, &p)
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

    pub fn star_removal_result(&self) -> Option<&StarRemovalResult> {
        self.removal.res.as_ref()
    }

    pub fn deconvolution_result(&self) -> Option<&DeconvolutionResult> {
        self.deconv.res.as_ref()
    }

    pub fn denoise_result(&self) -> Option<&DenoiseResult> {
        self.denoise.res.as_ref()
    }

    pub fn local_contrast_result(&self) -> Option<&LocalContrastResult> {
        self.lc.res.as_ref()
    }

    pub fn star_recompose_result(&self) -> Option<&StarRecomposeResult> {
        self.recompose.res.as_ref()
    }

    pub fn scnr_result(&self) -> Option<&ScnrResult> {
        self.scnr.res.as_ref()
    }

    pub fn effective_stf_config(step: PipelineStep, params: &PipelineParams) -> StfConfig {
        if step == PipelineStep::ColourCalibration {
            // Link RGB STF channels on Step 6 so color-balance and green-cast shifts remain visible.
            StfConfig {
                linked: true,
                ..params.stf
            }
        } else {
            params.stf
        }
    }

    pub fn stats_and_stf_for_step(
        &mut self,
        params: &PipelineParams,
        step: PipelineStep,
    ) -> (&ImageStats, StfParams) {
        self.ensure_up_to(params, step);
        let img = self.image_for_step_with_params(step, params);
        self.cached_stats = Some(compute_stats(img));
        self.cached_stats_step = Some(step);
        self.cached_stats_gen = self.source_gen;
        let stats = self.cached_stats.as_ref().expect("stats computed");
        let stf_cfg = Self::effective_stf_config(step, params);
        let stf = compute_auto_stf(stats, &stf_cfg);
        (stats, stf)
    }

    pub fn should_apply_stf_view(step: PipelineStep, params: &PipelineParams) -> bool {
        if step == PipelineStep::SingleExposure {
            return false;
        }
        if step == PipelineStep::BackgroundExtraction && params.background.show_model_only {
            return true;
        }
        if step == PipelineStep::StarRemoval
            && params.star_removal.preview == StarRemovalPreview::StarsOnly
        {
            return false;
        }
        if step == PipelineStep::StarRecomposition
            && params.star_recompose.preview == RecomposePreview::StretchedStarsOnly
        {
            return false;
        }
        if step.number() >= 10 && params.ghs.enabled {
            return false;
        }
        params.stf.enabled
    }

    pub fn render_thumbnail_rgb8(
        &mut self,
        params: &PipelineParams,
        step: PipelineStep,
        max_long_edge: u32,
    ) -> (u32, u32, Vec<u8>) {
        self.ensure_up_to(params, step);
        let apply_stf = Self::should_apply_stf_view(step, params)
            || (step != PipelineStep::SingleExposure
                && step != PipelineStep::StarRemoval
                && step.number() < 10);

        let full = self
            .image_for_step_with_params(step, params)
            .downscale_proxy(max_long_edge.max(16));
        let stf = if apply_stf {
            let stats = compute_stats(&full);
            let stf_cfg = Self::effective_stf_config(step, params);
            Some(compute_auto_stf(&stats, &stf_cfg))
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
        let pct_diff = |a: f32, b: f32| -> f32 {
            if a > 1e-6 { ((a - b) / a * 100.0).clamp(-99.0, 99.9) } else { 0.0 }
        };

        let bg_badge = self
            .bg
            .res
            .as_ref()
            .map(|r| format!("-{:.0}% grad", pct_diff(r.gradient_before, r.gradient_after)))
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
        let rem_badge = self
            .removal
            .res
            .as_ref()
            .map(|r| format!("{:.1}% mask", r.star_pixel_ratio * 100.0))
            .unwrap_or_default();
        let dec_badge = self
            .deconv
            .res
            .as_ref()
            .map(|r| {
                let g = if r.sharpness_before > 1e-6 {
                    ((r.sharpness_after - r.sharpness_before) / r.sharpness_before * 100.0).clamp(-99.0, 999.0)
                } else { 0.0 };
                format!("+{g:.0}% sharp")
            })
            .unwrap_or_default();
        let dn_badge = self
            .denoise
            .res
            .as_ref()
            .map(|r| format!("-{:.0}% noise", pct_diff(r.noise_before, r.noise_after)))
            .unwrap_or_default();
        let lc_badge = self
            .lc
            .res
            .as_ref()
            .map(|r| {
                let g = if r.local_contrast_before > 1e-6 {
                    ((r.local_contrast_after - r.local_contrast_before) / r.local_contrast_before * 100.0)
                        .clamp(-99.0, 999.0)
                } else { 0.0 };
                format!("+{g:.0}% LCE")
            })
            .unwrap_or_default();

        vec![
            StageMetric { step: PipelineStep::SingleExposure, badge: format!("med {:.3}", raw_stats.channels[0].median) },
            StageMetric { step: PipelineStep::AutoStretch, badge: if params.stf.linked { "Linked" } else { "Unlinked" }.to_owned() },
            StageMetric { step: PipelineStep::BackgroundExtraction, badge: bg_badge },
            StageMetric { step: PipelineStep::StarCorrection, badge: star_badge },
            StageMetric { step: PipelineStep::ColourCalibration, badge: cc_badge },
            StageMetric { step: PipelineStep::StarRemoval, badge: rem_badge },
            StageMetric { step: PipelineStep::Deconvolution, badge: dec_badge },
            StageMetric { step: PipelineStep::Denoise, badge: dn_badge },
            StageMetric { step: PipelineStep::StretchGhs, badge: format!("D={:.1} b={:.1}", params.ghs.stretch_factor, params.ghs.local_intensity) },
            StageMetric { step: PipelineStep::LocalContrast, badge: lc_badge },
            StageMetric { step: PipelineStep::StarRecomposition, badge: format!("{:.0}% stars", params.star_recompose.opacity * 100.0) },
            StageMetric { step: PipelineStep::Vibrance, badge: format!("+{:.0}% vib", params.vibrance.vibrance * 100.0) },
            StageMetric { step: PipelineStep::ColourNeutralization, badge: format!("{:.0}% SCNR", params.scnr.amount * 100.0) },
            StageMetric {
                step: PipelineStep::FinalAdjustment,
                badge: if params.final_adjust.crop_rotate.is_identity() { "Curves" } else { "Cropped" }.to_owned(),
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
    cache.image_for_step_with_params(target_step, params).clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::{SampleTarget, generate_sample_target};

    #[test]
    fn dag_cache_evaluates_all_14_branching_stages_and_thumbnails() {
        let img = generate_sample_target(SampleTarget::AndromedaM31, 160, 108);
        let params = PipelineParams::default();
        let mut dag = DagPipelineCache::new(img.clone(), 1);
        dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);

        assert!(dag.background_result().is_some());
        assert!(dag.star_correction_result().is_some());
        assert!(dag.color_cal_result().is_some());
        assert!(dag.star_removal_result().is_some());
        assert!(dag.deconvolution_result().is_some());
        assert!(dag.denoise_result().is_some());
        assert!(dag.local_contrast_result().is_some());
        assert!(dag.star_recompose_result().is_some());
        assert!(dag.scnr_result().is_some());
        assert_eq!(
            dag.image_for_step_with_params(PipelineStep::FinalAdjustment, &params).color_space,
            crate::image::ColorSpace::NonLinear
        );

        let batch = process_pipeline(&img, &params, PipelineStep::FinalAdjustment);
        assert_eq!(batch.width, 160);
        let (tw, th, bytes) = dag.render_thumbnail_rgb8(&params, PipelineStep::StarRemoval, 96);
        assert_eq!(tw, 96);
        assert_eq!(bytes.len(), (tw * th * 3) as usize);
    }
}
