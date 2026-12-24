//! Regression tests covering all Astrophoto Studio Pipeline Audit findings on realistic
//! faint stacked linear data (sky ≈ 0.004, σ ≈ 0.0006).

use astro_core::background::{BackgroundConfig, SurfaceModel, extract_background};
use astro_core::chroma_cleanup::{ChromaCleanupConfig, apply_chroma_cleanup};
use astro_core::color_cal::{ColorCalConfig, calibrate_colors};
use astro_core::color_space::rec709_luma;
use astro_core::deconvolution::{DeconvolutionConfig, deconvolve_rl_with_psf};
use astro_core::denoise::{DenoiseConfig, denoise_wavelets};
use astro_core::ghs::{GhsConfig, apply_ghs, ghs_scalar, suggest_auto_ghs};
use astro_core::image::{AstroImage, ColorSpace, ImageMetadata};
use astro_core::local_contrast::{LocalContrastConfig, apply_local_contrast_masked};
use astro_core::pipeline::PipelineStep;
use astro_core::star_correction::{StarCorrectionConfig, correct_stars};
use astro_core::star_recompose::{StarRecomposeConfig, recompose_stars_matched};
use astro_core::star_removal::{StarRemovalConfig, remove_stars};
use astro_core::stats::compute_stats;
use std::f32::consts::TAU;

fn rng_gauss(state: &mut u64) -> f32 {
    let mut next = || {
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let u1 = ((next() >> 40) as f32 + 1.0) / ((1_u32 << 24) as f32 + 1.0);
    let u2 = ((next() >> 40) as f32) / ((1_u32 << 24) as f32);
    (-2.0 * u1.ln()).sqrt() * (TAU * u2).cos()
}

fn patch_std(img: &AstroImage, x0: usize, y0: usize, x1: usize, y1: usize) -> f32 {
    let w = img.width as usize;
    let mut vals = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let i = y * w + x;
            vals.push(rec709_luma([img.r[i], img.g[i], img.b[i]]));
        }
    }
    let mean = vals.iter().copied().sum::<f32>() / vals.len().max(1) as f32;
    let var = vals.iter().map(|&v| (v - mean) * (v - mean)).sum::<f32>() / vals.len().max(1) as f32;
    var.sqrt()
}

fn disk_flux_and_stats(
    orig: &AstroImage,
    starless: &AstroImage,
    cx: f32,
    cy: f32,
    r_in: f32,
    r_out: f32,
    sky: f32,
) -> (f32, f32, f32) {
    let w = orig.width as usize;
    let h = orig.height as usize;
    let mut orig_flux = 0.0_f32;
    let mut rem_flux = 0.0_f32;
    let mut rem_sum = 0.0_f32;
    let mut cnt = 0_usize;
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if d >= r_in && d <= r_out {
                let i = y * w + x;
                let lo = rec709_luma([orig.r[i], orig.g[i], orig.b[i]]) - sky;
                let ls = rec709_luma([starless.r[i], starless.g[i], starless.b[i]]) - sky;
                orig_flux += lo;
                rem_flux += ls;
                rem_sum += ls;
                cnt += 1;
            }
        }
    }
    (rem_flux / orig_flux.max(1e-6), rem_sum / cnt.max(1) as f32, orig_flux)
}

