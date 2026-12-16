use std::path::PathBuf;

use astro_core::{
    AstroImage, BackgroundConfig, ColorSpace, CropRotateConfig, DagPipelineCache,
    DeconvolutionConfig, FinalAdjustConfig, ImageMetadata, LocalContrastConfig, PipelineParams,
    PipelineStep, SampleTarget, ScnrChannel, ScnrConfig, ScnrMethod, SplineCurve,
    StarCorrectionConfig, StfConfig, VibranceConfig, apply_final_adjustment, apply_local_contrast,
    apply_scnr, apply_stf_cpu, apply_vibrance, calibrate_colors, compute_auto_stf, compute_stats,
    correct_stars, deconvolve_rl, extract_background, generate_sample_target, process_pipeline,
    suggest_auto_ghs,
};
use astro_io::{decode_tiff, encode_jpeg_u8, encode_png_u16, encode_tiff_u16};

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
fn e2e_step5_star_correction_reduces_fwhm_and_elongation() {
    let w = 240_u32;
    let h = 160_u32;
    let n = (w * h) as usize;
    let sky = 0.022_f32;
    let mut r = vec![sky; n];
    let mut g = vec![sky; n];
    let mut b = vec![sky; n];

    // Synthetic starfield with tracked elongation + nebula gradient below.
    let star_pos = [
        (36.0_f32, 34.0_f32),
        (92.0, 40.0),
        (150.0, 32.0),
        (204.0, 44.0),
        (54.0, 110.0),
        (124.0, 118.0),
        (188.0, 108.0),
    ];
    for &(sx, sy) in &star_pos {
        for y in 0..h {
            for x in 0..w {
                let dx = x as f32 - sx;
                let dy = y as f32 - sy;
                let amp = 0.65 * (-0.5 * ((dx * dx) / 4.4 + (dy * dy) / 1.5)).exp();
                let i = y as usize * w as usize + x as usize;
                r[i] += amp;
                g[i] += amp * 0.96;
                b[i] += amp * 0.92;
            }
        }
    }

    let raw = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
        .unwrap();
    let res = correct_stars(
        &raw,
        &StarCorrectionConfig {
            strength: 0.70,
            elongation_fix: 0.65,
            iterations: 6,
            ..Default::default()
        },
    );
    assert!(res.stars_detected >= 6);
    assert!(
        res.fwhm_after < res.fwhm_before,
        "before={} after={}",
        res.fwhm_before,
        res.fwhm_after
    );
    assert!(
        res.elongation_after < res.elongation_before,
        "before={} after={}",
        res.elongation_before,
        res.elongation_after
    );
    assert!((res.image.sample_pixel(3, 3).unwrap()[0] - sky).abs() < 1e-6);

    let before_stf = render_stf_view(&raw, &StfConfig::default());
    let after_stf = render_stf_view(&res.image, &StfConfig::default());
    let sheet = compose_grid(&[&before_stf, &after_stf], 2, 8);
    maybe_export("phase3_step5_star_correction.png", &sheet);
}

#[test]
fn e2e_step8_deconvolution_sharpens_without_sky_noise_blowup() {
    let raw = generate_sample_target(SampleTarget::RhoOphiuchi, 320, 214);
    let bg = extract_background(&raw, &BackgroundConfig::default());
    let stars = correct_stars(&bg.image, &StarCorrectionConfig::default());
    let cc = calibrate_colors(&stars.image, &Default::default());

    let sky_mad_before = compute_stats(&cc.image).channels[1].mad;
    let res = deconvolve_rl(&cc.image, &DeconvolutionConfig::default());
    let sky_mad_after = compute_stats(&res.image).channels[1].mad;

    assert!(
        res.sharpness_after > res.sharpness_before,
        "before={} after={}",
        res.sharpness_before,
        res.sharpness_after
    );
    assert!(
        sky_mad_after < sky_mad_before * 1.25,
        "expected sky noise protected: before={sky_mad_before} after={sky_mad_after}"
    );

    let before_stf = render_stf_view(&cc.image, &StfConfig::default());
    let after_stf = render_stf_view(&res.image, &StfConfig::default());
    let sheet = compose_grid(&[&before_stf, &after_stf], 2, 8);
    maybe_export("phase3_step8_deconvolution.png", &sheet);
}

#[test]
fn e2e_step11_clahe_local_contrast_and_zero_identity() {
    let raw = generate_sample_target(SampleTarget::OrionM42, 320, 214);
    let mut dag = DagPipelineCache::new(raw, 1);
    let mut params = PipelineParams::default();
    dag.ensure_up_to(&params, PipelineStep::Deconvolution);
    let stats = compute_stats(dag.image_for_step(PipelineStep::Deconvolution, false));
    params.ghs = suggest_auto_ghs(&stats);
    dag.ensure_up_to(&params, PipelineStep::StretchGhs);

    let ghs_img = dag.image_for_step(PipelineStep::StretchGhs, false);
    let id = apply_local_contrast(
        ghs_img,
        &LocalContrastConfig {
            amount: 0.0,
            ..Default::default()
        },
    );
    assert!((id.local_contrast_after - id.local_contrast_before).abs() < 1e-6);

    let lc = apply_local_contrast(ghs_img, &LocalContrastConfig::default());
    assert!(
        lc.local_contrast_after > lc.local_contrast_before * 1.05,
        "before={} after={}",
        lc.local_contrast_before,
        lc.local_contrast_after
    );

    let sheet = compose_grid(&[ghs_img, &lc.image], 2, 8);
    maybe_export("phase3_step11_local_contrast.png", &sheet);
}

