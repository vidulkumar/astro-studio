//! Deterministic, preset-aware per-step Auto tuners, adaptive preset execution,
//! and upstream-to-downstream Auto synchronization across the 17-step DAG.

mod tuners;

use crate::background::PollutionMask;
use crate::color_space::{linear_rgb_to_lab, rec709_luma, rgb_to_lab};
use crate::dag::{DagPipelineCache, PipelineParams};
use crate::denoise::detail_scale0;
use crate::image::{AstroImage, ColorSpace};
use crate::linear_crop::detect_black_borders;
use crate::pipeline::PipelineStep;
use crate::presets::{PresetId, build_preset_params, preset_profile};
use crate::stats::strided_mad;

pub use self::tuners::{
    auto_background, auto_background_with_profile, auto_chroma_cleanup,
    auto_chroma_cleanup_with_profile, auto_color_cal, auto_color_cal_with_profile,
    auto_deconvolution, auto_deconvolution_with_profile, auto_denoise, auto_denoise_with_profile,
    auto_final_adjust, auto_final_adjust_with_profile, auto_ghs, auto_ghs_with_profile,
    auto_linear_crop, auto_local_contrast, auto_local_contrast_with_profile, auto_scnr,
    auto_scnr_with_profile, auto_star_correction, auto_star_correction_with_profile,
    auto_star_recompose, auto_star_recompose_with_profile, auto_star_removal,
    auto_star_removal_with_profile, auto_stf, auto_stf_with_profile, auto_vibrance,
    auto_vibrance_with_profile,
};

#[derive(Debug, Clone)]
pub struct PresetApplyReport {
    pub preset: PresetId,
    pub auto_trimmed_borders: bool,
    pub tuned_steps: Vec<PipelineStep>,
    pub step_notes: Vec<(PipelineStep, String)>,
}

/// Tunes `step` using its upstream image and `PresetProfile` (`None` uses the balanced profile).
pub fn auto_tune_step_with_preset(
    step: PipelineStep,
    preset: Option<PresetId>,
    upstream: &AstroImage,
    stars_only: Option<&AstroImage>,
    pollution_mask: Option<&PollutionMask>,
    params: &mut PipelineParams,
) -> String {
    let profile = preset_profile(preset.unwrap_or(PresetId::BalancedDeepSky));
    match step {
        PipelineStep::SingleExposure | PipelineStep::Stacking => {
            "Inspection stage — no auto adjustments needed.".to_owned()
        }
        PipelineStep::AutoStretch => {
            let (mut cfg, mut msg) = auto_stf_with_profile(upstream, profile);
            if preset == Some(PresetId::PreStretchedPhoto) {
                cfg.enabled = false;
                msg = "Pre-stretched photo preset — Auto-STF kept OFF.".to_owned();
            }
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
            let msg = auto_background_with_profile(upstream, profile, &mut base);
            params.background = base;
            msg
        }
        PipelineStep::StarCorrection => {
            let (cfg, msg) = auto_star_correction_with_profile(upstream, profile);
            params.star_correction = cfg;
            msg
        }
        PipelineStep::ColourCalibration => {
            let prev_roi = params.color_cal.bg_roi;
            let (mut cfg, msg) = auto_color_cal_with_profile(upstream, profile);
            cfg.bg_roi = prev_roi;
            params.color_cal = cfg;
            msg
        }
        PipelineStep::StarRemoval => {
            let mut base = params.star_removal.clone();
            let msg = auto_star_removal_with_profile(upstream, profile, &mut base);
            params.star_removal = base;
            msg
        }
        PipelineStep::Deconvolution => {
            let mut base = params.deconvolution.clone();
            let msg = auto_deconvolution_with_profile(upstream, profile, &mut base);
            params.deconvolution = base;
            msg
        }
        PipelineStep::Denoise => {
            let mut base = params.denoise.clone();
            let msg = auto_denoise_with_profile(upstream, pollution_mask, profile, &mut base);
            params.denoise = base;
            msg
        }
        PipelineStep::StretchGhs => {
            let (cfg, msg) = auto_ghs_with_profile(upstream, pollution_mask, profile);
            params.ghs = cfg;
            msg
        }
        PipelineStep::ChromaCleanup => {
            let mut base = params.chroma_cleanup.clone();
            let msg =
                auto_chroma_cleanup_with_profile(upstream, pollution_mask, profile, &mut base);
            params.chroma_cleanup = base;
            msg
        }
        PipelineStep::LocalContrast => {
            let (cfg, msg) =
                auto_local_contrast_with_profile(upstream, params.star_removal.enabled, profile);
            params.local_contrast = cfg;
            msg
        }
        PipelineStep::StarRecomposition => {
            let mut base = params.star_recompose.clone();
            let active_stars = params.star_removal.enabled.then_some(stars_only).flatten();
            let msg = auto_star_recompose_with_profile(
                active_stars.unwrap_or(upstream),
                profile,
                &mut base,
            );
            params.star_recompose = base;
            if active_stars.is_none() {
                format!("{msg} (local star mask)")
            } else {
                msg
            }
        }
        PipelineStep::ColourNeutralization => {
            let (cfg, msg) = auto_scnr_with_profile(upstream, profile);
            params.scnr = cfg;
            msg
        }
        PipelineStep::Vibrance => {
            let (cfg, msg) = auto_vibrance_with_profile(upstream, pollution_mask, profile);
            params.vibrance = cfg;
            msg
        }
        PipelineStep::FinalAdjustment => {
            let mut base = params.final_adjust.clone();
            let msg = auto_final_adjust_with_profile(upstream, profile, &mut base);
            params.final_adjust = base;
            msg
        }
    }
}

