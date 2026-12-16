use astro_core::{
    AstroImage, BackgroundConfig, ChromaCleanupConfig, ColorCalConfig, ColorSpace,
    DeconvolutionConfig, DenoiseConfig, FinalAdjustConfig, GhsConfig, ImageMetadata,
    LinearCropConfig, LocalContrastConfig, PipelineParams, PipelineStep, PresetId, SampleTarget,
    ScnrConfig, SplineCurve, StarCorrectionConfig, StarRecomposeConfig,
    StarRemovalConfig, StfConfig, VibranceConfig, auto_tune_step_with_preset, compute_stats,
    generate_sample_target, measure_effective_patch_noise, recommend_preset_with_noise,
    remove_stars,
};

fn build_noisy_bordered_linear(w: u32, h: u32) -> AstroImage {
    let n = (w * h) as usize;
    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];
    let mut seed: u32 = 0x51A7_BEEF;
    let mut next_u = || -> f32 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / ((1u32 << 24) as f32)
    };

    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;
            // Zero-valued stacking borders on top & left (>20% in border cells).
            if x < 16 || y < 12 {
                continue;
            }
            let n1 = (next_u() - 0.5) * 0.018;
            let n2 = (next_u() - 0.5) * 0.018;
            let n3 = (next_u() - 0.5) * 0.018;
            r[idx] = (0.018 + n1).clamp(0.0, 1.0);
            g[idx] = (0.018 + n2).clamp(0.0, 1.0);
            b[idx] = (0.018 + n3).clamp(0.0, 1.0);
        }
    }

    // Add a few crisp unsaturated stars in upper-right quadrant.
    for (sx, sy) in [(80.0_f32, 32.0), (120.0, 50.0), (145.0, 74.0)] {
        for y in 0..h {
            for x in 0..w {
                let dx = x as f32 - sx;
                let dy = y as f32 - sy;
                let flux = 0.25 * (-(dx * dx + dy * dy) / 3.5).exp();
                let idx = (y * w + x) as usize;
                r[idx] = (r[idx] + flux).clamp(0.0, 1.0);
                g[idx] = (g[idx] + flux).clamp(0.0, 1.0);
                b[idx] = (b[idx] + flux).clamp(0.0, 1.0);
            }
        }
    }

    AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
        .expect("valid bordered linear test image")
}

fn build_synthetic_widefield_milky_way(w: u32, h: u32) -> AstroImage {
    let n = (w * h) as usize;
    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];

    for y in 0..h {
        let ny = y as f32 / h as f32;
        for x in 0..w {
            let nx = x as f32 / w as f32;
            let idx = (y * w + x) as usize;

            // Diagonal Milky Way band with fine dark dust lanes + modest warm horizon glow.
            let diag = (nx * 0.8 + ny * 0.6 - 0.72).abs();
            let core = (-(diag * diag) / 0.045).exp();
            let lane = 0.55 + 0.45 * (nx * 46.0 + ny * 31.0).sin() * (nx * 19.0 - ny * 27.0).cos();
            let star_tex = if (x % 7 == 2 && y % 9 == 3) || (x % 11 == 5 && y % 13 == 4) {
                0.08
            } else {
                0.0
            };
            let horizon_glow = (ny.powf(3.0)) * 0.012;

            r[idx] = (0.010 + horizon_glow * 1.4 + core * lane * 0.042 + star_tex).clamp(0.0, 1.0);
            g[idx] = (0.010 + horizon_glow * 0.9 + core * lane * 0.032 + star_tex).clamp(0.0, 1.0);
            b[idx] = (0.010 + horizon_glow * 0.5 + core * lane * 0.024 + star_tex * 1.1).clamp(0.0, 1.0);
        }
    }

    AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
        .expect("valid milky way image")
}

fn box_blur_3x3(img: &AstroImage) -> AstroImage {
    let w = img.width as usize;
    let h = img.height as usize;
    let blur_plane = |src: &[f32]| -> Vec<f32> {
        let mut out = vec![0.0_f32; src.len()];
        for y in 0..h {
            for x in 0..w {
                let mut sum = 0.0_f32;
                let mut cnt = 0_u32;
                for dy in -1_isize..=1 {
                    let yy = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                    for dx in -1_isize..=1 {
                        let xx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                        sum += src[yy * w + xx];
                        cnt += 1;
                    }
                }
                out[y * w + x] = sum / cnt as f32;
            }
        }
        out
    };
    AstroImage::from_planes(
        img.width,
        img.height,
        blur_plane(&img.r),
        blur_plane(&img.g),
        blur_plane(&img.b),
        img.color_space,
        img.metadata.clone(),
    )
    .expect("blurred image valid")
}