#[test]
fn star_removal_faint_stacked_probe_and_grain() {
    let (w, h) = (256_u32, 256_u32);
    let n = (w * h) as usize;
    let sky = 0.004_f32;
    let sigma = 0.0006_f32;
    let mut seed = 0xA570_57A2_0001_u64;

    let stars: [(&str, f32, f32, f32, f32); 5] = [
        ("faint1(0.004)", 42.0, 42.0, 0.004, 1.6),
        ("faint2(0.008)", 110.0, 42.0, 0.008, 1.6),
        ("med(0.03)", 180.0, 42.0, 0.03, 1.8),
        ("bright(0.2)", 55.0, 130.0, 0.20, 2.0),
        ("giant(0.85)", 135.0, 155.0, 0.85, 4.5),
    ];
    let neb_cx = 205.0_f32;
    let neb_cy = 195.0_f32;

    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let mut val = sky;
            for &(_, sx, sy, amp, sig) in &stars {
                let dx = x as f32 - sx;
                let dy = y as f32 - sy;
                val += amp * (-(dx * dx + dy * dy) / (2.0 * sig * sig)).exp();
            }
            let ndx = x as f32 - neb_cx;
            let ndy = y as f32 - neb_cy;
            let neb = 0.06 * (-(ndx * ndx + ndy * ndy) / (2.0 * 24.0 * 24.0)).exp();
            let i = y * w as usize + x;
            r[i] = (val + neb + rng_gauss(&mut seed) * sigma).clamp(0.0, 1.0);
            g[i] = (val + neb + rng_gauss(&mut seed) * sigma).clamp(0.0, 1.0);
            b[i] = (val + neb + rng_gauss(&mut seed) * sigma).clamp(0.0, 1.0);
        }
    }

    let orig = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
        .unwrap();
    let res = remove_stars(&orig, &StarRemovalConfig::default());

    println!("=== Audit Probe: Star Removal (sky={sky}, σ={sigma}) ===");
    for &(label, sx, sy, _amp, sig) in &stars {
        let (frac, mean_res, _of) =
            disk_flux_and_stats(&orig, &res.starless, sx, sy, 0.0, 3.0 * sig, sky);
        println!("  {label}: residual={:.1}%, mean_res={:.2}σ", frac * 100.0, mean_res / sigma);
        let limit = if label.starts_with("faint") {
            0.15
        } else if label.starts_with("med") {
            0.10
        } else {
            0.05
        };
        assert!(frac < limit, "{label} residual flux too high: {:.1}% (limit {:.0}%)", frac * 100.0, limit * 100.0);
    }

    let (_, giant_core_mean, _) =
        disk_flux_and_stats(&orig, &res.starless, 135.0, 155.0, 0.0, 4.5, sky);
    let (_, giant_ring_mean, _) =
        disk_flux_and_stats(&orig, &res.starless, 135.0, 155.0, 8.0, 18.0, sky);
    println!(
        "  giant core={:.2}σ, ring={:.2}σ",
        giant_core_mean / sigma,
        giant_ring_mean / sigma
    );
    assert!(giant_core_mean.abs() < 3.0 * sigma, "giant core residual {:.2}σ", giant_core_mean / sigma);
    assert!(giant_ring_mean.abs() < 3.0 * sigma, "giant ring residual {:.2}σ", giant_ring_mean / sigma);

    let sky_std = patch_std(&res.starless, 8, 200, 56, 248);
    let hole_std = patch_std(&res.starless, 125, 145, 145, 165);
    let grain_ratio = hole_std / sky_std.max(1e-6);
    println!("  inpainted noise ratio: {grain_ratio:.2}× (hole={hole_std:.5}, sky={sky_std:.5})");
    assert!(
        (0.70..=1.35).contains(&grain_ratio),
        "expected grain ratio in [0.70, 1.35], got {grain_ratio:.2}"
    );

    let neb_orig = orig.sample_pixel(neb_cx as u32, neb_cy as u32).unwrap()[0];
    let neb_less = res.starless.sample_pixel(neb_cx as u32, neb_cy as u32).unwrap()[0];
    let neb_kept = neb_less / neb_orig;
    println!("  nebula retained: {:.1}%", neb_kept * 100.0);
    assert!(neb_kept > 0.90, "nebula center eroded: {neb_kept:.3}");

    let max_err = (0..n)
        .map(|i| {
            (res.starless.r[i] + res.stars_only.r[i] - orig.r[i])
                .abs()
                .max((res.starless.g[i] + res.stars_only.g[i] - orig.g[i]).abs())
                .max((res.starless.b[i] + res.stars_only.b[i] - orig.b[i]).abs())
        })
        .fold(0.0_f32, f32::max);
    assert!(max_err < 1e-4, "energy conservation error: {max_err}");
}

#[test]
fn auto_ghs_faint_bright_lut_and_bp_color() {
    let make_frame = |sky: f32, sigma: f32, seed_init: u64| {
        let (w, h) = (128_u32, 128_u32);
        let n = (w * h) as usize;
        let mut seed = seed_init;
        let mut r = vec![0.0_f32; n];
        let mut g = vec![0.0_f32; n];
        let mut b = vec![0.0_f32; n];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let dx = x as f32 - 64.0;
                let dy = y as f32 - 64.0;
                let neb = (sky * 6.0).min(0.18) * (-(dx * dx + dy * dy) / 220.0).exp();
                let i = y * w as usize + x;
                r[i] = (sky + neb + rng_gauss(&mut seed) * sigma).clamp(0.0, 1.0);
                g[i] = (sky + neb + rng_gauss(&mut seed) * sigma).clamp(0.0, 1.0);
                b[i] = (sky + neb + rng_gauss(&mut seed) * sigma).clamp(0.0, 1.0);
            }
        }
        AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default()).unwrap()
    };

    let faint = make_frame(0.004, 0.0006, 0x1111_2222);
    let faint_cfg = suggest_auto_ghs(&compute_stats(&faint));
    let f_sky = ghs_scalar(0.004, &faint_cfg);
    let f_lo = ghs_scalar(0.004 - 0.0006, &faint_cfg);
    let f_hi = ghs_scalar(0.004 + 0.0006, &faint_cfg);
    let f_span = f_hi - f_lo;
    println!(
        "=== Audit Probe: Auto-GHS faint D={:.2} SP={:.5} sky={f_sky:.3} ±1σ=[{f_lo:.3}, {f_hi:.3}] span={f_span:.3} ===",
        faint_cfg.stretch_factor, faint_cfg.symmetry_point
    );
    assert!(faint_cfg.stretch_factor < 8.5, "D stuck near ceiling: {}", faint_cfg.stretch_factor);
    assert!((0.06..=0.16).contains(&f_sky), "faint sky={f_sky:.3}");
    assert!(f_span <= 0.07, "faint noise span={f_span:.3}");

    let bright = make_frame(0.06, 0.004, 0x3333_4444);
    let bright_cfg = suggest_auto_ghs(&compute_stats(&bright));
    let b_sky = ghs_scalar(0.06, &bright_cfg);
    println!(
        "=== Audit Probe: Auto-GHS bright D={:.2} SP={:.5} sky={b_sky:.3} ===",
        bright_cfg.stretch_factor, bright_cfg.symmetry_point
    );
    assert!((0.09..=0.16).contains(&b_sky), "bright sky={b_sky:.3}");

    // Smooth monotonic LUT on [0.002, 0.02]
    let ramp_vals: Vec<f32> = (0..256)
        .map(|x| 0.002 + (0.020 - 0.002) * x as f32 / 255.0)
        .collect();
    let ramp = AstroImage::from_planes(
        256,
        1,
        ramp_vals.clone(),
        ramp_vals.clone(),
        ramp_vals,
        ColorSpace::Linear,
        ImageMetadata::default(),
    )
    .unwrap();
    let ramp_out = apply_ghs(&ramp, &faint_cfg);
    let mut max_step = 0.0_f32;
    for x in 1..256 {
        let d = ramp_out.r[x] - ramp_out.r[x - 1];
        assert!(d >= -1e-6, "non-monotonic LUT at {x}: {d}");
        max_step = max_step.max(d);
    }
    assert!(max_step < 0.05, "coarse LUT step detected: {max_step}");

    // BP-subtracted color ratio preserves saturation above pedestal
    let warm = AstroImage::from_planes(
        1,
        1,
        vec![0.04],
        vec![0.015],
        vec![0.01],
        ColorSpace::Linear,
        ImageMetadata::default(),
    )
    .unwrap();
    let cfg_color = GhsConfig {
        enabled: true,
        stretch_factor: 4.0,
        local_intensity: 1.5,
        symmetry_point: 0.01,
        shadow_protection: 0.0,
        highlight_protection: 0.95,
        black_point: 0.008,
        color_blend: 1.0,
        pollution_rolloff: 0.0,
    };
    let out_warm = apply_ghs(&warm, &cfg_color);
    let out_px = out_warm.sample_pixel(0, 0).unwrap();
    let sat_ratio = (out_px[0] - out_px[2]) / out_px[0].max(1e-5);
    let raw_ratio = (0.04 - 0.01) / 0.04;
    let bp_ratio = ((0.04 - 0.008) - (0.01 - 0.008)) / (0.04 - 0.008);
    assert!(
        sat_ratio > raw_ratio * 1.05 && (sat_ratio - bp_ratio).abs() < 0.15,
        "expected BP-subtracted color saturation near {bp_ratio:.3} (> {raw_ratio:.3}), got {sat_ratio:.3}"
    );
}

