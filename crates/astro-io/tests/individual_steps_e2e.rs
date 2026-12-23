use astro_core::{
    AstroImage, ColorSpace, DagPipelineCache, PipelineParams, PipelineStep, SampleTarget,
    apply_stf_cpu, compute_auto_stf, compute_stats, generate_sample_target, suggest_auto_ghs,
};

fn render_display_for_step(
    source: &AstroImage,
    params: &PipelineParams,
    step: PipelineStep,
) -> (AstroImage, DagPipelineCache) {
    let mut dag = DagPipelineCache::new(source.clone(), 1);
    dag.ensure_up_to(params, step);
    let stage = dag.image_for_step_with_params(step, params);
    let displayed = if DagPipelineCache::should_apply_stf_view(step, params) {
        let stats = compute_stats(stage);
        let stf_cfg = DagPipelineCache::effective_stf_config(step, params);
        let stf = compute_auto_stf(&stats, &stf_cfg);
        let n = stage.pixel_count();
        let mut r = Vec::with_capacity(n);
        let mut g = Vec::with_capacity(n);
        let mut b = Vec::with_capacity(n);
        for i in 0..n {
            let p = apply_stf_cpu([stage.r[i], stage.g[i], stage.b[i]], &stf);
            r.push(p[0]);
            g.push(p[1]);
            b.push(p[2]);
        }
        AstroImage::from_planes(
            stage.width,
            stage.height,
            r,
            g,
            b,
            ColorSpace::NonLinear,
            stage.metadata.clone(),
        )
        .expect("stf display planes valid")
    } else {
        stage.clone()
    };
    (displayed, dag)
}

fn assert_finite_unit(img: &AstroImage, context: &str) {
    for (&r, (&g, &b)) in img.r.iter().zip(img.g.iter().zip(img.b.iter())) {
        assert!(
            r.is_finite() && g.is_finite() && b.is_finite(),
            "{context}: non-finite pixel [{r}, {g}, {b}]"
        );
        assert!(
            (0.0..=1.0).contains(&r) && (0.0..=1.0).contains(&g) && (0.0..=1.0).contains(&b),
            "{context}: out-of-range pixel [{r}, {g}, {b}]"
        );
    }
}

fn diff_images(a: &AstroImage, b: &AstroImage) -> (f32, f32, usize) {
    assert_eq!(a.width, b.width);
    assert_eq!(a.height, b.height);
    let mut sum_abs = 0.0_f64;
    let mut max_abs = 0.0_f32;
    let mut changed_px = 0_usize;
    let n = a.pixel_count();
    for i in 0..n {
        let dr = (a.r[i] - b.r[i]).abs();
        let dg = (a.g[i] - b.g[i]).abs();
        let db = (a.b[i] - b.b[i]).abs();
        let px_max = dr.max(dg).max(db);
        sum_abs += (dr + dg + db) as f64;
        max_abs = max_abs.max(px_max);
        if px_max > 1e-4 {
            changed_px += 1;
        }
    }
    ((sum_abs / (n * 3) as f64) as f32, max_abs, changed_px)
}

fn mean_rgb8_luma(rgb8: &[u8]) -> f32 {
    let mut sum = 0.0_f64;
    let count = (rgb8.len() / 3).max(1);
    for px in rgb8.as_chunks::<3>().0 {
        let r = px[0] as f64 / 255.0;
        let g = px[1] as f64 / 255.0;
        let b = px[2] as f64 / 255.0;
        sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
    }
    (sum / count as f64) as f32
}

