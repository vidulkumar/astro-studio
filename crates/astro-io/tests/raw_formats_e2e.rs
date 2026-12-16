mod common;

use astro_core::{
    AstroImage, BayerPattern, ColorSpace, DagPipelineCache, ImageMetadata, PipelineParams,
    PipelineStep, SampleTarget, generate_sample_target, suggest_auto_ghs, compute_stats,
};
use astro_io::{encode_fits_u16, encode_jpeg_u8, encode_xisf_f32, load_image_from_bytes};
use common::dng::{DngSpec, encode_dng, mosaic_from_image};
use flate2::Compression;
use flate2::write::GzEncoder;
use std::io::Write;

fn run_full_dag_and_assert_finite(img: AstroImage) {
    let mut dag = DagPipelineCache::new(img, 1);
    let mut params = PipelineParams::default();
    dag.ensure_up_to(&params, PipelineStep::Denoise);
    let denoise_stats = compute_stats(dag.image_for_step_with_params(PipelineStep::Denoise, &params));
    params.ghs = suggest_auto_ghs(&denoise_stats);
    dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);
    let final_img = dag.image_for_step_with_params(PipelineStep::FinalAdjustment, &params);
    assert!(
        final_img.r.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0)
            && final_img.g.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0)
            && final_img.b.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0),
        "non-finite or out-of-range pixel after full 14-step DAG"
    );
}

#[test]
fn dng_16bit_bayer_crop_wb_and_full_pipeline() {
    // 132x100 sensor with a 2px border cropped via DNG ActiveArea -> 128x96 active frame.
    let (full_w, full_h) = (132_u32, 100_u32);
    let n = (full_w * full_h) as usize;
    let mut r = vec![0.02_f32; n];
    let mut g = vec![0.02_f32; n];
    let mut b = vec![0.02_f32; n];
    for y in 0..full_h {
        for x in 0..full_w {
            let i = (y * full_w + x) as usize;
            if (16..full_w - 16).contains(&x) && (10..44).contains(&y) {
                r[i] = 0.65;
                g[i] = 0.08;
                b[i] = 0.04;
            } else if (16..full_w - 16).contains(&x) && (56..90).contains(&y) {
                r[i] = 0.04;
                g[i] = 0.14;
                b[i] = 0.70;
            }
        }
    }
    let synthetic = AstroImage::from_planes(
        full_w,
        full_h,
        r,
        g,
        b,
        ColorSpace::Linear,
        ImageMetadata::default(),
    )
    .unwrap();

    let spec = DngSpec {
        black: 512,
        white: 16383,
        as_shot_neutral: [0.55, 1.0, 0.72],
        pattern: BayerPattern::Rggb,
        active_area: Some([2, 2, full_h - 2, full_w - 2]),
    };
    let mosaic = mosaic_from_image(&synthetic, &spec);
    let dng_bytes = encode_dng(&mosaic, full_w, full_h, &spec);

    let loaded = load_image_from_bytes("capture.dng", &dng_bytes).expect("DNG decode");
    assert_eq!((loaded.image.width, loaded.image.height), (128, 96));
    assert_eq!(loaded.image.metadata.bayer, BayerPattern::Rggb);
    assert!(loaded.raw_mono.is_some(), "expected raw_mono mosaic preserved for Step 1");

    let top = loaded.image.sample_pixel(64, 24).unwrap();
    let bot = loaded.image.sample_pixel(64, 70).unwrap();
    assert!(top[0] > top[2] + 0.35, "expected red-dominant top patch, got {top:?}");
    assert!(bot[2] > bot[0] + 0.35, "expected blue-dominant bottom patch, got {bot:?}");

    run_full_dag_and_assert_finite(loaded.image);
}

#[test]
fn xisf_float32_and_zlib_sh_through_dag() {
    let neb = generate_sample_target(SampleTarget::OrionM42, 160, 110);
    let f32_bytes = encode_xisf_f32(&neb);
    let loaded = load_image_from_bytes("m42_master.xisf", &f32_bytes).unwrap();
    assert_eq!((loaded.image.width, loaded.image.height), (160, 110));
    run_full_dag_and_assert_finite(loaded.image);

    // Also run a zlib+sh uint16 RGB XISF through DAG.
    let (w, h) = (96_usize, 64_usize);
    let mut raw = Vec::with_capacity(w * h * 3 * 2);
    for c in 0..3 {
        let plane = match c {
            0 => &neb.r,
            1 => &neb.g,
            _ => &neb.b,
        };
        for y in 0..h {
            for x in 0..w {
                let v = (plane[y * 160 + x].clamp(0.0, 1.0) * 65535.0).round() as u16;
                raw.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    let items = raw.len() / 2;
    let mut shuffled = vec![0_u8; raw.len()];
    for i in 0..items {
        for b in 0..2 {
            shuffled[b * items + i] = raw[i * 2 + b];
        }
    }
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(&shuffled).unwrap();
    let comp = enc.finish().unwrap();

    let xml = format!(
        "<xisf version=\"1.0\"><Image geometry=\"{w}:{h}:3\" sampleFormat=\"UInt16\" \
         colorSpace=\"RGB\" location=\"attachment:512:{}\" compression=\"zlib+sh:{}:2\"></Image></xisf>",
        comp.len(),
        raw.len()
    );
    let mut xisf_zlib = b"XISF0100".to_vec();
    xisf_zlib.extend_from_slice(&(xml.len() as u32).to_le_bytes());
    xisf_zlib.extend_from_slice(&[0_u8; 4]);
    xisf_zlib.extend_from_slice(xml.as_bytes());
    xisf_zlib.resize(512, 0);
    xisf_zlib.extend_from_slice(&comp);

    let loaded_zlib = load_image_from_bytes("sub_zlib.xisf", &xisf_zlib).unwrap();
    assert_eq!((loaded_zlib.image.width, loaded_zlib.image.height), (w as u32, h as u32));
    run_full_dag_and_assert_finite(loaded_zlib.image);
}

#[test]
fn gzipped_fits_roundtrip_matches_uncompressed() {
    let neb = generate_sample_target(SampleTarget::RhoOphiuchi, 96, 64);
    let fits_bytes = encode_fits_u16(&neb);
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(&fits_bytes).unwrap();
    let gz_bytes = enc.finish().unwrap();

    let uncomp = load_image_from_bytes("jwst_cutout.fits", &fits_bytes).unwrap();
    let gz = load_image_from_bytes("jwst_cutout.fits.gz", &gz_bytes).unwrap();
    assert_eq!(uncomp.image.r, gz.image.r);
    assert_eq!(uncomp.image.g, gz.image.g);
    assert_eq!(uncomp.image.b, gz.image.b);
    assert_eq!(gz.image.metadata.name, "jwst_cutout.fits.gz");
    run_full_dag_and_assert_finite(gz.image);
}

#[test]
fn jpeg_nonlinear_srgb_load_through_dag() {
    let neb = generate_sample_target(SampleTarget::AndromedaM31, 160, 110);
    let jpg_bytes = encode_jpeg_u8(&neb, 92).unwrap();
    let loaded = load_image_from_bytes("night_sky.jpg", &jpg_bytes).unwrap();
    assert_eq!(loaded.image.color_space, ColorSpace::NonLinear);
    assert_eq!((loaded.image.width, loaded.image.height), (160, 110));
    run_full_dag_and_assert_finite(loaded.image);
}
