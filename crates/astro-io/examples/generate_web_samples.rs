//! Generates the web showcase sample JPEGs (`960x640`) across all 3 real Public Domain
//! NASA/ESA Hubble Heritage targets (`m51`, `veil`, `m16`), the 00–17 stage progression
//! strip (`480x320`) from `veil.fits.gz`, and the `1200x630` Open Graph image (`og-preview.jpg`)
//! from `m51.fits.gz` — all processed directly through Astrophoto Studio's own Rust pipeline.

use std::path::{Path, PathBuf};

use astro_core::{
    AstroImage, ColorSpace, DagPipelineCache, LinearCropConfig, PipelineStep, PresetId,
    RecomposePreview, StarRemovalPreview, StfConfig, apply_linear_crop, apply_preset_adaptive,
    apply_stf_cpu, compute_auto_stf, compute_stats,
};
use astro_io::{encode_jpeg_u8, load_image_from_bytes};

fn load_sample_fits(samples_dir: &Path, slug: &str) -> AstroImage {
    let fname = format!("{slug}.fits.gz");
    let path = samples_dir.join(&fname);
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    load_image_from_bytes(&fname, &bytes)
        .unwrap_or_else(|e| panic!("failed to decode {}: {e}", path.display()))
        .image
}

fn resize_box(src: &AstroImage, out_w: usize, out_h: usize) -> AstroImage {
    let sw = src.width as usize;
    let sh = src.height as usize;
    if sw == out_w && sh == out_h {
        return src.clone();
    }
    let mut r = vec![0.0_f32; out_w * out_h];
    let mut g = vec![0.0_f32; out_w * out_h];
    let mut b = vec![0.0_f32; out_w * out_h];
    for oy in 0..out_h {
        let sy0 = (oy * sh) / out_h;
        let sy1 = (((oy + 1) * sh) / out_h).max(sy0 + 1).min(sh);
        for ox in 0..out_w {
            let sx0 = (ox * sw) / out_w;
            let sx1 = (((ox + 1) * sw) / out_w).max(sx0 + 1).min(sw);
            let mut sr = 0.0_f64;
            let mut sg = 0.0_f64;
            let mut sb = 0.0_f64;
            let mut cnt = 0usize;
            for sy in sy0..sy1 {
                let row = sy * sw;
                for sx in sx0..sx1 {
                    let i = row + sx;
                    sr += src.r[i] as f64;
                    sg += src.g[i] as f64;
                    sb += src.b[i] as f64;
                    cnt += 1;
                }
            }
            let oi = oy * out_w + ox;
            let inv = 1.0 / cnt as f64;
            r[oi] = (sr * inv) as f32;
            g[oi] = (sg * inv) as f32;
            b[oi] = (sb * inv) as f32;
        }
    }
    AstroImage::from_planes(
        out_w as u32,
        out_h as u32,
        r,
        g,
        b,
        src.color_space,
        src.metadata.clone(),
    )
    .expect("resized image valid")
}

fn center_crop(src: &AstroImage, crop_w: usize, crop_h: usize) -> AstroImage {
    let sw = src.width as usize;
    let sh = src.height as usize;
    assert!(crop_w <= sw && crop_h <= sh, "crop larger than source");
    let x0 = (sw - crop_w) / 2;
    let y0 = (sh - crop_h) / 2;
    let mut r = Vec::with_capacity(crop_w * crop_h);
    let mut g = Vec::with_capacity(crop_w * crop_h);
    let mut b = Vec::with_capacity(crop_w * crop_h);
    for y in y0..(y0 + crop_h) {
        let row = y * sw;
        r.extend_from_slice(&src.r[row + x0..row + x0 + crop_w]);
        g.extend_from_slice(&src.g[row + x0..row + x0 + crop_w]);
        b.extend_from_slice(&src.b[row + x0..row + x0 + crop_w]);
    }
    AstroImage::from_planes(
        crop_w as u32,
        crop_h as u32,
        r,
        g,
        b,
        src.color_space,
        src.metadata.clone(),
    )
    .expect("cropped image valid")
}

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

