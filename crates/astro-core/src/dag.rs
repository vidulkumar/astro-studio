//! Non-destructive branching DAG cache and headless execution for all 16 active stages (17-step workflow).

use crate::background::{BackgroundConfig, BackgroundResult, PollutionMask, extract_background};
use crate::chroma_cleanup::{ChromaCleanupConfig, ChromaCleanupResult, apply_chroma_cleanup};
use crate::color_cal::{ColorCalConfig, ColorCalResult, calibrate_colors};
use crate::deconvolution::{DeconvolutionConfig, DeconvolutionResult, deconvolve_rl_with_psf};
use crate::denoise::{DenoiseConfig, DenoiseEngine, DenoiseResult, denoise_wavelets_with_mask};
use crate::final_adjust::{FinalAdjustConfig, apply_final_adjustment};
use crate::ghs::{GhsConfig, apply_ghs_with_mask};
use crate::image::{AstroImage, ColorSpace};
use crate::linear_crop::{LinearCropConfig, LinearCropResult, apply_linear_crop};
use crate::local_contrast::{LocalContrastConfig, LocalContrastResult, apply_local_contrast_masked};
pub use crate::params::PipelineParams;
use crate::pipeline::PipelineStep;
use crate::scnr::{ScnrConfig, ScnrResult, apply_scnr};
use crate::star_correction::{StarCorrectionConfig, StarCorrectionResult, correct_stars};
use crate::star_recompose::{
    RecomposePreview, StarRecomposeConfig, StarRecomposeResult, recompose_stars,
    recompose_stars_matched, unscreen_images,
};
use crate::star_removal::{
    StarRemovalConfig, StarRemovalEngine, StarRemovalPreview, StarRemovalResult, remove_stars,
    remove_stars_with_psf,
};
use crate::stats::{ImageStats, compute_stats};
use crate::stf::{StfConfig, StfParams, apply_stf_cpu, compute_auto_stf};
use crate::vibrance::{VibranceConfig, apply_vibrance_with_mask};

#[derive(Debug, Clone)]
pub struct StageMetric {
    pub step: PipelineStep,
    pub badge: String,
}

#[inline]
fn mix_sig(a: u64, b: u64) -> u64 {
    let mut x = a ^ b.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x.wrapping_mul(0x94d0_49bb_1331_11eb) ^ (x >> 31)
}

/// Content-addressed DAG cache node. Comparing `input_sig` + `cfg` against monotonic `output_gen`
/// guarantees that enabling or editing ANY upstream node (such as Step 09 Star Removal) ALWAYS
/// propagates cleanly down every downstream branch on subsequent evaluations.
struct CachedNode<C, R> {
    input_sig: u64,
    output_gen: u64,
    cfg: Option<C>,
    res: Option<R>,
}

impl<C, R> Default for CachedNode<C, R> {
    fn default() -> Self {
        Self {
            input_sig: 0,
            output_gen: 0,
            cfg: None,
            res: None,
        }
    }
}

impl<C: PartialEq + Clone, R> CachedNode<C, R> {
    fn invalidate(&mut self) {
        self.cfg = None;
        self.res = None;
    }

    fn update_if_needed<F>(
        &mut self,
        needed: bool,
        in_sig: u64,
        cfg: &C,
        next_gen: &mut u64,
        eval: F,
    ) -> (u64, bool)
    where
        F: FnOnce() -> R,
    {
        if !needed {
            return (self.output_gen, false);
        }
        let stale = self.res.is_none() || self.input_sig != in_sig || self.cfg.as_ref() != Some(cfg);
        if stale {
            *next_gen = next_gen.saturating_add(1);
            self.res = Some(eval());
            self.input_sig = in_sig;
            self.output_gen = *next_gen;
            self.cfg = Some(cfg.clone());
            (self.output_gen, true)
        } else {
            (self.output_gen, false)
        }
    }
}

/// Non-destructive branching DAG cache:
/// `1..8 -> 9 (Star Removal Fork: starless + stars_only) -> 10..13 (Starless) -> 14 (Merge) -> 15..17`
pub struct DagPipelineCache {
    source_gen: u64,
    next_gen: u64,
    source: AstroImage,

    external_starless: Option<AstroImage>,
    external_denoised: Option<AstroImage>,
    external_gen: u64,

    crop: CachedNode<LinearCropConfig, LinearCropResult>,
    bg: CachedNode<BackgroundConfig, BackgroundResult>,
    stars: CachedNode<StarCorrectionConfig, StarCorrectionResult>,
    cc: CachedNode<ColorCalConfig, ColorCalResult>,
    deconv: CachedNode<(DeconvolutionConfig, Option<u32>), DeconvolutionResult>,
    removal: CachedNode<(StarRemovalConfig, u64, Option<u32>), StarRemovalResult>,
    denoise: CachedNode<(DenoiseConfig, u64), DenoiseResult>,
    ghs: CachedNode<GhsConfig, AstroImage>,
    chroma_cln: CachedNode<ChromaCleanupConfig, ChromaCleanupResult>,
    lc: CachedNode<(LocalContrastConfig, bool), LocalContrastResult>,
    recompose: CachedNode<(StarRecomposeConfig, bool, GhsConfig), StarRecomposeResult>,
    recompose_local_starless: Option<AstroImage>,
    scnr: CachedNode<ScnrConfig, ScnrResult>,
    vib: CachedNode<VibranceConfig, AstroImage>,
    final_adj: CachedNode<FinalAdjustConfig, AstroImage>,

