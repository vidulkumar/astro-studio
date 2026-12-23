//! Regenerates the hero layer JPEGs (`960x640`) for `m51`, `veil`, and `m16` from the real
//! Public Domain NASA/ESA Hubble Heritage `.fits.gz` files in `web/assets/samples/`.

use std::path::Path;

use astro_core::{
    AstroImage, ColorSpace, DagPipelineCache, PipelineStep, PresetId, RecomposePreview,
    StarRemovalPreview, StfConfig, apply_preset_adaptive, apply_stf_cpu, compute_auto_stf,
    compute_stats,
};
use astro_io::{encode_jpeg_u8, load_image_from_bytes};

fn to_stf_srgb(img: &AstroImage, stf_cfg: &StfConfig) -> AstroImage {
    let stats = compute_stats(img);
    let stf = compute_auto_stf(&stats, stf_cfg);
    let n = img.pixel_count();
    let mut r = Vec::with_capacity(n);
    let mut g = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);
    for i in 0..n {
        let p = apply_stf_cpu([img.r[i], img.g[i], img.b[i]], &stf);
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
    .expect("stf output valid")
}

fn save_jpg(dir: &Path, name: &str, img: &AstroImage) {
    let bytes = encode_jpeg_u8(img, 88).expect("encode landing JPEG");
    std::fs::write(dir.join(name), &bytes).expect("write landing JPEG");
    println!("Wrote {} ({} KB)", name, bytes.len() / 1024);
}

fn main() {
    let out_dir = Path::new("web/assets/samples");
    std::fs::create_dir_all(out_dir).expect("create web/assets/samples");

    for (slug, preset) in [
        ("m51", PresetId::BrightCoreHdr),
        ("veil", PresetId::BalancedDeepSky),
        ("m16", PresetId::BalancedDeepSky),
    ] {
        let fname = format!("{slug}.fits.gz");
        let bytes = std::fs::read(out_dir.join(&fname)).expect("read real sample fits.gz");
        let raw = load_image_from_bytes(&fname, &bytes)
            .expect("decode real sample fits.gz")
            .image
            .downscale_proxy(960);

        let mut dag = DagPipelineCache::new(raw.clone(), 1);
        let (params, _) = apply_preset_adaptive(&mut dag, preset, true);
        dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);

        let stf_view = to_stf_srgb(
            dag.image_for_step_with_params(PipelineStep::AutoStretch, &params),
            &params.stf,
        );
        let final_img = dag.image_for_step_with_params(PipelineStep::FinalAdjustment, &params);

        save_jpg(out_dir, &format!("{slug}_raw.jpg"), &raw);
        save_jpg(out_dir, &format!("{slug}_stf.jpg"), &stf_view);
        save_jpg(out_dir, &format!("{slug}_final.jpg"), final_img);

        let mut p_less = params.clone();
        p_less.star_removal.preview = StarRemovalPreview::Starless;
        let starless_stf = to_stf_srgb(
            dag.image_for_step_with_params(PipelineStep::StarRemoval, &p_less),
            &params.stf,
        );
        save_jpg(out_dir, &format!("{slug}_starless.jpg"), &starless_stf);

        let mut p_stars = params.clone();
        p_stars.star_recompose.preview = RecomposePreview::StretchedStarsOnly;
        let stars_only = dag.image_for_step_with_params(PipelineStep::StarRecomposition, &p_stars);
        save_jpg(out_dir, &format!("{slug}_stars.jpg"), stars_only);
    }
}