fn write_jpg(path: &Path, img: &AstroImage, quality: u8) {
    let bytes = encode_jpeg_u8(img, quality).expect("jpeg encode");
    std::fs::write(path, &bytes).expect("write jpeg");
    println!("Wrote {} ({} KB)", path.display(), bytes.len() / 1024);
}

fn main() {
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/assets");
    let out_root = assets_dir.join("samples");
    let steps_dir = out_root.join("steps");
    std::fs::create_dir_all(&steps_dir).expect("create sample dirs");

    let targets = [
        ("m51", PresetId::BrightCoreHdr),
        ("veil", PresetId::BalancedDeepSky),
        ("m16", PresetId::BalancedDeepSky),
    ];

    for (slug, preset) in targets {
        let full_raw = load_sample_fits(&out_root, slug);
        let raw = resize_box(&full_raw, 960, 640);
        let mut dag = DagPipelineCache::new(raw.clone(), 1);
        let (params, report) = apply_preset_adaptive(&mut dag, preset, true);
        println!(
            "{slug}: preset={preset:?} notes={}",
            report.step_notes.len()
        );
        dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);

        let stf = render_stf_image(&raw, &params.stf);
        let final_img = dag.image_for_step_with_params(PipelineStep::FinalAdjustment, &params);

        let mut p_starless = params.clone();
        p_starless.star_removal.preview = StarRemovalPreview::Starless;
        let starless_raw = dag.image_for_step_with_params(PipelineStep::StarRemoval, &p_starless);
        let starless_stf = render_stf_image(starless_raw, &params.stf);

        let mut p_stars = params.clone();
        p_stars.star_recompose.preview = RecomposePreview::StretchedStarsOnly;
        let stars_only = dag.image_for_step_with_params(PipelineStep::StarRecomposition, &p_stars);

        write_jpg(&out_root.join(format!("{slug}_raw.jpg")), &raw, 88);
        write_jpg(&out_root.join(format!("{slug}_stf.jpg")), &stf, 88);
        write_jpg(&out_root.join(format!("{slug}_starless.jpg")), &starless_stf, 88);
        write_jpg(&out_root.join(format!("{slug}_stars.jpg")), stars_only, 88);
        write_jpg(&out_root.join(format!("{slug}_final.jpg")), final_img, 90);

        if slug == "m51" {
            // Render Open Graph preview directly from full 1200x800 M51 FITS.GZ processed by Astrophoto Studio.
            let mut og_dag = DagPipelineCache::new(full_raw.clone(), 2);
            let (og_params, _) = apply_preset_adaptive(&mut og_dag, preset, true);
            og_dag.ensure_up_to(&og_params, PipelineStep::FinalAdjustment);
            let og_full = og_dag.image_for_step_with_params(PipelineStep::FinalAdjustment, &og_params);
            let og_resized = if og_full.width == 1200 && og_full.height == 800 {
                og_full.clone()
            } else {
                resize_box(og_full, 1200, 800)
            };
            let og_crop = center_crop(&og_resized, 1200, 630);
            write_jpg(&assets_dir.join("og-preview.jpg"), &og_crop, 88);
        }
    }

    // Generate 00..=17 progression steps at 480x320 from real HST WFC3 Veil Nebula (NGC 6960) FITS.GZ.
    let veil_full = load_sample_fits(&out_root, "veil");
    let raw_small = resize_box(&veil_full, 480, 320);

    let mut dag = DagPipelineCache::new(raw_small.clone(), 1);
    let (params, _) = apply_preset_adaptive(&mut dag, PresetId::BalancedDeepSky, true);
    dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);

    // s00: Raw linear sensor data (near-black)
    write_jpg(&steps_dir.join("s00.jpg"), &raw_small, 85);
    // s01: Single exposure inspected with unlinked Auto-STF
    let s01_stf = render_stf_image(&raw_small, &StfConfig { linked: false, ..StfConfig::default() });
    write_jpg(&steps_dir.join("s01.jpg"), &s01_stf, 86);
    // s02: Linked preview illustrating master stack baseline
    let s02_stf = render_stf_image(&raw_small, &StfConfig { linked: true, ..StfConfig::default() });
    write_jpg(&steps_dir.join("s02.jpg"), &s02_stf, 86);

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

    println!("Generated all real observatory web showcase assets in {}", out_root.display());
}
