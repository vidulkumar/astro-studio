//! End-to-end technical & image-quality verification on the real public-domain NASA/STScI
//! Hubble Heritage FITS.GZ sample datasets bundled in `web/assets/samples/`:
//! - `m51.fits.gz` (Whirlpool Galaxy, ACS/WFC)
//! - `veil.fits.gz` (Veil Nebula, WFC3/UVIS)
//! - `m16.fits.gz` (Eagle Nebula, WFC3/UVIS SHO)

use std::fs;
use std::path::PathBuf;

use astro_core::color_space::rec709_luma;
use astro_core::stats::compute_stats;
use astro_core::{
    AstroImage, DagPipelineCache, PipelineStep, PresetId, apply_preset_adaptive,
    build_preset_params, process_pipeline,
};
use astro_io::load_image_from_bytes;

fn sample_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../web/assets/samples")
        .join(name)
}

fn assert_hst_quality(
    label: &str,
    src: &AstroImage,
    out: &AstroImage,
    in_med: f32,
    min_std: f64,
) -> f64 {
    let n = out.pixel_count();
    assert_eq!(out.width, src.width, "{label} width changed unexpectedly");
    assert_eq!(out.height, src.height, "{label} height changed unexpectedly");

    let mut crushed_black = 0usize;
    let mut blown_white = 0usize;
    let mut luma_sum = 0.0_f64;
    let mut luma_sq = 0.0_f64;
    let mut r_sum = 0.0_f64;
    let mut g_sum = 0.0_f64;
    let mut b_sum = 0.0_f64;

    for i in 0..n {
        let px = [out.r[i], out.g[i], out.b[i]];
        for &c in &px {
            assert!(c.is_finite() && (0.0..=1.0).contains(&c), "{label}: invalid pixel {c}");
        }
        let l = rec709_luma(px);
        if l <= 0.002 {
            crushed_black += 1;
        }
        if px[0] >= 0.998 && px[1] >= 0.998 && px[2] >= 0.998 {
            blown_white += 1;
        }
        luma_sum += l as f64;
        luma_sq += (l * l) as f64;
        r_sum += px[0] as f64;
        g_sum += px[1] as f64;
        b_sum += px[2] as f64;
    }

    let mean_luma = luma_sum / n as f64;
    let std_luma = ((luma_sq / n as f64) - mean_luma * mean_luma).max(0.0).sqrt();
    let crushed_frac = crushed_black as f64 / n as f64;
    let blown_frac = blown_white as f64 / n as f64;
    let mean_r = r_sum / n as f64;
    let mean_g = g_sum / n as f64;
    let mean_b = b_sum / n as f64;
    let max_ch = mean_r.max(mean_g).max(mean_b);
    let min_ch = mean_r.min(mean_g).min(mean_b).max(1e-6);
    let color_ratio = max_ch / min_ch;

    println!(
        "=== HST {label} === in_med={in_med:.4} out_mean={mean_luma:.4} out_std={std_luma:.4} crushed={:.1}% blown={:.2}% rgb_mean=[{mean_r:.3},{mean_g:.3},{mean_b:.3}] ratio={color_ratio:.2}",
        crushed_frac * 100.0,
        blown_frac * 100.0,
    );

    // Output must be visibly lifted out of linear darkness without collapsing or blowing out.
    assert!(
        mean_luma > 0.08 && mean_luma < 0.72,
        "{label}: bad output mean luminance {mean_luma:.4}"
    );
    assert!(
        std_luma > min_std,
        "{label}: flat/washed output std {std_luma:.4} (expected > {min_std:.2})"
    );
    assert!(
        crushed_frac < 0.25,
        "{label}: excessive black crush {:.1}%",
        crushed_frac * 100.0
    );
    assert!(
        blown_frac < 0.08,
        "{label}: excessive blown highlights {:.2}%",
        blown_frac * 100.0
    );
    assert!(
        color_ratio < 3.5,
        "{label}: extreme color cast imbalance ratio={color_ratio:.2} ({mean_r:.3}, {mean_g:.3}, {mean_b:.3})"
    );

    std_luma
}

