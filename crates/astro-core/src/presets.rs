//! Curated pipeline presets, unified `PresetProfile` intents for synced Auto-tuning,
//! and deterministic scene analysis for preset recommendation.

use serde::{Deserialize, Serialize};

use crate::auto_tune::measure_effective_patch_noise;
use crate::background::pollution::{PollutionMask, build_pollution_mask};
use crate::background::{BackgroundMode, SurfaceModel};
use crate::color_space::rec709_luma;
use crate::final_adjust::SplineCurve;
use crate::ghs::{
    GhsConfig, bisect_ghs_stretch_to_target, bisect_ghs_stretch_with_noise_cap,
    suggest_auto_ghs_with_target,
};
use crate::image::{AstroImage, ColorSpace};
use crate::linear_crop::{apply_linear_crop, detect_black_borders};
use crate::params::PipelineParams;
use crate::pipeline::PipelineStep;
use crate::scnr::{ScnrChannel, ScnrMethod};
use crate::stats::{ImageStats, compute_stats, median_in_place};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PresetId {
    CleanStart,
    BalancedDeepSky,
    HeavyLightPollution,
    NoisyShortExposure,
    BrightCoreHdr,
    WidefieldMilkyWay,
    PreStretchedPhoto,
}

#[derive(Debug, Clone, Copy)]
pub struct ProcessingPreset {
    pub id: PresetId,
    pub slug: &'static str,
    pub name: &'static str,
    pub short_label: &'static str,
    pub summary: &'static str,
    pub enabled_steps: &'static [PipelineStep],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoCurveStyle {
    Subtle,
    GentleS,
    HdrProtect,
    PreStretchedPolish,
}

impl AutoCurveStyle {
    pub fn to_spline(self) -> SplineCurve {
        match self {
            Self::Subtle => SplineCurve {
                points: vec![
                    [0.0, 0.0],
                    [0.25, 0.24],
                    [0.50, 0.51],
                    [0.75, 0.77],
                    [1.0, 1.0],
                ],
            },
            Self::GentleS => SplineCurve::gentle_s_curve(),
            Self::HdrProtect => SplineCurve {
                points: vec![
                    [0.0, 0.0],
                    [0.22, 0.24],
                    [0.52, 0.54],
                    [0.80, 0.80],
                    [1.0, 1.0],
                ],
            },
            Self::PreStretchedPolish => SplineCurve {
                points: vec![
                    [0.0, 0.0],
                    [0.25, 0.23],
                    [0.55, 0.56],
                    [0.82, 0.83],
                    [1.0, 1.0],
                ],
            },
        }
    }
}

/// Unified intent profile shared between Preset initialization and per-step Auto tuners.
#[derive(Debug, Clone, Copy)]
pub struct PresetProfile {
    pub bg_prefer_vignette: bool,
    pub bg_force_subtraction: bool,
    pub bg_center_protect: f32,
    pub bg_smoothing: f32,
    pub bg_tolerance_sigma: f32,
    pub bg_shadow_headroom: f32,
    pub bg_dense_grid: bool,

    pub star_corr_strength: f32,
    pub star_corr_reduction: f32,
    pub star_rem_radius_delta: i32,
    pub star_rem_sensitivity_bias: f32,
    pub star_rem_halo_bias: f32,
    pub deconv_scale: f32,

    pub denoise_luma_scale: f32,
    pub denoise_chroma_scale: f32,
    pub denoise_min_scales: u8,
    pub denoise_shadow_bias: f32,
    pub denoise_pollution_bias: f32,
    pub denoise_detail_preserve: f32,

    pub ghs_target_bg: f32,
    pub ghs_local_intensity_bias: f32,
    pub ghs_max_hp: f32,
    pub ghs_bp_scale: f32,
    pub ghs_min_pollution_rolloff: f32,
    pub ghs_color_blend: f32,

    pub chroma_strength_scale: f32,
    pub chroma_min_scales: u8,
    pub chroma_shadow_bias: f32,
    pub chroma_pollution_bias: f32,

    pub lc_amount_scale: f32,
    pub lc_limit_bias: f32,

    pub recompose_stretch_scale: f32,
    pub recompose_size_reduction: f32,
    pub recompose_opacity: f32,

    pub scnr_amount_scale: f32,
    pub scnr_shadow_bias: f32,
    pub vibrance_bias: f32,
    pub cool_boost: f32,
    pub warm_boost: f32,
    pub pollution_guard_min: f32,

    pub final_curve: AutoCurveStyle,
    pub final_black_clip_scale: f32,
}