/// Computes optimal settings for `step` using its upstream image (balanced profile).
pub fn auto_tune_step(
    step: PipelineStep,
    upstream: &AstroImage,
    stars_only: Option<&AstroImage>,
    pollution_mask: Option<&PollutionMask>,
    params: &mut PipelineParams,
) -> String {
    auto_tune_step_with_preset(step, None, upstream, stars_only, pollution_mask, params)
}

fn ensure_and_tune_step(
    dag: &mut DagPipelineCache,
    params: &mut PipelineParams,
    preset: Option<PresetId>,
    step: PipelineStep,
) -> String {
    let prev_num = step.number().saturating_sub(1);
    let upstream_step = PipelineStep::ACTIVE_CURRENT
        .iter()
        .rev()
        .copied()
        .find(|&s| s.number() <= prev_num)
        .unwrap_or(PipelineStep::SingleExposure);

    let ensure_target = if step == PipelineStep::StarRecomposition {
        PipelineStep::LocalContrast
    } else {
        upstream_step
    };
    dag.ensure_up_to(params, ensure_target);

    let upstream = dag.stage_output_for_step(upstream_step);
    let stars_only = dag.star_removal_result().map(|r| &r.stars_only);
    let mask = dag.active_pollution_mask(params);
    auto_tune_step_with_preset(step, preset, upstream, stars_only, mask, params)
}

/// Returns the DAG stage that must be cached before tuning `step`.
pub fn upstream_ensure_target(step: PipelineStep) -> PipelineStep {
    if step == PipelineStep::StarRecomposition {
        PipelineStep::LocalContrast
    } else {
        let prev_num = step.number().saturating_sub(1);
        PipelineStep::ACTIVE_CURRENT
            .iter()
            .rev()
            .copied()
            .find(|&s| s.number() <= prev_num)
            .unwrap_or(PipelineStep::SingleExposure)
    }
}

/// Tunes `step` purely from already-cached DAG outputs without forcing synchronous upstream evaluation.
pub fn tune_step_from_cached_dag(
    dag: &DagPipelineCache,
    params: &mut PipelineParams,
    preset: Option<PresetId>,
    step: PipelineStep,
) -> String {
    let prev_num = step.number().saturating_sub(1);
    let upstream_step = PipelineStep::ACTIVE_CURRENT
        .iter()
        .rev()
        .copied()
        .find(|&s| s.number() <= prev_num)
        .unwrap_or(PipelineStep::SingleExposure);
    let upstream = dag.stage_output_for_step(upstream_step);
    let stars_only = dag.star_removal_result().map(|r| &r.stars_only);
    let mask = dag.active_pollution_mask(params);
    auto_tune_step_with_preset(step, preset, upstream, stars_only, mask, params)
}

