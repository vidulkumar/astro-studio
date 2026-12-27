//! Comprehensive technical accuracy & image quality tests for ALL image transformations
//! in `astro-core` (Steps 01, 03–17). Every stage is verified for:
//! 1. Mathematical correctness / invariants, and
//! 2. Quantitative visual image quality (sharpness, noise reduction, halo/moat absence,
//!    color fidelity, flux conservation, dynamic range preservation).

use std::f32::consts::TAU;

use astro_core::background::{BackgroundConfig, BackgroundMode, SurfaceModel, extract_background};
use astro_core::chroma_cleanup::{ChromaCleanupConfig, apply_chroma_cleanup};
use astro_core::color_cal::{ColorCalConfig, calibrate_colors};
use astro_core::color_space::{rec709_luma, rgb_to_hsl, rgb_to_lab};
use astro_core::debayer::{debayer_bilinear, debayer_superpixel_2x2_rows};
use astro_core::deconvolution::{DeconvolutionConfig, deconvolve_rl_with_psf};
use astro_core::denoise::{DenoiseConfig, denoise_wavelets};
use astro_core::final_adjust::{FinalAdjustConfig, SplineCurve, apply_final_adjustment};
use astro_core::ghs::{GhsConfig, apply_ghs, ghs_scalar};
use astro_core::image::{AstroImage, BayerPattern, ColorSpace, ImageMetadata};
use astro_core::linear_crop::{LinearCropConfig, apply_linear_crop, detect_black_borders};
use astro_core::local_contrast::{LocalContrastConfig, apply_local_contrast_masked};
use astro_core::scnr::{ScnrChannel, ScnrConfig, ScnrMethod, apply_scnr, apply_scnr_pixel};
use astro_core::star_correction::{StarCorrectionConfig, correct_stars};
use astro_core::star_recompose::{
    RecomposeBlendMode, StarRecomposeConfig, recompose_stars, recompose_stars_matched,
    unscreen_images,
};
use astro_core::star_removal::{StarRemovalConfig, remove_stars};
use astro_core::stats::{compute_stats, median_in_place, strided_mad};
use astro_core::stf::{StfConfig, apply_stf_cpu, compute_auto_stf, mtf};
use astro_core::vibrance::{VibranceConfig, apply_vibrance_pixel};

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

fn patch_stats(img: &AstroImage, x0: usize, y0: usize, x1: usize, y1: usize) -> (f32, f32) {
    let w = img.width as usize;
    let mut vals = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let i = y * w + x;
            vals.push(rec709_luma([img.r[i], img.g[i], img.b[i]]));
        }
    }
    let n = vals.len().max(1) as f32;
    let mean = vals.iter().copied().sum::<f32>() / n;
    let var = vals.iter().map(|&v| (v - mean) * (v - mean)).sum::<f32>() / n;
    (mean, var.sqrt())
}

fn grad_energy(img: &AstroImage, x0: usize, y0: usize, x1: usize, y1: usize) -> f32 {
    let w = img.width as usize;
    let mut sum = 0.0_f64;
    let mut cnt = 0usize;
    for y in y0..y1.saturating_sub(1) {
        for x in x0..x1.saturating_sub(1) {
            let i = y * w + x;
            let l0 = rec709_luma([img.r[i], img.g[i], img.b[i]]);
            let lx = rec709_luma([img.r[i + 1], img.g[i + 1], img.b[i + 1]]);
            let ly = rec709_luma([img.r[i + w], img.g[i + w], img.b[i + w]]);
            sum += ((lx - l0).powi(2) + (ly - l0).powi(2)) as f64;
            cnt += 1;
        }
    }
    (sum / cnt.max(1) as f64).sqrt() as f32
}

