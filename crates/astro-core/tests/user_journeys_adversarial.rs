//! Adversarial & end-to-end user journey tests for `astro-core`:
//! - Degenerate geometries (1x1, 2x2, 3x5, 17x19)
//! - Hostile floats (NaN, +Inf, -Inf, negative, >1.0)
//! - Constant planes (all-zero, all-one, mid-gray)
//! - Extreme/inverted slider configurations across every stage
//! - Star Recomposition ON with Star Removal OFF
//! - Zero-star and 100%-saturated-star fields
//! - Rapid upstream DAG cache invalidation thrashing matching cold evaluation
//! - Corrupt/partial/hostile JSON `PipelineParams` deserialization
//! - Preset switching + Undo/Redo `EditHistory` + pre-stretched detection

use astro_core::background::BackgroundConfig;
use astro_core::chroma_cleanup::ChromaCleanupConfig;
use astro_core::color_cal::ColorCalConfig;
use astro_core::deconvolution::DeconvolutionConfig;
use astro_core::denoise::DenoiseConfig;
use astro_core::final_adjust::{FinalAdjustConfig, SplineCurve};
use astro_core::ghs::{GhsConfig, apply_ghs, ghs_scalar};
use astro_core::linear_crop::LinearCropConfig;
use astro_core::local_contrast::LocalContrastConfig;
use astro_core::scnr::ScnrConfig;
use astro_core::star_correction::StarCorrectionConfig;
use astro_core::star_recompose::StarRecomposeConfig;
use astro_core::star_removal::StarRemovalConfig;
use astro_core::stats::compute_stats;
use astro_core::stf::StfConfig;
use astro_core::vibrance::VibranceConfig;
use astro_core::{
    AstroImage, ColorSpace, DagPipelineCache, EditHistory, HistoryEntry, ImageMetadata,
    PipelineParams, PipelineStep, PresetId, build_preset_params, is_likely_pre_stretched,
    process_pipeline,
};

fn assert_finite_bounded(img: &AstroImage, label: &str) {
    assert!(img.width >= 1 && img.height >= 1, "{label}: zero dimension");
    assert_eq!(img.r.len(), img.pixel_count(), "{label}: r len");
    assert_eq!(img.g.len(), img.pixel_count(), "{label}: g len");
    assert_eq!(img.b.len(), img.pixel_count(), "{label}: b len");
    for (name, ch) in [("r", &img.r), ("g", &img.g), ("b", &img.b)] {
        for (i, &v) in ch.iter().enumerate() {
            assert!(
                v.is_finite(),
                "{label}: non-finite value {v} in {name}[{i}]"
            );
            assert!(
                (-1e-4..=1.0 + 1e-4).contains(&v),
                "{label}: out-of-range value {v} in {name}[{i}]"
            );
        }
    }
}

fn enable_all_active(params: &mut PipelineParams) {
    for step in PipelineStep::ACTIVE_CURRENT {
        if step.is_processing_stage() {
            params.set_step_enabled(step, true);
        }
    }
}

fn make_image(w: u32, h: u32, fill: impl Fn(u32, u32) -> [f32; 3]) -> AstroImage {
    let n = (w * h) as usize;
    let mut r = Vec::with_capacity(n);
    let mut g = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);
    for y in 0..h {
        for x in 0..w {
            let p = fill(x, y);
            r.push(p[0]);
            g.push(p[1]);
            b.push(p[2]);
        }
    }
    AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default()).unwrap()
}

#[test]
fn degenerate_and_odd_geometries_survive_full_dag() {
    let mut params = PipelineParams::default();
    enable_all_active(&mut params);
    for &(w, h) in &[(1u32, 1u32), (2, 2), (3, 5), (17, 19)] {
        let img = make_image(w, h, |x, y| {
            let v = 0.02 + 0.05 * ((x + y) as f32 / (w + h).max(1) as f32);
            [v, v * 0.9, v * 1.1]
        });
        let out = process_pipeline(&img, &params, PipelineStep::FinalAdjustment);
        assert_finite_bounded(&out, &format!("degenerate {w}x{h}"));
    }
}