#[test]
fn clahe_guards_stretched_sky_and_interpolates_ramps() {
    let (w, h) = (256_u32, 256_u32);
    let n = (w * h) as usize;
    let mut seed = 0xCAFE_BABE_u64;
    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let t = ((x as f32 - 112.0) / 24.0).clamp(0.0, 1.0);
            let blend = t * t * (3.0 - 2.0 * t);
            let sky = 0.13_f32;
            let neb = 0.36 + 0.05 * (x as f32 * 0.25).sin() * (y as f32 * 0.22).cos();
            let noise = rng_gauss(&mut seed) * 0.015;
            let v = (sky + blend * (neb - sky) + noise).clamp(0.0, 1.0);
            let i = y * w as usize + x;
            r[i] = v;
            g[i] = v;
            b[i] = v;
        }
    }
    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::NonLinear, ImageMetadata::default())
        .unwrap();
    let res = apply_local_contrast_masked(&img, &LocalContrastConfig::default(), true);
    let sky_before = patch_std(&img, 4, 4, 80, 80);
    let sky_after = patch_std(&res.image, 4, 4, 80, 80);
    let ratio = sky_after / sky_before.max(1e-6);
    let neb_before = patch_std(&img, 160, 48, 240, 208);
    let neb_after = patch_std(&res.image, 160, 48, 240, 208);
    println!(
        "=== Audit Probe: CLAHE sky noise ratio={ratio:.3}× (before={sky_before:.5} after={sky_after:.5}), neb std {neb_before:.4} -> {neb_after:.4} ({:.2}×), global contrast {:.3} -> {:.3} ===",
        neb_after / neb_before.max(1e-6),
        res.local_contrast_before,
        res.local_contrast_after
    );
    assert!(ratio <= 1.05, "CLAHE boosted sky noise by {ratio:.3}×");
    assert!(
        neb_after > neb_before * 1.15 && res.local_contrast_after > res.local_contrast_before * 1.10,
        "expected nebula contrast lift: global {} -> {}, neb {neb_before:.4} -> {neb_after:.4}",
        res.local_contrast_before,
        res.local_contrast_after
    );

    // Smooth gradient ramp has no discrete 256-bin banding steps.
    let (rw, rh) = (256_u32, 64_u32);
    let mut rr = vec![0.0_f32; (rw * rh) as usize];
    for y in 0..rh as usize {
        for x in 0..rw as usize {
            rr[y * rw as usize + x] = 0.10 + 0.80 * x as f32 / (rw - 1) as f32;
        }
    }
    let ramp = AstroImage::from_planes(rw, rh, rr.clone(), rr.clone(), rr, ColorSpace::NonLinear, ImageMetadata::default())
        .unwrap();
    let ramp_res = apply_local_contrast_masked(&ramp, &LocalContrastConfig::default(), true);
    let max_jump = (1..rw as usize)
        .map(|x| (ramp_res.image.r[32 * rw as usize + x] - ramp_res.image.r[32 * rw as usize + x - 1]).abs())
        .fold(0.0_f32, f32::max);
    assert!(max_jump < 0.02, "CLAHE ramp banding jump too large: {max_jump:.4}");
}

