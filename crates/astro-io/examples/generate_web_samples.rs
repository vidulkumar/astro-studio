//! Generates the web showcase sample JPEGs across Hero targets (00 raw / 03 STF / 15 final)
//! and every step 00 through 15 for the homepage progressive explorer.

use std::path::PathBuf;

use astro_core::{
    AstroImage, ColorSpace, DagPipelineCache, LinearCropConfig, PipelineParams, PipelineStep,
    SampleTarget, StfConfig, apply_linear_crop, apply_stf_cpu, compute_auto_stf, compute_stats,
    generate_sample_target, suggest_auto_ghs,
};
use astro_io::encode_jpeg_u8;

fn render_stf_image(img: &AstroImage, cfg: &StfConfig) -> AstroImage {
    let stats = compute_stats(img);
    let stf = compute_auto_stf(&stats, cfg);
    let n = img.pixel_count();
    let (mut r, mut g, mut b) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
    for i in 0..n {
        let mapped = apply_stf_cpu([img.r[i], img.g[i], img.b[i]], &stf);
        r.push(mapped[0]);
        g.push(mapped[1]);
        b.push(mapped[2]);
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
    .expect("stf image valid")
}

fn add_deterministic_shot_noise(img: &AstroImage, amplitude: f32) -> AstroImage {
    let mut out = img.clone();
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for i in 0..out.pixel_count() {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let n1 = ((state >> 32) as f32 / u32::MAX as f32) - 0.5;
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let n2 = ((state >> 32) as f32 / u32::MAX as f32) - 0.5;
        out.r[i] = (out.r[i] + n1 * amplitude).clamp(0.0, 1.0);
        out.g[i] = (out.g[i] + n2 * amplitude * 0.9).clamp(0.0, 1.0);
        out.b[i] = (out.b[i] + (n1 - n2) * amplitude * 0.7).clamp(0.0, 1.0);
    }
    out
}

fn boost_stars_visibility(stars: &AstroImage) -> AstroImage {
    let mut out = stars.clone();
    for i in 0..out.pixel_count() {
        out.r[i] = (out.r[i] * 5.0).sqrt().clamp(0.0, 1.0);
        out.g[i] = (out.g[i] * 5.0).sqrt().clamp(0.0, 1.0);
        out.b[i] = (out.b[i] * 5.0).sqrt().clamp(0.0, 1.0);
    }
    out.color_space = ColorSpace::NonLinear;
    out
}

fn write_jpg(path: &std::path::Path, img: &AstroImage, quality: u8) {
    let bytes = encode_jpeg_u8(img, quality).expect("jpeg encode");
    std::fs::write(path, bytes).expect("write jpeg");
}

fn main() {
    let out_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/assets/samples");
    let steps_dir = out_root.join("steps");
    std::fs::create_dir_all(&steps_dir).expect("create sample dirs");

    let targets = [
        ("rho", SampleTarget::RhoOphiuchi),
        ("m42", SampleTarget::OrionM42),
        ("m31", SampleTarget::AndromedaM31),
    ];

    for (slug, target) in targets {
        let raw = generate_sample_target(target, 960, 640);
        let mut params = PipelineParams::default();
        let mut dag = DagPipelineCache::new(raw.clone(), 1);
        dag.ensure_up_to(&params, PipelineStep::Denoise);
        let dn_stats = compute_stats(dag.image_for_step_with_params(PipelineStep::Denoise, &params));
        params.ghs = suggest_auto_ghs(&dn_stats);
        dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);

        let stf = render_stf_image(&raw, &params.stf);
        let final_img = dag.image_for_step_with_params(PipelineStep::FinalAdjustment, &params);

        write_jpg(&out_root.join(format!("{slug}_raw.jpg")), &raw, 88);
        write_jpg(&out_root.join(format!("{slug}_stf.jpg")), &stf, 88);
        write_jpg(&out_root.join(format!("{slug}_final.jpg")), final_img, 90);

        if slug == "rho" {
            let starless_stf = render_stf_image(
                dag.star_removal_result().expect("step 7").starless.as_ref_or_self(),
                &params.stf,
            );
            let stars_vis = boost_stars_visibility(&dag.star_removal_result().expect("step 7").stars_only);
            write_jpg(&out_root.join("rho_starless.jpg"), &starless_stf, 88);
            write_jpg(&out_root.join("rho_stars.jpg"), &stars_vis, 88);
        }
    }

    // Generate 00..=17 progression steps for Rho Ophiuchi at 480x320.
    let raw_small = generate_sample_target(SampleTarget::RhoOphiuchi, 480, 320);
    let noisy_raw = add_deterministic_shot_noise(&raw_small, 0.014);
    let noisy_sub_stf = render_stf_image(&noisy_raw, &StfConfig::default());

    let mut params = PipelineParams::default();
    let mut dag = DagPipelineCache::new(raw_small.clone(), 1);
    dag.ensure_up_to(&params, PipelineStep::Denoise);
    let dn_stats = compute_stats(dag.stage_output_for_step(PipelineStep::Denoise));
    params.ghs = suggest_auto_ghs(&dn_stats);
    dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);

    // s00: Raw uncalibrated linear exposure (near-black, only bright star cores visible)
    write_jpg(&steps_dir.join("s00.jpg"), &noisy_raw, 85);
    // s01: Single Exposure inspected (noisy single sub with quick view boost)
    write_jpg(&steps_dir.join("s01.jpg"), &noisy_sub_stf, 85);
    // s02: Stacked Master (noise reduced via multi-frame integration, still raw uncalibrated gradients)
    let stacked_stf = render_stf_image(&raw_small, &StfConfig { linked: true, ..StfConfig::default() });
    write_jpg(&steps_dir.join("s02.jpg"), &stacked_stf, 86);

    for step in PipelineStep::ALL {
        let num = step.number();
        if num <= 2 {
            continue;
        }
        if step == PipelineStep::LinearCrop {
            let trimmed = apply_linear_crop(
                dag.stage_output_for_step(PipelineStep::AutoStretch),
                &LinearCropConfig {
                    enabled: true,
                    left: 0.04,
                    top: 0.04,
                    right: 0.96,
                    bottom: 0.96,
                },
            )
            .image;
            let trimmed_stf = render_stf_image(&trimmed, &params.stf);
            write_jpg(&steps_dir.join("s04.jpg"), &trimmed_stf, 86);
            continue;
        }
        let img = dag.stage_output_for_step(step);
        let out_img = if DagPipelineCache::should_apply_stf_view(step, &params) || num < 11 {
            render_stf_image(img, &params.stf)
        } else {
            img.clone()
        };
        write_jpg(&steps_dir.join(format!("s{num:02}.jpg")), &out_img, 86);
    }

    println!("Generated all web sample images in {}", out_root.display());
}

trait SelfRef {
    fn as_ref_or_self(&self) -> &Self;
}
impl SelfRef for AstroImage {
    fn as_ref_or_self(&self) -> &Self {
        self
    }
}