impl PresetProfile {
    pub const NEUTRAL: Self = Self {
        bg_prefer_vignette: false,
        bg_force_subtraction: false,
        bg_center_protect: 0.16,
        bg_smoothing: 0.25,
        bg_tolerance_sigma: 1.5,
        bg_shadow_headroom: 0.020,
        bg_dense_grid: false,

        star_corr_strength: 0.45,
        star_corr_reduction: 0.12,
        star_rem_radius_delta: 0,
        star_rem_sensitivity_bias: 0.0,
        star_rem_halo_bias: 0.0,
        deconv_scale: 1.0,

        denoise_luma_scale: 1.0,
        denoise_chroma_scale: 1.0,
        denoise_min_scales: 5,
        denoise_shadow_bias: 0.0,
        denoise_pollution_bias: 0.0,
        denoise_detail_preserve: 0.55,

        ghs_target_bg: 0.13,
        ghs_local_intensity_bias: 0.0,
        ghs_max_hp: 0.92,
        ghs_bp_scale: 1.0,
        ghs_min_pollution_rolloff: 0.0,
        ghs_color_blend: 0.75,

        chroma_strength_scale: 1.0,
        chroma_min_scales: 5,
        chroma_shadow_bias: 0.0,
        chroma_pollution_bias: 0.0,

        lc_amount_scale: 1.0,
        lc_limit_bias: 0.0,

        recompose_stretch_scale: 1.0,
        recompose_size_reduction: 0.16,
        recompose_opacity: 0.90,

        scnr_amount_scale: 1.0,
        scnr_shadow_bias: 0.0,
        vibrance_bias: 0.0,
        cool_boost: 0.06,
        warm_boost: 0.05,
        pollution_guard_min: 0.55,

        final_curve: AutoCurveStyle::GentleS,
        final_black_clip_scale: 1.0,
    };

    pub const fn for_optional(preset: Option<PresetId>) -> Self {
        match preset {
            Some(id) => preset_profile(id),
            None => Self::NEUTRAL,
        }
    }
}

pub const fn preset_profile(id: PresetId) -> PresetProfile {
    match id {
        PresetId::CleanStart => PresetProfile::NEUTRAL,
        PresetId::BalancedDeepSky => PresetProfile {
            vibrance_bias: 0.04,
            cool_boost: 0.08,
            warm_boost: 0.06,
            ..PresetProfile::NEUTRAL
        },
        PresetId::HeavyLightPollution => PresetProfile {
            bg_prefer_vignette: true,
            bg_center_protect: 0.24,
            bg_smoothing: 0.22,
            bg_tolerance_sigma: 1.6,
            bg_shadow_headroom: 0.022,
            bg_dense_grid: true,
            denoise_luma_scale: 1.05,
            denoise_chroma_scale: 1.30,
            denoise_min_scales: 6,
            denoise_shadow_bias: 0.20,
            denoise_pollution_bias: 0.28,
            ghs_target_bg: 0.105,
            ghs_max_hp: 0.90,
            ghs_bp_scale: 0.55,
            ghs_min_pollution_rolloff: 0.45,
            chroma_strength_scale: 1.18,
            chroma_min_scales: 6,
            chroma_shadow_bias: 0.12,
            chroma_pollution_bias: 0.22,
            scnr_amount_scale: 1.15,
            scnr_shadow_bias: 0.15,
            pollution_guard_min: 0.75,
            final_curve: AutoCurveStyle::Subtle,
            final_black_clip_scale: 0.7,
            ..PresetProfile::NEUTRAL
        },
        PresetId::NoisyShortExposure => PresetProfile {
            bg_smoothing: 0.35,
            bg_shadow_headroom: 0.025,
            denoise_luma_scale: 1.30,
            denoise_chroma_scale: 1.40,
            denoise_min_scales: 6,
            denoise_shadow_bias: 0.30,
            denoise_pollution_bias: 0.18,
            denoise_detail_preserve: 0.48,
            ghs_target_bg: 0.10,
            ghs_local_intensity_bias: -0.25,
            ghs_bp_scale: 0.45,
            ghs_min_pollution_rolloff: 0.28,
            chroma_strength_scale: 1.25,
            chroma_min_scales: 6,
            chroma_shadow_bias: 0.22,
            scnr_amount_scale: 1.10,
            scnr_shadow_bias: 0.10,
            vibrance_bias: -0.04,
            pollution_guard_min: 0.65,
            final_curve: AutoCurveStyle::Subtle,
            final_black_clip_scale: 0.5,
            ..PresetProfile::NEUTRAL
        },
        PresetId::BrightCoreHdr => PresetProfile {
            bg_center_protect: 0.26,
            star_rem_sensitivity_bias: 0.35,
            deconv_scale: 0.85,
            ghs_target_bg: 0.12,
            ghs_local_intensity_bias: 0.65,
            ghs_max_hp: 0.72,
            lc_amount_scale: 1.28,
            lc_limit_bias: 0.35,
            final_curve: AutoCurveStyle::HdrProtect,
            ..PresetProfile::NEUTRAL
        },
        PresetId::WidefieldMilkyWay => PresetProfile {
            bg_prefer_vignette: true,
            bg_center_protect: 0.0,
            bg_tolerance_sigma: 1.8,
            star_rem_radius_delta: -1,
            star_rem_halo_bias: -0.08,
            denoise_chroma_scale: 1.22,
            denoise_min_scales: 6,
            denoise_pollution_bias: 0.20,
            ghs_target_bg: 0.115,
            ghs_min_pollution_rolloff: 0.38,
            chroma_strength_scale: 1.15,
            chroma_min_scales: 6,
            chroma_pollution_bias: 0.20,
            recompose_stretch_scale: 0.72,
            recompose_size_reduction: 0.34,
            recompose_opacity: 0.85,
            scnr_shadow_bias: 0.22,
            cool_boost: 0.18,
            warm_boost: 0.24,
            pollution_guard_min: 0.72,
            ..PresetProfile::NEUTRAL
        },
        PresetId::PreStretchedPhoto => PresetProfile {
            bg_force_subtraction: true,
            bg_smoothing: 0.45,
            bg_shadow_headroom: 0.04,
            chroma_strength_scale: 1.05,
            chroma_min_scales: 5,
            chroma_shadow_bias: 0.10,
            scnr_shadow_bias: 0.18,
            vibrance_bias: 0.02,
            cool_boost: 0.08,
            warm_boost: 0.08,
            pollution_guard_min: 0.60,
            final_curve: AutoCurveStyle::PreStretchedPolish,
            final_black_clip_scale: 0.6,
            ..PresetProfile::NEUTRAL
        },
    }
}

