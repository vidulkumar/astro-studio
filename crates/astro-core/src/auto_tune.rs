//! Deterministic, non-AI per-step Auto tuners driven purely by image statistics and masks.

use crate::background::pollution::build_pollution_mask;
use crate::background::{BackgroundConfig, BackgroundMode, PollutionMask, SurfaceModel};
use crate::chroma_cleanup::ChromaCleanupConfig;
use crate::color_cal::ColorCalConfig;
use crate::color_space::{rec709_luma, rgb_to_hsl};
use crate::deconvolution::DeconvolutionConfig;
use crate::denoise::{DenoiseConfig, detail_scale0};
use crate::final_adjust::{FinalAdjustConfig, SplineCurve};
use crate::ghs::{GhsConfig, suggest_auto_ghs};
use crate::image::{AstroImage, ColorSpace};
use crate::linear_crop::{LinearCropConfig, detect_black_borders};
use crate::local_contrast::LocalContrastConfig;
use crate::params::PipelineParams;
use crate::pipeline::PipelineStep;
use crate::scnr::{ScnrChannel, ScnrConfig, ScnrMethod};
use crate::star_correction::{StarCorrectionConfig, correct_stars};
use crate::star_recompose::StarRecomposeConfig;
use crate::star_removal::StarRemovalConfig;
use crate::stats::{compute_stats, median_in_place, strided_mad};
use crate::stf::StfConfig;
use crate::vibrance::VibranceConfig;

/// Computes optimal settings for `step` using its upstream image (and optional Stars-Only / PollutionMask),
/// updates ONLY that step inside `params`, enables it (unless Step 04 finds no borders), and returns a summary.
pub fn auto_tune_step(
    step: PipelineStep,
    upstream: &AstroImage,
    stars_only: Option<&AstroImage>,
    pollution_mask: Option<&PollutionMask>,
    params: &mut PipelineParams,
) -> String {
    match step {
        PipelineStep::SingleExposure | PipelineStep::Stacking => {
            "Inspection stage — no auto adjustments needed.".to_owned()
        }
        PipelineStep::AutoStretch => {
            let (cfg, msg) = auto_stf(upstream);
            params.stf = cfg;
            msg
        }
        PipelineStep::LinearCrop => {
            let (cfg, msg) = auto_linear_crop(upstream);
            params.linear_crop = cfg;
            msg
        }
        PipelineStep::BackgroundExtraction => {
            let mut base = params.background.clone();
            let msg = auto_background(upstream, &mut base);
            params.background = base;
            msg
        }
        PipelineStep::StarCorrection => {
            let (cfg, msg) = auto_star_correction(upstream);
            params.star_correction = cfg;
            msg
        }
        PipelineStep::ColourCalibration => {
            let (cfg, msg) = auto_color_cal(upstream);
            params.color_cal = cfg;
            msg
        }
        PipelineStep::StarRemoval => {
            let mut base = params.star_removal.clone();
            let msg = auto_star_removal(upstream, &mut base);
            params.star_removal = base;
            msg
        }
        PipelineStep::Deconvolution => {
            let mut base = params.deconvolution.clone();
            let msg = auto_deconvolution(upstream, &mut base);
            params.deconvolution = base;
            msg
        }
        PipelineStep::Denoise => {
            let mut base = params.denoise.clone();
            let msg = auto_denoise(upstream, pollution_mask, &mut base);
            params.denoise = base;
            msg
        }
        PipelineStep::StretchGhs => {
            let (cfg, msg) = auto_ghs(upstream, pollution_mask);
            params.ghs = cfg;
            msg
        }
        PipelineStep::ChromaCleanup => {
            let mut base = params.chroma_cleanup.clone();
            let msg = auto_chroma_cleanup(upstream, pollution_mask, &mut base);
            params.chroma_cleanup = base;
            msg
        }
        PipelineStep::LocalContrast => {
            let (cfg, msg) = auto_local_contrast(upstream, params.star_removal.enabled);
            params.local_contrast = cfg;
            msg
        }
        PipelineStep::StarRecomposition => {
            let mut base = params.star_recompose.clone();
            let msg = auto_star_recompose(stars_only.unwrap_or(upstream), &mut base);
            params.star_recompose = base;
            msg
        }
        PipelineStep::ColourNeutralization => {
            let (cfg, msg) = auto_scnr(upstream);
            params.scnr = cfg;
            msg
        }
        PipelineStep::Vibrance => {
            let (cfg, msg) = auto_vibrance(upstream, pollution_mask);
            params.vibrance = cfg;
            msg
        }
        PipelineStep::FinalAdjustment => {
            let mut base = params.final_adjust.clone();
            let msg = auto_final_adjust(upstream, &mut base);
            params.final_adjust = base;
            msg
        }
    }
}