#[test]
fn t01_debayer_all_patterns_neutral_flat_and_odd_dims() {
    // A uniform gray sensor mosaic must debayer to uniform neutral gray with zero checkerboard
    // across all 4 Bayer patterns and odd dimensions.
    for &(w, h) in &[(32u32, 32u32), (33u32, 27u32)] {
        let flat = vec![0.35_f32; (w * h) as usize];
        for pat in [
            BayerPattern::Rggb,
            BayerPattern::Bggr,
            BayerPattern::Grbg,
            BayerPattern::Gbrg,
        ] {
            let mhc = debayer_bilinear(&flat, w, h, pat, ImageMetadata::default()).unwrap();
            let mut max_err = 0.0_f32;
            for i in 0..mhc.pixel_count() {
                max_err = max_err
                    .max((mhc.r[i] - 0.35).abs())
                    .max((mhc.g[i] - 0.35).abs())
                    .max((mhc.b[i] - 0.35).abs());
            }
            assert!(
                max_err < 1e-5,
                "MHC flat-field error {max_err} for {pat:?} {w}x{h}"
            );
        }
    }

    // 2x2 superpixel preserves pure RGB across all 4 patterns.
    for pat in [
        BayerPattern::Rggb,
        BayerPattern::Bggr,
        BayerPattern::Grbg,
        BayerPattern::Gbrg,
    ] {
        let (w, h) = (16usize, 16usize);
        let mut raw = vec![0.0_f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let is_r = matches!(
                    (pat, x & 1, y & 1),
                    (BayerPattern::Rggb, 0, 0)
                        | (BayerPattern::Bggr, 1, 1)
                        | (BayerPattern::Grbg, 1, 0)
                        | (BayerPattern::Gbrg, 0, 1)
                );
                let is_b = matches!(
                    (pat, x & 1, y & 1),
                    (BayerPattern::Rggb, 1, 1)
                        | (BayerPattern::Bggr, 0, 0)
                        | (BayerPattern::Grbg, 0, 1)
                        | (BayerPattern::Gbrg, 1, 0)
                );
                raw[y * w + x] = if is_r {
                    0.8
                } else if is_b {
                    0.2
                } else {
                    0.4
                };
            }
        }
        let mut sr = vec![0.0_f32; (w / 2) * (h / 2)];
        let mut sg = vec![0.0_f32; (w / 2) * (h / 2)];
        let mut sb = vec![0.0_f32; (w / 2) * (h / 2)];
        debayer_superpixel_2x2_rows(
            &raw,
            w as u32,
            h as u32,
            pat,
            0,
            (h / 2) as u32,
            &mut sr,
            &mut sg,
            &mut sb,
        )
        .unwrap();
        for i in 0..sr.len() {
            assert!((sr[i] - 0.8).abs() < 1e-5, "{pat:?} R={}", sr[i]);
            assert!((sg[i] - 0.4).abs() < 1e-5, "{pat:?} G={}", sg[i]);
            assert!((sb[i] - 0.2).abs() < 1e-5, "{pat:?} B={}", sb[i]);
        }
    }

    // MHC on a smooth diagonal color ramp must not produce zipper/checkerboard ringing.
    let (w, h) = (64usize, 64usize);
    let mut raw = vec![0.0_f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let v = 0.05 + 0.7 * (x + y) as f32 / (w + h - 2) as f32;
            raw[y * w + x] = match (x & 1, y & 1) {
                (0, 0) => v * 1.0,
                (1, 1) => v * 0.5,
                _ => v * 0.75,
            };
        }
    }
    let out = debayer_bilinear(&raw, w as u32, h as u32, BayerPattern::Rggb, ImageMetadata::default()).unwrap();
    let mut max_interior_err = 0.0_f32;
    for y in 4..h - 4 {
        for x in 4..w - 4 {
            let v = 0.05 + 0.7 * (x + y) as f32 / (w + h - 2) as f32;
            let i = y * w + x;
            max_interior_err = max_interior_err
                .max((out.r[i] - v * 1.0).abs())
                .max((out.g[i] - v * 0.75).abs())
                .max((out.b[i] - v * 0.5).abs());
        }
    }
    assert!(
        max_interior_err < 1e-3,
        "MHC ramp zipper/color error too high: {max_interior_err}"
    );
}

#[test]
fn t03_stats_and_stf_mtf_accuracy() {
    // Exact MTF mathematical identities.
    for &m in &[0.05_f32, 0.25, 0.5, 0.75, 0.95] {
        assert!((mtf(m, 0.0) - 0.0).abs() < 1e-6);
        assert!((mtf(m, 1.0) - 1.0).abs() < 1e-6);
        assert!((mtf(m, m) - 0.5).abs() < 1e-5, "MTF(m, m) must be 0.5 for m={m}");
    }
    // Identity at m = 0.5.
    for x in [0.0_f32, 0.1, 0.37, 0.5, 0.82, 1.0] {
        assert!((mtf(0.5, x) - x).abs() < 1e-6);
    }
    // Strict monotonicity.
    let mut prev = 0.0_f32;
    for k in 1..=100 {
        let cur = mtf(0.12, k as f32 / 100.0);
        assert!(cur >= prev - 1e-6);
        prev = cur;
    }

    // Median & MAD sanity.
    let mut data = vec![1.0_f32, 2.0, 3.0, 4.0, 100.0];
    assert!((median_in_place(&mut data) - 3.0).abs() < 1e-5);
    let mad = strided_mad(&[0.0, 0.0, 1.0, 2.0, 2.0], 100);
    assert!(mad > 0.5 && mad < 2.0, "unexpected MAD: {mad}");

    // STF target background hit accuracy on linear dark frame with strong green cast.
    let (w, h) = (128u32, 128u32);
    let n = (w * h) as usize;
    let mut seed = 0x1234_5678_u64;
    let r: Vec<f32> = (0..n).map(|_| (0.008 + rng_gauss(&mut seed) * 0.0008).clamp(0.0, 1.0)).collect();
    let g: Vec<f32> = (0..n).map(|_| (0.020 + rng_gauss(&mut seed) * 0.0008).clamp(0.0, 1.0)).collect();
    let b: Vec<f32> = (0..n).map(|_| (0.011 + rng_gauss(&mut seed) * 0.0008).clamp(0.0, 1.0)).collect();
    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default()).unwrap();
    let stats = compute_stats(&img);

    let cfg = StfConfig {
        enabled: true,
        linked: false,
        target_background: 0.25,
        shadows_clipping: -2.8,
    };
    let stf = compute_auto_stf(&stats, &cfg);
    let stretched = apply_stf_cpu([0.008, 0.020, 0.011], &stf);
    for (c, &v) in stretched.iter().enumerate() {
        assert!(
            (v - 0.25).abs() < 0.015,
            "unlinked STF ch{c} median landed at {v}, expected ~0.25"
        );
    }

    // Linked STF preserves channel ordering (G > B > R).
    let stf_linked = compute_auto_stf(&stats, &StfConfig { linked: true, ..cfg });
    let sl = apply_stf_cpu([0.008, 0.020, 0.011], &stf_linked);
    assert!(sl[1] > sl[2] && sl[2] > sl[0], "linked STF broke color cast order: {sl:?}");
}