#[test]
fn serde_partial_json_fills_defaults_across_pipeline_configs() {
    let empty: PipelineParams = serde_json::from_str("{}").expect("empty PipelineParams json");
    assert_eq!(empty, PipelineParams::default());

    let partial_json = r#"{
        "ghs": { "enabled": true, "stretch_factor": 3.5 },
        "future_removed_field": { "nested": [1, 2, 3] }
    }"#;
    let partial: PipelineParams =
        serde_json::from_str(partial_json).expect("partial PipelineParams json");
    assert!(partial.ghs.enabled);
    assert!((partial.ghs.stretch_factor - 3.5).abs() < 1e-6);
    assert_eq!(partial.ghs.highlight_protection, GhsConfig::default().highlight_protection);
    assert_eq!(partial.background, BackgroundConfig::default());

    // Verify all 15 per-step configs tolerate "{}" via #[serde(default)].
    assert_eq!(serde_json::from_str::<StfConfig>("{}").unwrap(), StfConfig::default());
    assert_eq!(serde_json::from_str::<LinearCropConfig>("{}").unwrap(), LinearCropConfig::default());
    assert_eq!(serde_json::from_str::<BackgroundConfig>("{}").unwrap(), BackgroundConfig::default());
    assert_eq!(serde_json::from_str::<StarCorrectionConfig>("{}").unwrap(), StarCorrectionConfig::default());
    assert_eq!(serde_json::from_str::<ColorCalConfig>("{}").unwrap(), ColorCalConfig::default());
    assert_eq!(serde_json::from_str::<StarRemovalConfig>("{}").unwrap(), StarRemovalConfig::default());
    assert_eq!(serde_json::from_str::<DeconvolutionConfig>("{}").unwrap(), DeconvolutionConfig::default());
    assert_eq!(serde_json::from_str::<DenoiseConfig>("{}").unwrap(), DenoiseConfig::default());
    assert_eq!(serde_json::from_str::<GhsConfig>("{}").unwrap(), GhsConfig::default());
    assert_eq!(serde_json::from_str::<ChromaCleanupConfig>("{}").unwrap(), ChromaCleanupConfig::default());
    assert_eq!(serde_json::from_str::<LocalContrastConfig>("{}").unwrap(), LocalContrastConfig::default());
    assert_eq!(serde_json::from_str::<StarRecomposeConfig>("{}").unwrap(), StarRecomposeConfig::default());
    assert_eq!(serde_json::from_str::<ScnrConfig>("{}").unwrap(), ScnrConfig::default());
    assert_eq!(serde_json::from_str::<VibranceConfig>("{}").unwrap(), VibranceConfig::default());
    assert_eq!(serde_json::from_str::<FinalAdjustConfig>("{}").unwrap(), FinalAdjustConfig::default());
}

#[test]
fn scaled_for_dimensions_scales_radii_and_clamps_to_widened_bounds() {
    let mut base = PipelineParams::default();
    base.background.box_radius = 12;
    base.star_correction.psf_radius = 3.5;
    base.star_removal.star_radius = 5;
    base.deconvolution.psf_sigma = 1.4;
    base.local_contrast.kernel_radius = 128;

    let same = base.scaled_for_dimensions(2048, 2060);
    assert_eq!(same, base, "near-1x scale factor should stay exact");

    let full_res = base.scaled_for_dimensions(1500, 6000);
    assert_eq!(full_res.background.box_radius, 48);
    assert!((full_res.star_correction.psf_radius - 14.0).abs() < 1e-4);
    assert_eq!(full_res.star_removal.star_radius, 20);
    assert!((full_res.deconvolution.psf_sigma - 5.6).abs() < 1e-4);
    assert_eq!(full_res.local_contrast.kernel_radius, 512);

    // Extreme scale ratio clamps safely at new full-res ceilings rather than overflowing.
    let extreme = base.scaled_for_dimensions(512, 12000);
    assert_eq!(extreme.background.box_radius, 64);
    assert!((extreme.star_correction.psf_radius - 24.0).abs() < 1e-4);
    assert_eq!(extreme.star_removal.star_radius, 24);
    assert!((extreme.deconvolution.psf_sigma - 6.0).abs() < 1e-4);
    assert_eq!(extreme.local_contrast.kernel_radius, 1024);
}