#[test]
fn denoise_b3_scaling_and_post_stretch_sky_luma_nr() {
    let (w, h) = (160_u32, 160_u32);
    let n = (w * h) as usize;
    let mut seed = 0xD015_E001_u64;
    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let dx = x as f32 - 80.0;
            let dy = y as f32 - 80.0;
            let neb = 0.05 * (-(dx * dx + dy * dy) / (2.0 * 24.0 * 24.0)).exp();
            let i = y * w as usize + x;
            r[i] = (0.004 + neb + rng_gauss(&mut seed) * 0.0006).clamp(0.0, 1.0);
            g[i] = (0.004 + neb + rng_gauss(&mut seed) * 0.0006).clamp(0.0, 1.0);
            b[i] = (0.004 + neb + rng_gauss(&mut seed) * 0.0006).clamp(0.0, 1.0);
        }
    }
    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
        .unwrap();
    let res = denoise_wavelets(&img, &DenoiseConfig::default());
    let sky_before = patch_std(&img, 4, 4, 36, 36);
    let sky_after = patch_std(&res.image, 4, 4, 36, 36);
    let neb_before = img.sample_pixel(80, 80).unwrap()[0];
    let neb_after = res.image.sample_pixel(80, 80).unwrap()[0];
    assert!(
        sky_after <= sky_before * 0.55,
        "linear denoise too weak on faint sky: {sky_before:.6} -> {sky_after:.6}"
    );
    assert!(
        neb_after > neb_before * 0.92,
        "linear denoise flattened nebula core: {neb_before:.5} -> {neb_after:.5}"
    );

    // Post-stretch sky-masked luma NR in Step 12.
    let mut sr = vec![0.0_f32; n];
    let mut sg = vec![0.0_f32; n];
    let mut sb = vec![0.0_f32; n];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let dx = x as f32 - 80.0;
            let dy = y as f32 - 80.0;
            let neb = 0.52 * (-(dx * dx + dy * dy) / (2.0 * 18.0 * 18.0)).exp();
            let v = (0.13 + neb + rng_gauss(&mut seed) * 0.025).clamp(0.0, 1.0);
            let i = y * w as usize + x;
            sr[i] = v;
            sg[i] = v;
            sb[i] = v;
        }
    }
    let stretched = AstroImage::from_planes(w, h, sr, sg, sb, ColorSpace::NonLinear, ImageMetadata::default())
        .unwrap();
    let cc = apply_chroma_cleanup(
        &stretched,
        &ChromaCleanupConfig {
            enabled: true,
            strength: 0.0,
            luma_denoise: 0.55,
            ..Default::default()
        },
        None,
    );
    let s_sky_before = patch_std(&stretched, 4, 4, 36, 36);
    let s_sky_after = patch_std(&cc.image, 4, 4, 36, 36);
    let core_diff = (cc.image.sample_pixel(80, 80).unwrap()[0] - stretched.sample_pixel(80, 80).unwrap()[0]).abs();
    assert!(
        s_sky_after < s_sky_before * 0.85,
        "post-stretch sky luma NR too weak: {s_sky_before:.5} -> {s_sky_after:.5}"
    );
    assert!(core_diff < 0.01, "post-stretch sky luma NR altered bright nebula core: {core_diff:.5}");
}

#[test]
fn deconvolution_order_isotropy_tv_and_auto_psf() {
    assert_eq!(PipelineStep::Deconvolution.number(), 8);
    assert_eq!(PipelineStep::StarRemoval.number(), 9);

    let (w, h) = (128_u32, 128_u32);
    let n = (w * h) as usize;
    let mut seed = 0xDEC0_0001_u64;
    let mut r = vec![0.0_f32; n];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let dx = x as f32 - 64.0;
            let dy = y as f32 - 64.0;
            let star = 0.50 * (-(dx * dx + dy * dy) / (2.0 * 2.0 * 2.0)).exp();
            r[y * w as usize + x] = (0.02 + star + rng_gauss(&mut seed) * 0.001).clamp(0.0, 1.0);
        }
    }
    let img = AstroImage::from_planes(w, h, r.clone(), r.clone(), r, ColorSpace::Linear, ImageMetadata::default())
        .unwrap();
    let cfg = DeconvolutionConfig {
        enabled: true,
        auto_psf: true,
        psf_sigma: 0.9,
        iterations: 8,
        regularization: 0.25,
        dering_threshold: 3.0,
        amount: 0.85,
        ..Default::default()
    };
    let auto_res = deconvolve_rl_with_psf(&img, &cfg, Some(2.0 * 2.3548));
    let manual_res = deconvolve_rl_with_psf(
        &img,
        &DeconvolutionConfig {
            auto_psf: false,
            ..cfg
        },
        Some(2.0 * 2.3548),
    );
    assert!(
        (auto_res.image.sample_pixel(64, 64).unwrap()[0] - manual_res.image.sample_pixel(64, 64).unwrap()[0]).abs() > 1e-3,
        "expected auto_psf to apply measured FWHM"
    );

    let sky_before = patch_std(&img, 4, 4, 36, 36);
    let sky_after = patch_std(&auto_res.image, 4, 4, 36, 36);
    assert!(
        sky_after / sky_before.max(1e-6) < 1.05,
        "RL-TV amplified sky noise: {sky_before:.5} -> {sky_after:.5}"
    );

    // Check radial symmetry (horizontal vs diagonal at ~2.8 px using bilinear sample).
    let sample_bilerp = |im: &AstroImage, x: f32, y: f32| -> f32 {
        let x0 = x.floor() as u32;
        let y0 = y.floor() as u32;
        let fx = x - x0 as f32;
        let fy = y - y0 as f32;
        let p00 = im.sample_pixel(x0, y0).unwrap()[0];
        let p10 = im.sample_pixel(x0 + 1, y0).unwrap()[0];
        let p01 = im.sample_pixel(x0, y0 + 1).unwrap()[0];
        let p11 = im.sample_pixel(x0 + 1, y0 + 1).unwrap()[0];
        (p00 * (1.0 - fx) + p10 * fx) * (1.0 - fy) + (p01 * (1.0 - fx) + p11 * fx) * fy
    };
    let h_val = sample_bilerp(&auto_res.image, 64.0 + 2.8284, 64.0);
    let d_val = sample_bilerp(&auto_res.image, 64.0 + 2.0, 64.0 + 2.0);
    assert!(
        (h_val - d_val).abs() < 0.025,
        "non-isotropic Moffat PSF detected: horiz={h_val:.4} diag={d_val:.4}"
    );
}