#[test]
fn constant_planes_zero_mid_saturated_survive_full_dag() {
    let mut params = PipelineParams::default();
    enable_all_active(&mut params);
    for (label, val) in [("all_zero", 0.0_f32), ("mid_gray", 0.5), ("all_sat", 1.0)] {
        let img = make_image(64, 48, |_, _| [val, val, val]);
        let out = process_pipeline(&img, &params, PipelineStep::FinalAdjustment);
        assert_finite_bounded(&out, label);
    }
}

#[test]
fn hostile_float_planes_nan_inf_negative_overflow_do_not_panic_or_leak_nan() {
    let mut params = PipelineParams::default();
    enable_all_active(&mut params);
    let img = make_image(48, 36, |x, y| match (x + y * 7) % 11 {
        0 => [f32::NAN, 0.05, 0.05],
        1 => [f32::INFINITY, f32::NEG_INFINITY, 0.1],
        2 => [-1.5, -0.01, 2.5],
        3 => [100.0, 0.02, 0.02],
        _ => [0.02, 0.03, 0.025],
    });
    let out = process_pipeline(&img, &params, PipelineStep::FinalAdjustment);
    assert_finite_bounded(&out, "hostile_floats");
}

#[test]
fn extreme_and_inverted_slider_configs_never_panic_or_produce_nan() {
    let img = make_image(64, 48, |x, y| {
        let dx = x as f32 - 32.0;
        let dy = y as f32 - 24.0;
        let star = 0.7 * (-(dx * dx + dy * dy) / 6.0).exp();
        [
            (0.01 + star).clamp(0.0, 1.0),
            (0.012 + star).clamp(0.0, 1.0),
            (0.015 + star).clamp(0.0, 1.0),
        ]
    });

    let extreme = PipelineParams {
        stf: StfConfig {
            enabled: true,
            linked: false,
            target_background: 5.0,
            shadows_clipping: -100.0,
        },
        linear_crop: LinearCropConfig {
            enabled: true,
            left: 0.9,
            top: 0.9,
            right: 0.1,
            bottom: 0.1,
        },
        background: BackgroundConfig {
            enabled: true,
            grid_cols: 0,
            grid_rows: 0,
            box_radius: 0,
            tolerance_sigma: 0.0,
            smoothing: 10.0,
            center_protect: 2.0,
            shadow_headroom: -1.0,
            ..BackgroundConfig::default()
        },
        star_correction: StarCorrectionConfig {
            enabled: true,
            threshold_sigma: 0.0,
            psf_radius: 0.0,
            strength: 5.0,
            iterations: 0,
            elongation_fix: 5.0,
            star_reduction: 5.0,
        },
        color_cal: ColorCalConfig {
            enabled: true,
            white_ref_sigma: 0.0,
            saturation_ceiling: 0.0,
            manual_gains: [10.0, 0.0, -1.0],
            bg_roi: Some([0.9, 0.9, 0.1, 0.1]),
            ..ColorCalConfig::default()
        },
        star_removal: StarRemovalConfig {
            enabled: true,
            tile_overlap: 500,
            sensitivity: 0.0,
            star_radius: 0,
            halo_suppression: 5.0,
            ..StarRemovalConfig::default()
        },
        deconvolution: DeconvolutionConfig {
            enabled: true,
            psf_sigma: 0.0,
            moffat_beta: 0.0,
            iterations: 0,
            regularization: -1.0,
            dering_threshold: -1.0,
            amount: 5.0,
            ..DeconvolutionConfig::default()
        },
        denoise: DenoiseConfig {
            enabled: true,
            strength: 5.0,
            luma_strength: 5.0,
            chroma_strength: 5.0,
            detail_preserve: 5.0,
            chroma_scales: 99,
            shadow_boost: 5.0,
            pollution_boost: 5.0,
            grain_preserve: 5.0,
            ..DenoiseConfig::default()
        },
        ghs: GhsConfig {
            enabled: true,
            stretch_factor: 10.0,
            local_intensity: 15.0,
            symmetry_point: 0.0,
            shadow_protection: 0.9,
            highlight_protection: 0.1,
            black_point: 0.8,
            color_blend: 5.0,
            pollution_rolloff: 5.0,
        },
        chroma_cleanup: ChromaCleanupConfig {
            enabled: true,
            strength: 5.0,
            scales: 0,
            shadow_focus: 5.0,
            pollution_boost: 5.0,
            protect_bright: 5.0,
            luma_denoise: 5.0,
        },
        local_contrast: LocalContrastConfig {
            enabled: true,
            kernel_radius: 0,
            contrast_limit: 0.0,
            amount: 5.0,
            multi_scale: true,
            protect_stars: true,
            wavelet_detail: 5.0,
        },
        star_recompose: StarRecomposeConfig {
            enabled: true,
            star_stretch: 20.0,
            star_saturation: 5.0,
            star_size_reduction: 5.0,
            opacity: 5.0,
            ..StarRecomposeConfig::default()
        },
        scnr: ScnrConfig {
            enabled: true,
            amount: 5.0,
            shadow_only: 5.0,
            ..ScnrConfig::default()
        },
        vibrance: VibranceConfig {
            enabled: true,
            vibrance: 5.0,
            saturation: -2.0,
            cool_boost: 5.0,
            warm_boost: 5.0,
            protect_shadows: true,
            pollution_guard: 5.0,
        },
        final_adjust: FinalAdjustConfig {
            enabled: true,
            master_curve: SplineCurve { points: vec![] },
            red_curve: SplineCurve { points: vec![[0.8, 0.2], [0.2, 0.9]] },
            green_curve: SplineCurve { points: vec![[0.5, 0.5], [0.5, 0.5]] },
            blue_curve: SplineCurve::identity(),
            ..FinalAdjustConfig::default()
        },
    };
    let out = process_pipeline(&img, &extreme, PipelineStep::FinalAdjustment);
    assert_finite_bounded(&out, "extreme_params");

    // Also test GHS SP=1.0 and D=0.0.
    let mut ghs_edge = PipelineParams::only_step(PipelineStep::StretchGhs);
    ghs_edge.ghs.symmetry_point = 1.0;
    ghs_edge.ghs.stretch_factor = 0.0;
    let out2 = process_pipeline(&img, &ghs_edge, PipelineStep::FinalAdjustment);
    assert_finite_bounded(&out2, "ghs_sp1_d0");
}

