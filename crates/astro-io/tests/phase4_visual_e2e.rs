use std::path::PathBuf;

use astro_core::{
    AstroImage, BackgroundConfig, ColorCalConfig, ColorSpace, DagPipelineCache, DenoiseConfig,
    ImageMetadata, PipelineParams, PipelineStep, RecomposePreview, SampleTarget, StarCorrectionConfig,
    StarRecomposeConfig, StarRemovalConfig, StfConfig, apply_stf_cpu, calibrate_colors,
    compute_auto_stf, compute_stats, correct_stars, denoise_wavelets, extract_background,
    generate_sample_target, recompose_stars, remove_stars, suggest_auto_ghs,
};
use astro_io::encode_png_u16;

fn render_stf_view(img: &AstroImage, cfg: &StfConfig) -> AstroImage {
    let stats = compute_stats(img);
    let params = compute_auto_stf(&stats, cfg);
    let n = img.pixel_count();
    let mut r = Vec::with_capacity(n);
    let mut g = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);
    for i in 0..n {
        let p = apply_stf_cpu([img.r[i], img.g[i], img.b[i]], &params);
        r.push(p[0]);
        g.push(p[1]);
        b.push(p[2]);
    }
    AstroImage::from_planes(
        img.width,
        img.height,
        r,
        g,
        b,
        ColorSpace::NonLinear,
        img.metadata.clone(),
    )
    .expect("stf view valid")
}

fn compose_grid(panels: &[&AstroImage], cols: usize, gap: u32) -> AstroImage {
    let pw = panels[0].width;
    let ph = panels[0].height;
    let rows = panels.len().div_ceil(cols);
    let total_w = cols as u32 * pw + (cols as u32 + 1) * gap;
    let total_h = rows as u32 * ph + (rows as u32 + 1) * gap;
    let total = total_w as usize * total_h as usize;
    let mut r = vec![0.07_f32; total];
    let mut g = vec![0.09_f32; total];
    let mut b = vec![0.13_f32; total];

    for (idx, panel) in panels.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let ox = gap + col as u32 * (pw + gap);
        let oy = gap + row as u32 * (ph + gap);
        for y in 0..ph {
            for x in 0..pw {
                let si = y as usize * pw as usize + x as usize;
                let di = (oy + y) as usize * total_w as usize + (ox + x) as usize;
                r[di] = panel.r[si];
                g[di] = panel.g[si];
                b[di] = panel.b[si];
            }
        }
    }

    AstroImage::from_planes(
        total_w,
        total_h,
        r,
        g,
        b,
        ColorSpace::NonLinear,
        ImageMetadata::default(),
    )
    .expect("grid valid")
}

fn maybe_export(filename: &str, img: &AstroImage) {
    let Ok(dir) = std::env::var("ASTRO_E2E_OUT") else {
        return;
    };
    let out_dir = PathBuf::from(dir);
    std::fs::create_dir_all(&out_dir).expect("create E2E dir");
    let bytes = encode_png_u16(img).expect("encode PNG");
    std::fs::write(out_dir.join(filename), bytes).expect("write PNG");
}