#[test]
fn every_active_step_is_individually_applyable_with_visible_effect() {
    let rho = generate_sample_target(SampleTarget::RhoOphiuchi, 256, 172);
    let m31 = generate_sample_target(SampleTarget::AndromedaM31, 256, 172);

    let baseline_off = PipelineParams::all_disabled();
    let (raw_disp, _) = render_display_for_step(&rho, &baseline_off, PipelineStep::SingleExposure);
    let raw_stats = compute_stats(&raw_disp);
    assert!(
        raw_stats.channels[0].median < 0.05,
        "expected raw linear dark median < 0.05, got {}",
        raw_stats.channels[0].median
    );

    for step in PipelineStep::ACTIVE_CURRENT {
        let mut only = PipelineParams::only_step(step);
        if step == PipelineStep::LinearCrop {
            only.linear_crop = astro_core::LinearCropConfig {
                enabled: true,
                left: 0.05,
                top: 0.04,
                right: 0.95,
                bottom: 0.96,
            };
        } else if step == PipelineStep::StretchGhs {
            only.ghs = suggest_auto_ghs(&compute_stats(&rho));
        }

        let (on_img, mut on_dag) = render_display_for_step(&rho, &only, step);
        assert_finite_unit(&on_img, step.name());

        if step == PipelineStep::SingleExposure {
            // Single Exposure shows unstretched linear pixels vs Auto-STF ON baseline.
            let (stf_img, _) = render_display_for_step(&rho, &baseline_off, PipelineStep::AutoStretch);
            let (mean_d, max_d, changed) = diff_images(&on_img, &stf_img);
            assert!(
                mean_d > 0.15 && max_d > 0.25 && changed > 10_000,
                "Step 1 must differ strongly from STF view: mean={mean_d}, max={max_d}, changed={changed}"
            );
            continue;
        }

        let mut off_params = only.clone();
        off_params.set_step_enabled(step, false);
        let (off_img, _) = render_display_for_step(&rho, &off_params, step);
        let changed = if step == PipelineStep::LinearCrop {
            assert!(
                on_img.width < off_img.width && on_img.height < off_img.height,
                "Step 4 (Linear Border Trim) must shrink dimensions: {}x{} vs {}x{}",
                on_img.width,
                on_img.height,
                off_img.width,
                off_img.height
            );
            on_img.pixel_count()
        } else {
            let (mean_d, max_d, changed) = diff_images(&on_img, &off_img);
            assert!(
                max_d > 0.005 && changed > 20,
                "Step {} ({}) failed individual ON vs OFF check: mean={mean_d:.5}, max={max_d:.5}, changed={changed}",
                step.number(),
                step.name()
            );
            changed
        };

        // Verify thumbnail never turns black when upstream steps (including GHS) are disabled.
        let (tw, th, thumb_rgb) = on_dag.render_thumbnail_rgb8(&only, step, 128);
        assert_eq!(thumb_rgb.len(), (tw * th * 3) as usize);
        let thumb_luma = mean_rgb8_luma(&thumb_rgb);
        assert!(
            thumb_luma > 0.08,
            "Step {} thumbnail is too dark in isolation (luma={thumb_luma:.3})",
            step.number()
        );

        match step {
            PipelineStep::BackgroundExtraction => {
                let (_, m31_dag) = render_display_for_step(&m31, &only, step);
                let bg_res = m31_dag.background_result().expect("bg result");
                assert!(
                    bg_res.gradient_after < bg_res.gradient_before * 0.4,
                    "isolated Step 5 must reduce gradient: {} -> {}",
                    bg_res.gradient_before,
                    bg_res.gradient_after
                );
            }
            PipelineStep::StarCorrection => {
                let res = on_dag.star_correction_result().expect("star correction");
                assert!(res.stars_detected > 5);
                assert!(res.fwhm_after <= res.fwhm_before);
            }
            PipelineStep::ColourCalibration => {
                let res = on_dag.color_cal_result().expect("color cal");
                let spread = res.bg_after.into_iter().fold(0.0_f32, f32::max)
                    - res.bg_after.into_iter().fold(1.0_f32, f32::min);
                assert!(spread < 0.002, "expected neutral sky bg, got {:?}", res.bg_after);
            }
            PipelineStep::StarRemoval => {
                let res = on_dag.star_removal_result().expect("star removal");
                assert!(res.star_pixel_ratio > 0.001);
            }
            PipelineStep::Deconvolution => {
                let res = on_dag.deconvolution_result().expect("deconv");
                assert!(res.sharpness_after > res.sharpness_before);
            }
            PipelineStep::Denoise => {
                let res = on_dag.denoise_result().expect("denoise");
                assert!(res.noise_after < res.noise_before);
            }
            PipelineStep::StretchGhs => {
                let stretched_node = on_dag.image_for_step_with_params(step, &only);
                assert_eq!(stretched_node.color_space, ColorSpace::NonLinear);
                assert!(compute_stats(&on_img).channels[0].median > 0.08);
            }
            PipelineStep::ChromaCleanup => {
                let cc = on_dag.chroma_cleanup_result().expect("chroma cleanup");
                assert!(
                    cc.chroma_noise_after <= cc.chroma_noise_before,
                    "isolated Step 12 must not raise chroma noise: {} -> {}",
                    cc.chroma_noise_before,
                    cc.chroma_noise_after
                );
            }
            PipelineStep::LocalContrast => {
                let lc = on_dag.local_contrast_result().expect("local contrast");
                assert!(
                    lc.local_contrast_after > lc.local_contrast_before * 1.08,
                    "isolated linear Step 13 must lift L* contrast: {} vs {}",
                    lc.local_contrast_before,
                    lc.local_contrast_after
                );
            }
            PipelineStep::StarRecomposition => {
                assert!(
                    changed > 200,
                    "Step 14 isolated must detect & recompose stars locally (changed={changed})"
                );
            }
            PipelineStep::ColourNeutralization => {
                let scnr = on_dag.scnr_result().expect("scnr result");
                assert!(scnr.pixels_affected > 0 && changed > 20);
            }
            PipelineStep::Vibrance => {
                assert!(changed > 500, "Step 16 isolated changed only {changed} px");
            }
            PipelineStep::FinalAdjustment => {
                assert!(changed > 10_000, "Step 17 isolated changed only {changed} px");
            }
            _ => {}
        }
    }
}