#[test]
fn star_recompose_on_with_star_removal_off_falls_back_safely() {
    let img = make_image(96, 96, |x, y| {
        let dx = x as f32 - 48.0;
        let dy = y as f32 - 48.0;
        let star = 0.85 * (-(dx * dx + dy * dy) / 5.0).exp();
        [0.01 + star, 0.01 + star, 0.012 + star]
    });
    let mut params = PipelineParams::all_disabled();
    params.star_removal.enabled = false;
    params.ghs.enabled = true;
    params.star_recompose.enabled = true;

    let mut cache = DagPipelineCache::new(img.clone(), 1);
    cache.ensure_up_to(&params, PipelineStep::FinalAdjustment);
    let cached = cache.stage_output_for_step(PipelineStep::FinalAdjustment);
    let cold = process_pipeline(&img, &params, PipelineStep::FinalAdjustment);
    assert_finite_bounded(cached, "recompose_without_removal_cached");
    assert_finite_bounded(&cold, "recompose_without_removal_cold");

    let mut max_diff = 0.0_f32;
    for i in 0..cached.pixel_count() {
        max_diff = max_diff
            .max((cached.r[i] - cold.r[i]).abs())
            .max((cached.g[i] - cold.g[i]).abs())
            .max((cached.b[i] - cold.b[i]).abs());
    }
    assert!(max_diff < 1e-4, "cached vs cold mismatch: {max_diff}");
}