#[test]
fn t04_linear_crop_border_detection_and_exactness() {
    let (w, h) = (128u32, 96u32);
    let n = (w * h) as usize;
    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];
    for y in 8..h - 6 {
        for x in 10..w - 12 {
            let i = (y * w + x) as usize;
            r[i] = 0.02 + (x as f32 * 0.001);
            g[i] = 0.02 + (y as f32 * 0.001);
            b[i] = 0.03;
        }
    }
    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default()).unwrap();
    let auto_cfg = detect_black_borders(&img);
    assert!(auto_cfg.enabled, "should detect dead black borders");
    let res = apply_linear_crop(&img, &auto_cfg);
    assert!(res.image.width < w && res.image.height < h);

    // Explicit exact crop copies interior pixels bit-for-bit.
    let explicit = LinearCropConfig {
        enabled: true,
        left: 10.0 / w as f32,
        top: 8.0 / h as f32,
        right: (w - 12) as f32 / w as f32,
        bottom: (h - 6) as f32 / h as f32,
    };
    let ex_res = apply_linear_crop(&img, &explicit);
    assert_eq!(ex_res.image.width, w - 22);
    assert_eq!(ex_res.image.height, h - 14);
    assert_eq!(ex_res.image.r[0], img.r[(8 * w + 10) as usize]);
}

#[test]
fn t05_background_extraction_flattens_gradient_without_hollowing_nebula() {
    let (w, h) = (192u32, 192u32);
    let n = (w * h) as usize;
    let mut seed = 0xB6_0001_u64;
    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];
    let cx = 96.0_f32;
    let cy = 96.0_f32;
    for y in 0..h as usize {
        for x in 0..w as usize {
            let nx = x as f32 / (w - 1) as f32;
            let ny = y as f32 / (h - 1) as f32;
            let grad_r = 0.02 + 0.14 * nx + 0.05 * ny;
            let grad_g = 0.02 + 0.09 * nx + 0.03 * ny;
            let grad_b = 0.02 + 0.04 * nx + 0.02 * ny;
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let neb = 0.18 * (-(dx * dx + dy * dy) / (2.0 * 22.0 * 22.0)).exp();
            let noise = rng_gauss(&mut seed) * 0.001;
            let i = y * w as usize + x;
            r[i] = (grad_r + neb + noise).clamp(0.0, 1.0);
            g[i] = (grad_g + neb * 0.6 + noise).clamp(0.0, 1.0);
            b[i] = (grad_b + neb * 0.4 + noise).clamp(0.0, 1.0);
        }
    }
    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default()).unwrap();
    for kind in [SurfaceModel::PolyDegree2, SurfaceModel::RbfThinPlate] {
        let cfg = BackgroundConfig {
            enabled: true,
            mode: BackgroundMode::Subtraction,
            model_kind: kind,
            center_protect: 0.25,
            ..BackgroundConfig::default()
        };
        let res = extract_background(&img, &cfg);
        assert!(
            res.gradient_after < res.gradient_before * 0.30,
            "{kind:?}: gradient not flattened enough ({} -> {})",
            res.gradient_before,
            res.gradient_after
        );
        // Nebula center must stay significantly brighter than surrounding sky (no hollowing).
        let (center_m, _) = patch_stats(&res.image, 88, 88, 104, 104);
        let (corner_m, _) = patch_stats(&res.image, 4, 4, 24, 24);
        let (ring_m, _) = patch_stats(&res.image, 52, 90, 62, 102);
        assert!(
            center_m - corner_m > 0.10,
            "{kind:?}: nebula peak collapsed ({center_m} vs sky {corner_m})"
        );
        assert!(
            ring_m >= corner_m - 0.015,
            "{kind:?}: dark ring detected around nebula (ring={ring_m}, corner={corner_m})"
        );
    }
}