#[test]
fn every_toggleable_step_contributes_visibly_when_toggled_in_full_pipeline() {
    let rho = generate_sample_target(SampleTarget::RhoOphiuchi, 256, 172);
    let mut full = PipelineParams {
        linear_crop: astro_core::LinearCropConfig {
            enabled: true,
            left: 0.04,
            top: 0.0,
            right: 0.96,
            bottom: 1.0,
        },
        ..Default::default()
    };
    let mut seed_dag = DagPipelineCache::new(rho.clone(), 1);
    seed_dag.ensure_up_to(&full, PipelineStep::Denoise);
    let dn_stats = compute_stats(seed_dag.image_for_step_with_params(PipelineStep::Denoise, &full));
    full.ghs = suggest_auto_ghs(&dn_stats);

    for step in PipelineStep::ACTIVE_CURRENT {
        if step.number() < 3 {
            continue;
        }
        let (on_img, _) = render_display_for_step(&rho, &full, step);
        let mut toggled = full.clone();
        toggled.set_step_enabled(step, false);
        let (off_img, _) = render_display_for_step(&rho, &toggled, step);
        if step == PipelineStep::LinearCrop {
            assert!(
                on_img.width < off_img.width,
                "Step 4 (Linear Border Trim) should shrink width when toggled on ({} vs {})",
                on_img.width,
                off_img.width
            );
            continue;
        }
        let (mean_d, max_d, changed) = diff_images(&on_img, &off_img);
        assert!(
            max_d > 0.004 && changed > 15,
            "Step {} ({}) had no measurable toggle delta in full pipeline: mean={mean_d:.5} max={max_d:.5} changed={changed}",
            step.number(),
            step.name()
        );
    }
}

#[test]
fn step2_stacking_placeholder_evaluates_safely() {
    let rho = generate_sample_target(SampleTarget::RhoOphiuchi, 96, 64);
    let params = PipelineParams::default();
    let (img, _) = render_display_for_step(&rho, &params, PipelineStep::Stacking);
    assert_finite_unit(&img, "Stacking placeholder");
    assert_eq!(img.width, rho.width);
    assert_eq!(img.height, rho.height);
}