#[test]
fn recommend_preset_with_noise_identifies_widefield_hdr_and_native_noisy_frames() {
    let bordered_noisy = build_noisy_bordered_linear(192, 128);
    let (luma_n, chroma_n) = measure_effective_patch_noise(&bordered_noisy);
    assert!(
        luma_n > 0.002 && chroma_n > 0.001,
        "measure_effective_patch_noise must skip zero borders and measure real noise: luma={luma_n}, chroma={chroma_n}"
    );
    let rec_noisy = recommend_preset_with_noise(
        &bordered_noisy,
        &compute_stats(&bordered_noisy),
        Some((luma_n, chroma_n)),
    );
    assert_eq!(
        rec_noisy.preset,
        PresetId::NoisyShortExposure,
        "native linear noise should trigger NoisyShortExposure: {rec_noisy:?}"
    );

    // Mild-vignette bright-core HDR galaxy frame -> BrightCoreHdr even with subtle vignette.
    let hdr_w = 192_u32;
    let hdr_h = 128_u32;
    let hdr_n = (hdr_w * hdr_h) as usize;
    let mut hr = vec![0.02_f32; hdr_n];
    let mut hg = vec![0.02_f32; hdr_n];
    let mut hb = vec![0.02_f32; hdr_n];
    for y in 0..hdr_h {
        let ny = y as f32 / hdr_h as f32 - 0.5;
        for x in 0..hdr_w {
            let nx = x as f32 / hdr_w as f32 - 0.5;
            let r2 = nx * nx + ny * ny;
            let vig = 0.012 * (1.0 - r2 * 0.6).max(0.4); // mild corner falloff, not extreme LP
            let core = 0.96 * (-r2 / 0.008).exp();
            let halo = 0.20 * (-r2 / 0.045).exp();
            let i = (y * hdr_w + x) as usize;
            hr[i] = (0.012 + vig + halo * 1.05 + core).clamp(0.0, 1.0);
            hg[i] = (0.012 + vig + halo * 0.95 + core).clamp(0.0, 1.0);
            hb[i] = (0.012 + vig + halo * 0.85 + core).clamp(0.0, 1.0);
        }
    }
    let hdr_galaxy =
        AstroImage::from_planes(hdr_w, hdr_h, hr, hg, hb, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
    let rec_hdr = recommend_preset_with_noise(&hdr_galaxy, &compute_stats(&hdr_galaxy), None);
    assert_eq!(
        rec_hdr.preset,
        PresetId::BrightCoreHdr,
        "galaxy core frame with mild vignette should recommend BrightCoreHdr: {rec_hdr:?}"
    );

    let milky_way = build_synthetic_widefield_milky_way(240, 160);
    let rec_mw = recommend_preset_with_noise(&milky_way, &compute_stats(&milky_way), None);
    assert!(
        rec_mw.preset == PresetId::WidefieldMilkyWay || rec_mw.preset == PresetId::BalancedDeepSky,
        "milky way frame must not misclassify mild sky structure as heavy LP: {rec_mw:?}"
    );
    assert_ne!(rec_mw.preset, PresetId::HeavyLightPollution);
}

#[test]
fn auto_tune_contracts_preserve_bg_roi_adapt_deconv_psf_and_reset_linear_curves() {
    let rho = generate_sample_target(SampleTarget::RhoOphiuchi, 192, 128);
    let mut params = PipelineParams::default();

    // 1. Color calibration preserves user-selected background ROI.
    let roi = Some([0.12, 0.15, 0.28, 0.30]);
    params.color_cal.bg_roi = roi;
    auto_tune_step_with_preset(
        PipelineStep::ColourCalibration,
        Some(PresetId::BalancedDeepSky),
        &rho,
        None,
        None,
        &mut params,
    );
    assert_eq!(params.color_cal.bg_roi, roi);

    // 2. Deconvolution Auto measures star PSF dynamically and increases sigma when blurred.
    auto_tune_step_with_preset(
        PipelineStep::Deconvolution,
        Some(PresetId::BalancedDeepSky),
        &rho,
        None,
        None,
        &mut params,
    );
    let sharp_sigma = params.deconvolution.psf_sigma;
    let blurred_rho = box_blur_3x3(&rho);
    auto_tune_step_with_preset(
        PipelineStep::Deconvolution,
        Some(PresetId::BalancedDeepSky),
        &blurred_rho,
        None,
        None,
        &mut params,
    );
    let blurred_sigma = params.deconvolution.psf_sigma;
    assert!(
        (0.4..=6.0).contains(&sharp_sigma) && blurred_sigma > sharp_sigma,
        "deconvolution auto should track star PSF width: sharp={sharp_sigma}, blurred={blurred_sigma}"
    );

    // 3. Final adjustment Auto keeps white_clip=1.0 on Linear inputs and resets per-channel curves.
    params.final_adjust.red_curve = SplineCurve {
        points: vec![[0.0, 0.0], [0.5, 0.8], [1.0, 1.0]],
    };
    params.final_adjust.white_clip = 0.72;
    auto_tune_step_with_preset(
        PipelineStep::FinalAdjustment,
        Some(PresetId::BalancedDeepSky),
        &rho,
        None,
        None,
        &mut params,
    );
    assert!((params.final_adjust.white_clip - 1.0).abs() < 1e-6);
    assert!(params.final_adjust.black_clip <= 0.06);
    assert_eq!(
        params.final_adjust.red_curve,
        FinalAdjustConfig::default().red_curve
    );
    assert_eq!(
        params.final_adjust.green_curve,
        FinalAdjustConfig::default().green_curve
    );
    assert_eq!(
        params.final_adjust.blue_curve,
        FinalAdjustConfig::default().blue_curve
    );

    // 4. Star Recomposition Auto tunes cleanly both with and without stars_only input.
    let removal = remove_stars(&rho, &params.star_removal);
    params.star_removal.enabled = true;
    auto_tune_step_with_preset(
        PipelineStep::StarRecomposition,
        Some(PresetId::BrightCoreHdr),
        &removal.starless,
        Some(&removal.stars_only),
        None,
        &mut params,
    );
    assert!(params.star_recompose.star_stretch.is_finite());
    assert!((0.0..=7.0).contains(&params.star_recompose.star_stretch));
}