#[test]
fn star_recomposition_matched_ghs_curve() {
    let (w, h) = (96_u32, 96_u32);
    let n = (w * h) as usize;
    let mut sl_r = vec![0.0_f32; n];
    let mut sl_g = vec![0.0_f32; n];
    let mut sl_b = vec![0.0_f32; n];
    let mut st_r = vec![0.0_f32; n];
    let mut st_g = vec![0.0_f32; n];
    let mut st_b = vec![0.0_f32; n];
    let mut or_r = vec![0.0_f32; n];
    let mut or_g = vec![0.0_f32; n];
    let mut or_b = vec![0.0_f32; n];

    for y in 0..h as usize {
        for x in 0..w as usize {
            let dx = x as f32 - 48.0;
            let dy = y as f32 - 48.0;
            let neb = 0.04 * (-(dx * dx + dy * dy) / (2.0 * 20.0 * 20.0)).exp();
            let sdx = x as f32 - 36.0;
            let sdy = y as f32 - 36.0;
            let star = 0.35 * (-(sdx * sdx + sdy * sdy) / (2.0 * 1.8 * 1.8)).exp();
            let i = y * w as usize + x;
            sl_r[i] = 0.004 + neb;
            sl_g[i] = 0.004 + neb * 0.8;
            sl_b[i] = 0.004 + neb * 0.9;
            st_r[i] = star;
            st_g[i] = star * 0.9;
            st_b[i] = star * 0.65;
            or_r[i] = (sl_r[i] + st_r[i]).clamp(0.0, 1.0);
            or_g[i] = (sl_g[i] + st_g[i]).clamp(0.0, 1.0);
            or_b[i] = (sl_b[i] + st_b[i]).clamp(0.0, 1.0);
        }
    }
    let starless_lin = AstroImage::from_planes(w, h, sl_r, sl_g, sl_b, ColorSpace::Linear, ImageMetadata::default()).unwrap();
    let stars_lin = AstroImage::from_planes(w, h, st_r, st_g, st_b, ColorSpace::Linear, ImageMetadata::default()).unwrap();
    let orig_lin = AstroImage::from_planes(w, h, or_r, or_g, or_b, ColorSpace::Linear, ImageMetadata::default()).unwrap();

    let ghs_cfg = suggest_auto_ghs(&compute_stats(&starless_lin));
    let starless_nl = apply_ghs(&starless_lin, &ghs_cfg);
    let expected = apply_ghs(&orig_lin, &ghs_cfg);
    let rec = recompose_stars_matched(
        &starless_nl,
        &starless_lin,
        &stars_lin,
        &ghs_cfg,
        &StarRecomposeConfig {
            star_stretch: 3.0,
            star_saturation: 0.0,
            star_size_reduction: 0.0,
            opacity: 1.0,
            ..Default::default()
        },
    );
    let max_err = (0..n)
        .map(|i| {
            (rec.image.r[i] - expected.r[i])
                .abs()
                .max((rec.image.g[i] - expected.g[i]).abs())
                .max((rec.image.b[i] - expected.b[i]).abs())
        })
        .fold(0.0_f32, f32::max);
    assert!(max_err < 0.02, "matched recompose diverged from apply_ghs(orig): max_err={max_err:.4}");
}