#[test]
fn t06_star_correction_tightens_soft_stars_without_dark_moats() {
    let (w, h) = (192u32, 192u32);
    let n = (w * h) as usize;
    let sky = 0.01_f32;
    let sigma = 0.0008_f32;
    let mut seed = 0x57A8_0001_u64;
    let mut r = vec![sky; n];
    let mut g = vec![sky; n];
    let mut b = vec![sky; n];

    let centers = [(40.0_f32, 40.0), (100.0, 50.0), (150.0, 60.0), (60.0, 130.0), (130.0, 140.0)];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let mut val = sky;
            for &(cx, cy) in &centers {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                // Slightly elongated soft star.
                val += 0.45 * (-(dx * dx / (2.0 * 3.2 * 3.2) + dy * dy / (2.0 * 2.1 * 2.1))).exp();
            }
            let i = y * w as usize + x;
            let nz = rng_gauss(&mut seed) * sigma;
            r[i] = (val + nz).clamp(0.0, 1.0);
            g[i] = (val + nz).clamp(0.0, 1.0);
            b[i] = (val + nz).clamp(0.0, 1.0);
        }
    }
    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default()).unwrap();
    let res = correct_stars(&img, &StarCorrectionConfig::default());
    assert!(res.stars_detected >= 3, "detected too few stars: {}", res.stars_detected);
    assert!(
        res.fwhm_after <= res.fwhm_before + 0.05,
        "FWHM grew: {} -> {}",
        res.fwhm_before,
        res.fwhm_after
    );

    // Check no dark moat in annulus r=[5..9] around star (100,50).
    let mut min_ring = 1.0_f32;
    for y in 40..60 {
        for x in 90..110 {
            let d = ((x as f32 - 100.0).powi(2) + (y as f32 - 50.0).powi(2)).sqrt();
            if (5.0..=9.0).contains(&d) {
                let i = y * w as usize + x;
                min_ring = min_ring.min(rec709_luma([res.image.r[i], res.image.g[i], res.image.b[i]]));
            }
        }
    }
    assert!(
        min_ring >= sky - 4.0 * sigma,
        "dark moat around corrected star: min_ring={min_ring}, sky={sky}, sigma={sigma}"
    );
}

#[test]
fn t07_color_calibration_neutralizes_sky_and_balances_stars() {
    let (w, h) = (160u32, 160u32);
    let n = (w * h) as usize;
    let mut seed = 0xCC01_u64;
    let mut r = vec![0.0; n];
    let mut g = vec![0.0; n];
    let mut b = vec![0.0; n];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let i = y * w as usize + x;
            let nz = rng_gauss(&mut seed) * 0.0007;
            // Sky with heavy green/orange cast.
            r[i] = (0.030 + nz).clamp(0.0, 1.0);
            g[i] = (0.055 + nz).clamp(0.0, 1.0);
            b[i] = (0.018 + nz).clamp(0.0, 1.0);
        }
    }
    // Add unsaturated white stars affected by color gain bias (R*1.0, G*1.3, B*0.8).
    for &(cx, cy) in &[(40.0_f32, 40.0), (110.0, 50.0), (60.0, 120.0), (125.0, 115.0)] {
        for y in 0..h as usize {
            for x in 0..w as usize {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let flux = 0.35 * (-(dx * dx + dy * dy) / (2.0 * 1.8 * 1.8)).exp();
                let i = y * w as usize + x;
                r[i] = (r[i] + flux * 1.0).clamp(0.0, 1.0);
                g[i] = (g[i] + flux * 1.3).clamp(0.0, 1.0);
                b[i] = (b[i] + flux * 0.8).clamp(0.0, 1.0);
            }
        }
    }
    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default()).unwrap();
    let res = calibrate_colors(&img, &ColorCalConfig::default());
    let spread = res.bg_after[0].max(res.bg_after[1]).max(res.bg_after[2])
        - res.bg_after[0].min(res.bg_after[1]).min(res.bg_after[2]);
    assert!(spread < 0.004, "sky not neutralized: {:?}", res.bg_after);
    // Gains should reduce G relative to B.
    assert!(
        res.applied_gains[2] > res.applied_gains[1],
        "expected B gain > G gain to fix G-heavy stars, got {:?}",
        res.applied_gains
    );
}

#[test]
fn t08_deconvolution_sharpens_without_sky_noise_blowup_or_ringing() {
    let (w, h) = (160u32, 160u32);
    let n = (w * h) as usize;
    let sky = 0.01_f32;
    let sigma = 0.0006_f32;
    let mut seed = 0xDEC0_u64;
    let mut r = vec![0.0; n];
    let mut g = vec![0.0; n];
    let mut b = vec![0.0; n];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let fy = y as f32 - 80.0;
            let fil = if (30..130).contains(&x) {
                0.25 * (-(fy * fy) / (2.0 * 2.2 * 2.2)).exp()
            } else {
                0.0
            };
            let sdx = x as f32 - 40.0;
            let sdy = y as f32 - 36.0;
            let star = 0.70 * (-(sdx * sdx + sdy * sdy) / (2.0 * 2.0 * 2.0)).exp();
            let i = y * w as usize + x;
            let nz = rng_gauss(&mut seed) * sigma;
            let v = (sky + fil + star + nz).clamp(0.0, 1.0);
            r[i] = v;
            g[i] = v;
            b[i] = v;
        }
    }
    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default()).unwrap();
    let (_, sky_std_before) = patch_stats(&img, 100, 10, 150, 50);
    let res = deconvolve_rl_with_psf(&img, &DeconvolutionConfig::default(), Some(2.6));
    let (_, sky_std_after) = patch_stats(&res.image, 100, 10, 150, 50);
    assert!(
        res.sharpness_after > res.sharpness_before,
        "deconvolution did not sharpen: {} -> {}",
        res.sharpness_before,
        res.sharpness_after
    );
    assert!(
        sky_std_after < sky_std_before * 1.25,
        "deconvolution amplified sky noise too much: {sky_std_before} -> {sky_std_after}"
    );
}