    cached_stats_step: Option<PipelineStep>,
    cached_stats_gen: u64,
    cached_stats: Option<ImageStats>,
}

impl DagPipelineCache {
    pub fn new(source: AstroImage, source_gen: u64) -> Self {
        let base_gen = source_gen.max(1);
        Self {
            source_gen: base_gen,
            next_gen: base_gen.saturating_add(1),
            source,
            external_starless: None,
            external_denoised: None,
            external_gen: 0,
            crop: CachedNode::default(),
            bg: CachedNode::default(),
            stars: CachedNode::default(),
            cc: CachedNode::default(),
            removal: CachedNode::default(),
            deconv: CachedNode::default(),
            denoise: CachedNode::default(),
            ghs: CachedNode::default(),
            chroma_cln: CachedNode::default(),
            lc: CachedNode::default(),
            recompose: CachedNode::default(),
            recompose_local_starless: None,
            scnr: CachedNode::default(),
            vib: CachedNode::default(),
            final_adj: CachedNode::default(),
            cached_stats_step: None,
            cached_stats_gen: 0,
            cached_stats: None,
        }
    }

    pub fn set_source(&mut self, source: AstroImage, source_gen: u64) {
        self.source = source;
        self.source_gen = source_gen.max(self.next_gen + 1);
        self.next_gen = self.source_gen.saturating_add(1);
        self.external_starless = None;
        self.external_denoised = None;
        self.external_gen = self.external_gen.saturating_add(1);
        self.crop.invalidate();
        self.bg.invalidate();
        self.stars.invalidate();
        self.cc.invalidate();
        self.removal.invalidate();
        self.deconv.invalidate();
        self.denoise.invalidate();
        self.ghs.invalidate();
        self.chroma_cln.invalidate();
        self.lc.invalidate();
        self.recompose.invalidate();
        self.recompose_local_starless = None;
        self.scnr.invalidate();
        self.vib.invalidate();
        self.final_adj.invalidate();
        self.cached_stats_step = None;
    }

    /// Injects an external ONNX-inferred starless output into Step 8 while preserving `stars_only = Orig - Starless`.
    pub fn set_external_starless(&mut self, starless: Option<AstroImage>) {
        self.external_starless = starless;
        self.external_gen = self.external_gen.saturating_add(1);
        self.removal.invalidate();
        self.cached_stats_step = None;
    }

    /// Injects an external ONNX-inferred denoised output into Step 10 on the starless branch.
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
        let mut any_recomputed = false;
        let next_gen = &mut self.next_gen;

        let src = &self.source;
        let (crop_gen, changed) = self.crop.update_if_needed(
            step_num >= 4,
            self.source_gen,
            &params.linear_crop,
            next_gen,
            || apply_linear_crop(src, &params.linear_crop),
        );
        any_recomputed |= changed;

        let crop_img = self.crop.res.as_ref().map(|r| &r.image).unwrap_or(src);
        let mut bg_key = params.background.clone();
        let need_bg_preview = !params.background.enabled
            && (params.background.show_model_only || params.background.show_pollution_map);
        bg_key.show_model_only = need_bg_preview;
        bg_key.show_pollution_map = need_bg_preview;
        let (bg_gen, changed) = self.bg.update_if_needed(
            step_num >= 5,
            crop_gen,
            &bg_key,
            next_gen,
            || extract_background(crop_img, &params.background),
        );
        any_recomputed |= changed;

        // Strictly respect Step 5 enabled flag for downstream pollution masking.
        let active_mask: Option<&PollutionMask> = if params.background.enabled {
            self.bg.res.as_ref().map(|r| &r.pollution_mask)
        } else {
            None
        };
        let mask_sig = if params.background.enabled { bg_gen } else { 0 };

        let bg_img = self.bg.res.as_ref().map(|r| &r.image).unwrap_or(crop_img);
        let (stars_gen, changed) = self.stars.update_if_needed(
            step_num >= 6,
            bg_gen,
            &params.star_correction,
            next_gen,
            || correct_stars(bg_img, &params.star_correction),
        );
        any_recomputed |= changed;

        let star_img = self.stars.res.as_ref().map(|r| &r.image).unwrap_or(bg_img);
        let (cc_gen, changed) = self.cc.update_if_needed(
            step_num >= 7,
            stars_gen,
            &params.color_cal,
            next_gen,
            || calibrate_colors(star_img, &params.color_cal),
        );
        any_recomputed |= changed;

        let cc_img = self.cc.res.as_ref().map(|r| &r.image).unwrap_or(star_img);
        let measured_fwhm = if params.star_correction.enabled {
            self.stars
                .res
                .as_ref()
                .and_then(|r| (r.fwhm_after > 0.5).then_some(r.fwhm_after))
        } else {
            None
        };
        let dec_key = (params.deconvolution.clone(), measured_fwhm.map(f32::to_bits));
        let (dec_gen, changed) = self.deconv.update_if_needed(
            step_num >= 8,
            cc_gen,
            &dec_key,
            next_gen,
            || deconvolve_rl_with_psf(cc_img, &params.deconvolution, measured_fwhm),
        );
        any_recomputed |= changed;