#[test]
fn color_calibration_ignores_ha_nebula_pollution() {
    let (w, h) = (160_u32, 160_u32);
    let n = (w * h) as usize;
    let mut r = vec![0.01_f32; n];
    let mut g = vec![0.01_f32; n];
    let mut b = vec![0.01_f32; n];

    // Bright Hα red nebula covering a large region.
    for y in 40..120 {
        for x in 40..120 {
            let dx = x as f32 - 80.0;
            let dy = y as f32 - 80.0;
            let neb = (-(dx * dx + dy * dy) / (2.0 * 24.0 * 24.0)).exp();
            let i = y * w as usize + x;
            r[i] += 0.25 * neb;
            g[i] += 0.02 * neb;
            b[i] += 0.03 * neb;
        }
    }

    // 15 neutral white Gaussian stars in clean sky around the border.
    let star_coords: [(f32, f32); 15] = [
        (16.0, 16.0), (48.0, 16.0), (80.0, 16.0), (112.0, 16.0), (144.0, 16.0),
        (16.0, 144.0), (48.0, 144.0), (80.0, 144.0), (112.0, 144.0), (144.0, 144.0),
        (16.0, 56.0), (16.0, 104.0), (144.0, 56.0), (144.0, 104.0), (144.0, 80.0),
    ];
    for &(sx, sy) in &star_coords {
        for y in 0..h as usize {
            for x in 0..w as usize {
                let dx = x as f32 - sx;
                let dy = y as f32 - sy;
                let s = 0.35 * (-(dx * dx + dy * dy) / (2.0 * 1.6 * 1.6)).exp();
                let i = y * w as usize + x;
                r[i] = (r[i] + s).clamp(0.0, 1.0);
                g[i] = (g[i] + s).clamp(0.0, 1.0);
                b[i] = (b[i] + s).clamp(0.0, 1.0);
            }
        }
    }

    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
        .unwrap();
    let res = calibrate_colors(&img, &ColorCalConfig::default());
    assert!(
        (0.85..=1.15).contains(&res.applied_gains[0]),
        "Hα nebula skewed red gain: {:?}",
        res.applied_gains
    );
}

#[test]
fn star_correction_handles_faint_and_many_stars_without_floor_lift() {
    let (w, h) = (256_u32, 256_u32);
    let n = (w * h) as usize;
    let sky = 0.004_f32;
    let sigma = 0.0005_f32;
    let mut seed = 0x57A2_C022_u64;
    let mut r = vec![0.0_f32; n];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let mut val = sky;
            for gy in 0..10 {
                let sy = 24.0 + gy as f32 * 22.0;
                for gx in 0..10 {
                    let sx = 24.0 + gx as f32 * 22.0;
                    let dx = x as f32 - sx;
                    let dy = y as f32 - sy;
                    if dx.abs() <= 7.0 && dy.abs() <= 7.0 {
                        val += 0.006 * (-(dx * dx + dy * dy) / (2.0 * 1.8 * 1.8)).exp();
                    }
                }
            }
            r[y * w as usize + x] = (val + rng_gauss(&mut seed) * sigma).clamp(0.0, 1.0);
        }
    }
    let img = AstroImage::from_planes(w, h, r.clone(), r.clone(), r, ColorSpace::Linear, ImageMetadata::default())
        .unwrap();
    let res = correct_stars(&img, &StarCorrectionConfig::default());
    assert!(
        res.stars_detected > 80,
        "expected > 80 faint stars detected, got {}",
        res.stars_detected
    );

    // Check sky floor in margin ring around a star is not lifted.
    let mut ring_vals = Vec::new();
    for y in 0..h as usize {
        for x in 0..w as usize {
            let d = ((x as f32 - 24.0).powi(2) + (y as f32 - 24.0).powi(2)).sqrt();
            if (5.0..=8.0).contains(&d) {
                ring_vals.push(res.image.r[y * w as usize + x]);
            }
        }
    }
    ring_vals.sort_by(f32::total_cmp);
    let med = ring_vals[ring_vals.len() / 2];
    assert!(
        med <= sky + 0.5 * sigma,
        "star correction lifted sky floor: med={med:.6} (sky={sky}, σ={sigma})"
    );
}

#[test]
fn background_extraction_shared_pedestal_and_default_model() {
    assert_eq!(BackgroundConfig::default().model_kind, SurfaceModel::PolyDegree2);

    let (w, h) = (160_u32, 160_u32);
    let n = (w * h) as usize;
    let mut seed = 0xBAC0_0001_u64;
    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let xn = x as f32 / (w - 1) as f32;
            let base = 0.004 + 0.002 * xn;
            let i = y * w as usize + x;
            r[i] = (base + rng_gauss(&mut seed) * 0.0006).clamp(0.0, 1.0);
            g[i] = (base + rng_gauss(&mut seed) * 0.0006).clamp(0.0, 1.0);
            b[i] = (base + rng_gauss(&mut seed) * 0.0006).clamp(0.0, 1.0);
        }
    }
    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
        .unwrap();
    let res = extract_background(&img, &BackgroundConfig::default());
    let clipped = (0..n)
        .filter(|&i| res.image.r[i] == 0.0 || res.image.g[i] == 0.0 || res.image.b[i] == 0.0)
        .count();
    assert_eq!(clipped, 0, "expected zero clipped sky pixels, got {clipped}");

    let st = compute_stats(&res.image);
    let meds = [st.channels[0].median, st.channels[1].median, st.channels[2].median];
    let spread = meds.into_iter().fold(0.0_f32, f32::max) - meds.into_iter().fold(1.0_f32, f32::min);
    assert!(spread < 0.0005, "expected neutral shared pedestal, meds={meds:?}");
}