/// Applies `preset_id` adaptively through the live DAG:
/// auto-detects dead borders for Step 4 and sequentially auto-tunes every enabled step in order.
pub fn apply_preset_adaptive(
    dag: &mut DagPipelineCache,
    preset_id: PresetId,
    is_linear_dark: bool,
) -> (PipelineParams, PresetApplyReport) {
    if preset_id == PresetId::CleanStart {
        return (
            PipelineParams::clean_start(is_linear_dark),
            PresetApplyReport {
                preset: PresetId::CleanStart,
                auto_trimmed_borders: false,
                tuned_steps: Vec::new(),
                step_notes: Vec::new(),
            },
        );
    }

    let mut params = build_preset_params(preset_id, None, is_linear_dark);
    let mut tuned_steps = Vec::with_capacity(14);
    let mut step_notes = Vec::with_capacity(14);

    let stf_note = ensure_and_tune_step(
        dag,
        &mut params,
        Some(preset_id),
        PipelineStep::AutoStretch,
    );
    tuned_steps.push(PipelineStep::AutoStretch);
    step_notes.push((PipelineStep::AutoStretch, stf_note));

    let border_det = detect_black_borders(dag.source());
    let mut auto_trimmed_borders = false;
    if border_det.enabled {
        let lp = (border_det.left * 100.0).round();
        let tp = (border_det.top * 100.0).round();
        let rp = ((1.0 - border_det.right) * 100.0).round();
        let bp = ((1.0 - border_det.bottom) * 100.0).round();
        params.linear_crop = border_det;
        auto_trimmed_borders = true;
        tuned_steps.push(PipelineStep::LinearCrop);
        step_notes.push((
            PipelineStep::LinearCrop,
            format!("Auto-trimmed dark stacking borders (L {lp:.0}% T {tp:.0}% R {rp:.0}% B {bp:.0}%)."),
        ));
    }

    for step in PipelineStep::ACTIVE_CURRENT {
        if step.number() >= 5 && params.is_step_enabled(step) {
            let note = ensure_and_tune_step(dag, &mut params, Some(preset_id), step);
            tuned_steps.push(step);
            step_notes.push((step, note));
        }
    }

    let report = PresetApplyReport {
        preset: preset_id,
        auto_trimmed_borders,
        tuned_steps,
        step_notes,
    };
    (params, report)
}

/// Re-tunes enabled downstream steps whose `auto_steps[num]` flag is `true`, leaving
/// manually edited (`false`) or disabled steps completely untouched.
pub fn resync_auto_steps(
    dag: &mut DagPipelineCache,
    params: &mut PipelineParams,
    preset: Option<PresetId>,
    auto_steps: &[bool; 18],
    start_after_step: u8,
) -> Vec<(PipelineStep, String)> {
    let mut notes = Vec::new();
    for step in PipelineStep::ACTIVE_CURRENT {
        let num = step.number();
        if num > start_after_step && params.is_step_enabled(step) && auto_steps[num as usize] {
            let note = ensure_and_tune_step(dag, params, preset, step);
            notes.push((step, note));
        }
    }
    notes
}

/// Sequentially auto-tunes all currently enabled steps (`3..=17`) in order under `preset`.
pub fn auto_tune_all_enabled(
    dag: &mut DagPipelineCache,
    params: &mut PipelineParams,
    preset: Option<PresetId>,
) -> Vec<(PipelineStep, String)> {
    let mut notes = Vec::new();
    let effective_preset = preset.filter(|&p| p != PresetId::CleanStart);
    for step in PipelineStep::ACTIVE_CURRENT {
        if step.number() >= 3 && params.is_step_enabled(step) {
            let note = ensure_and_tune_step(dag, params, effective_preset, step);
            notes.push((step, note));
        }
    }
    notes
}

fn patch_coords(w: usize, h: usize) -> (usize, usize, Vec<(usize, usize)>) {
    if w <= 256 && h <= 256 {
        return (w, h, vec![(0, 0)]);
    }
    let pw = 96.min(w);
    let ph = 96.min(h);
    let coords = [
        (w / 6, h / 6),
        ((w * 5 / 6).saturating_sub(pw), h / 6),
        (w / 6, (h * 5 / 6).saturating_sub(ph)),
        ((w - pw) / 2, (h - ph) / 2),
    ]
    .into_iter()
    .map(|(x, y)| (x.min(w - pw), y.min(h - ph)))
    .collect();
    (pw, ph, coords)
}