        let deconv_img = self.deconv.res.as_ref().map(|r| &r.image).unwrap_or(cc_img);
        let mut rem_cfg = params.star_removal.clone();
        rem_cfg.preview = StarRemovalPreview::Starless;
        let rem_key = (
            rem_cfg,
            self.external_gen,
            measured_fwhm.map(f32::to_bits),
        );
        let ext_starless = &self.external_starless;
        let (rem_gen, changed) = self.removal.update_if_needed(
            step_num >= 9,
            dec_gen,
            &rem_key,
            next_gen,
            || {
                if params.star_removal.enabled
                    && params.star_removal.engine == StarRemovalEngine::CustomOnnx
                    && let Some(ext) = ext_starless
                    && ext.width == deconv_img.width
                    && ext.height == deconv_img.height
                {
                    let n = deconv_img.pixel_count();
                    let mut sr = Vec::with_capacity(n);
                    let mut sg = Vec::with_capacity(n);
                    let mut sb = Vec::with_capacity(n);
                    for i in 0..n {
                        sr.push((deconv_img.r[i] - ext.r[i]).clamp(0.0, 1.0));
                        sg.push((deconv_img.g[i] - ext.g[i]).clamp(0.0, 1.0));
                        sb.push((deconv_img.b[i] - ext.b[i]).clamp(0.0, 1.0));
                    }
                    let stars_only = AstroImage::from_planes(
                        deconv_img.width,
                        deconv_img.height,
                        sr,
                        sg,
                        sb,
                        deconv_img.color_space,
                        deconv_img.metadata.clone(),
                    )
                    .expect("external stars_only valid");
                    return StarRemovalResult {
                        starless: ext.clone(),
                        stars_only,
                        star_pixel_ratio: 0.05,
                        tiles_processed: 1,
                    };
                }
                remove_stars_with_psf(deconv_img, &params.star_removal, measured_fwhm)
            },
        );
        any_recomputed |= changed;

        // Starless branch (Steps 10-13)
        let starless_linear = self.removal.res.as_ref().map(|r| &r.starless).unwrap_or(deconv_img);
        let dn_key = (params.denoise.clone(), self.external_gen);
        let ext_denoised = &self.external_denoised;
        let (dn_gen, changed) = self.denoise.update_if_needed(
            step_num >= 10,
            mix_sig(rem_gen, mask_sig),
            &dn_key,
            next_gen,
            || {
                if params.denoise.enabled
                    && params.denoise.engine == DenoiseEngine::CustomOnnx
                    && let Some(ext) = ext_denoised
                    && ext.width == starless_linear.width
                    && ext.height == starless_linear.height
                {
                    return DenoiseResult {
                        image: ext.clone(),
                        noise_before: 0.0,
                        noise_after: 0.0,
                    };
                }
                denoise_wavelets_with_mask(starless_linear, &params.denoise, active_mask)
            },
        );
        any_recomputed |= changed;

        let dn_img = self.denoise.res.as_ref().map(|r| &r.image).unwrap_or(starless_linear);
        let (ghs_gen, changed) = self.ghs.update_if_needed(
            step_num >= 11,
            mix_sig(dn_gen, mask_sig),
            &params.ghs,
            next_gen,
            || apply_ghs_with_mask(dn_img, &params.ghs, active_mask),
        );
        any_recomputed |= changed;

        let ghs_img = self.ghs.res.as_ref().unwrap_or(dn_img);
        let (chr_gen, changed) = self.chroma_cln.update_if_needed(
            step_num >= 12,
            mix_sig(ghs_gen, mask_sig),
            &params.chroma_cleanup,
            next_gen,
            || apply_chroma_cleanup(ghs_img, &params.chroma_cleanup, active_mask),
        );
        any_recomputed |= changed;

        let chr_img = self.chroma_cln.res.as_ref().map(|r| &r.image).unwrap_or(ghs_img);
        let lc_key = (params.local_contrast.clone(), params.star_removal.enabled);
        let (lc_gen, changed) = self.lc.update_if_needed(
            step_num >= 13,
            chr_gen,
            &lc_key,
            next_gen,
            || apply_local_contrast_masked(chr_img, &params.local_contrast, params.star_removal.enabled),
        );
        any_recomputed |= changed;

        // Merge Step 14 + Non-linear finishing (Steps 15-17)
        let lc_img = self.lc.res.as_ref().map(|r| &r.image).unwrap_or(chr_img);
        let stars_only_ref = self.removal.res.as_ref().map(|r| &r.stars_only).unwrap_or(cc_img);
        let mut rec_cfg = params.star_recompose.clone();
        rec_cfg.preview = RecomposePreview::Merged;
        let recompose_key = (rec_cfg, params.star_removal.enabled, params.ghs);
        let recompose_local_starless = &mut self.recompose_local_starless;
        let (rec_gen, changed) = self.recompose.update_if_needed(
            step_num >= 14,
            mix_sig(mix_sig(lc_gen, rem_gen), mix_sig(dn_gen, ghs_gen)),
            &recompose_key,
            next_gen,
            || {
                if params.star_recompose.enabled && !params.star_removal.enabled {
                    let local_cfg = StarRemovalConfig {
                        enabled: true,
                        ..params.star_removal.clone()
                    };
                    let local_split = remove_stars(lc_img, &local_cfg);
                    *recompose_local_starless = Some(local_split.starless.clone());
                    if lc_img.color_space == ColorSpace::NonLinear {
                        let stars_nl = unscreen_images(lc_img, &local_split.starless);
                        recompose_stars(&local_split.starless, &stars_nl, &params.star_recompose)
                    } else {
                        recompose_stars(
                            &local_split.starless,
                            &local_split.stars_only,
                            &params.star_recompose,
                        )
                    }
                } else if params.star_recompose.enabled
                    && params.star_removal.enabled
                    && params.ghs.enabled
                {
                    *recompose_local_starless = None;
                    recompose_stars_matched(
                        lc_img,
                        dn_img,
                        stars_only_ref,
                        &params.ghs,
                        &params.star_recompose,
                    )
                } else {
                    *recompose_local_starless = None;
                    recompose_stars(lc_img, stars_only_ref, &params.star_recompose)
                }
            },
        );
        any_recomputed |= changed;