#[test]
fn cumulative_enabled_steps_only_apply_selected_stages() {
    let m31 = generate_sample_target(SampleTarget::AndromedaM31, 144, 96);

    // 1. CleanStart: nothing in processing steps alters pixels at any step.
    let clean = PipelineParams::clean_start(true);
    let mut clean_dag = DagPipelineCache::new(m31.clone(), 1);
    clean_dag.ensure_up_to(&clean, PipelineStep::FinalAdjustment);
    for step in PipelineStep::ACTIVE_CURRENT {
        if step.is_processing_stage() {
            let out = clean_dag.image_for_step_with_params(step, &clean);
            assert_eq!(out.r, m31.r, "step {} mutated red in CleanStart", step.number());
            assert_eq!(out.g, m31.g, "step {} mutated green in CleanStart", step.number());
            assert_eq!(out.b, m31.b, "step {} mutated blue in CleanStart", step.number());
        }
    }
    let metrics = clean_dag.stage_metrics(&clean);
    for m in metrics {
        if m.step.is_processing_stage() {
            assert_eq!(m.badge, "Off", "disabled step {} should report Off metric", m.step.number());
        }
    }

    // 2. Enabling Step 10 alone vs Step 4 + Step 10 vs disabling Step 4 again.
    let mut p_10 = clean.clone();
    p_10.set_step_enabled(PipelineStep::StretchGhs, true);
    p_10.ghs = suggest_auto_ghs(&compute_stats(&m31));
    p_10.ghs.enabled = true;

    let mut p_4_10 = p_10.clone();
    p_4_10.set_step_enabled(PipelineStep::BackgroundExtraction, true);

    let (img_10, _) = render_display_for_step(&m31, &p_10, PipelineStep::StretchGhs);
    let (img_4_10, _) = render_display_for_step(&m31, &p_4_10, PipelineStep::StretchGhs);
    let (mean_d, _, changed) = diff_images(&img_10, &img_4_10);
    assert!(
        mean_d > 0.01 && changed > 1000,
        "enabling Step 4 before Step 10 must alter Step 10 output cleanly"
    );

    let mut p_reverted = p_4_10;
    p_reverted.set_step_enabled(PipelineStep::BackgroundExtraction, false);
    let (img_rev, _) = render_display_for_step(&m31, &p_reverted, PipelineStep::StretchGhs);
    assert_eq!(img_rev.r, img_10.r);
    assert_eq!(img_rev.g, img_10.g);
    assert_eq!(img_rev.b, img_10.b);
}

