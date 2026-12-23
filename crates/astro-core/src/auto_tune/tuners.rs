//! Profile-aware deterministic estimators for Steps 3–17 using continuous interpolation,
//! native-resolution patch noise estimation, and CIE L*a*b* chroma residual measurement.

use crate::background::pollution::build_pollution_mask;
use crate::background::{BackgroundConfig, BackgroundMode, PollutionMask, SurfaceModel};
use crate::chroma_cleanup::ChromaCleanupConfig;
use crate::color_cal::ColorCalConfig;
use crate::color_space::{rec709_luma, rgb_to_hsl};
use crate::deconvolution::DeconvolutionConfig;
use crate::denoise::DenoiseConfig;
use crate::final_adjust::{FinalAdjustConfig, SplineCurve};
use crate::ghs::{GhsConfig, suggest_auto_ghs_with_target};
use crate::image::{AstroImage, ColorSpace};
use crate::linear_crop::{LinearCropConfig, detect_black_borders};
use crate::local_contrast::LocalContrastConfig;
use crate::presets::{
    AutoCurveStyle, PresetProfile, apply_profile_to_ghs_with_noise, is_likely_pre_stretched,
};
use crate::scnr::{ScnrChannel, ScnrConfig, ScnrMethod};
use crate::star_correction::{StarCorrectionConfig, measure_star_psf};
use crate::star_recompose::StarRecomposeConfig;
use crate::star_removal::StarRemovalConfig;
use crate::stats::{compute_stats, median_in_place};
use crate::stf::StfConfig;
use crate::vibrance::VibranceConfig;

use super::{measure_effective_patch_noise, measure_lab_chroma_noise, measure_patch_noise};

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