        let merged_img = self.recompose.res.as_ref().map(|r| &r.image).unwrap_or(lc_img);
        let (scnr_gen, changed) = self.scnr.update_if_needed(
            step_num >= 15,
            rec_gen,
            &params.scnr,
            next_gen,
            || apply_scnr(merged_img, &params.scnr),
        );
        any_recomputed |= changed;

        let scnr_img = self.scnr.res.as_ref().map(|r| &r.image).unwrap_or(merged_img);
        let (vib_gen, changed) = self.vib.update_if_needed(
            step_num >= 16,
            mix_sig(scnr_gen, mask_sig),
            &params.vibrance,
            next_gen,
            || apply_vibrance_with_mask(scnr_img, &params.vibrance, active_mask),
        );
        any_recomputed |= changed;

        let vib_img = self.vib.res.as_ref().unwrap_or(scnr_img);
        let (_, changed) = self.final_adj.update_if_needed(
            step_num >= 17,
            vib_gen,
            &params.final_adjust,
            next_gen,
            || apply_final_adjustment(vib_img, &params.final_adjust),
        );
        any_recomputed |= changed;

        if any_recomputed {
            self.cached_stats_step = None;
        }
    }

    /// Returns the true processing output computed at or before `step`, never returning preview-only
    /// overlays (model residual, stars-only mask) or regressing to `&self.source` when an earlier stage ran.
    pub fn stage_output_for_step(&self, step: PipelineStep) -> &AstroImage {
        let num = step.number();
        if num >= 17
            && let Some(ref r) = self.final_adj.res
        {
            return r;
        }
        if num >= 16
            && let Some(ref r) = self.vib.res
        {
            return r;
        }
        if num >= 15
            && let Some(ref r) = self.scnr.res
        {
            return &r.image;
        }
        if num >= 14
            && let Some(ref r) = self.recompose.res
        {
            return &r.image;
        }
        if num >= 13
            && let Some(ref r) = self.lc.res
        {
            return &r.image;
        }
        if num >= 12
            && let Some(ref r) = self.chroma_cln.res
        {
            return &r.image;
        }
        if num >= 11
            && let Some(ref r) = self.ghs.res
        {
            return r;
        }
        if num >= 10
            && let Some(ref r) = self.denoise.res
        {
            return &r.image;
        }
        if num >= 9
            && let Some(ref r) = self.removal.res
        {
            return &r.starless;
        }
        if num >= 8
            && let Some(ref r) = self.deconv.res
        {
            return &r.image;
        }
        if num >= 7
            && let Some(ref r) = self.cc.res
        {
            return &r.image;
        }
        if num >= 6
            && let Some(ref r) = self.stars.res
        {
            return &r.image;
        }
        if num >= 5
            && let Some(ref r) = self.bg.res
        {
            return &r.image;
        }
        if num >= 4
            && let Some(ref r) = self.crop.res
        {
            return &r.image;
        }
        &self.source
    }

    pub fn image_for_step_with_params(&self, step: PipelineStep, params: &PipelineParams) -> &AstroImage {
        match step {
            PipelineStep::BackgroundExtraction if params.background.show_model_only => self
                .bg
                .res
                .as_ref()
                .map(|r| &r.model_image)
                .unwrap_or_else(|| self.stage_output_for_step(step)),
            PipelineStep::StarRemoval => match params.star_removal.preview {
                StarRemovalPreview::Starless => self.stage_output_for_step(step),
                StarRemovalPreview::StarsOnly => self
                    .removal
                    .res
                    .as_ref()
                    .map(|r| &r.stars_only)
                    .unwrap_or_else(|| self.stage_output_for_step(step)),
                StarRemovalPreview::Original => self
                    .deconv
                    .res
                    .as_ref()
                    .map(|r| &r.image)
                    .unwrap_or_else(|| self.stage_output_for_step(PipelineStep::Deconvolution)),
            },
            PipelineStep::StarRecomposition => match params.star_recompose.preview {
                RecomposePreview::Merged => self.stage_output_for_step(step),
                RecomposePreview::StarlessOnly => {
                    if !params.star_removal.enabled {
                        self.recompose_local_starless
                            .as_ref()
                            .unwrap_or_else(|| self.stage_output_for_step(PipelineStep::LocalContrast))
                    } else {
                        self.stage_output_for_step(PipelineStep::LocalContrast)
                    }
                }
                RecomposePreview::StretchedStarsOnly => self
                    .recompose
                    .res
                    .as_ref()
                    .map(|r| &r.stretched_stars)
                    .unwrap_or_else(|| self.stage_output_for_step(step)),
            },
            _ => self.stage_output_for_step(step),
        }
    }

    pub fn image_for_step(&self, step: PipelineStep, show_bg_model: bool) -> &AstroImage {
        let mut p = PipelineParams::default();
        p.background.show_model_only = show_bg_model;
        self.image_for_step_with_params(step, &p)
    }

    /// Returns the cached stage image immediately preceding `step`, for "Compare vs Previous Step".
    pub fn image_before_step_with_params(
        &self,
        step: PipelineStep,
        _params: &PipelineParams,
    ) -> &AstroImage {
        let prev_num = step.number().saturating_sub(1);
        let prev_step = PipelineStep::ACTIVE_CURRENT
            .iter()
            .rev()
            .copied()
            .find(|&s| s.number() <= prev_num)
            .unwrap_or(PipelineStep::SingleExposure);
        self.stage_output_for_step(prev_step)
    }

    pub fn linear_crop_result(&self) -> Option<&LinearCropResult> {
        self.crop.res.as_ref()
    }

    pub fn background_result(&self) -> Option<&BackgroundResult> {
        self.bg.res.as_ref()
    }

    pub fn active_pollution_mask(&self, params: &PipelineParams) -> Option<&PollutionMask> {
        params
            .background
            .enabled
            .then(|| self.bg.res.as_ref().map(|r| &r.pollution_mask))
            .flatten()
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

    pub fn chroma_cleanup_result(&self) -> Option<&ChromaCleanupResult> {
        self.chroma_cln.res.as_ref()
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
        let stage_gen = match step {
            PipelineStep::SingleExposure | PipelineStep::Stacking | PipelineStep::AutoStretch => {
                self.source_gen
            }
            PipelineStep::LinearCrop => self.crop.output_gen,
            PipelineStep::BackgroundExtraction => {
                mix_sig(self.bg.output_gen, u64::from(params.background.show_model_only))
            }
            PipelineStep::StarCorrection => self.stars.output_gen,
            PipelineStep::ColourCalibration => self.cc.output_gen,
            PipelineStep::StarRemoval => {
                mix_sig(self.removal.output_gen, params.star_removal.preview as u64 + 1)
            }
            PipelineStep::Deconvolution => self.deconv.output_gen,
            PipelineStep::Denoise => self.denoise.output_gen,
            PipelineStep::StretchGhs => self.ghs.output_gen,
            PipelineStep::ChromaCleanup => self.chroma_cln.output_gen,
            PipelineStep::LocalContrast => self.lc.output_gen,
            PipelineStep::StarRecomposition => {
                mix_sig(self.recompose.output_gen, params.star_recompose.preview as u64 + 1)
            }
            PipelineStep::ColourNeutralization => self.scnr.output_gen,
            PipelineStep::Vibrance => self.vib.output_gen,
            PipelineStep::FinalAdjustment => self.final_adj.output_gen,
        };
        let cache_hit = self.cached_stats_step == Some(step)
            && self.cached_stats_gen == stage_gen
            && self.cached_stats.is_some();
        if !cache_hit {
            let img = self.image_for_step_with_params(step, params);
            self.cached_stats = Some(compute_stats(img));
            self.cached_stats_step = Some(step);
            self.cached_stats_gen = stage_gen;
        }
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
        if step.is_non_linear() && params.ghs.enabled {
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
        let apply_stf = Self::should_apply_stf_view(step, params);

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
        let fmt_reduction = |a: f32, b: f32, unit: &str| -> String {
            let pct = if a > 1e-6 {
                ((a - b) / a * 100.0).clamp(-99.0, 99.9)
            } else {
                0.0
            };
            if pct >= 0.0 {
                format!("-{pct:.0}% {unit}")
            } else {
                format!("+{:.0}% {unit}", -pct)
            }
        };

        let crop_badge = if !params.linear_crop.enabled || params.linear_crop.is_identity() {
            "Off".to_owned()
        } else {
            self.crop
                .res
                .as_ref()
                .map(|r| format!("{}x{}", r.image.width, r.image.height))
                .unwrap_or_default()
        };
        let bg_badge = if !params.background.enabled {
            "Off".to_owned()
        } else {
            self.bg
                .res
                .as_ref()
                .map(|r| fmt_reduction(r.gradient_before, r.gradient_after, "grad"))
                .unwrap_or_default()
        };
        let star_badge = if !params.star_correction.enabled {
            "Off".to_owned()
        } else {
            self.stars
                .res
                .as_ref()
                .map(|r| format!("FWHM {:.2}", r.fwhm_after))
                .unwrap_or_default()
        };
        let cc_badge = if !params.color_cal.enabled {
            "Off".to_owned()
        } else {
            self.cc
                .res
                .as_ref()
                .map(|r| format!("{} star px", r.star_pixel_count))
                .unwrap_or_default()
        };
        let rem_badge = if !params.star_removal.enabled {
            "Off".to_owned()
        } else {
            self.removal
                .res
                .as_ref()
                .map(|r| format!("{:.1}% mask", r.star_pixel_ratio * 100.0))
                .unwrap_or_default()
        };
        let dec_badge = if !params.deconvolution.enabled {
            "Off".to_owned()
        } else {
            self.deconv
                .res
                .as_ref()
                .map(|r| {
                    let g = if r.sharpness_before > 1e-6 {
                        ((r.sharpness_after - r.sharpness_before) / r.sharpness_before * 100.0)
                            .clamp(-99.0, 999.0)
                    } else {
                        0.0
                    };
                    if g >= 0.0 {
                        format!("+{g:.0}% sharp")
                    } else {
                        format!("{g:.0}% sharp")
                    }
                })
                .unwrap_or_default()
        };
        let dn_badge = if !params.denoise.enabled {
            "Off".to_owned()
        } else {
            self.denoise
                .res
                .as_ref()
                .map(|r| fmt_reduction(r.noise_before, r.noise_after, "noise"))
                .unwrap_or_default()
        };
        let chr_badge = if !params.chroma_cleanup.enabled {
            "Off".to_owned()
        } else {
            self.chroma_cln
                .res
                .as_ref()
                .map(|r| fmt_reduction(r.chroma_noise_before, r.chroma_noise_after, "c-nr"))
                .unwrap_or_default()
        };
        let lc_badge = if !params.local_contrast.enabled {
            "Off".to_owned()
        } else {
            self.lc
                .res
                .as_ref()
                .map(|r| {
                    let g = if r.local_contrast_before > 1e-6 {
                        ((r.local_contrast_after - r.local_contrast_before)
                            / r.local_contrast_before
                            * 100.0)
                            .clamp(-99.0, 999.0)
                    } else {
                        0.0
                    };
                    if g >= 0.0 {
                        format!("+{g:.0}% LCE")
                    } else {
                        format!("{g:.0}% LCE")
                    }
                })
                .unwrap_or_default()
        };

        vec![
            StageMetric { step: PipelineStep::SingleExposure, badge: format!("med {:.3}", raw_stats.channels[0].median) },
            StageMetric {
                step: PipelineStep::AutoStretch,
                badge: if !params.stf.enabled {
                    "Off".to_owned()
                } else if params.stf.linked {
                    "Linked".to_owned()
                } else {
                    "Unlinked".to_owned()
                },
            },
            StageMetric { step: PipelineStep::LinearCrop, badge: crop_badge },
            StageMetric { step: PipelineStep::BackgroundExtraction, badge: bg_badge },
            StageMetric { step: PipelineStep::StarCorrection, badge: star_badge },
            StageMetric { step: PipelineStep::ColourCalibration, badge: cc_badge },
            StageMetric { step: PipelineStep::Deconvolution, badge: dec_badge },
            StageMetric { step: PipelineStep::StarRemoval, badge: rem_badge },
            StageMetric { step: PipelineStep::Denoise, badge: dn_badge },
            StageMetric {
                step: PipelineStep::StretchGhs,
                badge: if params.ghs.enabled {
                    format!("D={:.1} b={:.1}", params.ghs.stretch_factor, params.ghs.local_intensity)
                } else {
                    "Off".to_owned()
                },
            },
            StageMetric { step: PipelineStep::ChromaCleanup, badge: chr_badge },
            StageMetric { step: PipelineStep::LocalContrast, badge: lc_badge },
            StageMetric {
                step: PipelineStep::StarRecomposition,
                badge: if params.star_recompose.enabled {
                    format!("{:.0}% stars", params.star_recompose.opacity * 100.0)
                } else {
                    "Off".to_owned()
                },
            },
            StageMetric {
                step: PipelineStep::ColourNeutralization,
                badge: if params.scnr.enabled {
                    format!("{:.0}% {}", params.scnr.amount * 100.0, params.scnr.channel.label())
                } else {
                    "Off".to_owned()
                },
            },
            StageMetric {
                step: PipelineStep::Vibrance,
                badge: if params.vibrance.enabled {
                    format!("+{:.0}% vib", params.vibrance.vibrance * 100.0)
                } else {
                    "Off".to_owned()
                },
            },
            StageMetric {
                step: PipelineStep::FinalAdjustment,
                badge: if !params.final_adjust.enabled {
                    "Off".to_owned()
                } else if params.final_adjust.crop_rotate.is_identity() {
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
    cache.stage_output_for_step(target_step).clone()
}

/// Move-only sequential executor for full-resolution export.
/// Drops each completed stage's input buffer immediately so WASM RAM holds only the active
/// working image (plus `stars_only` when both Step 8 and Step 14 are active).
pub struct StreamingPipelineExport {
    current: Option<AstroImage>,
    stars_only: Option<AstroImage>,
    starless_linear: Option<AstroImage>,
    pollution_mask: Option<PollutionMask>,
    measured_fwhm: Option<f32>,
    ext_starless: Option<AstroImage>,
    ext_denoised: Option<AstroImage>,
    params: PipelineParams,
    target_step: PipelineStep,
    steps: Vec<PipelineStep>,
    cursor: usize,
}

impl StreamingPipelineExport {
    pub fn new(source: AstroImage, params: PipelineParams, target_step: PipelineStep) -> Self {
        let steps: Vec<PipelineStep> = PipelineStep::ACTIVE_CURRENT
            .iter()
            .copied()
            .filter(|&s| {
                s.is_processing_stage()
                    && s.number() <= target_step.number()
                    && params.is_step_enabled(s)
            })
            .collect();
        Self {
            current: Some(source),
            stars_only: None,
            starless_linear: None,
            pollution_mask: None,
            measured_fwhm: None,
            ext_starless: None,
            ext_denoised: None,
            params,
            target_step,
            steps,
            cursor: 0,
        }
    }

    pub fn with_external(
        mut self,
        ext_starless: Option<AstroImage>,
        ext_denoised: Option<AstroImage>,
    ) -> Self {
        self.ext_starless = ext_starless;
        self.ext_denoised = ext_denoised;
        self
    }

    pub fn total_steps(&self) -> usize {
        self.steps.len()
    }

    pub fn next_step(&self) -> Option<PipelineStep> {
        self.steps.get(self.cursor).copied()
    }

    /// Executes the next active step, returning `true` when more steps remain.
    pub fn step_one(&mut self) -> bool {
        let Some(step) = self.next_step() else {
            return false;
        };
        let Some(cur) = self.current.take() else {
            self.cursor = self.steps.len();
            return false;
        };

        let needs_stars_for_recompose = self.target_step.number() >= 14
            && self.params.star_removal.enabled
            && self.params.star_recompose.enabled;
        let active_mask = if self.params.background.enabled {
            self.pollution_mask.as_ref()
        } else {
            None
        };

        let next_img = match step {
            PipelineStep::LinearCrop => apply_linear_crop(&cur, &self.params.linear_crop).image,
            PipelineStep::BackgroundExtraction => {
                let res = extract_background(&cur, &self.params.background);
                self.pollution_mask = Some(res.pollution_mask);
                res.image
            }
            PipelineStep::StarCorrection => {
                let res = correct_stars(&cur, &self.params.star_correction);
                self.measured_fwhm = (res.fwhm_after > 0.5).then_some(res.fwhm_after);
                res.image
            }
            PipelineStep::ColourCalibration => calibrate_colors(&cur, &self.params.color_cal).image,
            PipelineStep::Deconvolution => {
                deconvolve_rl_with_psf(&cur, &self.params.deconvolution, self.measured_fwhm).image
            }
            PipelineStep::StarRemoval => {
                if self.params.star_removal.engine == StarRemovalEngine::CustomOnnx
                    && let Some(ext) = self.ext_starless.take()
                    && ext.width == cur.width
                    && ext.height == cur.height
                {
                    if needs_stars_for_recompose {
                        let n = cur.pixel_count();
                        let (mut sr, mut sg, mut sb) =
                            (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
                        for i in 0..n {
                            sr.push((cur.r[i] - ext.r[i]).clamp(0.0, 1.0));
                            sg.push((cur.g[i] - ext.g[i]).clamp(0.0, 1.0));
                            sb.push((cur.b[i] - ext.b[i]).clamp(0.0, 1.0));
                        }
                        self.stars_only = AstroImage::from_planes(
                            cur.width,
                            cur.height,
                            sr,
                            sg,
                            sb,
                            cur.color_space,
                            cur.metadata.clone(),
                        )
                        .ok();
                    }
                    ext
                } else {
                    let res = remove_stars_with_psf(&cur, &self.params.star_removal, self.measured_fwhm);
                    if needs_stars_for_recompose {
                        self.stars_only = Some(res.stars_only);
                    }
                    res.starless
                }
            }
            PipelineStep::Denoise => {
                if self.params.denoise.engine == DenoiseEngine::CustomOnnx
                    && let Some(ext) = self.ext_denoised.take()
                    && ext.width == cur.width
                    && ext.height == cur.height
                {
                    ext
                } else {
                    denoise_wavelets_with_mask(&cur, &self.params.denoise, active_mask).image
                }
            }
            PipelineStep::StretchGhs => {
                if needs_stars_for_recompose {
                    self.starless_linear = Some(cur.clone());
                }
                apply_ghs_with_mask(&cur, &self.params.ghs, active_mask)
            }
            PipelineStep::ChromaCleanup => {
                apply_chroma_cleanup(&cur, &self.params.chroma_cleanup, active_mask).image
            }
            PipelineStep::LocalContrast => apply_local_contrast_masked(
                &cur,
                &self.params.local_contrast,
                self.params.star_removal.enabled,
            )
            .image,
            PipelineStep::StarRecomposition => {
                if let Some(stars) = self.stars_only.take() {
                    if let Some(starless_lin) = self.starless_linear.take()
                        && self.params.ghs.enabled
                    {
                        recompose_stars_matched(
                            &cur,
                            &starless_lin,
                            &stars,
                            &self.params.ghs,
                            &self.params.star_recompose,
                        )
                        .image
                    } else {
                        recompose_stars(&cur, &stars, &self.params.star_recompose).image
                    }
                } else if !self.params.star_removal.enabled {
                    let local_cfg = StarRemovalConfig {
                        enabled: true,
                        ..self.params.star_removal.clone()
                    };
                    let split = remove_stars(&cur, &local_cfg);
                    if cur.color_space == ColorSpace::NonLinear {
                        let stars_nl = unscreen_images(&cur, &split.starless);
                        recompose_stars(&split.starless, &stars_nl, &self.params.star_recompose)
                            .image
                    } else {
                        recompose_stars(
                            &split.starless,
                            &split.stars_only,
                            &self.params.star_recompose,
                        )
                        .image
                    }
                } else {
                    recompose_stars(&cur, &cur, &self.params.star_recompose).image
                }
            }
            PipelineStep::ColourNeutralization => apply_scnr(&cur, &self.params.scnr).image,
            PipelineStep::Vibrance => {
                apply_vibrance_with_mask(&cur, &self.params.vibrance, active_mask)
            }
            PipelineStep::FinalAdjustment => apply_final_adjustment(&cur, &self.params.final_adjust),
            PipelineStep::SingleExposure
            | PipelineStep::Stacking
            | PipelineStep::AutoStretch => cur,
        };

        self.current = Some(next_img);
        self.cursor += 1;
        self.cursor < self.steps.len()
    }

    pub fn finish(mut self) -> AstroImage {
        while self.step_one() {}
        self.current
            .take()
            .expect("StreamingPipelineExport always yields an output image")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::{SampleTarget, generate_sample_target};

    #[test]
    fn dag_cache_evaluates_all_16_active_stages_and_thumbnails() {
        let img = generate_sample_target(SampleTarget::AndromedaM31, 160, 108);
        let params = PipelineParams::default();
        let mut dag = DagPipelineCache::new(img.clone(), 1);
        dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);

        assert!(dag.linear_crop_result().is_some());
        assert!(dag.background_result().is_some());
        assert!(dag.star_correction_result().is_some());
        assert!(dag.color_cal_result().is_some());
        assert!(dag.star_removal_result().is_some());
        assert!(dag.deconvolution_result().is_some());
        assert!(dag.denoise_result().is_some());
        assert!(dag.chroma_cleanup_result().is_some());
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

    #[test]
    fn enabling_starless_then_enabling_downstream_steps_keeps_stars_removed() {
        let rho = generate_sample_target(SampleTarget::RhoOphiuchi, 160, 108);
        let stats = compute_stats(&rho);
        let ghs = crate::ghs::suggest_auto_ghs(&stats);
        let mut params = PipelineParams::clean_start(true);
        params.ghs = ghs;
        params.ghs.enabled = false;

        let mut dag = DagPipelineCache::new(rho.clone(), 1);
        // 1. Warm up all stages while Clean Start is OFF (reproduces full warmup before user edits).
        dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);

        // 2. User opens Step 8 Star Removal and turns it ON -> inspects Step 8.
        params.set_step_enabled(PipelineStep::StarRemoval, true);
        dag.ensure_up_to(&params, PipelineStep::StarRemoval);
        let star_peak = rho.r.iter().copied().fold(0.0_f32, f32::max);

        // 3. Now user enables Step 11 (Stretch) & Step 16 (Vibrance) WITHOUT turning on Step 14 (Recompose).
        params.set_step_enabled(PipelineStep::StretchGhs, true);
        params.set_step_enabled(PipelineStep::Vibrance, true);
        dag.ensure_up_to(&params, PipelineStep::Vibrance);
        let vib_starless = dag.image_for_step_with_params(PipelineStep::Vibrance, &params).clone();

        // Compare against running the exact same params from a fresh DAG (ground truth).
        let fresh_starless = process_pipeline(&rho, &params, PipelineStep::Vibrance);
        assert_eq!(vib_starless.r, fresh_starless.r, "stale upstream leaked into Step 16!");
        assert_eq!(vib_starless.g, fresh_starless.g);
        assert_eq!(vib_starless.b, fresh_starless.b);

        // Also compare vs StretchGhs with StarRemoval OFF to confirm star peaks stayed suppressed.
        let mut with_stars_params = params.clone();
        with_stars_params.set_step_enabled(PipelineStep::StarRemoval, false);
        let with_stars = process_pipeline(&rho, &with_stars_params, PipelineStep::Vibrance);
        let diff_px = vib_starless
            .r
            .iter()
            .zip(&with_stars.r)
            .filter(|(a, b)| (*a - *b).abs() > 0.05)
            .count();
        assert!(star_peak > 0.5 && diff_px > 20, "starless vs starred difference lost: {diff_px}");

        // 4. Now turn StarRemoval OFF while viewing Step 16 -> stars must return cleanly.
        params.set_step_enabled(PipelineStep::StarRemoval, false);
        dag.ensure_up_to(&params, PipelineStep::Vibrance);
        let reverted = dag.image_for_step_with_params(PipelineStep::Vibrance, &params);
        assert_eq!(reverted.r, with_stars.r);
    }

    #[test]
    fn streaming_pipeline_export_matches_process_pipeline_including_disabled_target() {
        let rho = generate_sample_target(SampleTarget::RhoOphiuchi, 96, 64);

        // 1. All steps enabled -> final output matches DAG `process_pipeline` bit-identically.
        let params_all = PipelineParams::default();
        let expected_all = process_pipeline(&rho, &params_all, PipelineStep::FinalAdjustment);
        let streamed_all = StreamingPipelineExport::new(
            rho.clone(),
            params_all.clone(),
            PipelineStep::FinalAdjustment,
        )
        .finish();
        assert_eq!(streamed_all.r, expected_all.r);
        assert_eq!(streamed_all.g, expected_all.g);
        assert_eq!(streamed_all.b, expected_all.b);

        // 2. Target step disabled (`StretchGhs` OFF while earlier `BackgroundExtraction` ON) -> exports processed BG, not raw source!
        let mut params_partial = PipelineParams::clean_start(true);
        params_partial.set_step_enabled(PipelineStep::BackgroundExtraction, true);
        params_partial.set_step_enabled(PipelineStep::ColourCalibration, true);
        let expected_partial = process_pipeline(&rho, &params_partial, PipelineStep::StretchGhs);
        let streamed_partial =
            StreamingPipelineExport::new(rho.clone(), params_partial, PipelineStep::StretchGhs)
                .finish();
        assert_eq!(streamed_partial.r, expected_partial.r);
        assert_eq!(streamed_partial.g, expected_partial.g);
        assert_eq!(streamed_partial.b, expected_partial.b);
        assert_ne!(streamed_partial.r, rho.r, "disabled target_step must preserve enabled upstream stages");

        // 3. Toggle preview flags (`show_model_only`, `star_removal.preview`) must not dirty downstream cache or compare-before image.
        let mut dag = DagPipelineCache::new(rho, 1);
        dag.ensure_up_to(&params_all, PipelineStep::FinalAdjustment);
        let before_toggle = dag.stage_output_for_step(PipelineStep::FinalAdjustment).clone();
        let mut previewed = params_all.clone();
        previewed.background.show_model_only = true;
        previewed.star_removal.preview = StarRemovalPreview::StarsOnly;
        dag.ensure_up_to(&previewed, PipelineStep::FinalAdjustment);
        let after_toggle = dag.stage_output_for_step(PipelineStep::FinalAdjustment);
        assert_eq!(after_toggle.r, before_toggle.r);
        let compare_prev = dag.image_before_step_with_params(PipelineStep::StarCorrection, &previewed);
        assert_eq!(compare_prev.r, dag.stage_output_for_step(PipelineStep::BackgroundExtraction).r);
    }
}