#[test]
fn rapid_upstream_dag_invalidation_matches_cold_evaluation() {
    let img = make_image(96, 72, |x, y| {
        let nx = x as f32 / 95.0;
        let dx = x as f32 - 48.0;
        let dy = y as f32 - 36.0;
        let neb = 0.12 * (-(dx * dx + dy * dy) / 180.0).exp();
        [0.01 + 0.04 * nx + neb, 0.015 + 0.02 * nx + neb * 0.6, 0.01 + neb * 0.4]
    });
    let mut params = PipelineParams::default();
    enable_all_active(&mut params);

    let mut cache = DagPipelineCache::new(img.clone(), 1);
    cache.ensure_up_to(&params, PipelineStep::FinalAdjustment);
    let gen0 = cache.stage_output_gen(PipelineStep::FinalAdjustment, &params);

    // Thrash upstream toggles: disable/enable Star Removal, change Background & Linear Crop.
    params.star_removal.enabled = false;
    cache.ensure_up_to(&params, PipelineStep::FinalAdjustment);
    let gen1 = cache.stage_output_gen(PipelineStep::FinalAdjustment, &params);
    assert_ne!(gen0, gen1, "disabling Star Removal must advance downstream gen");

    params.star_removal.enabled = true;
    params.background.enabled = false;
    params.ghs.stretch_factor = 3.1;
    cache.ensure_up_to(&params, PipelineStep::FinalAdjustment);
    let gen2 = cache.stage_output_gen(PipelineStep::FinalAdjustment, &params);
    assert_ne!(gen1, gen2, "changing upstream Background & GHS must advance downstream gen");

    let cached_final = cache.stage_output_for_step(PipelineStep::FinalAdjustment);
    let cold_final = process_pipeline(&img, &params, PipelineStep::FinalAdjustment);
    assert_eq!(cached_final.width, cold_final.width);
    assert_eq!(cached_final.height, cold_final.height);
    let mut max_diff = 0.0_f32;
    for i in 0..cached_final.pixel_count() {
        max_diff = max_diff
            .max((cached_final.r[i] - cold_final.r[i]).abs())
            .max((cached_final.g[i] - cold_final.g[i]).abs())
            .max((cached_final.b[i] - cold_final.b[i]).abs());
    }
    assert!(
        max_diff < 1e-4,
        "stale DAG cache after upstream thrashing: max_diff={max_diff}"
    );
}