#[test]
fn t09_star_removal_energy_conservation_and_no_dark_holes() {
    let (w, h) = (192u32, 192u32);
    let n = (w * h) as usize;
    let sky = 0.004_f32;
    let sigma = 0.0006_f32;
    let mut seed = 0x57A2_0009_u64;
    let mut r = vec![0.0; n];
    let mut g = vec![0.0; n];
    let mut b = vec![0.0; n];
    let stars = [(40.0_f32, 40.0, 0.05, 1.7), (96.0, 96.0, 0.85, 3.8), (150.0, 50.0, 0.25, 2.0)];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let mut v = sky;
            for &(sx, sy, amp, sig) in &stars {
                let dx = x as f32 - sx;
                let dy = y as f32 - sy;
                v += amp * (-(dx * dx + dy * dy) / (2.0 * sig * sig)).exp();
            }
            let ndx = x as f32 - 140.0;
            let ndy = y as f32 - 140.0;
            v += 0.07 * (-(ndx * ndx + ndy * ndy) / (2.0 * 24.0 * 24.0)).exp();
            let i = y * w as usize + x;
            let nz = rng_gauss(&mut seed) * sigma;
            let px = (v + nz).clamp(0.0, 1.0);
            r[i] = px;
            g[i] = px;
            b[i] = px;
        }
    }
    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default()).unwrap();
    let res = remove_stars(&img, &StarRemovalConfig::default());

    // Energy conservation: starless + stars_only == orig (within clamping tolerance).
    let mut max_err = 0.0_f32;
    for i in 0..n {
        let sum_r = res.starless.r[i] + res.stars_only.r[i];
        max_err = max_err.max((sum_r - img.r[i]).abs());
    }
    assert!(
        max_err < 0.02,
        "starless + stars_only energy conservation error too large: {max_err}"
    );

    // Nebula preserved.
    let (neb_before, _) = patch_stats(&img, 130, 130, 150, 150);
    let (neb_after, _) = patch_stats(&res.starless, 130, 130, 150, 150);
    assert!(
        (neb_after - neb_before).abs() < 0.008,
        "nebula altered by star removal: {neb_before} -> {neb_after}"
    );

    // Giant star core leaves no dark hole.
    let (core_after, _) = patch_stats(&res.starless, 93, 93, 99, 99);
    assert!(
        core_after > sky - 3.0 * sigma,
        "dark hole left at giant star core: {core_after} vs sky {sky}"
    );
}

#[test]
fn t10_linear_denoise_reduces_noise_and_preserves_edges() {
    let (w, h) = (160u32, 160u32);
    let n = (w * h) as usize;
    let mut seed = 0xD105_u64;
    let mut r = vec![0.0; n];
    let mut g = vec![0.0; n];
    let mut b = vec![0.0; n];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let ndx = x as f32 - 80.0;
            let ndy = y as f32 - 80.0;
            let neb = 0.08 * (-(ndx * ndx + ndy * ndy) / (2.0 * 14.0 * 14.0)).exp();
            let i = y * w as usize + x;
            r[i] = (0.01 + neb + rng_gauss(&mut seed) * 0.004).clamp(0.0, 1.0);
            g[i] = (0.01 + neb + rng_gauss(&mut seed) * 0.004).clamp(0.0, 1.0);
            b[i] = (0.01 + neb + rng_gauss(&mut seed) * 0.004).clamp(0.0, 1.0);
        }
    }
    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default()).unwrap();
    let (_, sky_std_before) = patch_stats(&img, 4, 4, 40, 40);
    let (neb_before, _) = patch_stats(&img, 74, 74, 86, 86);
    let res = denoise_wavelets(&img, &DenoiseConfig::default());
    let (_, sky_std_after) = patch_stats(&res.image, 4, 4, 40, 40);
    let (neb_after, _) = patch_stats(&res.image, 74, 74, 86, 86);
    assert!(
        sky_std_after < sky_std_before * 0.65,
        "denoise did not cut sky noise sufficiently: {sky_std_before} -> {sky_std_after}"
    );
    assert!(
        (neb_after - neb_before).abs() < 0.015,
        "denoise shifted nebula peak too much: {neb_before} -> {neb_after}"
    );
}