/// Fast native-resolution `(luma_sigma, chroma_sigma)` estimator using high-frequency wavelet MAD
/// on up to 4 patches, skipping dead black border regions and taking the 2nd-lowest valid patch.
pub(crate) fn measure_patch_noise(img: &AstroImage) -> (f32, f32) {
    let w = img.width as usize;
    let h = img.height as usize;
    if w < 12 || h < 12 {
        return (0.0, 0.0);
    }
    let (pw, ph, coords) = patch_coords(w, h);
    let n_patch = pw * ph;
    let mut y_buf = vec![0.0_f32; n_patch];
    let mut u_buf = vec![0.0_f32; n_patch];
    let mut v_buf = vec![0.0_f32; n_patch];
    let mut valid: Vec<(f32, f32)> = Vec::with_capacity(coords.len());
    let mut all: Vec<(f32, f32)> = Vec::with_capacity(coords.len());

    for (ox, oy) in coords {
        let mut dead = 0_usize;
        for py in 0..ph {
            let src_row = (oy + py) * w + ox;
            let dst_row = py * pw;
            for px in 0..pw {
                let i = src_row + px;
                let r = img.r[i];
                let g = img.g[i];
                let b = img.b[i];
                let l = rec709_luma([r, g, b]);
                if l < 1e-4 {
                    dead += 1;
                }
                y_buf[dst_row + px] = l;
                u_buf[dst_row + px] = r - l;
                v_buf[dst_row + px] = b - l;
            }
        }
        let ls = strided_mad(&detail_scale0(&y_buf, pw, ph), 8_192);
        let us = strided_mad(&detail_scale0(&u_buf, pw, ph), 8_192);
        let vs = strided_mad(&detail_scale0(&v_buf, pw, ph), 8_192);
        let pair = (ls, 0.5 * (us + vs));
        all.push(pair);
        if (dead as f32 / n_patch.max(1) as f32) <= 0.20 {
            valid.push(pair);
        }
    }

    let mut pool = if !valid.is_empty() { valid } else { all };
    if pool.is_empty() {
        return (0.0, 0.0);
    }
    pool.sort_by(|a, b| a.0.total_cmp(&b.0));
    let l_val = pool[1.min(pool.len() - 1)].0;
    pool.sort_by(|a, b| a.1.total_cmp(&b.1));
    let c_val = pool[1.min(pool.len() - 1)].1;
    if l_val.is_finite() && c_val.is_finite() {
        (l_val, c_val)
    } else {
        (0.0, 0.0)
    }
}

/// Computes `(luma_sigma, chroma_sigma)` normalized for display-stretched dynamic range on dark
/// linear camera files (`median < 0.08`), keeping ultra-dark 16-bit FITS noise comparable without
/// over-triggering on clean frames.
pub fn measure_effective_patch_noise(img: &AstroImage) -> (f32, f32) {
    let (l_sig, c_sig) = measure_patch_noise(img);
    if img.color_space != ColorSpace::Linear || img.pixel_count() < 16 {
        return (l_sig, c_sig);
    }
    let stride = (img.pixel_count() / 16_384).max(1);
    let mut lums: Vec<f32> = (0..img.pixel_count())
        .step_by(stride)
        .map(|i| rec709_luma([img.r[i], img.g[i], img.b[i]]))
        .collect();
    if lums.len() < 4 {
        return (l_sig, c_sig);
    }
    let n = lums.len();
    let (_, p50_ref, _) = lums.select_nth_unstable_by(n / 2, f32::total_cmp);
    let p50 = *p50_ref;
    if p50 >= 0.08 {
        return (l_sig, c_sig);
    }
    let p95_idx = (n * 95 / 100).min(n - 1);
    let (_, p95_ref, _) = lums.select_nth_unstable_by(p95_idx, f32::total_cmp);
    let p95 = *p95_ref;
    let gain = (0.15 / (p95 - p50).max(0.02)).clamp(0.5, 4.0);
    (l_sig * gain, c_sig * gain)
}