fn check_hst_sample(filename: &str, preset: PresetId) {
    let path = sample_path(filename);
    let bytes = fs::read(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    let loaded = load_image_from_bytes(filename, &bytes)
        .unwrap_or_else(|e| panic!("failed to decode {filename}: {e}"));
    let src: AstroImage = loaded.image.downscale_proxy(256);
    let stats_in = compute_stats(&src);

    let params = build_preset_params(preset, None, true);
    let out = process_pipeline(&src, &params, PipelineStep::FinalAdjustment);
    assert_hst_quality(
        &format!("{filename} ({preset:?})"),
        &src,
        &out,
        stats_in.channels[1].median,
        0.05,
    );
}

fn check_hst_sample_adaptive(filename: &str, preset: PresetId, min_std: f64) -> f64 {
    let path = sample_path(filename);
    let bytes = fs::read(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    let loaded = load_image_from_bytes(filename, &bytes)
        .unwrap_or_else(|e| panic!("failed to decode {filename}: {e}"));
    let src: AstroImage = loaded.image.downscale_proxy(256);
    let stats_in = compute_stats(&src);

    let mut dag = DagPipelineCache::new(src.clone(), 1);
    let (params, report) = apply_preset_adaptive(&mut dag, preset, true);
    dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);
    let out = dag.stage_output_for_step(PipelineStep::FinalAdjustment);

    println!(
        "  [adaptive {filename} {preset:?}] auto_trimmed={} ghs=(D={:.2}, b={:.2}, SP={:.4}, BP={:.4}) tuned_steps={}",
        report.auto_trimmed_borders,
        params.ghs.stretch_factor,
        params.ghs.local_intensity,
        params.ghs.symmetry_point,
        params.ghs.black_point,
        report.tuned_steps.len(),
    );

    assert_hst_quality(
        &format!("{filename} ({preset:?} adaptive)"),
        dag.stage_output_for_step(PipelineStep::LinearCrop),
        out,
        stats_in.channels[1].median,
        min_std,
    )
}

#[test]
fn hst_m51_balanced_and_hdr_presets_quality() {
    check_hst_sample("m51.fits.gz", PresetId::BalancedDeepSky);
    check_hst_sample("m51.fits.gz", PresetId::BrightCoreHdr);
}

#[test]
fn hst_veil_balanced_and_city_lp_presets_quality() {
    check_hst_sample("veil.fits.gz", PresetId::BalancedDeepSky);
    check_hst_sample("veil.fits.gz", PresetId::HeavyLightPollution);
}

#[test]
fn hst_m16_balanced_and_noisy_presets_quality() {
    check_hst_sample("m16.fits.gz", PresetId::BalancedDeepSky);
    check_hst_sample("m16.fits.gz", PresetId::NoisyShortExposure);
}

#[test]
fn hst_m51_adaptive_balanced_and_hdr_quality() {
    check_hst_sample_adaptive("m51.fits.gz", PresetId::BalancedDeepSky, 0.05);
    check_hst_sample_adaptive("m51.fits.gz", PresetId::BrightCoreHdr, 0.05);
}

#[test]
fn hst_veil_adaptive_balanced_and_city_lp_quality() {
    let balanced_std = check_hst_sample_adaptive("veil.fits.gz", PresetId::BalancedDeepSky, 0.05);
    let lp_std = check_hst_sample_adaptive("veil.fits.gz", PresetId::HeavyLightPollution, 0.03);
    assert!(
        lp_std < balanced_std,
        "veil.fits.gz HeavyLightPollution adaptive out_std ({lp_std:.4}) must be strictly below BalancedDeepSky ({balanced_std:.4})"
    );
}

#[test]
fn hst_m16_adaptive_balanced_and_noisy_quality() {
    let balanced_std = check_hst_sample_adaptive("m16.fits.gz", PresetId::BalancedDeepSky, 0.05);
    let noisy_std = check_hst_sample_adaptive("m16.fits.gz", PresetId::NoisyShortExposure, 0.03);
    assert!(
        noisy_std < balanced_std,
        "m16.fits.gz NoisyShortExposure adaptive out_std ({noisy_std:.4}) must be strictly below BalancedDeepSky ({balanced_std:.4})"
    );
}