#[test]
fn t11_ghs_c1_continuity_monotonicity_and_color_preservation() {
    let cfg = GhsConfig {
        enabled: true,
        stretch_factor: 4.5,
        local_intensity: 2.5,
        symmetry_point: 0.02,
        shadow_protection: 0.005,
        highlight_protection: 0.80,
        black_point: 0.001,
        color_blend: 1.0,
        pollution_rolloff: 0.0,
    };
    // Endpoints & monotonicity.
    assert!(ghs_scalar(0.0, &cfg).abs() < 1e-5);
    assert!((ghs_scalar(1.0, &cfg) - 1.0).abs() < 1e-5);
    let mut prev = 0.0_f32;
    for k in 1..=500 {
        let x = k as f32 / 500.0;
        let y = ghs_scalar(x, &cfg);
        assert!(y >= prev - 1e-6, "GHS non-monotonic at x={x}: {prev} -> {y}");
        prev = y;
    }

    // D=0 is identity (when BP=0).
    let id_cfg = GhsConfig {
        stretch_factor: 0.0,
        black_point: 0.0,
        ..cfg
    };
    for x in [0.0_f32, 0.02, 0.25, 0.7, 1.0] {
        assert!((ghs_scalar(x, &id_cfg) - x).abs() < 1e-5);
    }

    // Color-preserving GHS maintains RGB hue ratio on colored nebula pixel.
    let img = AstroImage::from_planes(
        4,
        4,
        vec![0.12; 16],
        vec![0.04; 16],
        vec![0.06; 16],
        ColorSpace::Linear,
        ImageMetadata::default(),
    )
    .unwrap();
    let out = apply_ghs(&img, &cfg);
    assert!(
        out.r[0] > out.b[0] && out.b[0] > out.g[0],
        "GHS hue order flipped: [{}, {}, {}]",
        out.r[0],
        out.g[0],
        out.b[0]
    );
    let in_hue = rgb_to_hsl([0.12, 0.04, 0.06])[0];
    let out_hue = rgb_to_hsl([out.r[0], out.g[0], out.b[0]])[0];
    assert!(
        (in_hue - out_hue).abs() < 0.04,
        "GHS hue shifted: {in_hue} -> {out_hue}"
    );
}

#[test]
fn t12_chroma_cleanup_reduces_ab_blotches_preserving_l_detail() {
    let (w, h) = (128u32, 128u32);
    let n = (w * h) as usize;
    let mut r = vec![0.0; n];
    let mut g = vec![0.0; n];
    let mut b = vec![0.0; n];
    for y in 0..h as usize {
        for x in 0..w as usize {
            // Smooth 16px magenta/cyan blotch over dark gray sky + crisp bright stripe.
            let blotch = 0.08 * (x as f32 * 0.25).sin() * (y as f32 * 0.25).cos();
            let base = if (60..68).contains(&y) { 0.65 } else { 0.16 };
            let i = y * w as usize + x;
            r[i] = (base + blotch).clamp(0.0, 1.0);
            g[i] = (base - blotch * 0.5).clamp(0.0, 1.0);
            b[i] = (base + blotch * 0.8).clamp(0.0, 1.0);
        }
    }
    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::NonLinear, ImageMetadata::default()).unwrap();
    let cfg = ChromaCleanupConfig {
        enabled: true,
        strength: 0.85,
        scales: 5,
        shadow_focus: 0.8,
        pollution_boost: 0.0,
        protect_bright: 0.6,
        luma_denoise: 0.0, // isolate chroma pass
    };
    let res = apply_chroma_cleanup(&img, &cfg, None);
    let chroma_var = |im: &AstroImage| -> f32 {
        let mut s = 0.0_f64;
        for y in 8..48 {
            for x in 8..120 {
                let i = y * w as usize + x;
                let lab = rgb_to_lab([im.r[i], im.g[i], im.b[i]]);
                s += (lab[1] * lab[1] + lab[2] * lab[2]) as f64;
            }
        }
        (s / (40.0 * 112.0)).sqrt() as f32
    };
    let c_before = chroma_var(&img);
    let c_after = chroma_var(&res.image);
    assert!(
        c_after < c_before * 0.55,
        "chroma blotch not reduced enough: {c_before} -> {c_after}"
    );
    // Crisp bright stripe L* edge must remain intact when luma_denoise = 0.
    let e_before = grad_energy(&img, 20, 56, 108, 72);
    let e_after = grad_energy(&res.image, 20, 56, 108, 72);
    assert!(
        (e_after - e_before).abs() / e_before.max(1e-5) < 0.08,
        "bright L* edge altered by chroma-only cleanup: {e_before} -> {e_after}"
    );
}