pub fn auto_stf(img: &AstroImage) -> (StfConfig, String) {
    let st = compute_stats(img);
    let r = st.channels[0].median;
    let g = st.channels[1].median;
    let b = st.channels[2].median;
    let avg = (r + g + b) / 3.0;
    let spread = r.max(g).max(b) - r.min(g).min(b);
    let is_linear = img.color_space == ColorSpace::Linear && avg < 0.16;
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

pub fn auto_background(img: &AstroImage, cfg: &mut BackgroundConfig) -> String {
    let mask = build_pollution_mask(img, 0.22);
    let w = img.width as usize;
    let h = img.height as usize;

    // Sample corner vs inner quartiles to separate vignetting from linear sky ramps.
    let corner_val = |x0: usize, y0: usize, x1: usize, y1: usize| -> f32 {
        let mut vals = Vec::with_capacity(64);
        let sx = ((x1 - x0) / 8).max(1);
        let sy = ((y1 - y0) / 8).max(1);
        for y in (y0..y1).step_by(sy) {
            for x in (x0..x1).step_by(sx) {
                let i = y * w + x;
                vals.push(rec709_luma([img.r[i], img.g[i], img.b[i]]));
            }
        }
        median_in_place(&mut vals)
    };
    let cw = (w / 6).max(2);
    let ch = (h / 6).max(2);
    let corners = [
        corner_val(0, 0, cw, ch),
        corner_val(w - cw, 0, w, ch),
        corner_val(0, h - ch, cw, h),
        corner_val(w - cw, h - ch, w, h),
    ];
    let corner_avg = corners.iter().sum::<f32>() / 4.0;
    let center_sky = corner_val(w / 4, h / 4, (w * 3) / 4, (h * 3) / 4);
    let corner_spread = corners.iter().copied().fold(0.0_f32, f32::max)
        - corners.iter().copied().fold(f32::INFINITY, f32::min);
    let has_vignetting = center_sky - corner_avg > (center_sky * 0.08).max(0.008)
        && corner_spread < (center_sky - corner_avg) * 1.4;

    cfg.enabled = true;
    cfg.mode = if has_vignetting || mask.max_score > 0.35 {
        BackgroundMode::VignetteAndGlow
    } else {
        BackgroundMode::Subtraction
    };
    cfg.model_kind = SurfaceModel::RbfThinPlate;
    cfg.edge_boost = true;
    cfg.center_protect = if mask.max_score > 0.25 { 0.22 } else { 0.14 };
    cfg.grid_cols = if mask.max_score > 0.35 { 10 } else { 8 };
    cfg.grid_rows = if mask.max_score > 0.35 { 8 } else { 6 };
    cfg.smoothing = if mask.max_score > 0.35 { 0.22 } else { 0.30 };

    format!(
        "Auto BG: {} + RBF (pollution peak {:.0}%).",
        cfg.mode.label(),
        mask.max_score * 100.0
    )
}

pub fn auto_star_correction(img: &AstroImage) -> (StarCorrectionConfig, String) {
    let probe = StarCorrectionConfig {
        enabled: true,
        iterations: 1,
        strength: 0.4,
        ..Default::default()
    };
    let res = correct_stars(img, &probe);
    let elong = res.elongation_before.clamp(1.0, 2.5);
    let fwhm = res.fwhm_before.clamp(1.5, 8.0);
    let cfg = StarCorrectionConfig {
        enabled: true,
        threshold_sigma: if res.stars_detected < 12 { 4.2 } else { 6.0 },
        psf_radius: (fwhm * 0.45).clamp(1.0, 2.6),
        strength: 0.45,
        iterations: 5,
        elongation_fix: ((elong - 1.05) * 1.6).clamp(0.0, 0.85),
        star_reduction: 0.12,
    };
    (
        cfg,
        format!(
            "Auto Star PSF: {} stars, FWHM {:.2}px, elong {:.2}.",
            res.stars_detected, fwhm, elong
        ),
    )
}

pub fn auto_color_cal(img: &AstroImage) -> (ColorCalConfig, String) {
    let st = compute_stats(img);
    let avg_med =
        (st.channels[0].median + st.channels[1].median + st.channels[2].median) / 3.0;
    let avg_mad =
        ((st.channels[0].mad + st.channels[1].mad + st.channels[2].mad) / 3.0).max(0.001);
    let count_stars = |sigma: f32| -> usize {
        let thr = avg_med + sigma * avg_mad;
        let stride = (img.pixel_count() / 60_000).max(1);
        (0..img.pixel_count())
            .step_by(stride)
            .filter(|&i| {
                let rgb = [img.r[i], img.g[i], img.b[i]];
                rec709_luma(rgb) > thr && rgb[0].max(rgb[1]).max(rgb[2]) < 0.90
            })
            .count()
    };
    let sigma = if count_stars(4.5) >= 32 {
        4.5
    } else if count_stars(3.2) >= 24 {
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

pub fn auto_star_removal(img: &AstroImage, cfg: &mut StarRemovalConfig) -> String {
    let st = compute_stats(img);
    let avg_mad = (st.channels[0].mad + st.channels[1].mad + st.channels[2].mad) / 3.0;
    cfg.enabled = true;
    cfg.sensitivity = if avg_mad > 0.015 { 3.8 } else { 3.1 };
    cfg.star_radius = 5;
    cfg.halo_suppression = 0.50;
    format!(
        "Auto Star Removal: {:.1}σ sensitivity, 5px core mask.",
        cfg.sensitivity
    )
}

pub fn auto_deconvolution(img: &AstroImage, cfg: &mut DeconvolutionConfig) -> String {
    let st = compute_stats(img);
    let avg_mad = (st.channels[0].mad + st.channels[1].mad + st.channels[2].mad) / 3.0;
    cfg.enabled = true;
    cfg.luminance_only = true;
    if avg_mad > 0.014 {
        cfg.iterations = 4;
        cfg.dering_threshold = 3.0;
        cfg.regularization = 0.30;
        cfg.amount = 0.42;
    } else {
        cfg.iterations = 9;
        cfg.dering_threshold = 1.8;
        cfg.regularization = 0.16;
        cfg.amount = 0.68;
    }
    format!(
        "Auto Deconv: {} iters, dering {:.1}σ.",
        cfg.iterations, cfg.dering_threshold
    )
}

pub fn auto_denoise(
    img: &AstroImage,
    mask: Option<&PollutionMask>,
    cfg: &mut DenoiseConfig,
) -> String {
    let w = img.width as usize;
    let h = img.height as usize;
    let luma: Vec<f32> = (0..img.pixel_count())
        .map(|i| rec709_luma([img.r[i], img.g[i], img.b[i]]))
        .collect();
    let u: Vec<f32> = (0..img.pixel_count()).map(|i| img.r[i] - luma[i]).collect();
    let l_sig = strided_mad(&detail_scale0(&luma, w.max(8), h.max(8)), 16_384);
    let c_sig = strided_mad(&detail_scale0(&u, w.max(8), h.max(8)), 16_384);
    let noisy = l_sig > 0.012 || c_sig > 0.010;
    let poll = mask.map(|m| m.max_score).unwrap_or(0.0);

    cfg.enabled = true;
    cfg.strength = if noisy { 0.78 } else { 0.52 };
    cfg.luma_strength = if l_sig > 0.014 { 0.85 } else { 0.55 };
    cfg.chroma_strength = if c_sig > 0.010 || poll > 0.25 { 1.25 } else { 0.85 };
    cfg.chroma_scales = if c_sig > 0.012 || poll > 0.30 { 6 } else { 5 };
    cfg.shadow_boost = if noisy || poll > 0.25 { 0.68 } else { 0.35 };
    cfg.pollution_boost = if poll > 0.20 { 0.75 } else { 0.40 };

    format!(
        "Auto Linear NR: {}-scale chroma, strength {:.2}.",
        cfg.chroma_scales, cfg.strength
    )
}

pub fn auto_ghs(img: &AstroImage, mask: Option<&PollutionMask>) -> (GhsConfig, String) {
    let st = compute_stats(img);
    let mut cfg = suggest_auto_ghs(&st);
    let stride = (img.pixel_count() / 64_000).max(1);
    let bright_hits = (0..img.pixel_count())
        .step_by(stride)
        .filter(|&i| img.r[i].max(img.g[i]).max(img.b[i]) > 0.65)
        .count();
    let sample_n = (img.pixel_count() / stride).max(1);
    if bright_hits as f32 / sample_n as f32 > 0.015 {
        cfg.highlight_protection = 0.86;
    }
    let poll = mask.map(|m| m.max_score).unwrap_or(0.0);
    cfg.pollution_rolloff = if poll > 0.35 {
        (poll * 0.65).clamp(0.20, 0.55)
    } else {
        0.0
    };
    (
        cfg,
        format!(
            "Auto GHS: D={:.2}, SP={:.3}, Edge Roll-off {:.0}%.",
            cfg.stretch_factor,
            cfg.symmetry_point,
            cfg.pollution_rolloff * 100.0
        ),
    )
}

pub fn auto_chroma_cleanup(
    img: &AstroImage,
    mask: Option<&PollutionMask>,
    cfg: &mut ChromaCleanupConfig,
) -> String {
    let st = compute_stats(img);
    let spread = (st.channels[0].mad - st.channels[1].mad).abs()
        + (st.channels[2].mad - st.channels[1].mad).abs();
    let poll = mask.map(|m| m.max_score).unwrap_or(0.0);

    cfg.enabled = true;
    cfg.strength = if spread > 0.015 || poll > 0.35 { 0.80 } else { 0.62 };
    cfg.scales = if poll > 0.35 || spread > 0.02 { 6 } else { 5 };
    cfg.shadow_focus = if poll > 0.25 { 0.78 } else { 0.60 };
    cfg.pollution_boost = if poll > 0.20 { 0.75 } else { 0.45 };
    cfg.protect_bright = 0.55;

    format!(
        "Auto Chroma NR: {}-scale CIELAB a*/b*, strength {:.2}.",
        cfg.scales, cfg.strength
    )
}

pub fn auto_local_contrast(
    img: &AstroImage,
    stars_removed: bool,
) -> (LocalContrastConfig, String) {
    let st = compute_stats(img);
    let avg_mad = (st.channels[0].mad + st.channels[1].mad + st.channels[2].mad) / 3.0;
    let amount = if avg_mad < 0.04 { 0.45 } else { 0.32 };
    let limit = if avg_mad < 0.04 { 2.4 } else { 2.0 };
    let cfg = LocalContrastConfig {
        enabled: true,
        kernel_radius: 96,
        contrast_limit: limit,
        amount,
        multi_scale: true,
        protect_stars: !stars_removed,
    };
    (
        cfg,
        format!("Auto CLAHE: limit {limit:.1}, amount {:.0}%.", amount * 100.0),
    )
}

pub fn auto_star_recompose(stars_only: &AstroImage, cfg: &mut StarRecomposeConfig) -> String {
    let st = compute_stats(stars_only);
    let peak = st.channels[0].max.max(st.channels[1].max).max(st.channels[2].max);
    cfg.enabled = true;
    cfg.star_stretch = if peak > 0.75 { 2.6 } else { 3.6 };
    cfg.star_saturation = 0.28;
    cfg.star_size_reduction = 0.16;
    cfg.opacity = 0.90;
    format!("Auto Recombine: Arcsinh {:.1}x.", cfg.star_stretch)
}

pub fn auto_scnr(img: &AstroImage) -> (ScnrConfig, String) {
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
    let green_ex = mg - rb;
    let magenta_ex = rb - mg;

    if magenta_ex > green_ex && magenta_ex > 0.008 {
        let amt = (0.45 + magenta_ex * 4.5).clamp(0.45, 0.88);
        (
            ScnrConfig {
                enabled: true,
                channel: ScnrChannel::Magenta,
                method: ScnrMethod::AverageNeutral,
                amount: amt,
                preserve_lightness: true,
                shadow_only: 0.45,
            },
            format!("Auto Cast Cleanup: Magenta detected ({:.0}%).", amt * 100.0),
        )
    } else {
        let amt = (0.55 + green_ex.max(0.0) * 5.0).clamp(0.55, 0.88);
        (
            ScnrConfig {
                enabled: true,
                channel: ScnrChannel::Green,
                method: ScnrMethod::AverageNeutral,
                amount: amt,
                preserve_lightness: true,
                shadow_only: 0.35,
            },
            format!("Auto Cast Cleanup: Green SCNR ({:.0}%).", amt * 100.0),
        )
    }
}

pub fn auto_vibrance(
    img: &AstroImage,
    mask: Option<&PollutionMask>,
) -> (VibranceConfig, String) {
    let stride = (img.pixel_count() / 24_000).max(1);
    let mut sum_s = 0.0_f32;
    let mut cnt = 0_usize;
    for i in (0..img.pixel_count()).step_by(stride) {
        let px = [img.r[i], img.g[i], img.b[i]];
        if rec709_luma(px) > 0.14 {
            sum_s += rgb_to_hsl(px)[1];
            cnt += 1;
        }
    }
    let mean_s = sum_s / cnt.max(1) as f32;
    let vib = (0.28 - mean_s * 0.25).clamp(0.12, 0.30);
    let poll = mask.map(|m| m.max_score).unwrap_or(0.0);
    let guard = if poll > 0.25 { 0.70 } else { 0.50 };
    (
        VibranceConfig {
            enabled: true,
            vibrance: vib,
            saturation: 0.02,
            cool_boost: 0.08,
            warm_boost: 0.06,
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

pub fn auto_final_adjust(img: &AstroImage, cfg: &mut FinalAdjustConfig) -> String {
    let stride = (img.pixel_count() / 32_768).max(1);
    let mut lums: Vec<f32> = (0..img.pixel_count())
        .step_by(stride)
        .map(|i| rec709_luma([img.r[i], img.g[i], img.b[i]]))
        .collect();
    lums.sort_by(f32::total_cmp);
    let p02 = lums[(lums.len() / 50).min(lums.len().saturating_sub(1))];
    let p99 = lums[((lums.len() * 99) / 100).min(lums.len().saturating_sub(1))];

    cfg.enabled = true;
    cfg.black_clip = (p02 * 0.55).clamp(0.0, 0.035);
    cfg.white_clip = p99.clamp(0.97, 1.0);
    cfg.gamma = 1.0;
    cfg.master_curve = SplineCurve::gentle_s_curve();
    format!(
        "Auto Final: black clip {:.3}, gentle S-curve.",
        cfg.black_clip
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::ImageMetadata;
    use crate::sample::{SampleTarget, generate_sample_target};

    #[test]
    fn auto_tune_handles_every_step_and_detects_magenta_cast() {
        let rho = generate_sample_target(SampleTarget::RhoOphiuchi, 96, 64);
        let mut params = PipelineParams::clean_start(true);
        for step in PipelineStep::ACTIVE_CURRENT {
            if step == PipelineStep::LinearCrop {
                continue;
            }
            let summary = auto_tune_step(step, &rho, Some(&rho), None, &mut params);
            assert!(!summary.is_empty());
        }
        assert!(params.background.enabled);
        assert!(params.chroma_cleanup.enabled);
        assert!(params.scnr.enabled);

        let mag = AstroImage::from_planes(
            32,
            32,
            vec![0.42; 1024],
            vec![0.18; 1024],
            vec![0.40; 1024],
            ColorSpace::NonLinear,
            ImageMetadata::default(),
        )
        .unwrap();
        let (scnr_cfg, msg) = auto_scnr(&mag);
        assert_eq!(scnr_cfg.channel, ScnrChannel::Magenta, "msg={msg}");
    }
}