#[test]
fn directional_polarity_checks_for_ghs_scnr_and_vibrance() {
    use astro_core::{
        GhsConfig, ScnrChannel, ScnrConfig, ScnrMethod, VibranceConfig, apply_ghs, apply_scnr,
        apply_vibrance,
    };

    let percentile_995 = |vals: &[f32]| -> f32 {
        let mut sorted = vals.to_vec();
        sorted.sort_by(f32::total_cmp);
        let idx = (((sorted.len() - 1) as f32) * 0.995).round() as usize;
        sorted[idx]
    };

    let rho = generate_sample_target(SampleTarget::RhoOphiuchi, 160, 112);

    // 1. Lower Highlight Protection (HP) compresses highlights MORE than HP=1.0; higher D lifts midtones.
    let ghs_hi_hp = apply_ghs(
        &rho,
        &GhsConfig {
            enabled: true,
            stretch_factor: 4.5,
            highlight_protection: 0.95,
            ..Default::default()
        },
    );
    let ghs_lo_hp = apply_ghs(
        &rho,
        &GhsConfig {
            enabled: true,
            stretch_factor: 4.5,
            highlight_protection: 0.45,
            ..Default::default()
        },
    );
    let p99_hi = percentile_995(&ghs_hi_hp.r);
    let p99_lo = percentile_995(&ghs_lo_hp.r);
    assert!(
        p99_lo < p99_hi,
        "lower highlight_protection must compress p995 highlights more: lo={p99_lo}, hi={p99_hi}"
    );
    let ghs_weak = apply_ghs(
        &rho,
        &GhsConfig {
            enabled: true,
            stretch_factor: 1.0,
            ..Default::default()
        },
    );
    assert!(
        compute_stats(&ghs_hi_hp).channels[1].median > compute_stats(&ghs_weak).channels[1].median,
        "higher stretch_factor must lift median brightness"
    );

    // 2. SCNR Green reduces Green without touching R/B; SCNR Magenta lifts G (removing magenta cast) without touching R/B when preserve_lightness=false, and lowers R/B when preserve_lightness=true.
    let green_cast = AstroImage::from_planes(
        4,
        4,
        vec![0.30; 16],
        vec![0.75; 16],
        vec![0.30; 16],
        ColorSpace::NonLinear,
        rho.metadata.clone(),
    )
    .unwrap();
    let scnr_g = apply_scnr(
        &green_cast,
        &ScnrConfig {
            enabled: true,
            channel: ScnrChannel::Green,
            method: ScnrMethod::AverageNeutral,
            preserve_lightness: false,
            amount: 1.0,
            ..Default::default()
        },
    )
    .image;
    assert!(scnr_g.g[0] < 0.35 && (scnr_g.r[0] - 0.30).abs() < 1e-6);

    let mag_cast = AstroImage::from_planes(
        4,
        4,
        vec![0.80; 16],
        vec![0.30; 16],
        vec![0.78; 16],
        ColorSpace::NonLinear,
        rho.metadata.clone(),
    )
    .unwrap();
    let scnr_m = apply_scnr(
        &mag_cast,
        &ScnrConfig {
            enabled: true,
            channel: ScnrChannel::Magenta,
            method: ScnrMethod::AverageNeutral,
            preserve_lightness: false,
            amount: 1.0,
            ..Default::default()
        },
    )
    .image;
    let mag_excess_before = 0.5 * (mag_cast.r[0] + mag_cast.b[0]) - mag_cast.g[0];
    let mag_excess_after = 0.5 * (scnr_m.r[0] + scnr_m.b[0]) - scnr_m.g[0];
    assert!(
        mag_excess_after < mag_excess_before * 0.1 && (scnr_m.r[0] - 0.80).abs() < 1e-6,
        "SCNR Magenta should remove magenta excess: {mag_excess_before} -> {mag_excess_after}"
    );
    let scnr_m_luma = apply_scnr(
        &mag_cast,
        &ScnrConfig {
            enabled: true,
            channel: ScnrChannel::Magenta,
            method: ScnrMethod::AverageNeutral,
            preserve_lightness: true,
            amount: 1.0,
            ..Default::default()
        },
    )
    .image;
    assert!(
        scnr_m_luma.r[0] < mag_cast.r[0] - 0.10,
        "SCNR Magenta with preserve_lightness=true should pull down R/B highlights: {}",
        scnr_m_luma.r[0]
    );

    // 3. Vibrance boost increases chroma on unsaturated color while sparing neutral gray.
    let color_and_gray = AstroImage::from_planes(
        2,
        1,
        vec![0.42, 0.50],
        vec![0.35, 0.50],
        vec![0.32, 0.50],
        ColorSpace::NonLinear,
        rho.metadata.clone(),
    )
    .unwrap();
    let vib = apply_vibrance(
        &color_and_gray,
        &VibranceConfig {
            enabled: true,
            vibrance: 0.70,
            ..Default::default()
        },
    );
    let chroma_before = color_and_gray.r[0] - color_and_gray.b[0];
    let chroma_after = vib.r[0] - vib.b[0];
    assert!(chroma_after > chroma_before + 0.02);
    assert!((vib.r[1] - 0.50).abs() < 1e-4 && (vib.g[1] - 0.50).abs() < 1e-4);
}