#[test]
fn e2e_steps13_to_15_finishing_and_exports() {
    let raw = generate_sample_target(SampleTarget::RhoOphiuchi, 240, 160);
    let mut dag = DagPipelineCache::new(raw, 1);
    let mut params = PipelineParams::default();
    dag.ensure_up_to(&params, PipelineStep::Deconvolution);
    params.ghs = suggest_auto_ghs(&compute_stats(
        dag.image_for_step(PipelineStep::Deconvolution, false),
    ));
    dag.ensure_up_to(&params, PipelineStep::LocalContrast);

    let lc_img = dag.image_for_step(PipelineStep::LocalContrast, false);
    let vib = apply_vibrance(lc_img, &VibranceConfig::default());
    let scnr = apply_scnr(
        &vib,
        &ScnrConfig {
            enabled: true,
            channel: ScnrChannel::Green,
            method: ScnrMethod::AverageNeutral,
            amount: 1.0,
            preserve_lightness: false,
            ..Default::default()
        },
    );
    for i in 0..scnr.image.pixel_count() {
        assert!(scnr.image.g[i] <= 0.5 * (scnr.image.r[i] + scnr.image.b[i]) + 1e-6);
    }

    let final_cfg = FinalAdjustConfig {
        master_curve: SplineCurve::high_contrast_s(),
        crop_rotate: CropRotateConfig {
            left: 0.05,
            top: 0.05,
            right: 0.95,
            bottom: 0.95,
            rotation_deg: 1.5,
        },
        ..Default::default()
    };
    let final_img = apply_final_adjustment(&scnr.image, &final_cfg);
    assert_eq!(final_img.width, 216);
    assert_eq!(final_img.height, 144);

    // Bit-accurate 16-bit TIFF roundtrip, 16-bit PNG, and 8-bit JPEG export checks.
    let tiff_bytes = encode_tiff_u16(&final_img).expect("encode TIFF");
    let decoded_tiff = decode_tiff(&tiff_bytes, "final.tiff").expect("decode TIFF");
    assert_eq!(decoded_tiff.width, 216);
    assert_eq!(decoded_tiff.height, 144);
    for i in 0..final_img.pixel_count() {
        assert!((final_img.r[i] - decoded_tiff.r[i]).abs() <= 1.0 / 65535.0 + 1e-6);
    }

    let png_bytes = encode_png_u16(&final_img).expect("encode PNG");
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    let jpg_bytes = encode_jpeg_u8(&final_img, 95).expect("encode JPEG");
    assert!(jpg_bytes.len() > 500);
    assert_eq!(&jpg_bytes[0..2], &[0xFF, 0xD8]);
    assert_eq!(&jpg_bytes[jpg_bytes.len() - 2..], &[0xFF, 0xD9]);
}

#[test]
fn e2e_phase3_full_11step_progression_contact_sheet() {
    let mut owned = Vec::with_capacity(33);

    for target in SampleTarget::ALL {
        let raw = generate_sample_target(target, 240, 160);
        let mut dag = DagPipelineCache::new(raw.clone(), 1);
        let mut params = PipelineParams::default();
        dag.ensure_up_to(&params, PipelineStep::Deconvolution);
        params.ghs = suggest_auto_ghs(&compute_stats(
            dag.image_for_step(PipelineStep::Deconvolution, false),
        ));
        dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);

        let batch_final = process_pipeline(&raw, &params, PipelineStep::FinalAdjustment);
        let dag_final = dag.image_for_step(PipelineStep::FinalAdjustment, false);
        assert_eq!(batch_final.r, dag_final.r);

        const PHASE3_STEPS: [PipelineStep; 11] = [
            PipelineStep::SingleExposure,
            PipelineStep::AutoStretch,
            PipelineStep::BackgroundExtraction,
            PipelineStep::StarCorrection,
            PipelineStep::ColourCalibration,
            PipelineStep::Deconvolution,
            PipelineStep::StretchGhs,
            PipelineStep::LocalContrast,
            PipelineStep::Vibrance,
            PipelineStep::ColourNeutralization,
            PipelineStep::FinalAdjustment,
        ];

        for step in PHASE3_STEPS {
            let panel = match step {
                PipelineStep::SingleExposure => {
                    dag.image_for_step(PipelineStep::SingleExposure, false).clone()
                }
                s if !s.is_non_linear() => render_stf_view(
                    dag.image_for_step(s, false),
                    &params.stf,
                ),
                s => dag.image_for_step(s, false).clone(),
            };
            owned.push(panel);
        }
    }

    let refs: Vec<&AstroImage> = owned.iter().collect();
    let sheet = compose_grid(&refs, 11, 6);
    maybe_export("phase3_full_11step_progression.png", &sheet);
}