#[test]
fn corrupt_and_hostile_json_params_handled_safely() {
    assert!(serde_json::from_str::<PipelineParams>("{not json").is_err());
    assert!(serde_json::from_str::<PipelineParams>(r#"{"ghs": "wrong_type"}"#).is_err());
    assert!(serde_json::from_str::<PipelineParams>("").is_err());

    // Partial & unknown future fields fill defaults cleanly.
    let ok: PipelineParams = serde_json::from_str(
        r#"{"ghs":{"stretch_factor":2.75},"unknown_future_stage":{"foo":[1,2,3]}}"#,
    )
    .expect("partial JSON with unknown fields should deserialize");
    assert!((ok.ghs.stretch_factor - 2.75).abs() < 1e-6);
    assert_eq!(ok.scnr, ScnrConfig::default());
}

#[test]
fn preset_switching_history_undo_redo_and_pre_stretched_detection() {
    let dark_lin = make_image(64, 48, |x, y| {
        let v = 0.008 + if x == 32 && y == 24 { 0.7 } else { 0.0 };
        [v, v, v]
    });
    let bright_srgb = AstroImage::from_planes(
        64,
        48,
        vec![0.42; 64 * 48],
        vec![0.40; 64 * 48],
        vec![0.38; 64 * 48],
        ColorSpace::NonLinear,
        ImageMetadata::default(),
    )
    .unwrap();
    assert!(!is_likely_pre_stretched(&dark_lin, &compute_stats(&dark_lin)));
    assert!(is_likely_pre_stretched(&bright_srgb, &compute_stats(&bright_srgb)));

    let presets = [
        PresetId::CleanStart,
        PresetId::BalancedDeepSky,
        PresetId::HeavyLightPollution,
        PresetId::NoisyShortExposure,
        PresetId::BrightCoreHdr,
        PresetId::WidefieldMilkyWay,
        PresetId::PreStretchedPhoto,
    ];
    let mut history = EditHistory::default();
    let mut cur = build_preset_params(PresetId::CleanStart, None, true);
    for &id in &presets[1..] {
        let before = HistoryEntry::new(
            format!("Before {id:?}"),
            cur.clone(),
            PipelineStep::AutoStretch,
            Some(id),
            [false; 18],
        );
        let next = build_preset_params(id, None, id != PresetId::PreStretchedPhoto);
        history.record_discrete(before, &next);
        cur = next;
    }
    assert_eq!(history.undo_len(), 6);
    while history.can_undo() {
        let cur_entry = HistoryEntry::new("cur", cur.clone(), PipelineStep::FinalAdjustment, None, [false; 18]);
        cur = history.undo(cur_entry).unwrap().params;
    }
    assert_eq!(cur, build_preset_params(PresetId::CleanStart, None, true));
}

#[test]
fn ghs_huge_and_non_finite_parameters_stay_finite_and_bounded() {
    let img = make_image(8, 8, |x, y| match (x + y * 3) % 7 {
        0 => [f32::NAN, 0.05, 0.05],
        1 => [f32::INFINITY, f32::NEG_INFINITY, 0.2],
        2 => [-1.0, 2.0, 0.5],
        3 => [0.0, 0.01, 1.0],
        _ => [0.02, 0.08, 0.35],
    });

    let xs = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        0.0,
        0.015,
        0.5,
        1.0,
        2.0,
    ];
    let bad_stretches = [1000.0, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];
    let bad_floats = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];

    let check_cfg = |label: &str, cfg: &GhsConfig| {
        for &x in &xs {
            let y = ghs_scalar(x, cfg);
            assert!(
                y.is_finite() && (0.0..=1.0).contains(&y),
                "{label}: ghs_scalar({x}) = {y}"
            );
        }
        let out = apply_ghs(&img, cfg);
        assert_eq!(out.r.len(), out.pixel_count(), "{label}: r len");
        for (name, ch) in [("r", &out.r), ("g", &out.g), ("b", &out.b)] {
            for (i, &v) in ch.iter().enumerate() {
                assert!(
                    v.is_finite() && (0.0..=1.0).contains(&v),
                    "{label}: apply_ghs {name}[{i}] = {v}"
                );
            }
        }
    };

    for &d in &bad_stretches {
        for &b in &[-5.0, -1.0001, -1.0, -0.9999, 0.0, 15.0] {
            let cfg = GhsConfig {
                enabled: true,
                stretch_factor: d,
                local_intensity: b,
                ..GhsConfig::default()
            };
            check_cfg(&format!("d={d}_b={b}"), &cfg);
        }
    }

    for &v in &bad_floats {
        let base = GhsConfig {
            enabled: true,
            stretch_factor: 1000.0,
            ..GhsConfig::default()
        };
        check_cfg(
            &format!("local_intensity={v}"),
            &GhsConfig { local_intensity: v, ..base },
        );
        check_cfg(
            &format!("symmetry_point={v}"),
            &GhsConfig { symmetry_point: v, ..base },
        );
        check_cfg(
            &format!("black_point={v}"),
            &GhsConfig { black_point: v, ..base },
        );
        check_cfg(
            &format!("shadow_protection={v}"),
            &GhsConfig { shadow_protection: v, ..base },
        );
        check_cfg(
            &format!("highlight_protection={v}"),
            &GhsConfig { highlight_protection: v, ..base },
        );
        check_cfg(
            &format!("color_blend={v}"),
            &GhsConfig { color_blend: v, ..base },
        );
        check_cfg(
            &format!("pollution_rolloff={v}"),
            &GhsConfig { pollution_rolloff: v, ..base },
        );
        check_cfg(
            "all_non_finite",
            &GhsConfig {
                enabled: true,
                stretch_factor: v,
                local_intensity: v,
                symmetry_point: v,
                shadow_protection: v,
                highlight_protection: v,
                black_point: v,
                color_blend: v,
                pollution_rolloff: v,
            },
        );
    }
}