/// Fast native-resolution CIELAB `a*/b*` chroma noise & coarse blotch estimator for Step 12.
pub(crate) fn measure_lab_chroma_noise(img: &AstroImage) -> f32 {
    let w = img.width as usize;
    let h = img.height as usize;
    if w < 16 || h < 16 {
        return 0.0;
    }
    let (pw, ph, coords) = patch_coords(w, h);
    let n_patch = pw * ph;
    let is_linear = img.color_space == ColorSpace::Linear;
    let mut a_buf = vec![0.0_f32; n_patch];
    let mut b_buf = vec![0.0_f32; n_patch];
    let cw = (pw / 2).max(8);
    let ch = (ph / 2).max(8);
    let mut a_coarse = vec![0.0_f32; cw * ch];
    let mut b_coarse = vec![0.0_f32; cw * ch];
    let mut valid: Vec<f32> = Vec::with_capacity(coords.len());
    let mut all: Vec<f32> = Vec::with_capacity(coords.len());

    for (ox, oy) in coords {
        let mut dead = 0_usize;
        for py in 0..ph {
            let src_row = (oy + py) * w + ox;
            let dst_row = py * pw;
            for px in 0..pw {
                let i = src_row + px;
                let px_rgb = [img.r[i], img.g[i], img.b[i]];
                if rec709_luma(px_rgb) < 1e-4 {
                    dead += 1;
                }
                let lab = if is_linear {
                    linear_rgb_to_lab(px_rgb)
                } else {
                    rgb_to_lab(px_rgb)
                };
                a_buf[dst_row + px] = lab[1];
                b_buf[dst_row + px] = lab[2];
            }
        }
        let fine = 0.5
            * (strided_mad(&detail_scale0(&a_buf, pw, ph), 4_096)
                + strided_mad(&detail_scale0(&b_buf, pw, ph), 4_096));

        for cy in 0..ch {
            let sy = (cy * 2).min(ph - 2);
            for cx in 0..cw {
                let sx = (cx * 2).min(pw - 2);
                let p0 = sy * pw + sx;
                let p1 = p0 + 1;
                let p2 = (sy + 1) * pw + sx;
                let p3 = p2 + 1;
                a_coarse[cy * cw + cx] = 0.25 * (a_buf[p0] + a_buf[p1] + a_buf[p2] + a_buf[p3]);
                b_coarse[cy * cw + cx] = 0.25 * (b_buf[p0] + b_buf[p1] + b_buf[p2] + b_buf[p3]);
            }
        }
        let coarse = 0.5
            * (strided_mad(&detail_scale0(&a_coarse, cw, ch), 2_048)
                + strided_mad(&detail_scale0(&b_coarse, cw, ch), 2_048));
        let score = 0.55 * fine + 0.45 * coarse;
        all.push(score);
        if (dead as f32 / n_patch.max(1) as f32) <= 0.20 {
            valid.push(score);
        }
    }

    let mut pool = if !valid.is_empty() { valid } else { all };
    if pool.is_empty() {
        return 0.0;
    }
    pool.sort_by(f32::total_cmp);
    let chosen = pool[1.min(pool.len() - 1)];
    if chosen.is_finite() { chosen } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::ImageMetadata;
    use crate::sample::{SampleTarget, generate_sample_target};
    use crate::scnr::ScnrChannel;
    use crate::stats::compute_stats;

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

    #[test]
    fn adaptive_preset_trims_borders_detects_magenta_and_keeps_rho_bright() {
        let (w, h) = (160_u32, 112_u32);
        let n = (w * h) as usize;
        let mut r = vec![0.0_f32; n];
        let mut g = vec![0.0_f32; n];
        let mut b = vec![0.0_f32; n];
        let border = 12;
        for y in 0..h as usize {
            for x in 0..w as usize {
                if x >= border && x < w as usize - border && y >= border && y < h as usize - border
                {
                    let xn = x as f32 / (w - 1) as f32;
                    let yn = y as f32 / (h - 1) as f32;
                    let core = 0.18 * (-((xn - 0.5).powi(2) + (yn - 0.5).powi(2)) / 0.03).exp();
                    let i = y * w as usize + x;
                    r[i] = (0.14 + core * 0.9).clamp(0.0, 1.0);
                    g[i] = (0.04 + core * 0.8).clamp(0.0, 1.0);
                    b[i] = (0.14 + core * 0.85).clamp(0.0, 1.0);
                }
            }
        }
        let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let mut dag = DagPipelineCache::new(img, 1);
        let (mut params, report) =
            apply_preset_adaptive(&mut dag, PresetId::HeavyLightPollution, true);
        assert!(report.auto_trimmed_borders, "expected Step 4 border auto-trim");
        assert!(params.linear_crop.enabled && params.linear_crop.left > 0.04);
        dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);
        let out_city = dag.image_for_step_with_params(PipelineStep::FinalAdjustment, &params);
        let st_city = compute_stats(out_city);
        let sky_cast = (0.5 * (st_city.channels[0].median + st_city.channels[2].median)
            - st_city.channels[1].median)
            .abs();
        assert!(
            sky_cast < 0.03,
            "expected Steps 5+7+15 to neutralize magenta sky cast, got {sky_cast:.4}"
        );

        // When upstream sky calibration steps are turned off, downstream Auto-resync under City LP
        // dynamically detects Magenta on Step 15 instead of blindly forcing Green.
        let mut auto_flags = [false; 18];
        for s in &report.tuned_steps {
            auto_flags[s.number() as usize] = true;
        }
        params.background.enabled = false;
        params.color_cal.enabled = false;
        let resynced = resync_auto_steps(
            &mut dag,
            &mut params,
            Some(PresetId::HeavyLightPollution),
            &auto_flags,
            7,
        );
        assert!(resynced.iter().any(|(s, _)| *s == PipelineStep::ColourNeutralization));
        assert_eq!(
            params.scnr.channel,
            ScnrChannel::Magenta,
            "expected Step 15 under City LP to detect Magenta cast when Steps 5 & 7 are OFF, notes={resynced:?}"
        );

        let rho = generate_sample_target(SampleTarget::RhoOphiuchi, 160, 112);
        let mut rho_dag = DagPipelineCache::new(rho, 1);
        let (rho_params, rho_report) =
            apply_preset_adaptive(&mut rho_dag, PresetId::BalancedDeepSky, true);
        assert!(!rho_report.auto_trimmed_borders);
        rho_dag.ensure_up_to(&rho_params, PipelineStep::FinalAdjustment);
        let out = rho_dag.image_for_step_with_params(PipelineStep::FinalAdjustment, &rho_params);
        let st = compute_stats(out);
        let mean_l = (st.channels[0].median + st.channels[1].median + st.channels[2].median) / 3.0;
        assert!(mean_l > 0.10, "expected stretched Rho output > 0.10, got {mean_l:.3}");
    }

    #[test]
    fn preset_profiles_differentiate_auto_tune_and_resync_skips_manual_steps() {
        let rho = generate_sample_target(SampleTarget::RhoOphiuchi, 128, 96);
        let mut p_lp = PipelineParams::clean_start(true);
        let mut p_bal = PipelineParams::clean_start(true);
        let mut p_hdr = PipelineParams::clean_start(true);
        let mut p_mw = PipelineParams::clean_start(true);

        auto_tune_step_with_preset(
            PipelineStep::BackgroundExtraction,
            Some(PresetId::WidefieldMilkyWay),
            &rho,
            None,
            None,
            &mut p_mw,
        );
        assert_eq!(p_mw.background.center_protect, 0.0);

        auto_tune_step_with_preset(
            PipelineStep::StretchGhs,
            Some(PresetId::HeavyLightPollution),
            &rho,
            None,
            None,
            &mut p_lp,
        );
        auto_tune_step_with_preset(
            PipelineStep::StretchGhs,
            Some(PresetId::BalancedDeepSky),
            &rho,
            None,
            None,
            &mut p_bal,
        );
        auto_tune_step_with_preset(
            PipelineStep::StretchGhs,
            Some(PresetId::BrightCoreHdr),
            &rho,
            None,
            None,
            &mut p_hdr,
        );
        assert!(p_lp.ghs.pollution_rolloff >= 0.45);
        assert!(p_hdr.ghs.highlight_protection <= 0.75);
        assert!(p_lp.ghs.stretch_factor <= p_bal.ghs.stretch_factor);

        // Downstream resync must re-compute Step 11 (auto) while keeping Step 16 (manual) untouched.
        let mut dag = DagPipelineCache::new(rho, 1);
        let (mut params, report) =
            apply_preset_adaptive(&mut dag, PresetId::BalancedDeepSky, true);
        let mut auto_flags = [false; 18];
        for s in report.tuned_steps {
            auto_flags[s.number() as usize] = true;
        }
        auto_flags[PipelineStep::Vibrance.number() as usize] = false;
        params.vibrance.vibrance = 0.77;
        let orig_sp = params.ghs.symmetry_point;
        params.background.shadow_headroom = 0.055;
        let notes = resync_auto_steps(&mut dag, &mut params, Some(PresetId::BalancedDeepSky), &auto_flags, 5);
        assert!(notes.iter().any(|(s, _)| *s == PipelineStep::StretchGhs));
        assert!(
            (params.ghs.symmetry_point - orig_sp).abs() > 0.002,
            "expected Step 11 SP to adapt to upstream change: {orig_sp} -> {}",
            params.ghs.symmetry_point
        );
        assert_eq!(params.vibrance.vibrance, 0.77);
    }
}