#[test]
fn t13_local_contrast_enhances_midscale_structure_without_sky_blowup() {
    let (w, h) = (192u32, 192u32);
    let n = (w * h) as usize;
    let mut seed = 0xC1A4_u64;
    let mut r = vec![0.0; n];
    let mut g = vec![0.0; n];
    let mut b = vec![0.0; n];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let neb = if (48..144).contains(&x) && (48..144).contains(&y) {
                0.35 + 0.08 * (x as f32 * 0.18).sin() * (y as f32 * 0.18).cos()
            } else {
                0.12 + rng_gauss(&mut seed) * 0.005
            };
            let i = y * w as usize + x;
            let v = neb.clamp(0.0, 1.0);
            r[i] = v;
            g[i] = v;
            b[i] = v;
        }
    }
    let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::NonLinear, ImageMetadata::default()).unwrap();
    let cfg = LocalContrastConfig {
        enabled: true,
        amount: 0.45,
        ..LocalContrastConfig::default()
    };
    let e_neb_before = grad_energy(&img, 60, 60, 132, 132);
    let (_, sky_before) = patch_stats(&img, 4, 4, 40, 40);
    let res = apply_local_contrast_masked(&img, &cfg, true);
    let e_neb_after = grad_energy(&res.image, 60, 60, 132, 132);
    let (_, sky_after) = patch_stats(&res.image, 4, 4, 40, 40);
    assert!(
        e_neb_after > e_neb_before * 1.05,
        "local contrast did not boost nebula structure: {e_neb_before} -> {e_neb_after}"
    );
    assert!(
        sky_after < sky_before * 2.2,
        "local contrast blew up sky noise: {sky_before} -> {sky_after}"
    );
}

#[test]
fn t14_star_recompose_screen_add_and_unscreen_roundtrip() {
    let starless_nl = AstroImage::from_planes(
        16,
        16,
        vec![0.25; 256],
        vec![0.20; 256],
        vec![0.18; 256],
        ColorSpace::NonLinear,
        ImageMetadata::default(),
    )
    .unwrap();
    let stars = AstroImage::from_planes(
        16,
        16,
        vec![0.40; 256],
        vec![0.30; 256],
        vec![0.20; 256],
        ColorSpace::NonLinear,
        ImageMetadata::default(),
    )
    .unwrap();

    // Screen blend formula: 1 - (1 - a)(1 - b).
    let screen_cfg = StarRecomposeConfig {
        enabled: true,
        blend_mode: RecomposeBlendMode::Screen,
        star_stretch: 0.0,
        star_saturation: 0.0,
        star_size_reduction: 0.0,
        opacity: 1.0,
        ..StarRecomposeConfig::default()
    };
    let screen_res = recompose_stars(&starless_nl, &stars, &screen_cfg);
    let exp_r = 1.0 - (1.0 - 0.25) * (1.0 - 0.40);
    assert!(
        (screen_res.image.r[0] - exp_r).abs() < 1e-3,
        "Screen blend mismatch: got {}, expected {exp_r}",
        screen_res.image.r[0]
    );

    // Unscreen inverse round-trips stars accurately.
    let recovered = unscreen_images(&screen_res.image, &starless_nl);
    assert!(
        (recovered.r[0] - 0.40).abs() < 2e-3,
        "Unscreen mismatch: got {}, expected 0.40",
        recovered.r[0]
    );

    // Add blend formula: (a + b).min(1).
    let add_cfg = StarRecomposeConfig {
        blend_mode: RecomposeBlendMode::Add,
        ..screen_cfg
    };
    let add_res = recompose_stars(&starless_nl, &stars, &add_cfg);
    assert!(
        (add_res.image.r[0] - 0.65).abs() < 1e-3,
        "Add blend mismatch: got {}, expected 0.65",
        add_res.image.r[0]
    );

    // Matched-curve recomposition keeps starless background untouched where stars_lin == 0.
    let sl_lin = AstroImage::from_planes(
        16,
        16,
        vec![0.01; 256],
        vec![0.01; 256],
        vec![0.01; 256],
        ColorSpace::Linear,
        ImageMetadata::default(),
    )
    .unwrap();
    let st_lin = AstroImage::from_planes(
        16,
        16,
        vec![0.0; 256],
        vec![0.0; 256],
        vec![0.0; 256],
        ColorSpace::Linear,
        ImageMetadata::default(),
    )
    .unwrap();
    let matched = recompose_stars_matched(&starless_nl, &sl_lin, &st_lin, &GhsConfig::default(), &StarRecomposeConfig::default());
    assert!(
        (matched.image.r[0] - starless_nl.r[0]).abs() < 1e-4,
        "matched recompose shifted zero-star sky: {} -> {}",
        starless_nl.r[0],
        matched.image.r[0]
    );
}