#[test]
fn e2e_step7_star_removal_dag_fork_and_tile_seamlessness() {
    let raw = generate_sample_target(SampleTarget::RhoOphiuchi, 640, 480);
    let bg = extract_background(&raw, &BackgroundConfig::default());
    let stars = correct_stars(&bg.image, &StarCorrectionConfig::default());
    let cal = calibrate_colors(&stars.image, &ColorCalConfig::default()).image;

    let res = remove_stars(&cal, &StarRemovalConfig::default());
    assert!(
        res.tiles_processed >= 2,
        "640x480 image must span >= 2 512x512 Hann tiles, got {}",
        res.tiles_processed
    );
    assert!(
        res.star_pixel_ratio > 0.003 && res.star_pixel_ratio < 0.35,
        "unexpected masked star fraction: {}",
        res.star_pixel_ratio
    );

    let n = cal.pixel_count();
    let max_err = (0..n)
        .map(|i| {
            (res.starless.r[i] + res.stars_only.r[i] - cal.r[i])
                .abs()
                .max((res.starless.g[i] + res.stars_only.g[i] - cal.g[i]).abs())
                .max((res.starless.b[i] + res.stars_only.b[i] - cal.b[i]).abs())
        })
        .fold(0.0_f32, f32::max);
    assert!(max_err < 1e-4, "DAG linear conservation error too large: {max_err}");

    let orig_peak = cal.r.iter().copied().fold(0.0_f32, f32::max);
    let starless_peak = res.starless.r.iter().copied().fold(0.0_f32, f32::max);
    assert!(
        starless_peak < orig_peak * 0.65,
        "expected star removal to suppress star peaks: {starless_peak} vs {orig_peak}"
    );

    // Check continuity across x=512 tile seam vs neighbors x=509..511.
    let w = cal.width as usize;
    let h = cal.height as usize;
    let mut seam_diff = 0.0_f32;
    let mut ref_diff = 0.0_f32;
    for y in 40..(h - 40) {
        let i510 = y * w + 510;
        let i511 = y * w + 511;
        let i512 = y * w + 512;
        seam_diff += (res.starless.r[i512] - res.starless.r[i511]).abs();
        ref_diff += (res.starless.r[i511] - res.starless.r[i510]).abs();
    }
    let count = (h - 80) as f32;
    let seam_mean = seam_diff / count;
    let ref_mean = ref_diff / count;
    assert!(
        seam_mean <= ref_mean * 1.45 + 0.002,
        "visible Hann tile boundary discontinuity: seam_mean={seam_mean:.5} vs ref_mean={ref_mean:.5}"
    );

    let orig_stf = render_stf_view(&cal, &StfConfig::default());
    let starless_stf = render_stf_view(&res.starless, &StfConfig::default());
    let stars_vis = AstroImage::from_planes(
        res.stars_only.width,
        res.stars_only.height,
        res.stars_only.r.iter().map(|&v| (v * 6.0).clamp(0.0, 1.0)).collect(),
        res.stars_only.g.iter().map(|&v| (v * 6.0).clamp(0.0, 1.0)).collect(),
        res.stars_only.b.iter().map(|&v| (v * 6.0).clamp(0.0, 1.0)).collect(),
        ColorSpace::NonLinear,
        ImageMetadata::default(),
    )
    .expect("stars vis valid");

    let grid = compose_grid(&[&orig_stf, &starless_stf, &stars_vis], 3, 8);
    maybe_export("p4_step7_starless_fork_grid.png", &grid);
}

#[test]
fn e2e_step9_atrous_wavelet_denoise_reduces_noise_preserving_nebula() {
    let raw = generate_sample_target(SampleTarget::OrionM42, 320, 220);
    let bg = extract_background(&raw, &BackgroundConfig::default());
    let cal = calibrate_colors(&bg.image, &ColorCalConfig::default()).image;
    let starless = remove_stars(&cal, &StarRemovalConfig::default()).starless;

    // Inject deterministic high-frequency shot/read noise.
    let n = starless.pixel_count();
    let mut noisy = starless.clone();
    let mut seed = 0x51a7_9c33_u64;
    for i in 0..n {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let u1 = ((seed >> 32) as f32 / u32::MAX as f32) - 0.5;
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let u2 = ((seed >> 32) as f32 / u32::MAX as f32) - 0.5;
        noisy.r[i] = (noisy.r[i] + u1 * 0.032).clamp(0.0, 1.0);
        noisy.g[i] = (noisy.g[i] + u2 * 0.030).clamp(0.0, 1.0);
        noisy.b[i] = (noisy.b[i] + (u1 - u2) * 0.022).clamp(0.0, 1.0);
    }

    let cfg = DenoiseConfig {
        enabled: true,
        strength: 0.72,
        ..DenoiseConfig::default()
    };
    let dn = denoise_wavelets(&noisy, &cfg);
    assert!(
        dn.noise_after < dn.noise_before * 0.65,
        "expected >=35% MAD noise reduction: before={:.5} after={:.5}",
        dn.noise_before,
        dn.noise_after
    );

    let before_stats = compute_stats(&noisy);
    let after_stats = compute_stats(&dn.image);
    let before_mean = noisy.g.iter().sum::<f32>() / n as f32;
    let after_mean = dn.image.g.iter().sum::<f32>() / n as f32;
    assert!(
        (after_stats.channels[1].median - before_stats.channels[1].median).abs() < 0.025
            && (after_mean - before_mean).abs() < 0.025,
        "expected nebula luminance preservation"
    );

    let noisy_stf = render_stf_view(&noisy, &StfConfig::default());
    let clean_stf = render_stf_view(&dn.image, &StfConfig::default());
    let grid = compose_grid(&[&noisy_stf, &clean_stf], 2, 8);
    maybe_export("p4_step9_wavelet_denoise.png", &grid);
}