const BALANCED_STEPS: &[PipelineStep] = &[
    PipelineStep::BackgroundExtraction,
    PipelineStep::StarCorrection,
    PipelineStep::ColourCalibration,
    PipelineStep::Deconvolution,
    PipelineStep::StarRemoval,
    PipelineStep::Denoise,
    PipelineStep::StretchGhs,
    PipelineStep::ChromaCleanup,
    PipelineStep::LocalContrast,
    PipelineStep::StarRecomposition,
    PipelineStep::ColourNeutralization,
    PipelineStep::Vibrance,
    PipelineStep::FinalAdjustment,
];

const CITY_LP_STEPS: &[PipelineStep] = &[
    PipelineStep::BackgroundExtraction,
    PipelineStep::ColourCalibration,
    PipelineStep::StarRemoval,
    PipelineStep::Denoise,
    PipelineStep::StretchGhs,
    PipelineStep::ChromaCleanup,
    PipelineStep::StarRecomposition,
    PipelineStep::ColourNeutralization,
    PipelineStep::Vibrance,
];

const NOISY_STEPS: &[PipelineStep] = &[
    PipelineStep::BackgroundExtraction,
    PipelineStep::ColourCalibration,
    PipelineStep::StarRemoval,
    PipelineStep::Denoise,
    PipelineStep::StretchGhs,
    PipelineStep::ChromaCleanup,
    PipelineStep::StarRecomposition,
    PipelineStep::ColourNeutralization,
    PipelineStep::Vibrance,
    PipelineStep::FinalAdjustment,
];

const HDR_CORE_STEPS: &[PipelineStep] = &[
    PipelineStep::BackgroundExtraction,
    PipelineStep::ColourCalibration,
    PipelineStep::StarRemoval,
    PipelineStep::Denoise,
    PipelineStep::StretchGhs,
    PipelineStep::ChromaCleanup,
    PipelineStep::LocalContrast,
    PipelineStep::StarRecomposition,
    PipelineStep::ColourNeutralization,
    PipelineStep::Vibrance,
    PipelineStep::FinalAdjustment,
];

const WIDEFIELD_STEPS: &[PipelineStep] = &[
    PipelineStep::BackgroundExtraction,
    PipelineStep::ColourCalibration,
    PipelineStep::StarRemoval,
    PipelineStep::Denoise,
    PipelineStep::StretchGhs,
    PipelineStep::ChromaCleanup,
    PipelineStep::StarRecomposition,
    PipelineStep::ColourNeutralization,
    PipelineStep::Vibrance,
];

const STRETCHED_STEPS: &[PipelineStep] = &[
    PipelineStep::BackgroundExtraction,
    PipelineStep::ChromaCleanup,
    PipelineStep::ColourNeutralization,
    PipelineStep::Vibrance,
    PipelineStep::FinalAdjustment,
];

pub const PRESETS: [ProcessingPreset; 7] = [
    ProcessingPreset {
        id: PresetId::CleanStart,
        slug: "clean",
        name: "Clean Start (Manual)",
        short_label: "Clean",
        summary: "All edits off so you can turn on steps one by one.",
        enabled_steps: &[],
    },
    ProcessingPreset {
        id: PresetId::BalancedDeepSky,
        slug: "balanced",
        name: "Balanced Deep-Sky",
        short_label: "Dark Sky",
        summary: "Full workflow for dark-sky stacks: background, color, stars, stretch, chroma cleanup, and polish.",
        enabled_steps: BALANCED_STEPS,
    },
    ProcessingPreset {
        id: PresetId::HeavyLightPollution,
        slug: "city_lp",
        name: "Heavy Side Light Pollution",
        short_label: "City / Side LP",
        summary: "Per-channel vignette/glow pass + RBF, 6-scale chroma NR, polluted-edge GHS roll-off, and SCNR.",
        enabled_steps: CITY_LP_STEPS,
    },
    ProcessingPreset {
        id: PresetId::NoisyShortExposure,
        slug: "noisy",
        name: "Noisy / Short Exposure",
        short_label: "Noisy / Phone",
        summary: "6-scale linear & post-stretch chroma denoising with shadow boost; skips sharpening.",
        enabled_steps: NOISY_STEPS,
    },
    ProcessingPreset {
        id: PresetId::BrightCoreHdr,
        slug: "hdr_core",
        name: "Bright Core HDR",
        short_label: "Bright Core",
        summary: "High highlight protection and local contrast for bright Orion and galaxy cores.",
        enabled_steps: HDR_CORE_STEPS,
    },
    ProcessingPreset {
        id: PresetId::WidefieldMilkyWay,
        slug: "milky_way",
        name: "Widefield Milky Way",
        short_label: "Widefield",
        summary: "Flattens horizon glow without hollowing Milky Way dust; crushes wide-angle chroma mottling.",
        enabled_steps: WIDEFIELD_STEPS,
    },
    ProcessingPreset {
        id: PresetId::PreStretchedPhoto,
        slug: "stretched",
        name: "Already-Stretched Photo",
        short_label: "Stretched Photo",
        summary: "For JPEGs, PNGs, or phone Night Mode shots that are already bright.",
        enabled_steps: STRETCHED_STEPS,
    },
];