fn gauss_blur_plane(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let rad = (sigma * 3.0).ceil() as isize;
    let kernel: Vec<f32> = (-rad..=rad)
        .map(|d| (-(d * d) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let ksum: f32 = kernel.iter().sum();
    let mut tmp = vec![0.0_f32; w * h];
    let mut out = vec![0.0_f32; w * h];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut acc = 0.0_f32;
            for (j, &kv) in kernel.iter().enumerate() {
                let sx = (x as isize + j as isize - rad).clamp(0, w as isize - 1) as usize;
                acc += src[row + sx] * kv;
            }
            tmp[row + x] = acc / ksum;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0_f32;
            for (j, &kv) in kernel.iter().enumerate() {
                let sy = (y as isize + j as isize - rad).clamp(0, h as isize - 1) as usize;
                acc += tmp[sy * w + x] * kv;
            }
            out[y * w + x] = acc / ksum;
        }
    }
    out
}

fn turbulent_nebula_field(w: usize, h: usize, seed: &mut u64) -> Vec<f32> {
    let n = w * h;
    let mut field = vec![0.0_f32; n];
    for (oct, s) in [(1.0_f32, 24.0_f32), (0.6, 10.0), (0.4, 4.0), (0.25, 1.8)] {
        let white: Vec<f32> = (0..n).map(|_| rng_gauss(seed)).collect();
        let b = gauss_blur_plane(&white, w, h, s);
        let sd = (b.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt().max(1e-6);
        for i in 0..n {
            field[i] += oct * (1.0 - (b[i] / sd).abs());
        }
    }
    let env_white: Vec<f32> = (0..n).map(|_| rng_gauss(seed)).collect();
    let env = gauss_blur_plane(&env_white, w, h, 60.0);
    let esd = (env.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt().max(1e-6);
    field
        .iter()
        .zip(&env)
        .map(|(v, e)| ((v - 0.6).max(0.0) * (0.5 + 0.5 * (e / esd).tanh())).max(0.0))
        .collect()
}

fn band_correlation(
    a: &[f32],
    t: &[f32],
    w: usize,
    h: usize,
    s1: f32,
    s2: f32,
    region: &[bool],
) -> f32 {
    let a1 = if s1 > 0.0 {
        gauss_blur_plane(a, w, h, s1)
    } else {
        a.to_vec()
    };
    let a2 = gauss_blur_plane(a, w, h, s2);
    let t1 = if s1 > 0.0 {
        gauss_blur_plane(t, w, h, s1)
    } else {
        t.to_vec()
    };
    let t2 = gauss_blur_plane(t, w, h, s2);
    let (mut sab, mut saa, mut stt) = (0.0_f64, 0.0_f64, 0.0_f64);
    for i in 0..a.len() {
        if !region[i] {
            continue;
        }
        let da = (a1[i] - a2[i]) as f64;
        let dt = (t1[i] - t2[i]) as f64;
        sab += da * dt;
        saa += da * da;
        stt += dt * dt;
    }
    (sab / (saa.sqrt() * stt.sqrt()).max(1e-20)) as f32
}

#[test]
fn star_removal_preserves_star_free_turbulent_nebula() {
    let (w, h) = (512_usize, 512_usize);
    let sky = 0.004_f32;
    let sigma = 0.0006_f32;
    let neb_amp = 0.006_f32;
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;

    let neb = turbulent_nebula_field(w, h, &mut seed);
    let truth: Vec<f32> = gauss_blur_plane(
        &neb.iter().map(|v| sky + neb_amp * v).collect::<Vec<_>>(),
        w,
        h,
        1.3,
    );
    let noisy: Vec<f32> = truth
        .iter()
        .map(|&v| (v + sigma * (v / sky).sqrt() * rng_gauss(&mut seed)).clamp(0.0, 1.0))
        .collect();
    let img = AstroImage::from_planes(
        w as u32,
        h as u32,
        noisy.clone(),
        noisy.iter().map(|v| v * 0.8).collect(),
        noisy.iter().map(|v| v * 0.9).collect(),
        ColorSpace::Linear,
        ImageMetadata::default(),
    )
    .unwrap();

    let region: Vec<bool> = (0..(w * h))
        .map(|i| {
            let x = i % w;
            let y = i / w;
            x >= 16 && y >= 16 && x < w - 16 && y < h - 16 && truth[i] >= sky + 0.0015
        })
        .collect();

    let res = remove_stars(&img, &StarRemovalConfig::default());
    let corr_2_4 = band_correlation(&res.starless.r, &truth, w, h, 2.0, 4.0, &region);
    let corr_4_8 = band_correlation(&res.starless.r, &truth, w, h, 4.0, 8.0, &region);
    println!(
        "star-free nebula: masked={:.2}%, corr[2-4]={corr_2_4:.3}, corr[4-8]={corr_4_8:.3}",
        res.star_pixel_ratio * 100.0
    );
    assert!(
        res.star_pixel_ratio < 0.03,
        "false-positive star mask too high on star-free nebula: {:.2}%",
        res.star_pixel_ratio * 100.0
    );
    assert!(
        corr_2_4 > 0.90,
        "2-4px filament correlation degraded: {corr_2_4:.3}"
    );
    assert!(
        corr_4_8 > 0.90,
        "4-8px filament correlation degraded: {corr_4_8:.3}"
    );
}

#[test]
fn full_pipeline_preserves_continuous_nebula_filaments() {
    let (w, h) = (512_usize, 512_usize);
    let sky = 0.004_f32;
    let sigma = 0.0006_f32;
    let neb_amp = 0.006_f32;
    let mut seed = 0x517C_C1B7_2722_0A95_u64;

    let neb = turbulent_nebula_field(w, h, &mut seed);
    let truth_lin: Vec<f32> = gauss_blur_plane(
        &neb.iter().map(|v| sky + neb_amp * v).collect::<Vec<_>>(),
        w,
        h,
        1.3,
    );

    let mut star_plane = vec![0.0_f32; w * h];
    let mut star_pos = Vec::new();
    let mut next_u = || {
        seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 11) as f64 / (1_u64 << 53) as f64).max(1e-12)
    };
    for _ in 0..200 {
        let sx = next_u() as f32 * w as f32;
        let sy = next_u() as f32 * h as f32;
        let peak = (0.003 * (1.0 / next_u().powf(0.9)) as f32).min(0.9);
        star_pos.push((sx, sy));
        let s = 1.4_f32;
        for dy in -12_i32..=12 {
            for dx in -12_i32..=12 {
                let x = sx as i32 + dx;
                let y = sy as i32 + dy;
                if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                    continue;
                }
                let d2 = (x as f32 - sx).powi(2) + (y as f32 - sy).powi(2);
                star_plane[y as usize * w + x as usize] +=
                    peak * ((-d2 / (2.0 * s * s)).exp() + 0.03 * (1.0 + d2 / 9.0).powf(-1.5));
            }
        }
    }

    let obs_r: Vec<f32> = truth_lin
        .iter()
        .zip(&star_plane)
        .map(|(&t, &s)| {
            let v = t + s;
            (v + sigma * (v / sky).sqrt() * rng_gauss(&mut seed)).clamp(0.0, 1.0)
        })
        .collect();
    let obs = AstroImage::from_planes(
        w as u32,
        h as u32,
        obs_r.clone(),
        obs_r.iter().map(|v| v * 0.8).collect(),
        obs_r.iter().map(|v| v * 0.9).collect(),
        ColorSpace::Linear,
        ImageMetadata::default(),
    )
    .unwrap();
    let truth_img = AstroImage::from_planes(
        w as u32,
        h as u32,
        truth_lin.clone(),
        truth_lin.iter().map(|v| v * 0.8).collect(),
        truth_lin.iter().map(|v| v * 0.9).collect(),
        ColorSpace::Linear,
        ImageMetadata::default(),
    )
    .unwrap();

    let region: Vec<bool> = (0..(w * h))
        .map(|i| {
            let x = (i % w) as f32;
            let y = (i / w) as f32;
            if truth_lin[i] < sky + 0.0015
                || x < 16.0
                || y < 16.0
                || x > w as f32 - 16.0
                || y > h as f32 - 16.0
            {
                return false;
            }
            !star_pos
                .iter()
                .any(|&(sx, sy)| (sx - x).powi(2) + (sy - y).powi(2) < 100.0)
        })
        .collect();

    let dc = deconvolve_rl_with_psf(&obs, &DeconvolutionConfig::default(), None).image;
    let sr = remove_stars(&dc, &StarRemovalConfig::default());
    let dn = denoise_wavelets(&sr.starless, &DenoiseConfig::default()).image;
    let ghs_cfg = suggest_auto_ghs(&compute_stats(&dn));
    let st = apply_ghs(&dn, &ghs_cfg);
    let truth_st = apply_ghs(&truth_img, &ghs_cfg);
    let cc = apply_chroma_cleanup(&st, &ChromaCleanupConfig::default(), None).image;
    let lc = apply_local_contrast_masked(&cc, &LocalContrastConfig::default(), true).image;

    let corr_2_4 = band_correlation(&lc.r, &truth_st.r, w, h, 2.0, 4.0, &region);
    let hp: Vec<f32> = lc
        .r
        .iter()
        .zip(gauss_blur_plane(&lc.r, w, h, 1.5))
        .map(|(x, b)| x - b)
        .collect();
    let mut stds = Vec::new();
    for by in (16..h - 32).step_by(16) {
        for bx in (16..w - 32).step_by(16) {
            let mut vals = Vec::new();
            for y in by..(by + 16) {
                for x in bx..(bx + 16) {
                    if region[y * w + x] {
                        vals.push(hp[y * w + x]);
                    }
                }
            }
            if vals.len() < 200 {
                continue;
            }
            let m = vals.iter().sum::<f32>() / vals.len() as f32;
            stds.push((vals.iter().map(|q| (q - m) * (q - m)).sum::<f32>() / vals.len() as f32).sqrt());
        }
    }
    let m = stds.iter().sum::<f32>() / stds.len().max(1) as f32;
    let patch_cv = (stds.iter().map(|s| (s - m) * (s - m)).sum::<f32>() / stds.len().max(1) as f32).sqrt()
        / m.max(1e-6);

    println!(
        "full pipeline nebula: masked={:.2}%, corr[2-4]={corr_2_4:.3}, patch_cv={patch_cv:.3}",
        sr.star_pixel_ratio * 100.0
    );
    assert!(corr_2_4 > 0.65, "2-4px filament correlation too low: {corr_2_4:.3}");
    assert!(patch_cv < 0.30, "texture patchiness CV too high: {patch_cv:.3}");
}