#[inline]
fn ramp(x: f32, lo: f32, hi: f32) -> f32 {
    ((x - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0)
}

pub fn auto_stf_with_profile(img: &AstroImage, _profile: PresetProfile) -> (StfConfig, String) {
    let st = compute_stats(img);
    let r = st.channels[0].median;
    let g = st.channels[1].median;
    let b = st.channels[2].median;
    let avg = (r + g + b) / 3.0;
    let spread = r.max(g).max(b) - r.min(g).min(b);
    let is_linear = !is_likely_pre_stretched(img, &st);
    let linked = spread <= (avg * 0.12).max(0.006);
    let cfg = StfConfig {
        enabled: is_linear,
        linked,
        target_background: 0.24,
        shadows_clipping: -2.8,
    };
    let msg = if !is_linear {
        "Photo already stretched — Auto-STF set OFF.".to_owned()
    } else if linked {
        "Channels balanced — Auto-STF ON (Linked RGB).".to_owned()
    } else {
        "Sky cast detected — Auto-STF ON (Unlinked RGB).".to_owned()
    };
    (cfg, msg)
}

pub fn auto_stf(img: &AstroImage) -> (StfConfig, String) {
    auto_stf_with_profile(img, PresetProfile::NEUTRAL)
}

pub fn auto_linear_crop(img: &AstroImage) -> (LinearCropConfig, String) {
    let det = detect_black_borders(img);
    if det.enabled {
        let lp = (det.left * 100.0).round();
        let tp = (det.top * 100.0).round();
        let rp = ((1.0 - det.right) * 100.0).round();
        let bp = ((1.0 - det.bottom) * 100.0).round();
        (
            det,
            format!("Trimmed dark borders (L {lp:.0}% T {tp:.0}% R {rp:.0}% B {bp:.0}%)."),
        )
    } else {
        (
            det,
            "Borders already clean — no linear border trim needed.".to_owned(),
        )
    }
}

pub fn auto_background_with_profile(
    img: &AstroImage,
    profile: PresetProfile,
    cfg: &mut BackgroundConfig,
) -> String {
    let w = img.width as usize;
    let h = img.height as usize;
    if w < 4 || h < 4 {
        cfg.enabled = true;
        cfg.mode = if profile.bg_force_subtraction || img.color_space == ColorSpace::NonLinear {
            BackgroundMode::Subtraction
        } else if profile.bg_prefer_vignette {
            BackgroundMode::VignetteAndGlow
        } else {
            BackgroundMode::Subtraction
        };
        cfg.model_kind = SurfaceModel::RbfThinPlate;
        cfg.edge_boost = true;
        cfg.center_protect = profile.bg_center_protect;
        cfg.tolerance_sigma = profile.bg_tolerance_sigma;
        cfg.shadow_headroom = profile.bg_shadow_headroom;
        cfg.smoothing = profile.bg_smoothing.clamp(0.18, 0.55);
        return "Auto BG: image too small for gradient sampling; using baseline RBF.".to_owned();
    }

    let mask = build_pollution_mask(img, profile.bg_center_protect);
    let w_norm = (w - 1).max(1) as f32;
    let h_norm = (h - 1).max(1) as f32;

    let sample_median = |x0: usize, y0: usize, x1: usize, y1: usize, skip_protected: bool| -> f32 {
        let mut vals = Vec::with_capacity(64);
        let mut fallback = Vec::with_capacity(64);
        let sx = ((x1 - x0) / 8).max(1);
        let sy = ((y1 - y0) / 8).max(1);
        for y in (y0..y1).step_by(sy) {
            let ny = y as f32 / h_norm;
            for x in (x0..x1).step_by(sx) {
                let i = y * w + x;
                let lum = rec709_luma([img.r[i], img.g[i], img.b[i]]);
                fallback.push(lum);
                if !skip_protected || mask.sample_protected(x as f32 / w_norm, ny) < 0.45 {
                    vals.push(lum);
                }
            }
        }
        let chosen = if vals.len() >= 4 { &mut vals } else { &mut fallback };
        median_in_place(chosen)
    };
    let cw = (w / 6).max(2).min(w);
    let ch = (h / 6).max(2).min(h);
    let corners = [
        sample_median(0, 0, cw, ch, false),
        sample_median(w - cw, 0, w, ch, false),
        sample_median(0, h - ch, cw, h, false),
        sample_median(w - cw, h - ch, w, h, false),
    ];
    let corner_avg = corners.iter().sum::<f32>() / 4.0;
    let center_sky = sample_median(w / 4, h / 4, (w * 3) / 4, (h * 3) / 4, true);
    let corner_spread = corners.iter().copied().fold(0.0_f32, f32::max)
        - corners.iter().copied().fold(f32::INFINITY, f32::min);
    let has_vignetting = center_sky - corner_avg > (center_sky * 0.08).max(0.008)
        && corner_spread < (center_sky - corner_avg) * 1.4;

    cfg.enabled = true;
    cfg.mode = if profile.bg_force_subtraction || img.color_space == ColorSpace::NonLinear {
        BackgroundMode::Subtraction
    } else if profile.bg_prefer_vignette || has_vignetting || mask.max_score > 0.35 {
        BackgroundMode::VignetteAndGlow
    } else {
        BackgroundMode::Subtraction
    };
    cfg.model_kind = SurfaceModel::RbfThinPlate;
    cfg.edge_boost = true;
    cfg.center_protect = profile.bg_center_protect;
    cfg.tolerance_sigma = profile.bg_tolerance_sigma;
    cfg.shadow_headroom = profile.bg_shadow_headroom;
    cfg.grid_cols = if profile.bg_dense_grid || mask.max_score > 0.35 {
        10
    } else {
        8
    };
    cfg.grid_rows = if profile.bg_dense_grid || mask.max_score > 0.35 {
        8
    } else {
        6
    };
    cfg.smoothing = if mask.max_score > 0.35 {
        (profile.bg_smoothing * 0.90).clamp(0.15, 0.55)
    } else {
        profile.bg_smoothing.clamp(0.18, 0.55)
    };

    format!(
        "Auto BG: {} + RBF (pollution peak {:.0}%).",
        cfg.mode.label(),
        mask.max_score * 100.0
    )
}

pub fn auto_background(img: &AstroImage, cfg: &mut BackgroundConfig) -> String {
    auto_background_with_profile(img, PresetProfile::NEUTRAL, cfg)
}

pub fn auto_star_correction_with_profile(
    img: &AstroImage,
    profile: PresetProfile,
) -> (StarCorrectionConfig, String) {
    let (stars_detected, raw_fwhm, raw_elong) = measure_star_psf(img, 5.5);
    let elong = raw_elong.clamp(1.0, 2.5);
    let fwhm = raw_fwhm.clamp(1.5, 8.0);
    let cfg = StarCorrectionConfig {
        enabled: true,
        threshold_sigma: if stars_detected < 12 { 4.2 } else { 6.0 },
        psf_radius: (fwhm * 0.45).clamp(1.0, 2.6),
        strength: profile.star_corr_strength,
        iterations: 5,
        elongation_fix: ((elong - 1.05) * 1.6).clamp(0.0, 0.85),
        star_reduction: profile.star_corr_reduction,
    };
    (
        cfg,
        format!(
            "Auto Star PSF: {stars_detected} stars, FWHM {fwhm:.2}px, elong {elong:.2}."
        ),
    )
}

pub fn auto_star_correction(img: &AstroImage) -> (StarCorrectionConfig, String) {
    auto_star_correction_with_profile(img, PresetProfile::NEUTRAL)
}

pub fn auto_color_cal_with_profile(
    img: &AstroImage,
    _profile: PresetProfile,
) -> (ColorCalConfig, String) {
    let count_stars = |sigma: f32| -> usize {
        crate::star_correction::detect_stars_for_photometry(img, sigma, 0.90, 256)
            .0
            .len()
    };
    let sigma = if count_stars(4.5) >= 12 {
        4.5
    } else if count_stars(3.2) >= 6 {
        3.2
    } else {
        2.4
    };
    (
        ColorCalConfig {
            enabled: true,
            neutralize_background: true,
            white_balance_stars: true,
            white_ref_sigma: sigma,
            saturation_ceiling: 0.90,
            manual_gains: [1.0, 1.0, 1.0],
            bg_roi: None,
        },
        format!("Auto Color Cal: threshold {sigma:.1}σ neutral sky + stars."),
    )
}

pub fn auto_color_cal(img: &AstroImage) -> (ColorCalConfig, String) {
    auto_color_cal_with_profile(img, PresetProfile::NEUTRAL)
}

pub fn auto_star_removal_with_profile(
    img: &AstroImage,
    profile: PresetProfile,
    cfg: &mut StarRemovalConfig,
) -> String {
    let (l_sig, c_sig) = measure_effective_patch_noise(img);
    let noise_t = ramp(l_sig.max(c_sig), 0.005, 0.022);
    cfg.enabled = true;
    cfg.sensitivity =
        (lerp(2.9, 4.1, noise_t) + profile.star_rem_sensitivity_bias).clamp(2.2, 5.5);
    cfg.star_radius = (5 + profile.star_rem_radius_delta).clamp(2, 10) as u32;
    cfg.halo_suppression = (lerp(0.42, 0.60, noise_t) + profile.star_rem_halo_bias).clamp(0.15, 0.90);
    format!(
        "Auto Star Removal: {:.1}σ sensitivity, {}px core mask.",
        cfg.sensitivity, cfg.star_radius
    )
}

pub fn auto_star_removal(img: &AstroImage, cfg: &mut StarRemovalConfig) -> String {
    auto_star_removal_with_profile(img, PresetProfile::NEUTRAL, cfg)
}

pub fn auto_deconvolution_with_profile(
    img: &AstroImage,
    profile: PresetProfile,
    cfg: &mut DeconvolutionConfig,
) -> String {
    let (l_sig, _) = measure_effective_patch_noise(img);
    let clean_t = 1.0 - ramp(l_sig, 0.004, 0.020);
    let scale = profile.deconv_scale.clamp(0.5, 1.25);
    let (stars, fwhm, _) = measure_star_psf(img, 5.5);
    let psf_sigma = if stars >= 3 && fwhm > 0.5 {
        (fwhm / 2.3548).clamp(0.65, 2.8)
    } else {
        1.4
    };

    cfg.enabled = true;
    cfg.auto_psf = true;
    cfg.luminance_only = true;
    cfg.psf_sigma = psf_sigma;
    let mut iterations = lerp(3.0, 10.0, clean_t).round().clamp(2.0, 14.0) as u32;
    let mut amount = (lerp(0.35, 0.72, clean_t) * scale).clamp(0.20, 0.85);
    if stars >= 3 && fwhm > 0.5 && fwhm < 2.2 {
        amount *= ramp(fwhm, 1.2, 2.4).max(0.35);
        if fwhm < 2.0 {
            iterations = iterations.min(5);
        }
    }
    cfg.iterations = iterations;
    cfg.dering_threshold = lerp(4.0, 2.8, clean_t);
    cfg.regularization = lerp(0.32, 0.14, clean_t);
    cfg.amount = amount;
    format!(
        "Auto Deconv: PSF {psf_sigma:.2}px, {} iters, dering {:.1}σ, blend {:.0}%.",
        cfg.iterations,
        cfg.dering_threshold,
        cfg.amount * 100.0
    )
}

pub fn auto_deconvolution(img: &AstroImage, cfg: &mut DeconvolutionConfig) -> String {
    auto_deconvolution_with_profile(img, PresetProfile::NEUTRAL, cfg)
}

pub fn auto_denoise_with_profile(
    img: &AstroImage,
    mask: Option<&PollutionMask>,
    profile: PresetProfile,
    cfg: &mut DenoiseConfig,
) -> String {
    let (l_sig, c_sig) = measure_effective_patch_noise(img);
    let st = compute_stats(img);
    let avg_med =
        (st.channels[0].median + st.channels[1].median + st.channels[2].median) / 3.0;
    let rel_l = l_sig / avg_med.max(1e-4);
    let poll = mask.map(|m| m.max_score).unwrap_or(0.0);
    let l_t = ramp(l_sig, 0.003, 0.020);
    let l_eff = l_t.max(ramp(rel_l, 0.05, 0.25) * 0.85);
    let c_t = ramp(c_sig, 0.003, 0.018);
    let p_t = ramp(poll, 0.12, 0.70);

    cfg.enabled = true;
    cfg.strength = lerp(0.36, 0.72, l_eff.max(c_t).max(p_t * 0.55)).clamp(0.25, 0.78);
    cfg.luma_strength = (lerp(0.30, 0.74, l_eff) * profile.denoise_luma_scale).clamp(0.15, 0.92);
    cfg.chroma_strength =
        (lerp(0.70, 1.25, c_t.max(p_t * 0.85)) * profile.denoise_chroma_scale).clamp(0.45, 1.48);
    cfg.chroma_scales = if c_sig > 0.011 || poll > 0.30 {
        6
    } else {
        profile.denoise_min_scales
    }
    .max(profile.denoise_min_scales)
    .clamp(4, 6);
    cfg.shadow_boost =
        (lerp(0.28, 0.72, l_eff.max(c_t).max(p_t * 0.70)) + profile.denoise_shadow_bias)
            .clamp(0.15, 0.95);
    cfg.pollution_boost =
        (lerp(0.25, 0.80, p_t) + profile.denoise_pollution_bias).clamp(0.10, 0.98);
    cfg.detail_preserve = profile.denoise_detail_preserve;

    format!(
        "Auto Linear NR: {}-scale chroma, luma {:.2}, chroma {:.2}.",
        cfg.chroma_scales, cfg.luma_strength, cfg.chroma_strength
    )
}

pub fn auto_denoise(
    img: &AstroImage,
    mask: Option<&PollutionMask>,
    cfg: &mut DenoiseConfig,
) -> String {
    auto_denoise_with_profile(img, mask, PresetProfile::NEUTRAL, cfg)
}

pub fn auto_ghs_with_profile(
    img: &AstroImage,
    mask: Option<&PollutionMask>,
    profile: PresetProfile,
) -> (GhsConfig, String) {
    let st = compute_stats(img);
    let avg_med =
        (st.channels[0].median + st.channels[1].median + st.channels[2].median) / 3.0;
    let poll = mask.map(|m| m.max_score).unwrap_or(0.0);

    if is_likely_pre_stretched(img, &st) {
        let rolloff = (poll * 0.45).max(profile.ghs_min_pollution_rolloff).clamp(0.0, 0.75);
        let cfg = GhsConfig {
            enabled: true,
            stretch_factor: 0.75,
            local_intensity: 0.60,
            symmetry_point: avg_med.clamp(0.10, 0.60),
            shadow_protection: 0.0,
            highlight_protection: 0.94,
            black_point: 0.0,
            color_blend: profile.ghs_color_blend,
            pollution_rolloff: rolloff,
        };
        return (
            cfg,
            "Auto GHS: gentle pre-stretched contrast curve.".to_owned(),
        );
    }

    let mut cfg = suggest_auto_ghs_with_target(&st, profile.ghs_target_bg);
    let stride = (img.pixel_count() / 64_000).max(1);
    let bright_hits = (0..img.pixel_count())
        .step_by(stride)
        .filter(|&i| img.r[i].max(img.g[i]).max(img.b[i]) > 0.65)
        .count();
    let sample_n = (img.pixel_count() / stride).max(1);
    let bright_frac = bright_hits as f32 / sample_n as f32;
    if bright_frac > 0.012 {
        let target_hp = lerp(0.84, 0.68, ramp(bright_frac, 0.012, 0.08));
        cfg.highlight_protection = cfg
            .highlight_protection
            .min(target_hp)
            .max(cfg.symmetry_point + 0.02);
    }
    let measured_rolloff = if poll > 0.30 {
        (poll * 0.68).clamp(0.20, 0.55)
    } else {
        0.0
    };
    cfg.pollution_rolloff = measured_rolloff.max(profile.ghs_min_pollution_rolloff);
    let l_sig_px = measure_patch_noise(img).0 / 0.890_796;
    let sigma_for_cap = l_sig_px.min(avg_med * 0.35);
    apply_profile_to_ghs_with_noise(profile, &mut cfg, Some(avg_med), Some(sigma_for_cap));

    (
        cfg,
        format!(
            "Auto GHS: D={:.2}, SP={:.4} → bg {:.0}%, Edge Roll-off {:.0}%.",
            cfg.stretch_factor,
            cfg.symmetry_point,
            profile.ghs_target_bg * 100.0,
            cfg.pollution_rolloff * 100.0
        ),
    )
}

pub fn auto_ghs(img: &AstroImage, mask: Option<&PollutionMask>) -> (GhsConfig, String) {
    auto_ghs_with_profile(img, mask, PresetProfile::NEUTRAL)
}

pub fn auto_chroma_cleanup_with_profile(
    img: &AstroImage,
    mask: Option<&PollutionMask>,
    profile: PresetProfile,
    cfg: &mut ChromaCleanupConfig,
) -> String {
    let lab_c = measure_lab_chroma_noise(img);
    let poll = mask.map(|m| m.max_score).unwrap_or(0.0);
    let c_t = ramp(lab_c, 0.6, 4.5);
    let p_t = ramp(poll, 0.15, 0.70);

    cfg.enabled = true;
    cfg.strength = (lerp(0.48, 0.86, c_t.max(p_t * 0.85)) * profile.chroma_strength_scale)
        .clamp(0.30, 0.96);
    cfg.scales = if c_t > 0.55 || poll > 0.32 {
        6
    } else {
        profile.chroma_min_scales
    }
    .max(profile.chroma_min_scales)
    .clamp(4, 6);
    cfg.shadow_focus =
        (lerp(0.48, 0.80, c_t.max(p_t)) + profile.chroma_shadow_bias).clamp(0.20, 0.95);
    cfg.pollution_boost =
        (lerp(0.30, 0.82, p_t) + profile.chroma_pollution_bias).clamp(0.15, 0.98);
    cfg.protect_bright = 0.55;
    cfg.luma_denoise = lerp(
        0.22,
        0.55,
        ramp(measure_patch_noise(img).0, 0.006, 0.035).max(p_t * 0.6),
    );

    format!(
        "Auto Chroma NR: {}-scale CIELAB a*/b*, strength {:.2} (blotch {:.2}).",
        cfg.scales, cfg.strength, lab_c
    )
}

pub fn auto_chroma_cleanup(
    img: &AstroImage,
    mask: Option<&PollutionMask>,
    cfg: &mut ChromaCleanupConfig,
) -> String {
    auto_chroma_cleanup_with_profile(img, mask, PresetProfile::NEUTRAL, cfg)
}

pub fn auto_local_contrast_with_profile(
    img: &AstroImage,
    stars_removed: bool,
    profile: PresetProfile,
) -> (LocalContrastConfig, String) {
    let st = compute_stats(img);
    let avg_mad = (st.channels[0].mad + st.channels[1].mad + st.channels[2].mad) / 3.0;
    let flat_t = 1.0 - ramp(avg_mad, 0.015, 0.055);
    let amount = (lerp(0.28, 0.48, flat_t) * profile.lc_amount_scale).clamp(0.18, 0.68);
    let limit = (lerp(1.9, 2.5, flat_t) + profile.lc_limit_bias).clamp(1.4, 3.4);
    let cfg = LocalContrastConfig {
        enabled: true,
        kernel_radius: 96,
        contrast_limit: limit,
        amount,
        multi_scale: true,
        protect_stars: !stars_removed,
        wavelet_detail: 0.30,
    };
    (
        cfg,
        format!("Auto CLAHE: limit {limit:.1}, amount {:.0}%.", amount * 100.0),
    )
}

pub fn auto_local_contrast(
    img: &AstroImage,
    stars_removed: bool,
) -> (LocalContrastConfig, String) {
    auto_local_contrast_with_profile(img, stars_removed, PresetProfile::NEUTRAL)
}

pub fn auto_star_recompose_with_profile(
    stars_only: &AstroImage,
    profile: PresetProfile,
    cfg: &mut StarRecomposeConfig,
) -> String {
    let n = stars_only.pixel_count();
    let peak = if n > 0 {
        let stride = (n / 16_384).max(1);
        let mut peaks: Vec<f32> = (0..n)
            .step_by(stride)
            .map(|i| stars_only.r[i].max(stars_only.g[i]).max(stars_only.b[i]))
            .collect();
        let idx = ((peaks.len() * 199) / 200).min(peaks.len().saturating_sub(1));
        let (_, val, _) = peaks.select_nth_unstable_by(idx, f32::total_cmp);
        *val
    } else {
        0.0
    };
    let base_stretch = lerp(3.8, 2.4, ramp(peak, 0.35, 0.90));
    cfg.enabled = true;
    cfg.star_stretch = (base_stretch * profile.recompose_stretch_scale).clamp(1.2, 6.0);
    cfg.star_saturation = 0.28;
    cfg.star_size_reduction = profile.recompose_size_reduction;
    cfg.opacity = profile.recompose_opacity;
    format!(
        "Auto Recombine: Arcsinh {:.1}x, reduce {:.0}%.",
        cfg.star_stretch,
        cfg.star_size_reduction * 100.0
    )
}

pub fn auto_star_recompose(stars_only: &AstroImage, cfg: &mut StarRecomposeConfig) -> String {
    auto_star_recompose_with_profile(stars_only, PresetProfile::NEUTRAL, cfg)
}

pub fn auto_scnr_with_profile(img: &AstroImage, profile: PresetProfile) -> (ScnrConfig, String) {
    let mut rs = Vec::with_capacity(4096);
    let mut gs = Vec::with_capacity(4096);
    let mut bs = Vec::with_capacity(4096);
    let stride = (img.pixel_count() / 4096).max(1);
    for i in (0..img.pixel_count()).step_by(stride) {
        let l = rec709_luma([img.r[i], img.g[i], img.b[i]]);
        if l < 0.45 {
            rs.push(img.r[i]);
            gs.push(img.g[i]);
            bs.push(img.b[i]);
        }
    }
    let st = compute_stats(img);
    let (mr, mg, mb) = if rs.len() >= 32 {
        (
            median_in_place(&mut rs),
            median_in_place(&mut gs),
            median_in_place(&mut bs),
        )
    } else {
        (
            st.channels[0].median,
            st.channels[1].median,
            st.channels[2].median,
        )
    };
    let rb = 0.5 * (mr + mb);
    let avg_med = (mr + mg + mb) / 3.0;
    let is_linear = img.color_space == ColorSpace::Linear;
    let mag_thresh = if is_linear {
        (avg_med * 0.04).clamp(0.001, 0.007)
    } else {
        0.007
    };
    let green_thresh = if is_linear {
        (avg_med * 0.025).clamp(0.0008, 0.003)
    } else {
        0.003
    };
    let green_ex = mg - rb;
    let magenta_ex = rb - mg;

    if magenta_ex > green_ex && magenta_ex > mag_thresh {
        let amt = ((0.45 + magenta_ex * 4.5) * profile.scnr_amount_scale).clamp(0.40, 0.90);
        let sh = (0.42 + profile.scnr_shadow_bias).clamp(0.20, 0.85);
        (
            ScnrConfig {
                enabled: true,
                channel: ScnrChannel::Magenta,
                method: ScnrMethod::AverageNeutral,
                amount: amt,
                preserve_lightness: true,
                shadow_only: sh,
            },
            format!("Auto Cast Cleanup: Magenta detected ({:.0}%).", amt * 100.0),
        )
    } else if green_ex > green_thresh {
        let amt = ((0.52 + green_ex * 5.0) * profile.scnr_amount_scale).clamp(0.45, 0.90);
        let sh = (0.35 + profile.scnr_shadow_bias).clamp(0.18, 0.85);
        (
            ScnrConfig {
                enabled: true,
                channel: ScnrChannel::Green,
                method: ScnrMethod::AverageNeutral,
                amount: amt,
                preserve_lightness: true,
                shadow_only: sh,
            },
            format!("Auto Cast Cleanup: Green SCNR ({:.0}%).", amt * 100.0),
        )
    } else {
        let amt = (0.18 * profile.scnr_amount_scale).clamp(0.10, 0.30);
        let sh = (0.55 + profile.scnr_shadow_bias).clamp(0.35, 0.85);
        (
            ScnrConfig {
                enabled: true,
                channel: ScnrChannel::Green,
                method: ScnrMethod::AverageNeutral,
                amount: amt,
                preserve_lightness: true,
                shadow_only: sh,
            },
            format!("Auto Cast Cleanup: Sky balanced — light protective Green ({:.0}%).", amt * 100.0),
        )
    }
}

pub fn auto_scnr(img: &AstroImage) -> (ScnrConfig, String) {
    auto_scnr_with_profile(img, PresetProfile::NEUTRAL)
}

pub fn auto_vibrance_with_profile(
    img: &AstroImage,
    mask: Option<&PollutionMask>,
    profile: PresetProfile,
) -> (VibranceConfig, String) {
    let stride = (img.pixel_count() / 24_000).max(1);
    let lum_thresh = if img.color_space == ColorSpace::Linear {
        let st = compute_stats(img);
        let avg_med =
            (st.channels[0].median + st.channels[1].median + st.channels[2].median) / 3.0;
        let avg_mad = (st.channels[0].mad + st.channels[1].mad + st.channels[2].mad) / 3.0;
        (avg_med + 2.0 * avg_mad).clamp(1e-4, 0.25)
    } else {
        0.14
    };
    let mut sum_s = 0.0_f32;
    let mut cnt = 0_usize;
    let mut all_s = 0.0_f32;
    let mut all_cnt = 0_usize;
    for i in (0..img.pixel_count()).step_by(stride) {
        let px = [img.r[i], img.g[i], img.b[i]];
        let sat = rgb_to_hsl(px)[1];
        all_s += sat;
        all_cnt += 1;
        if rec709_luma(px) > lum_thresh {
            sum_s += sat;
            cnt += 1;
        }
    }
    let mean_s = if cnt >= 16 {
        sum_s / cnt as f32
    } else {
        all_s / all_cnt.max(1) as f32
    };
    let vib = (0.28 - mean_s * 0.25 + profile.vibrance_bias).clamp(0.08, 0.36);
    let poll = mask.map(|m| m.max_score).unwrap_or(0.0);
    let guard = (0.42 + poll * 0.55).max(profile.pollution_guard_min).clamp(0.35, 0.92);
    (
        VibranceConfig {
            enabled: true,
            vibrance: vib,
            saturation: 0.02,
            cool_boost: profile.cool_boost,
            warm_boost: profile.warm_boost,
            protect_shadows: true,
            pollution_guard: guard,
        },
        format!(
            "Auto Vibrance: +{:.0}% (pollution guard {:.0}%).",
            vib * 100.0,
            guard * 100.0
        ),
    )
}

pub fn auto_vibrance(img: &AstroImage, mask: Option<&PollutionMask>) -> (VibranceConfig, String) {
    auto_vibrance_with_profile(img, mask, PresetProfile::NEUTRAL)
}

pub fn auto_final_adjust_with_profile(
    img: &AstroImage,
    profile: PresetProfile,
    cfg: &mut FinalAdjustConfig,
) -> String {
    let stride = (img.pixel_count() / 32_768).max(1);
    let mut lums: Vec<f32> = (0..img.pixel_count())
        .step_by(stride)
        .map(|i| rec709_luma([img.r[i], img.g[i], img.b[i]]))
        .collect();
    lums.sort_by(f32::total_cmp);
    let p02 = lums[(lums.len() / 50).min(lums.len().saturating_sub(1))];
    let p95 = lums[((lums.len() * 95) / 100).min(lums.len().saturating_sub(1))];
    let p99 = lums[((lums.len() * 99) / 100).min(lums.len().saturating_sub(1))];

    let black_clip = if p02 <= 0.045 {
        0.0
    } else {
        ((p02 - 0.035) * 0.55 * profile.final_black_clip_scale).clamp(0.0, 0.06)
    };
    let curve_style = if profile.final_curve == AutoCurveStyle::GentleS && (p95 - p02) > 0.72 {
        AutoCurveStyle::Subtle
    } else {
        profile.final_curve
    };

    cfg.enabled = true;
    cfg.black_clip = black_clip;
    cfg.white_clip = if img.color_space == ColorSpace::Linear {
        1.0
    } else {
        p99.clamp(0.975, 1.0)
    };
    cfg.gamma = 1.0;
    cfg.master_curve = curve_style.to_spline();
    cfg.red_curve = SplineCurve::identity();
    cfg.green_curve = SplineCurve::identity();
    cfg.blue_curve = SplineCurve::identity();

    format!(
        "Auto Final: black clip {:.3}, {} curve.",
        cfg.black_clip,
        match curve_style {
            AutoCurveStyle::Subtle => "subtle",
            AutoCurveStyle::GentleS => "gentle S",
            AutoCurveStyle::HdrProtect => "HDR core",
            AutoCurveStyle::PreStretchedPolish => "polished S",
        }
    )
}

pub fn auto_final_adjust(img: &AstroImage, cfg: &mut FinalAdjustConfig) -> String {
    auto_final_adjust_with_profile(img, PresetProfile::NEUTRAL, cfg)
}
