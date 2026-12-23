use std::path::PathBuf;

use astro_core::{
    AstroImage, BackgroundConfig, BackgroundMode, ColorSpace, DagPipelineCache, GhsConfig,
    ImageMetadata, PipelineParams, PipelineStep, SampleTarget, StfConfig, SurfaceModel,
    apply_ghs, apply_stf_cpu, calibrate_colors, compute_auto_stf, compute_stats,
    extract_background, generate_sample_target, ghs_scalar, suggest_auto_ghs,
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
fn e2e_step4_background_extraction_poly_and_rbf() {
    let m31 = generate_sample_target(SampleTarget::AndromedaM31, 320, 214);

    for model in [
        SurfaceModel::PolyDegree2,
        SurfaceModel::PolyDegree3,
        SurfaceModel::RbfThinPlate,
    ] {
        let cfg = BackgroundConfig {
            model_kind: model,
            manual_samples: vec![[0.10, 0.88], [0.90, 0.12]],
            ..Default::default()
        };
        let res = extract_background(&m31, &cfg);
        assert!(
            res.gradient_after < res.gradient_before * 0.25,
            "{model:?}: before={} after={}",
            res.gradient_before,
            res.gradient_after
        );
        assert!(res.samples.iter().any(|s| s.rejected));
        assert!(res.samples.iter().any(|s| s.manual && !s.rejected));
    }

    // Verify Division mode removes multiplicative vignetting cleanly.
    let w = 128_u32;
    let h = 96_u32;
    let n = (w * h) as usize;
    let mut vr = vec![0.0_f32; n];
    let mut vg = vec![0.0_f32; n];
    let mut vb = vec![0.0_f32; n];
    for y in 0..h {
        let dy = y as f32 / h as f32 - 0.5;
        for x in 0..w {
            let dx = x as f32 / w as f32 - 0.5;
            let vignette = (1.0 - 0.55 * (dx * dx + dy * dy)).clamp(0.4, 1.0);
            let i = y as usize * w as usize + x as usize;
            vr[i] = 0.20 * vignette;
            vg[i] = 0.22 * vignette;
            vb[i] = 0.18 * vignette;
        }
    }
    let vig_img =
        AstroImage::from_planes(w, h, vr, vg, vb, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
    let div_res = extract_background(
        &vig_img,
        &BackgroundConfig {
            mode: BackgroundMode::Division,
            model_kind: SurfaceModel::PolyDegree2,
            ..Default::default()
        },
    );
    assert!(div_res.gradient_after < div_res.gradient_before * 0.25);
}

#[test]
fn e2e_step6_color_calibration_neutralizes_sky_and_balances_stars() {
    for target in SampleTarget::ALL {
        let img = generate_sample_target(target, 320, 214);
        let bg = extract_background(&img, &BackgroundConfig::default());
        let cc = calibrate_colors(&bg.image, &Default::default());
        let spread = cc.bg_after.into_iter().fold(0.0_f32, f32::max)
            - cc.bg_after.into_iter().fold(1.0_f32, f32::min);
        assert!(
            spread < 0.005,
            "{target:?}: expected neutral sky median, got {:?}",
            cc.bg_after
        );
        assert!(cc.star_pixel_count > 16, "{target:?}: too few stars");
    }
}

#[test]
fn e2e_step10_ghs_stretch_modes_and_highlight_protection() {
    let m42 = generate_sample_target(SampleTarget::OrionM42, 320, 214);
    let bg = extract_background(&m42, &BackgroundConfig::default());
    let cc = calibrate_colors(&bg.image, &Default::default());

    let id_cfg = GhsConfig {
        stretch_factor: 0.0,
        black_point: 0.0,
        ..Default::default()
    };
    assert!((ghs_scalar(0.42, &id_cfg) - 0.42).abs() < 1e-6);

    let cc_stats = compute_stats(&cc.image);
    let base_ghs = suggest_auto_ghs(&cc_stats);
    let unprotected = apply_ghs(
        &cc.image,
        &GhsConfig {
            stretch_factor: 6.0,
            highlight_protection: 1.0,
            ..base_ghs
        },
    );
    let protected = apply_ghs(
        &cc.image,
        &GhsConfig {
            stretch_factor: 6.0,
            highlight_protection: 0.55,
            ..base_ghs
        },
    );

    let clip_unprot = unprotected.r.iter().filter(|&&v| v >= 0.995).count();
    let clip_prot = protected.r.iter().filter(|&&v| v >= 0.995).count();
    assert!(
        clip_prot <= clip_unprot,
        "expected highlight protection to keep clipped highlights <= unprotected ({clip_prot} vs {clip_unprot})"
    );
    assert_eq!(protected.color_space, ColorSpace::NonLinear);

    // Color blend preserves higher chroma than independent channel stretching.
    let no_blend = apply_ghs(
        &cc.image,
        &GhsConfig {
            color_blend: 0.0,
            ..base_ghs
        },
    );
    let color_pres = apply_ghs(
        &cc.image,
        &GhsConfig {
            color_blend: 0.9,
            ..base_ghs
        },
    );
    let nebula_chroma = |img: &AstroImage| -> f64 {
        let mut sum = 0.0_f64;
        let mut cnt = 0_u64;
        for y in 70..160 {
            for x in 90..230 {
                if let Some([r, g, b]) = img.sample_pixel(x, y)
                    && r.max(g).max(b) < 0.95
                {
                    sum += (r.max(g).max(b) - r.min(g).min(b)) as f64;
                    cnt += 1;
                }
            }
        }
        sum / cnt.max(1) as f64
    };
    assert!(
        nebula_chroma(&color_pres) > nebula_chroma(&no_blend),
        "expected color_blend=0.9 to preserve higher nebula chroma ({} vs {})",
        nebula_chroma(&color_pres),
        nebula_chroma(&no_blend)
    );
}

#[test]
fn e2e_phase2_full_journey_progression_contact_sheet() {
    let mut all_panels = Vec::new();
    let mut owned_images = Vec::new();

    for target in SampleTarget::ALL {
        let raw = generate_sample_target(target, 320, 214);
        let mut dag = DagPipelineCache::new(raw, 1);
        let mut params = PipelineParams::default();
        dag.ensure_up_to(&params, PipelineStep::ColourCalibration);
        let cc_stats = compute_stats(dag.image_for_step(PipelineStep::ColourCalibration, false));
        params.ghs = suggest_auto_ghs(&cc_stats);
        dag.ensure_up_to(&params, PipelineStep::StretchGhs);

        let step1_raw = dag.image_for_step(PipelineStep::SingleExposure, false).clone();
        let step3_stf = render_stf_view(&step1_raw, &params.stf);
        let step4_bg = render_stf_view(
            dag.image_for_step(PipelineStep::BackgroundExtraction, false),
            &params.stf,
        );
        let step6_cc = render_stf_view(
            dag.image_for_step(PipelineStep::ColourCalibration, false),
            &params.stf,
        );
        let step10_ghs = dag.image_for_step(PipelineStep::StretchGhs, false).clone();

        let st1 = compute_stats(&step1_raw);
        let st10 = compute_stats(&step10_ghs);
        assert!(
            st1.channels[0].median < 0.08,
            "{target:?}: raw med={}",
            st1.channels[0].median
        );
        assert!(
            st10.channels[0].median > 0.095 && st10.channels[0].median > st1.channels[0].median * 2.0,
            "{target:?}: step10 med={} (ghs={:?}, cc_med={})",
            st10.channels[0].median,
            params.ghs,
            cc_stats.channels[0].median
        );

        if target == SampleTarget::AndromedaM31 {
            let bg_model = render_stf_view(
                dag.image_for_step(PipelineStep::BackgroundExtraction, true),
                &params.stf,
            );
            let m31_sheet = compose_grid(&[&step3_stf, &bg_model, &step4_bg], 3, 8);
            maybe_export("phase2_m31_bg_extraction.png", &m31_sheet);
        }

        if target == SampleTarget::OrionM42 {
            let ghs_hp = apply_ghs(
                dag.image_for_step(PipelineStep::ColourCalibration, false),
                &GhsConfig {
                    highlight_protection: 0.55,
                    stretch_factor: 4.5,
                    ..params.ghs
                },
            );
            let m42_sheet = compose_grid(&[&step6_cc, &step10_ghs, &ghs_hp], 3, 8);
            maybe_export("phase2_m42_ghs_hdr.png", &m42_sheet);
        }

        owned_images.push(step1_raw);
        owned_images.push(step3_stf);
        owned_images.push(step4_bg);
        owned_images.push(step6_cc);
        owned_images.push(step10_ghs);
    }

    for img in &owned_images {
        all_panels.push(img);
    }
    let sheet = compose_grid(&all_panels, 5, 8);
    maybe_export("phase2_full_progression.png", &sheet);
}