pub fn preset_info(id: PresetId) -> &'static ProcessingPreset {
    PRESETS
        .iter()
        .find(|p| p.id == id)
        .expect("every PresetId exists in PRESETS")
}

pub fn preset_from_slug(slug: &str) -> Option<PresetId> {
    let norm = slug.trim().to_ascii_lowercase();
    PRESETS
        .iter()
        .find(|p| p.slug == norm)
        .map(|p| p.id)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetRecommendation {
    pub preset: PresetId,
    pub reason: String,
}

/// Returns `true` when an uploaded frame already sits in a stretched/bright tone space.
pub fn is_likely_pre_stretched(img: &AstroImage, stats: &ImageStats) -> bool {
    if img.color_space == ColorSpace::NonLinear {
        return true;
    }
    let avg_med =
        (stats.channels[0].median + stats.channels[1].median + stats.channels[2].median) / 3.0;
    let avg_mad = (stats.channels[0].mad + stats.channels[1].mad + stats.channels[2].mad) / 3.0;
    avg_med > 0.28 || (avg_med > 0.20 && avg_mad > 0.08)
}

/// Inspects spatial gradients, native-pitch noise, highlight clipping, and linearity
/// to suggest the best starting preset for the uploaded or sample image.
pub fn recommend_preset(img: &AstroImage, stats: &ImageStats) -> PresetRecommendation {
    recommend_preset_with_noise(img, stats, None)
}

/// Variant of `recommend_preset` that accepts pre-downscale native `(luma, chroma)` noise
/// measured before proxy resampling.
pub fn recommend_preset_with_noise(
    img: &AstroImage,
    stats: &ImageStats,
    native_noise: Option<(f32, f32)>,
) -> PresetRecommendation {
    if is_likely_pre_stretched(img, stats) {
        return PresetRecommendation {
            preset: PresetId::PreStretchedPhoto,
            reason: "Already bright / non-linear photo — keeps raw stretch off and polishes color + chroma."
                .to_owned(),
        };
    }

    let crop = detect_black_borders(img);
    let cropped;
    let (work, work_stats_owned);
    let work_stats = if crop.enabled {
        cropped = apply_linear_crop(img, &crop).image;
        work_stats_owned = compute_stats(&cropped);
        work = &cropped;
        &work_stats_owned
    } else {
        work = img;
        stats
    };

    if is_likely_pre_stretched(work, work_stats) {
        return PresetRecommendation {
            preset: PresetId::PreStretchedPhoto,
            reason: "Already bright / non-linear photo — keeps raw stretch off and polishes color + chroma."
                .to_owned(),
        };
    }

    let avg_med = (work_stats.channels[0].median
        + work_stats.channels[1].median
        + work_stats.channels[2].median)
        / 3.0;
    let avg_mad = (work_stats.channels[0].mad
        + work_stats.channels[1].mad
        + work_stats.channels[2].mad)
        / 3.0;

    let mask = build_pollution_mask(work, 0.18);
    let prot_frac = mask
        .protected
        .iter()
        .filter(|&&p| p > 0.45)
        .count() as f32
        / mask.protected.len().max(1) as f32;
    let (side_delta, radial_vig, corner_spread) = measure_sky_asymmetry(work, &mask);
    let edge_poll = measure_border_pollution(&mask);
    let (l_sig, c_sig) = native_noise.unwrap_or_else(|| measure_effective_patch_noise(work));

    let stride = (work.pixel_count() / 64_000).max(1);
    let mut bright_72 = 0_usize;
    let mut blown_96 = 0_usize;
    let mut sampled = 0_usize;
    for i in (0..work.pixel_count()).step_by(stride) {
        let peak = work.r[i].max(work.g[i]).max(work.b[i]);
        if peak > 0.72 {
            bright_72 += 1;
        }
        if peak >= 0.96 {
            blown_96 += 1;
        }
        sampled += 1;
    }
    let bright_frac = bright_72 as f32 / sampled.max(1) as f32;
    let blown_frac = blown_96 as f32 / sampled.max(1) as f32;

    let has_strong_lp = side_delta > (avg_med * 0.30).max(0.022)
        || (corner_spread > (avg_med * 0.30).max(0.018) && edge_poll > 0.38)
        || radial_vig > (avg_med * 0.25).max(0.020);
    let has_extreme_lp = side_delta > (avg_med * 0.65).max(0.06) || edge_poll > 0.68;

    if (bright_frac > 0.012 || blown_frac > 0.002) && !has_extreme_lp {
        return PresetRecommendation {
            preset: PresetId::BrightCoreHdr,
            reason: "Bright core near highlight saturation — lowers the Highlight Protection threshold and uses HDR local contrast."
                .to_owned(),
        };
    }

    if prot_frac > 0.44 {
        return PresetRecommendation {
            preset: PresetId::WidefieldMilkyWay,
            reason: "Dense starfield / wide Milky Way structure — protects dust lanes and tones down star intensity."
                .to_owned(),
        };
    }

    if has_strong_lp {
        return PresetRecommendation {
            preset: PresetId::HeavyLightPollution,
            reason: "Noticeable side glow or corner vignetting — uses Vignette+RBF, 6-scale chroma NR & edge roll-off."
                .to_owned(),
        };
    }

    if l_sig > 0.011 || c_sig > 0.009 || avg_mad > 0.018 {
        return PresetRecommendation {
            preset: PresetId::NoisyShortExposure,
            reason: "Elevated background grain or color speckle — boosts 6-scale denoising and skips sharpening."
                .to_owned(),
        };
    }

    PresetRecommendation {
        preset: PresetId::BalancedDeepSky,
        reason: "Even linear sky frame — uses full calibration, starless sharpening, GHS, and vibrance."
            .to_owned(),
    }
}

fn measure_border_pollution(mask: &crate::background::PollutionMask) -> f32 {
    let w = mask.width as usize;
    let h = mask.height as usize;
    if w < 8 || h < 8 || mask.scores.len() != w * h {
        return 0.0;
    }
    let rim_x = (w / 7).max(1);
    let rim_y = (h / 7).max(1);
    let mut sum = 0.0_f32;
    let mut cnt = 0_usize;
    for y in 0..h {
        for x in 0..w {
            if x < rim_x || x >= w - rim_x || y < rim_y || y >= h - rim_y {
                sum += mask.scores[y * w + x];
                cnt += 1;
            }
        }
    }
    let avg_rim = sum / cnt.max(1) as f32;
    // Also check brightest edge side mean so a single-sided streetlight dome registers clearly.
    let top_m: f32 = (0..w).map(|x| mask.scores[2 * w + x]).sum::<f32>() / w as f32;
    let bot_m: f32 = (0..w).map(|x| mask.scores[(h - 3) * w + x]).sum::<f32>() / w as f32;
    let left_m: f32 = (0..h).map(|y| mask.scores[y * w + 2]).sum::<f32>() / h as f32;
    let right_m: f32 = (0..h).map(|y| mask.scores[y * w + (w - 3)]).sum::<f32>() / h as f32;
    avg_rim.max(top_m).max(bot_m).max(left_m).max(right_m)
}

fn measure_sky_asymmetry(img: &AstroImage, mask: &PollutionMask) -> (f32, f32, f32) {
    let w = img.width as usize;
    let h = img.height as usize;
    if w < 20 || h < 20 {
        return (0.0, 0.0, 0.0);
    }
    let grid = 5_usize;
    let cw = (w / grid).max(1);
    let ch = (h / grid).max(1);
    let w_norm = (w.saturating_sub(1)).max(1) as f32;
    let h_norm = (h.saturating_sub(1)).max(1) as f32;
    let mut patch = [[0.0_f32; 5]; 5];
    for (gy, row_cells) in patch.iter_mut().enumerate() {
        let y0 = gy * ch;
        let y1 = if gy + 1 == grid { h } else { (gy + 1) * ch };
        for (gx, slot) in row_cells.iter_mut().enumerate() {
            let x0 = gx * cw;
            let x1 = if gx + 1 == grid { w } else { (gx + 1) * cw };
            let sy = ((y1 - y0) / 10).max(1);
            let sx = ((x1 - x0) / 10).max(1);
            let mut lums = Vec::with_capacity(100);
            let mut all_lums = Vec::with_capacity(100);
            for y in (y0..y1).step_by(sy) {
                let ny = y as f32 / h_norm;
                for x in (x0..x1).step_by(sx) {
                    let i = y * w + x;
                    let lum = rec709_luma([img.r[i], img.g[i], img.b[i]]);
                    all_lums.push(lum);
                    let nx = x as f32 / w_norm;
                    if mask.sample_protected(nx, ny) <= 0.45 {
                        lums.push(lum);
                    }
                }
            }
            let active = if lums.len() >= 4 { &mut lums } else { &mut all_lums };
            if !active.is_empty() {
                let q = active.len() / 4;
                let (_, v, _) = active.select_nth_unstable_by(q, f32::total_cmp);
                *slot = *v;
            }
        }
    }
    let mut l_edge = [patch[0][0], patch[1][0], patch[2][0], patch[3][0], patch[4][0]];
    let mut r_edge = [patch[0][4], patch[1][4], patch[2][4], patch[3][4], patch[4][4]];
    let mut t_edge = [patch[0][0], patch[0][1], patch[0][2], patch[0][3], patch[0][4]];
    let mut b_edge = [patch[4][0], patch[4][1], patch[4][2], patch[4][3], patch[4][4]];
    let lr = (median_in_place(&mut l_edge) - median_in_place(&mut r_edge)).abs();
    let tb = (median_in_place(&mut t_edge) - median_in_place(&mut b_edge)).abs();
    let corners = [patch[0][0], patch[0][4], patch[4][0], patch[4][4]];
    let corner_avg = corners.iter().sum::<f32>() / 4.0;
    let corner_max = corners.iter().copied().fold(0.0_f32, f32::max);
    let corner_min = corners.iter().copied().fold(f32::INFINITY, f32::min);
    let corner_spread = corner_max - corner_min;
    let inner_pts = [patch[1][1], patch[1][3], patch[3][1], patch[3][3]];
    let inner_avg = inner_pts.iter().sum::<f32>() / 4.0;
    let inner_min = inner_pts.iter().copied().fold(f32::INFINITY, f32::min);
    let inner_max = inner_pts.iter().copied().fold(0.0_f32, f32::max);
    let inner_spread = inner_max - inner_min;
    let radial_diff = (inner_avg - corner_avg).abs();
    let symmetric_vig = if (inner_min > corner_max || corner_min > inner_max)
        && corner_spread < radial_diff * 1.15
        && inner_spread < radial_diff * 1.15
    {
        radial_diff
    } else {
        0.0
    };
    (lr.max(tb), symmetric_vig, corner_spread)
}

/// Applies `PresetProfile` stretch policy onto `ghs`, optionally bisecting against `linear_anchor`.
pub fn apply_preset_ghs_profile(id: PresetId, ghs: &mut GhsConfig) {
    apply_profile_to_ghs_with_noise(preset_profile(id), ghs, None, None);
}

#[allow(dead_code)]
pub(crate) fn apply_profile_to_ghs(
    profile: PresetProfile,
    ghs: &mut GhsConfig,
    linear_anchor: Option<f32>,
) {
    apply_profile_to_ghs_with_noise(profile, ghs, linear_anchor, None);
}

pub(crate) fn apply_profile_to_ghs_with_noise(
    profile: PresetProfile,
    ghs: &mut GhsConfig,
    linear_anchor: Option<f32>,
    noise_sigma: Option<f32>,
) {
    ghs.highlight_protection = ghs
        .highlight_protection
        .min(profile.ghs_max_hp)
        .max(ghs.symmetry_point + 0.02)
        .clamp(0.05, 1.0);
    ghs.local_intensity = (ghs.local_intensity + profile.ghs_local_intensity_bias).clamp(-4.0, 8.0);
    ghs.black_point = (ghs.black_point * profile.ghs_bp_scale).clamp(0.0, 0.15);
    ghs.color_blend = profile.ghs_color_blend;
    ghs.pollution_rolloff = ghs.pollution_rolloff.max(profile.ghs_min_pollution_rolloff);

    if let Some(anchor) = linear_anchor {
        let x_med_bp =
            ((anchor - ghs.black_point) / (1.0 - ghs.black_point).max(1e-6)).clamp(1e-5, 0.95);
        ghs.symmetry_point = ghs.symmetry_point.min(x_med_bp * 0.75).max(1e-5);
        ghs.highlight_protection = ghs.highlight_protection.max(ghs.symmetry_point + 0.02).min(1.0);
        if let Some(sigma) = noise_sigma {
            bisect_ghs_stretch_with_noise_cap(
                ghs,
                anchor,
                sigma,
                profile.ghs_target_bg,
                0.060,
            );
        } else {
            bisect_ghs_stretch_to_target(ghs, anchor, profile.ghs_target_bg);
        }
    }
}

/// Constructs static/seed `PipelineParams` tailored for `id` (use `apply_preset_adaptive` when a DAG image exists).
pub fn build_preset_params(
    id: PresetId,
    source_stats: Option<&ImageStats>,
    is_linear_dark: bool,
) -> PipelineParams {
    let info = preset_info(id);
    let profile = preset_profile(id);
    let mut p = PipelineParams::clean_start(is_linear_dark);
    for &step in info.enabled_steps {
        p.set_step_enabled(step, true);
    }

    if id == PresetId::CleanStart {
        return p;
    }
    if id == PresetId::PreStretchedPhoto {
        p.stf.enabled = false;
    }

    p.background.mode = if profile.bg_prefer_vignette {
        BackgroundMode::VignetteAndGlow
    } else {
        BackgroundMode::Subtraction
    };
    p.background.model_kind = SurfaceModel::RbfThinPlate;
    p.background.edge_boost = true;
    p.background.center_protect = profile.bg_center_protect;
    p.background.tolerance_sigma = profile.bg_tolerance_sigma;
    p.background.smoothing = profile.bg_smoothing;
    p.background.shadow_headroom = profile.bg_shadow_headroom;
    if profile.bg_dense_grid {
        p.background.grid_cols = 10;
        p.background.grid_rows = 8;
    }

    p.star_correction.strength = profile.star_corr_strength;
    p.star_correction.star_reduction = profile.star_corr_reduction;

    p.denoise.luma_strength = (p.denoise.luma_strength * profile.denoise_luma_scale).clamp(0.0, 1.5);
    p.denoise.chroma_strength =
        (p.denoise.chroma_strength * profile.denoise_chroma_scale).clamp(0.0, 1.5);
    p.denoise.chroma_scales = profile.denoise_min_scales.clamp(4, 6);
    p.denoise.shadow_boost = (p.denoise.shadow_boost + profile.denoise_shadow_bias).clamp(0.0, 1.0);
    p.denoise.pollution_boost =
        (p.denoise.pollution_boost + profile.denoise_pollution_bias).clamp(0.0, 1.0);
    p.denoise.detail_preserve = profile.denoise_detail_preserve;

    p.chroma_cleanup.strength =
        (p.chroma_cleanup.strength * profile.chroma_strength_scale).clamp(0.0, 1.0);
    p.chroma_cleanup.scales = profile.chroma_min_scales.clamp(4, 6);
    p.chroma_cleanup.shadow_focus =
        (p.chroma_cleanup.shadow_focus + profile.chroma_shadow_bias).clamp(0.0, 1.0);
    p.chroma_cleanup.pollution_boost =
        (p.chroma_cleanup.pollution_boost + profile.chroma_pollution_bias).clamp(0.0, 1.0);

    p.local_contrast.multi_scale = true;
    p.local_contrast.amount = (p.local_contrast.amount * profile.lc_amount_scale).clamp(0.0, 1.0);
    p.local_contrast.contrast_limit =
        (p.local_contrast.contrast_limit + profile.lc_limit_bias).clamp(1.1, 4.5);

    p.star_recompose.star_stretch =
        (p.star_recompose.star_stretch * profile.recompose_stretch_scale).clamp(0.5, 10.0);
    p.star_recompose.star_size_reduction = profile.recompose_size_reduction;
    p.star_recompose.opacity = profile.recompose_opacity;

    p.scnr.channel = ScnrChannel::Green;
    p.scnr.method = ScnrMethod::AverageNeutral;
    p.scnr.amount = (p.scnr.amount * profile.scnr_amount_scale).clamp(0.25, 0.92);
    p.scnr.shadow_only = (p.scnr.shadow_only + profile.scnr_shadow_bias).clamp(0.15, 0.85);

    p.vibrance.protect_shadows = true;
    p.vibrance.vibrance = (p.vibrance.vibrance + profile.vibrance_bias).clamp(-0.2, 0.6);
    p.vibrance.cool_boost = profile.cool_boost;
    p.vibrance.warm_boost = profile.warm_boost;
    p.vibrance.pollution_guard = profile.pollution_guard_min;

    p.final_adjust.master_curve = profile.final_curve.to_spline();

    if p.ghs.enabled
        && let Some(st) = source_stats
    {
        let anchor = (st.channels[0].median + st.channels[1].median + st.channels[2].median) / 3.0;
        p.ghs = suggest_auto_ghs_with_target(st, profile.ghs_target_bg);
        p.ghs.enabled = true;
        apply_profile_to_ghs(profile, &mut p.ghs, Some(anchor));
    } else if p.ghs.enabled {
        apply_preset_ghs_profile(id, &mut p.ghs);
    }

    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::background::extract_background;
    use crate::dag::{DagPipelineCache, process_pipeline};
    use crate::denoise::denoise_wavelets;
    use crate::image::ImageMetadata;
    use crate::sample::{SampleTarget, generate_sample_target};
    use crate::stats::compute_stats;

    #[test]
    fn clean_start_produces_bit_identical_output_across_all_stages() {
        let rho = generate_sample_target(SampleTarget::RhoOphiuchi, 96, 64);
        let clean = build_preset_params(PresetId::CleanStart, None, true);
        assert!(clean.enabled_processing_steps().is_empty());

        for step in PipelineStep::ACTIVE_CURRENT {
            if step.is_processing_stage() {
                let out = process_pipeline(&rho, &clean, step);
                assert_eq!(out.r, rho.r, "step {} altered red when OFF", step.number());
                assert_eq!(out.g, rho.g, "step {} altered green when OFF", step.number());
                assert_eq!(out.b, rho.b, "step {} altered blue when OFF", step.number());
            }
        }
    }

    #[test]
    fn recommend_preset_classifies_lp_noisy_hdr_stretched_and_clean_frames() {
        // 1. Clean Rho Ophiuchi -> BalancedDeepSky
        let rho = generate_sample_target(SampleTarget::RhoOphiuchi, 128, 96);
        let rec_rho = recommend_preset(&rho, &compute_stats(&rho));
        assert_eq!(rec_rho.preset, PresetId::BalancedDeepSky, "rho rec: {:?}", rec_rho);

        // 2. Heavy side LP -> HeavyLightPollution
        let (w, h) = (160_u32, 112_u32);
        let n = (w * h) as usize;
        let mut r = vec![0.02_f32; n];
        let mut g = vec![0.02_f32; n];
        let mut b = vec![0.02_f32; n];
        for y in 0..h as usize {
            let yn = y as f32 / (h - 1) as f32;
            for x in 0..w as usize {
                let xn = x as f32 / (w - 1) as f32;
                let glow = (1.0 - xn).powi(2) * 0.28 + yn.powi(2) * 0.14;
                let dx = xn - 0.5;
                let dy = yn - 0.5;
                let neb = 0.16 * (-(dx * dx + dy * dy) / 0.025).exp();
                let i = y * w as usize + x;
                r[i] = (0.02 + glow + neb).clamp(0.0, 1.0);
                g[i] = (0.02 + glow * 0.70 + neb * 0.7).clamp(0.0, 1.0);
                b[i] = (0.02 + glow * 0.35 + neb * 0.9).clamp(0.0, 1.0);
            }
        }
        let lp_img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let rec_lp = recommend_preset(&lp_img, &compute_stats(&lp_img));
        assert_eq!(rec_lp.preset, PresetId::HeavyLightPollution, "lp rec: {:?}", rec_lp);

        // 3. Noisy flat frame -> NoisyShortExposure
        let mut noisy = AstroImage::from_planes(
            w,
            h,
            vec![0.03; n],
            vec![0.03; n],
            vec![0.03; n],
            ColorSpace::Linear,
            ImageMetadata::default(),
        )
        .unwrap();
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        for i in 0..n {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let n_l = ((seed >> 40) as f32 / (1_u32 << 24) as f32 - 0.5) * 0.06;
            noisy.r[i] = (noisy.r[i] + n_l).clamp(0.0, 1.0);
            noisy.g[i] = (noisy.g[i] - n_l * 0.7).clamp(0.0, 1.0);
            noisy.b[i] = (noisy.b[i] + n_l * 0.9).clamp(0.0, 1.0);
        }
        let rec_noisy = recommend_preset(&noisy, &compute_stats(&noisy));
        assert_eq!(rec_noisy.preset, PresetId::NoisyShortExposure, "noisy rec: {:?}", rec_noisy);

        // 4. Clipped bright core -> BrightCoreHdr
        let mut hdr = AstroImage::from_planes(
            w,
            h,
            vec![0.02; n],
            vec![0.02; n],
            vec![0.02; n],
            ColorSpace::Linear,
            ImageMetadata::default(),
        )
        .unwrap();
        for y in 0..h as usize {
            for x in 0..w as usize {
                let dx = x as f32 / (w - 1) as f32 - 0.5;
                let dy = y as f32 / (h - 1) as f32 - 0.5;
                if dx * dx + dy * dy < 0.01 {
                    let i = y * w as usize + x;
                    hdr.r[i] = 0.97;
                    hdr.g[i] = 0.97;
                    hdr.b[i] = 0.97;
                }
            }
        }
        let rec_hdr = recommend_preset(&hdr, &compute_stats(&hdr));
        assert_eq!(rec_hdr.preset, PresetId::BrightCoreHdr, "hdr rec: {:?}", rec_hdr);

        // 5. Non-linear photo -> PreStretchedPhoto
        let stretched = AstroImage::from_planes(
            64,
            64,
            vec![0.35; 4096],
            vec![0.35; 4096],
            vec![0.35; 4096],
            ColorSpace::NonLinear,
            ImageMetadata::default(),
        )
        .unwrap();
        let rec_st = recommend_preset(&stretched, &compute_stats(&stretched));
        assert_eq!(rec_st.preset, PresetId::PreStretchedPhoto, "stretched rec: {:?}", rec_st);
    }

    #[test]
    fn all_presets_produce_finite_unit_outputs_and_solve_intended_conditions() {
        let m31 = generate_sample_target(SampleTarget::AndromedaM31, 144, 96);
        let stats = compute_stats(&m31);
        for preset in PRESETS {
            let params = build_preset_params(preset.id, Some(&stats), preset.id != PresetId::PreStretchedPhoto);
            let mut dag = DagPipelineCache::new(m31.clone(), 1);
            dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);
            let out = dag.image_for_step_with_params(PipelineStep::FinalAdjustment, &params);
            for (&rv, (&gv, &bv)) in out.r.iter().zip(out.g.iter().zip(out.b.iter())) {
                assert!(rv.is_finite() && (0.0..=1.0).contains(&rv));
                assert!(gv.is_finite() && (0.0..=1.0).contains(&gv));
                assert!(bv.is_finite() && (0.0..=1.0).contains(&bv));
            }
        }

        let (w, h) = (160_u32, 112_u32);
        let n = (w * h) as usize;
        let mut r = vec![0.02_f32; n];
        let mut g = vec![0.02_f32; n];
        let mut b = vec![0.02_f32; n];
        for y in 0..h as usize {
            let yn = y as f32 / (h - 1) as f32;
            for x in 0..w as usize {
                let xn = x as f32 / (w - 1) as f32;
                let glow = (1.0 - xn).powi(2) * 0.28 + yn.powi(2) * 0.14;
                let dx = xn - 0.5;
                let dy = yn - 0.5;
                let neb = 0.18 * (-(dx * dx + dy * dy) / 0.03).exp();
                let i = y * w as usize + x;
                r[i] = (0.02 + glow + neb).clamp(0.0, 1.0);
                g[i] = (0.02 + glow * 0.70 + neb * 0.7).clamp(0.0, 1.0);
                b[i] = (0.02 + glow * 0.35 + neb * 0.9).clamp(0.0, 1.0);
            }
        }
        let lp_img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let lp_params = build_preset_params(PresetId::HeavyLightPollution, Some(&compute_stats(&lp_img)), true);
        let bg_res = extract_background(&lp_img, &lp_params.background);
        assert!(bg_res.gradient_after < bg_res.gradient_before * 0.25);

        let dn_params = build_preset_params(PresetId::NoisyShortExposure, None, true);
        let mut noisy_img = lp_img.clone();
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        for i in 0..noisy_img.pixel_count() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let n_l = ((seed >> 40) as f32 / (1_u32 << 24) as f32 - 0.5) * 0.05;
            noisy_img.r[i] = (noisy_img.r[i] + n_l).clamp(0.0, 1.0);
            noisy_img.g[i] = (noisy_img.g[i] - n_l * 0.7).clamp(0.0, 1.0);
            noisy_img.b[i] = (noisy_img.b[i] + n_l * 0.9).clamp(0.0, 1.0);
        }
        let noisy_res = denoise_wavelets(&noisy_img, &dn_params.denoise);
        assert!(noisy_res.noise_after < noisy_res.noise_before * 0.65);
    }
}