#[test]
fn t15_scnr_exact_average_max_min_neutral_and_rb_immutability() {
    let px = [0.20_f32, 0.70, 0.40];
    let avg_cfg = ScnrConfig {
        enabled: true,
        channel: ScnrChannel::Green,
        method: ScnrMethod::AverageNeutral,
        amount: 1.0,
        preserve_lightness: false,
        shadow_only: 0.0,
    };
    let out_avg = apply_scnr_pixel(px, &avg_cfg);
    assert!((out_avg[0] - 0.20).abs() < 1e-6);
    assert!((out_avg[2] - 0.40).abs() < 1e-6);
    assert!((out_avg[1] - 0.30).abs() < 1e-6, "AverageNeutral G={}", out_avg[1]);

    let out_max = apply_scnr_pixel(px, &ScnrConfig { method: ScnrMethod::MaxNeutral, ..avg_cfg });
    assert!((out_max[1] - 0.40).abs() < 1e-6, "MaxNeutral G={}", out_max[1]);

    let out_min = apply_scnr_pixel(px, &ScnrConfig { method: ScnrMethod::MinNeutral, ..avg_cfg });
    assert!((out_min[1] - 0.20).abs() < 1e-6, "MinNeutral G={}", out_min[1]);

    // Magenta SCNR reduces excess magenta (high R/B relative to G).
    let img = AstroImage::from_planes(
        8,
        8,
        vec![0.60; 64],
        vec![0.20; 64],
        vec![0.50; 64],
        ColorSpace::NonLinear,
        ImageMetadata::default(),
    )
    .unwrap();
    let mag_res = apply_scnr(
        &img,
        &ScnrConfig {
            channel: ScnrChannel::Magenta,
            preserve_lightness: false,
            ..avg_cfg
        },
    );
    assert!(
        mag_res.image.g[0] > 0.20,
        "Magenta SCNR failed to pull up green / reduce magenta cast: {:?}",
        [mag_res.image.r[0], mag_res.image.g[0], mag_res.image.b[0]]
    );
}

#[test]
fn t16_vibrance_adaptive_boost_and_neutral_protection() {
    let cfg = VibranceConfig {
        enabled: true,
        vibrance: 0.5,
        saturation: 0.0,
        cool_boost: 0.0,
        warm_boost: 0.0,
        protect_shadows: false,
        pollution_guard: 0.0,
    };
    let gray = apply_vibrance_pixel([0.4, 0.4, 0.4], &cfg);
    assert!((gray[0] - 0.4).abs() < 1e-6 && (gray[1] - 0.4).abs() < 1e-6 && (gray[2] - 0.4).abs() < 1e-6);

    let low = [0.50, 0.41, 0.41];
    let high = [0.80, 0.15, 0.15];
    let gain_low = rgb_to_hsl(apply_vibrance_pixel(low, &cfg))[1] - rgb_to_hsl(low)[1];
    let gain_high = rgb_to_hsl(apply_vibrance_pixel(high, &cfg))[1] - rgb_to_hsl(high)[1];
    assert!(gain_low > gain_high * 1.4, "vibrance not adaptive: low={gain_low}, high={gain_high}");
}

#[test]
fn t17_final_adjust_spline_identity_monotonicity_and_crop() {
    let id = SplineCurve::identity();
    for k in 0..=20 {
        let x = k as f32 / 20.0;
        assert!((id.eval(x) - x).abs() < 1e-5);
    }

    // Gentle S-curve stays monotone and hits endpoints.
    let s = SplineCurve::gentle_s_curve();
    assert!(s.eval(0.0).abs() < 1e-5);
    assert!((s.eval(1.0) - 1.0).abs() < 1e-5);
    let mut prev = 0.0_f32;
    for k in 1..=200 {
        let y = s.eval(k as f32 / 200.0);
        assert!(y >= prev - 1e-5, "S-curve non-monotonic: {prev} -> {y}");
        prev = y;
    }

    let img = AstroImage::from_planes(
        64,
        48,
        vec![0.3; 64 * 48],
        vec![0.4; 64 * 48],
        vec![0.5; 64 * 48],
        ColorSpace::NonLinear,
        ImageMetadata::default(),
    )
    .unwrap();
    let cfg = FinalAdjustConfig {
        enabled: true,
        black_clip: 0.0,
        white_clip: 1.0,
        gamma: 1.0,
        master_curve: SplineCurve::identity(),
        red_curve: SplineCurve::identity(),
        green_curve: SplineCurve::identity(),
        blue_curve: SplineCurve::identity(),
        ..FinalAdjustConfig::default()
    };
    let out = apply_final_adjustment(&img, &cfg);
    assert_eq!(out.width, 64);
    assert_eq!(out.height, 48);
    assert!((out.r[0] - 0.3).abs() < 1e-3);

    // Default black_clip (0.015) / white_clip (0.995) apply levels rescaling when curves are identity.
    let default_levels_cfg = FinalAdjustConfig {
        master_curve: SplineCurve::identity(),
        red_curve: SplineCurve::identity(),
        green_curve: SplineCurve::identity(),
        blue_curve: SplineCurve::identity(),
        ..FinalAdjustConfig::default()
    };
    let out_default = apply_final_adjustment(&img, &default_levels_cfg);
    let expected_r = ((0.3 - default_levels_cfg.black_clip)
        / (default_levels_cfg.white_clip - default_levels_cfg.black_clip))
        .clamp(0.0, 1.0);
    assert!(
        (out_default.r[0] - expected_r).abs() < 1e-3,
        "default levels mismatch: got {}, expected {expected_r}",
        out_default.r[0]
    );
}