#[test]
fn e2e_step12_star_recomposition_arcsinh_and_screen_blend() {
    let raw = generate_sample_target(SampleTarget::OrionM42, 320, 214);
    let mut dag = DagPipelineCache::new(raw, 1);
    let mut params = PipelineParams::default();
    dag.ensure_up_to(&params, PipelineStep::Denoise);
    let denoise_stats =
        compute_stats(dag.image_for_step_with_params(PipelineStep::Denoise, &params));
    params.ghs = suggest_auto_ghs(&denoise_stats);

    dag.ensure_up_to(&params, PipelineStep::StarRecomposition);
    let starless_nl = dag.local_contrast_result().expect("step 13 valid").image.clone();
    let stars_linear = dag.star_removal_result().expect("step 8 valid").stars_only.clone();

    let cfg = StarRecomposeConfig {
        preview: RecomposePreview::Merged,
        ..StarRecomposeConfig::default()
    };
    let rec = recompose_stars(&starless_nl, &stars_linear, &cfg);
    assert_eq!(rec.image.color_space, ColorSpace::NonLinear);

    assert!(rec.image.r.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
    let starless_peak = starless_nl.r.iter().copied().fold(0.0_f32, f32::max);
    let merged_peak = rec.image.r.iter().copied().fold(0.0_f32, f32::max);
    assert!(
        merged_peak >= starless_peak,
        "recomposition must restore stars without darkening peak: {merged_peak} vs {starless_peak}"
    );

    let grid = compose_grid(&[&starless_nl, &rec.stretched_stars, &rec.image], 3, 8);
    maybe_export("p4_step12_star_recomposition.png", &grid);
}

#[test]
fn e2e_phase4_full_14step_progression_contact_sheet() {
    let raw = generate_sample_target(SampleTarget::RhoOphiuchi, 320, 214);
    let mut dag = DagPipelineCache::new(raw, 1);
    let mut params = PipelineParams::default();
    dag.ensure_up_to(&params, PipelineStep::Denoise);
    let denoise_stats =
        compute_stats(dag.image_for_step_with_params(PipelineStep::Denoise, &params));
    params.ghs = suggest_auto_ghs(&denoise_stats);
    dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);

    let mut owned_panels = Vec::with_capacity(16);
    for step in PipelineStep::ACTIVE_CURRENT {
        let img = dag.image_for_step_with_params(step, &params);
        assert!(img.r.iter().all(|v| v.is_finite()), "non-finite pixel in {step:?}");
        if step == PipelineStep::SingleExposure {
            owned_panels.push(img.clone());
        } else if DagPipelineCache::should_apply_stf_view(step, &params) || !step.is_non_linear() {
            owned_panels.push(render_stf_view(img, &params.stf));
        } else {
            owned_panels.push(img.clone());
        }
    }

    let metrics = dag.stage_metrics(&params);
    assert_eq!(metrics.len(), 16);
    let refs: Vec<&AstroImage> = owned_panels.iter().collect();
    let sheet = compose_grid(&refs, 7, 6);
    maybe_export("p4_14step_contact_sheet.png", &sheet);
}
