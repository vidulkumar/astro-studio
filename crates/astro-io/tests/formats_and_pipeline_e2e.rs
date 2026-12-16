//! Comprehensive multi-format decoding (`IncrementalDecodeJob` + `load_image_from_bytes`),
//! DNG container variants, zero-panic corrupt handling, and full-pipeline DAG edits.

use std::io::Write;

use astro_core::{ColorSpace, DagPipelineCache, PipelineParams, PipelineStep, generate_synthetic_nebula};
use astro_io::{
    DecodeStepOutcome, IncrementalDecodeJob, encode_fits_u16, encode_jpeg_u8, encode_png_u16,
    encode_tiff_u16, encode_xisf_f32, load_image_from_bytes,
};
use flate2::Compression;
use flate2::write::{GzEncoder, ZlibEncoder};

// ============================================================================
// Synthetic DNG Builders (pure Rust helpers for exhaustive format coverage)
// ============================================================================

struct IfdField {
    tag: u16,
    ty: u16,
    count: u32,
    bytes: Vec<u8>,
}

impl IfdField {
    fn short(tag: u16, v: u16) -> Self {
        Self { tag, ty: 3, count: 1, bytes: v.to_le_bytes().to_vec() }
    }
    fn shorts(tag: u16, vals: &[u16]) -> Self {
        let mut bytes = Vec::with_capacity(vals.len() * 2);
        for &v in vals {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        Self { tag, ty: 3, count: vals.len() as u32, bytes }
    }
    fn long(tag: u16, v: u32) -> Self {
        Self { tag, ty: 4, count: 1, bytes: v.to_le_bytes().to_vec() }
    }
    fn longs(tag: u16, vals: &[u32]) -> Self {
        let mut bytes = Vec::with_capacity(vals.len() * 4);
        for &v in vals {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        Self { tag, ty: 4, count: vals.len() as u32, bytes }
    }
    fn u8s(tag: u16, vals: &[u8]) -> Self {
        Self { tag, ty: 1, count: vals.len() as u32, bytes: vals.to_vec() }
    }
    fn ascii(tag: u16, s: &str) -> Self {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        Self { tag, ty: 2, count: b.len() as u32, bytes: b }
    }
    fn rationals(tag: u16, pairs: &[(u32, u32)]) -> Self {
        let mut bytes = Vec::with_capacity(pairs.len() * 8);
        for &(n, d) in pairs {
            bytes.extend_from_slice(&n.to_le_bytes());
            bytes.extend_from_slice(&d.to_le_bytes());
        }
        Self { tag, ty: 5, count: pairs.len() as u32, bytes }
    }
}

fn write_tiff_with_ifd(fields: &mut [IfdField], payload_blocks: &[Vec<u8>], patch_tag: u16) -> Vec<u8> {
    fields.sort_by_key(|f| f.tag);
    let ifd_off = 8usize;
    let ifd_size = 2 + fields.len() * 12 + 4;
    let mut data_cursor = ifd_off + ifd_size;
    let mut ool_blobs = Vec::new();
    for f in fields.iter() {
        if f.bytes.len() > 4 {
            data_cursor += f.bytes.len() + (f.bytes.len() & 1);
        }
    }

    let mut payload_offs = Vec::with_capacity(payload_blocks.len());
    for blk in payload_blocks {
        payload_offs.push(data_cursor as u32);
        data_cursor += blk.len() + (blk.len() & 1);
    }

    if let Some(target) = fields.iter_mut().find(|f| f.tag == patch_tag) {
        let mut b = Vec::with_capacity(payload_offs.len() * 4);
        for &o in &payload_offs {
            b.extend_from_slice(&o.to_le_bytes());
        }
        target.bytes = b;
    }

    let mut ool_cursor = ifd_off + ifd_size;
    let mut buf = vec![0_u8; data_cursor];
    buf[0..4].copy_from_slice(b"II*\0");
    buf[4..8].copy_from_slice(&(ifd_off as u32).to_le_bytes());
    buf[ifd_off..ifd_off + 2].copy_from_slice(&(fields.len() as u16).to_le_bytes());

    for (idx, f) in fields.iter().enumerate() {
        let eo = ifd_off + 2 + idx * 12;
        buf[eo..eo + 2].copy_from_slice(&f.tag.to_le_bytes());
        buf[eo + 2..eo + 4].copy_from_slice(&f.ty.to_le_bytes());
        buf[eo + 4..eo + 8].copy_from_slice(&f.count.to_le_bytes());
        if f.bytes.len() <= 4 {
            buf[eo + 8..eo + 8 + f.bytes.len()].copy_from_slice(&f.bytes);
        } else {
            buf[eo + 8..eo + 12].copy_from_slice(&(ool_cursor as u32).to_le_bytes());
            ool_blobs.push((ool_cursor, f.bytes.clone()));
            ool_cursor += f.bytes.len() + (f.bytes.len() & 1);
        }
    }
    for (pos, bytes) in ool_blobs {
        buf[pos..pos + bytes.len()].copy_from_slice(&bytes);
    }
    for (blk, &off) in payload_blocks.iter().zip(payload_offs.iter()) {
        let p = off as usize;
        buf[p..p + blk.len()].copy_from_slice(blk);
    }
    buf
}

fn encode_ljpeg_sof3(w: usize, h: usize, cps: usize, precision: u8, samples: &[u16]) -> Vec<u8> {
    // Simple deterministic single-symbol-friendly Huffman encoder covering categories 0..=16.
    // Category k encoded via fixed 5-bit table: wait — standard canonical DHT for lengths [1..=16]:
    // Use 4-bit / 5-bit fixed codes (length 5 for 16 symbols, len 4 for 0..16? Wait: 16 symbols fits 4 bits = 0..15, + len 5 for cat=16!):
    // 15 codes of len 4 (0..14) => 0..=14; 2 codes of len 5 (15, 16) => 30, 31!
    // Check Kraft sum: 15/16 + 2/32 = 1.0 EXACT!
    let mut out = Vec::new();
    out.extend_from_slice(&[0xFF, 0xD8]); // SOI
    // SOF3
    let sof_len = 8 + cps * 3;
    out.extend_from_slice(&[0xFF, 0xC3]);
    out.extend_from_slice(&(sof_len as u16).to_be_bytes());
    out.push(precision);
    out.extend_from_slice(&(h as u16).to_be_bytes());
    out.extend_from_slice(&(w as u16).to_be_bytes());
    out.push(cps as u8);
    for c in 0..cps {
        out.extend_from_slice(&[(c + 1) as u8, 0x11, 0x00]);
    }
    // DHT table 0: 15 symbols at length 4 (0..=14), 2 symbols at length 5 (15, 16) -> 17 total
    out.extend_from_slice(&[0xFF, 0xC4]);
    out.extend_from_slice(&(2 + 1 + 16 + 17_u16).to_be_bytes());
    out.push(0x00); // tc=0, th=0
    let mut bits = [0_u8; 16];
    bits[3] = 15; // length 4
    bits[4] = 2;  // length 5
    out.extend_from_slice(&bits);
    for sym in 0..=16_u8 {
        out.push(sym);
    }
    // SOS (predictor = 1)
    let sos_len = 6 + cps * 2;
    out.extend_from_slice(&[0xFF, 0xDA]);
    out.extend_from_slice(&(sos_len as u16).to_be_bytes());
    out.push(cps as u8);
    for c in 0..cps {
        out.extend_from_slice(&[(c + 1) as u8, 0x00]);
    }
    out.extend_from_slice(&[1, 0, 0]); // predictor=1, Se=0, Pt=0

    // Bitwriter with 0xFF 0x00 stuffing
    let mut bit_buf = 0_u64;
    let mut bit_cnt = 0_u8;
    let push_bits = |val: u32, len: u8, out: &mut Vec<u8>, bb: &mut u64, bc: &mut u8| {
        if len == 0 {
            return;
        }
        *bb = (*bb << len) | u64::from(val & ((1_u32 << len) - 1));
        *bc += len;
        while *bc >= 8 {
            *bc -= 8;
            let byte = ((*bb >> *bc) & 0xFF) as u8;
            out.push(byte);
            if byte == 0xFF {
                out.push(0x00);
            }
        }
    };

    let init_pred = 1_i32 << (precision - 1);
    let stride = w * cps;
    for y in 0..h {
        for x in 0..w {
            for c in 0..cps {
                let pred = if y == 0 && x == 0 {
                    init_pred
                } else if y == 0 {
                    i32::from(samples[(x - 1) * cps + c])
                } else if x == 0 {
                    i32::from(samples[(y - 1) * stride + c])
                } else {
                    i32::from(samples[y * stride + (x - 1) * cps + c])
                };
                let cur = i32::from(samples[y * stride + x * cps + c]);
                let mut diff = cur - pred;
                if precision == 16 {
                    // Wrap cleanly into i16 diff domain [-32768, 32767]
                    diff = ((cur as u16).wrapping_sub(pred as u16) as i16) as i32;
                }
                if diff == 0 {
                    push_bits(0, 4, &mut out, &mut bit_buf, &mut bit_cnt);
                } else if diff == -32768 {
                    push_bits(31, 5, &mut out, &mut bit_buf, &mut bit_cnt);
                } else {
                    let abs = diff.unsigned_abs();
                    let cat = (32 - abs.leading_zeros()) as u8;
                    if cat <= 14 {
                        push_bits(u32::from(cat), 4, &mut out, &mut bit_buf, &mut bit_cnt);
                    } else {
                        push_bits(30, 5, &mut out, &mut bit_buf, &mut bit_cnt);
                    }
                    let extra = if diff > 0 {
                        diff as u32
                    } else {
                        ((1_i32 << cat) - 1 + diff) as u32
                    };
                    push_bits(extra, cat, &mut out, &mut bit_buf, &mut bit_cnt);
                }
            }
        }
    }
    if bit_cnt > 0 {
        let pad = (bit_buf << (8 - bit_cnt)) & 0xFF;
        out.push(pad as u8);
        if pad == 0xFF {
            out.push(0x00);
        }
    }
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

fn pack_msb(samples: &[u16], bps: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity((samples.len() * usize::from(bps)).div_ceil(8));
    let mut bb = 0_u64;
    let mut bc = 0_u8;
    let mask = (1_u64 << bps) - 1;
    for &s in samples {
        bb = (bb << bps) | (u64::from(s) & mask);
        bc += bps;
        while bc >= 8 {
            bc -= 8;
            out.push(((bb >> bc) & 0xFF) as u8);
        }
    }
    if bc > 0 {
        out.push(((bb << (8 - bc)) & 0xFF) as u8);
    }
    out
}

fn expected_rgb_at(x: usize, y: usize, w: usize, h: usize) -> [f32; 3] {
    if y < h / 2 {
        if x < w / 2 {
            [0.65, 0.05, 0.04] // Top-left red nebula
        } else {
            [0.05, 0.50, 0.05] // Top-right OIII teal/green
        }
    } else {
        [0.04, 0.08, 0.70] // Bottom blue reflection
    }
}

fn make_bayer_u16_samples(w: usize, h: usize, max_val: u16, black: u16) -> Vec<u16> {
    let pat = [0, 1, 1, 2]; // RGGB
    let range = f32::from(max_val - black);
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let rgb = expected_rgb_at(x, y, w, h);
            let c = pat[(y & 1) * 2 + (x & 1)];
            out.push(black + (rgb[c] * range).round() as u16);
        }
    }
    out
}

fn step_incremental_to_end(name: &str, bytes: &[u8]) -> (astro_io::LoadedImage, Vec<f32>) {
    let mut job = IncrementalDecodeJob::start(name.to_owned(), bytes.to_vec(), None);
    let mut fractions = Vec::new();
    let mut last = -1.0_f32;
    loop {
        match job.step(1).expect("incremental step should succeed") {
            DecodeStepOutcome::InProgress(p) => {
                assert!(
                    p.fraction >= last - 1e-4 && p.fraction <= 1.0,
                    "{name}: fraction went backwards ({last} -> {})",
                    p.fraction
                );
                last = p.fraction;
                fractions.push(p.fraction);
            }
            DecodeStepOutcome::Finished(loaded) => return (loaded, fractions),
        }
    }
}

fn assert_pipeline_edits_modify_image(name: &str, img: &astro_core::AstroImage) {
    let mut params = PipelineParams::default();
    let mut dag = DagPipelineCache::new(img.clone(), 1);
    dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);
    let initial = dag.image_for_step_with_params(PipelineStep::FinalAdjustment, &params).clone();

    params.background.enabled = true;
    params.color_cal.enabled = true;
    params.ghs.enabled = true;
    params.ghs.stretch_factor = 3.5;
    params.vibrance.enabled = true;
    params.vibrance.vibrance = 0.65;
    params.scnr.enabled = true;
    params.final_adjust.enabled = true;
    params.final_adjust.gamma = 1.25;

    dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);
    let edited = dag.image_for_step_with_params(PipelineStep::FinalAdjustment, &params);

    assert!(edited.r.iter().all(|v| v.is_finite()), "{name}: NaN in edited image");
    let mean_diff: f32 = initial
        .r
        .iter()
        .zip(edited.r.iter())
        .chain(initial.g.iter().zip(edited.g.iter()))
        .chain(initial.b.iter().zip(edited.b.iter()))
        .map(|(a, b)| (a - b).abs())
        .sum::<f32>()
        / (initial.pixel_count() * 3) as f32;
    assert!(
        mean_diff > 0.003,
        "{name}: pipeline edits had negligible effect (mean_diff={mean_diff})"
    );
}

#[test]
fn dng_uncompressed_multistrip_and_packed_10_12bit_roundtrip() {
    let (w, h) = (96usize, 64usize);

    // 1. Multi-strip 16-bit uncompressed CFA DNG
    let samples16 = make_bayer_u16_samples(w, h, 65535, 256);
    let rps = 16usize;
    let strips16: Vec<Vec<u8>> = samples16
        .chunks(w * rps)
        .map(|chunk| chunk.iter().flat_map(|v| v.to_le_bytes()).collect())
        .collect();
    let counts16: Vec<u32> = strips16.iter().map(|s| s.len() as u32).collect();
    let dng16 = write_tiff_with_ifd(
        &mut [
            IfdField::long(256, w as u32),
            IfdField::long(257, h as u32),
            IfdField::short(258, 16),
            IfdField::short(259, 1),
            IfdField::short(262, 32803),
            IfdField::ascii(271, "Astro Studio"),
            IfdField::ascii(272, "MultiStrip-16"),
            IfdField::longs(273, &[0; 4]),
            IfdField::short(277, 1),
            IfdField::long(278, rps as u32),
            IfdField::longs(279, &counts16),
            IfdField::shorts(33421, &[2, 2]),
            IfdField::u8s(33422, &[0, 1, 1, 2]),
            IfdField::u8s(50706, &[1, 4, 0, 0]),
            IfdField::short(50714, 256),
            IfdField::long(50717, 65535),
            IfdField::rationals(
                50728,
                &[(1_000_000, 1_000_000), (1_000_000, 1_000_000), (1_000_000, 1_000_000)],
            ),
        ],
        &strips16,
        273,
    );
    let (loaded16, prog16) = step_incremental_to_end("multistrip_16.dng", &dng16);
    assert!(prog16.len() >= 3, "expected incremental multi-strip progress, got {prog16:?}");
    let p_red = loaded16.image.sample_pixel(20, 12).unwrap();
    let p_blue = loaded16.image.sample_pixel(48, 48).unwrap();
    assert!(p_red[0] > p_red[2] + 0.3, "16-bit DNG top-left not red: {p_red:?}");
    assert!(p_blue[2] > p_blue[0] + 0.3, "16-bit DNG bottom not blue: {p_blue:?}");
    assert_pipeline_edits_modify_image("multistrip_16.dng", &loaded16.image);

    // 2. 10-bit & 12-bit packed MSB uncompressed CFA DNG
    for bps in [10_u8, 12_u8] {
        let max_v = (1_u16 << bps) - 1;
        let samples = make_bayer_u16_samples(w, h, max_v, 32);
        let strip: Vec<u8> = samples.chunks(w).flat_map(|row| pack_msb(row, bps)).collect();
        let dng_packed = write_tiff_with_ifd(
            &mut [
                IfdField::long(256, w as u32),
                IfdField::long(257, h as u32),
                IfdField::short(258, u16::from(bps)),
                IfdField::short(259, 1),
                IfdField::short(262, 32803),
                IfdField::long(273, 0),
                IfdField::short(277, 1),
                IfdField::long(278, h as u32),
                IfdField::long(279, strip.len() as u32),
                IfdField::shorts(33421, &[2, 2]),
                IfdField::u8s(33422, &[0, 1, 1, 2]),
                IfdField::u8s(50706, &[1, 4, 0, 0]),
                IfdField::short(50714, 32),
                IfdField::long(50717, u32::from(max_v)),
            ],
            &[strip],
            273,
        );
        let loaded = load_image_from_bytes(&format!("packed_{bps}bit.dng"), &dng_packed).unwrap();
        let tl = loaded.image.sample_pixel(20, 12).unwrap();
        let bot = loaded.image.sample_pixel(48, 48).unwrap();
        assert!(tl[0] > tl[2] + 0.3, "{bps}-bit packed DNG top-left not red: {tl:?}");
        assert!(bot[2] > bot[0] + 0.3, "{bps}-bit packed DNG bottom not blue: {bot:?}");
    }
}

#[test]
fn dng_lossless_jpeg_tiled_subifd_10bit_12bit_and_3ch_proraw_roundtrip() {
    // 1. Tiled 12-bit LJPEG CFA split-Bayer (cps=2) inside a SubIFD with ActiveArea crop & edge padding
    let (w, h) = (96usize, 64usize);
    let tw = 48usize;
    let th = 40usize; // forces 2x2 tiles with bottom edge padding (80 > 64)
    let samples12 = make_bayer_u16_samples(w, h, 4095, 128);
    let mut tiles = Vec::new();
    for ty in 0..2 {
        for tx in 0..2 {
            let mut tile = vec![128_u16; tw * th];
            for y in 0..th {
                let gy = ty * th + y;
                if gy >= h {
                    continue;
                }
                for x in 0..tw {
                    let gx = tx * tw + x;
                    if gx < w {
                        tile[y * tw + x] = samples12[gy * w + gx];
                    }
                }
            }
            tiles.push(encode_ljpeg_sof3(tw / 2, th, 2, 12, &tile));
        }
    }
    let tile_counts: Vec<u32> = tiles.iter().map(|t| t.len() as u32).collect();
    let sub_dng = write_tiff_with_ifd(
        &mut [
            IfdField::long(254, 0),
            IfdField::long(256, w as u32),
            IfdField::long(257, h as u32),
            IfdField::short(258, 12),
            IfdField::short(259, 7),
            IfdField::short(262, 32803),
            IfdField::short(277, 1),
            IfdField::long(322, tw as u32),
            IfdField::long(323, th as u32),
            IfdField::longs(324, &[0; 4]),
            IfdField::longs(325, &tile_counts),
            IfdField::shorts(33421, &[2, 2]),
            IfdField::u8s(33422, &[0, 1, 1, 2]),
            IfdField::u8s(50706, &[1, 4, 0, 0]),
            IfdField::short(50714, 128),
            IfdField::long(50717, 4095),
            // ActiveArea = [top=2, left=2, bottom=62, right=94]
            IfdField::longs(50829, &[2, 2, (h - 2) as u32, (w - 2) as u32]),
        ],
        &tiles,
        324,
    );
    // Also test direct 10-bit SOF3 Android DNG & SubIFD wrapping
    let (loaded12, prog12) = step_incremental_to_end("subifd_tiled_12bit.dng", &sub_dng);
    assert!(prog12.len() >= 4, "expected per-tile progress notifications, got {}", prog12.len());
    assert_eq!((loaded12.image.width, loaded12.image.height), ((w - 4) as u32, (h - 4) as u32));
    assert!(loaded12.image.sample_pixel(16, 10).unwrap()[0] > 0.45);
    assert!(loaded12.image.sample_pixel(70, 10).unwrap()[1] > 0.35);
    assert!(loaded12.image.sample_pixel(45, 45).unwrap()[2] > 0.45);
    assert_pipeline_edits_modify_image("subifd_tiled_12bit.dng", &loaded12.image);

    // 2. 10-bit SOF3 LJPEG (requires precision=10 support — rawloader 0.37 panics or rejects this)
    let samples10 = make_bayer_u16_samples(64, 48, 1023, 64);
    let stream10 = encode_ljpeg_sof3(64, 48, 1, 10, &samples10);
    let dng10 = write_tiff_with_ifd(
        &mut [
            IfdField::long(256, 64),
            IfdField::long(257, 48),
            IfdField::short(258, 10),
            IfdField::short(259, 7),
            IfdField::short(262, 32803),
            IfdField::long(273, 0),
            IfdField::short(277, 1),
            IfdField::long(278, 48),
            IfdField::long(279, stream10.len() as u32),
            IfdField::shorts(33421, &[2, 2]),
            IfdField::u8s(33422, &[0, 1, 1, 2]),
            IfdField::u8s(50706, &[1, 4, 0, 0]),
            IfdField::short(50714, 64),
            IfdField::long(50717, 1023),
        ],
        &[stream10],
        273,
    );
    let loaded10 = load_image_from_bytes("phone_10bit_ljpeg.dng", &dng10).unwrap();
    assert!(loaded10.image.sample_pixel(12, 8).unwrap()[0] > 0.45);
    assert!(loaded10.image.sample_pixel(32, 36).unwrap()[2] > 0.45);

    // 3. 3-channel Linear DNG (Apple ProRAW style: Photometric=34892, SamplesPerPixel=3, SOF3 cps=3)
    let mut rgb16 = Vec::with_capacity(64 * 48 * 3);
    for y in 0..48 {
        for x in 0..64 {
            let [r, g, b] = expected_rgb_at(x, y, 64, 48);
            rgb16.push((r * 65535.0).round() as u16);
            rgb16.push((g * 65535.0).round() as u16);
            rgb16.push((b * 65535.0).round() as u16);
        }
    }
    let proraw_ljpeg = encode_ljpeg_sof3(64, 48, 3, 16, &rgb16);
    let proraw_dng = write_tiff_with_ifd(
        &mut [
            IfdField::long(256, 64),
            IfdField::long(257, 48),
            IfdField::shorts(258, &[16, 16, 16]),
            IfdField::short(259, 7),
            IfdField::short(262, 34892),
            IfdField::long(273, 0),
            IfdField::short(277, 3),
            IfdField::long(278, 48),
            IfdField::long(279, proraw_ljpeg.len() as u32),
            IfdField::u8s(50706, &[1, 6, 0, 0]),
            IfdField::long(50717, 65535),
        ],
        &[proraw_ljpeg],
        273,
    );
    let loaded_pro = load_image_from_bytes("apple_proraw_like.dng", &proraw_dng).unwrap();
    assert_eq!(loaded_pro.image.color_space, ColorSpace::Linear);
    assert!(loaded_pro.image.sample_pixel(12, 8).unwrap()[0] > 0.55);
    assert!(loaded_pro.image.sample_pixel(48, 8).unwrap()[1] > 0.40);
    assert!(loaded_pro.image.sample_pixel(32, 36).unwrap()[2] > 0.55);
}

#[test]
fn dng_deflate_predictor3_float32_lossy_jpeg_jxl_fallback_and_corrupt_are_safe() {
    let (w, h) = (64usize, 48usize);

    // 1. Deflate (8) + Predictor=3 IEEE Float32 Linear DNG (Lightroom HDR Enhance style)
    let row_bytes = w * 3 * 4;
    let spp = w * 3;
    let mut raw_pred3 = vec![0_u8; row_bytes * h];
    for y in 0..h {
        let row = &mut raw_pred3[y * row_bytes..(y + 1) * row_bytes];
        // Write shuffled BE bytes per plane first
        for x in 0..w {
            let rgb = expected_rgb_at(x, y, w, h);
            for (c, &val) in rgb.iter().enumerate() {
                let s = x * 3 + c;
                let be = val.to_be_bytes();
                row[s] = be[0];
                row[spp + s] = be[1];
                row[2 * spp + s] = be[2];
                row[3 * spp + s] = be[3];
            }
        }
        // Apply forward Predictor=3 byte delta right-to-left with stride cpp=3
        for i in (3..row_bytes).rev() {
            row[i] = row[i].wrapping_sub(row[i - 3]);
        }
    }
    let mut zenc = ZlibEncoder::new(Vec::new(), Compression::default());
    zenc.write_all(&raw_pred3).unwrap();
    let deflated = zenc.finish().unwrap();

    let deflate_dng = write_tiff_with_ifd(
        &mut [
            IfdField::long(256, w as u32),
            IfdField::long(257, h as u32),
            IfdField::shorts(258, &[32, 32, 32]),
            IfdField::short(259, 8),
            IfdField::short(262, 34892),
            IfdField::long(273, 0),
            IfdField::short(277, 3),
            IfdField::long(278, h as u32),
            IfdField::long(279, deflated.len() as u32),
            IfdField::short(317, 3), // Floating point predictor!
            IfdField::shorts(339, &[3, 3, 3]), // Float
            IfdField::u8s(50706, &[1, 6, 0, 0]),
            IfdField::long(50717, 1),
        ],
        &[deflated],
        273,
    );
    let loaded_f32 = load_image_from_bytes("lightroom_hdr_float.dng", &deflate_dng).unwrap();
    let tl = loaded_f32.image.sample_pixel(12, 8).unwrap();
    assert!((tl[0] - 0.65).abs() < 1e-4, "float Predictor=3 failed: {tl:?}");
    assert_pipeline_edits_modify_image("lightroom_hdr_float.dng", &loaded_f32.image);

    // 2. Lossy JPEG DNG (Compression=34892) with WhiteLevel=65535 must still be bright (`pre_normalized`)
    let mut src_rgb = astro_core::AstroImage::new_zeros(w as u32, h as u32, ColorSpace::Linear).unwrap();
    for y in 0..h {
        for x in 0..w {
            let [r, g, b] = expected_rgb_at(x, y, w, h);
            let i = y * w + x;
            src_rgb.r[i] = r;
            src_rgb.g[i] = g;
            src_rgb.b[i] = b;
        }
    }
    let jpeg_tile = encode_jpeg_u8(&src_rgb, 95).unwrap();
    let lossy_dng = write_tiff_with_ifd(
        &mut [
            IfdField::long(256, w as u32),
            IfdField::long(257, h as u32),
            IfdField::shorts(258, &[8, 8, 8]),
            IfdField::short(259, 34892),
            IfdField::short(262, 34892),
            IfdField::long(273, 0),
            IfdField::short(277, 3),
            IfdField::long(278, h as u32),
            IfdField::long(279, jpeg_tile.len() as u32),
            IfdField::u8s(50706, &[1, 4, 0, 0]),
            IfdField::long(50717, 65535),
        ],
        std::slice::from_ref(&jpeg_tile),
        273,
    );
    let loaded_lossy = load_image_from_bytes("lossy_lightroom.dng", &lossy_dng).unwrap();
    assert!(
        loaded_lossy.image.sample_pixel(12, 8).unwrap()[0] > 0.45,
        "Lossy JPEG DNG should not divide normalized [0,1] samples by 65535"
    );

    // 3. JPEG-XL (52546) without preview returns clear actionable Err instead of panicking
    let jxl_no_prev = write_tiff_with_ifd(
        &mut [
            IfdField::long(256, 32),
            IfdField::long(257, 32),
            IfdField::short(259, 52546),
            IfdField::short(262, 32803),
            IfdField::long(273, 0),
            IfdField::long(279, 4),
            IfdField::u8s(50706, &[1, 7, 0, 0]),
        ],
        &[vec![0_u8; 4]],
        273,
    );
    let err = load_image_from_bytes("jxl_raw.dng", &jxl_no_prev).unwrap_err().to_string();
    assert!(err.contains("JPEG-XL") || err.contains("52546"), "unexpected JXL error: {err}");

    // 3b. JPEG-XL (52546) WITH embedded JPEG preview IFD falls back cleanly to preview pixels
    let mut ifd0 = [
        IfdField::long(254, 1), // Reduced-res preview
        IfdField::long(256, w as u32),
        IfdField::long(257, h as u32),
        IfdField::short(259, 6),
        IfdField::long(513, 0),
        IfdField::long(514, jpeg_tile.len() as u32),
    ];
    let mut ifd1 = [
        IfdField::long(254, 0),
        IfdField::long(256, w as u32),
        IfdField::long(257, h as u32),
        IfdField::short(259, 52546),
        IfdField::short(262, 32803),
        IfdField::long(273, 0),
        IfdField::long(279, 4),
        IfdField::u8s(50706, &[1, 7, 0, 0]),
    ];
    ifd0.sort_by_key(|f| f.tag);
    ifd1.sort_by_key(|f| f.tag);
    let ifd0_off = 8usize;
    let ifd0_size = 2 + ifd0.len() * 12 + 4;
    let preview_off = ifd0_off + ifd0_size;
    let ifd1_off = preview_off + jpeg_tile.len() + (jpeg_tile.len() & 1);
    let ifd1_size = 2 + ifd1.len() * 12 + 4;
    let dummy_off = ifd1_off + ifd1_size;
    let mut jxl_prev_buf = vec![0_u8; dummy_off + 4];
    jxl_prev_buf[0..4].copy_from_slice(b"II*\0");
    jxl_prev_buf[4..8].copy_from_slice(&(ifd0_off as u32).to_le_bytes());
    let write_inline_ifd = |buf: &mut [u8], base: usize, entries: &[IfdField], next: u32| {
        buf[base..base + 2].copy_from_slice(&(entries.len() as u16).to_le_bytes());
        for (i, f) in entries.iter().enumerate() {
            let eo = base + 2 + i * 12;
            buf[eo..eo + 2].copy_from_slice(&f.tag.to_le_bytes());
            buf[eo + 2..eo + 4].copy_from_slice(&f.ty.to_le_bytes());
            buf[eo + 4..eo + 8].copy_from_slice(&f.count.to_le_bytes());
            buf[eo + 8..eo + 8 + f.bytes.len().min(4)].copy_from_slice(&f.bytes[..f.bytes.len().min(4)]);
        }
        let next_pos = base + 2 + entries.len() * 12;
        buf[next_pos..next_pos + 4].copy_from_slice(&next.to_le_bytes());
    };
    if let Some(f) = ifd0.iter_mut().find(|f| f.tag == 513) {
        f.bytes = (preview_off as u32).to_le_bytes().to_vec();
    }
    if let Some(f) = ifd1.iter_mut().find(|f| f.tag == 273) {
        f.bytes = (dummy_off as u32).to_le_bytes().to_vec();
    }
    write_inline_ifd(&mut jxl_prev_buf, ifd0_off, &ifd0, ifd1_off as u32);
    jxl_prev_buf[preview_off..preview_off + jpeg_tile.len()].copy_from_slice(&jpeg_tile);
    write_inline_ifd(&mut jxl_prev_buf, ifd1_off, &ifd1, 0);
    let loaded_jxl_prev = load_image_from_bytes("jxl_with_preview.dng", &jxl_prev_buf).unwrap();
    assert_eq!((loaded_jxl_prev.image.width, loaded_jxl_prev.image.height), (w as u32, h as u32));
    let jxl_px = loaded_jxl_prev.image.sample_pixel(12, 8).unwrap();
    assert!(
        jxl_px[0] > 0.30 && jxl_px[0] > jxl_px[1] + 0.25,
        "expected JXL preview fallback red pixel (linear sRGB), got {jxl_px:?}"
    );
    assert_pipeline_edits_modify_image("jxl_with_preview.dng", &loaded_jxl_prev.image);

    // 4. Corrupt / truncated / cyclic IFD DNG returns clean Err without panicking
    let mut cyclic = vec![0_u8; 64];
    cyclic[0..4].copy_from_slice(b"II*\0");
    cyclic[4..8].copy_from_slice(&8_u32.to_le_bytes());
    cyclic[8..10].copy_from_slice(&1_u16.to_le_bytes());
    cyclic[22..26].copy_from_slice(&8_u32.to_le_bytes()); // NextIFD points to self!
    assert!(load_image_from_bytes("cyclic_bad.dng", &cyclic).is_err());
    assert!(load_image_from_bytes("empty_bad.dng", &[0x49, 0x49, 0x2A, 0x00]).is_err());
}

#[test]
fn non_dng_formats_decode_incrementally_and_edit_through_dag() {
    let synth = generate_synthetic_nebula(96, 64);

    let fits = encode_fits_u16(&synth);
    let mut gz_enc = GzEncoder::new(Vec::new(), Compression::default());
    gz_enc.write_all(&fits).unwrap();
    let fits_gz = gz_enc.finish().unwrap();
    let xisf = encode_xisf_f32(&synth);
    let tiff = encode_tiff_u16(&synth).unwrap();
    let png = encode_png_u16(&synth).unwrap();
    let jpg = encode_jpeg_u8(&synth, 92).unwrap();

    for (name, bytes) in [
        ("m42.fits", fits),
        ("m42.fits.gz", fits_gz),
        ("m42.xisf", xisf),
        ("m42.tiff", tiff),
        ("m42.png", png),
        ("m42.jpg", jpg),
    ] {
        let (loaded, _prog) = step_incremental_to_end(name, &bytes);
        assert_eq!(loaded.image.metadata.name, name);
        assert_eq!((loaded.image.width, loaded.image.height), (96, 64), "{name}");
        assert_pipeline_edits_modify_image(name, &loaded.image);
    }
}

#[test]
fn pixel_limit_enforced_across_all_image_formats_before_decoding() {
    let synth = generate_synthetic_nebula(96, 64); // 6,144 pixels
    let fits = encode_fits_u16(&synth);
    let mut gz_enc = GzEncoder::new(Vec::new(), Compression::default());
    gz_enc.write_all(&fits).unwrap();
    let fits_gz = gz_enc.finish().unwrap();
    let xisf = encode_xisf_f32(&synth);
    let tiff = encode_tiff_u16(&synth).unwrap();
    let png = encode_png_u16(&synth).unwrap();
    let jpg = encode_jpeg_u8(&synth, 92).unwrap();

    for (name, bytes) in [
        ("cap.fits", fits),
        ("cap.fits.gz", fits_gz),
        ("cap.xisf", xisf),
        ("cap.tiff", tiff),
        ("cap.png", png),
        ("cap.jpg", jpg),
    ] {
        let ok = astro_io::load_image_from_bytes_with_limit(name, &bytes, Some(6_144));
        assert!(ok.is_ok(), "{name} should succeed at exact 6,144-pixel limit: {:?}", ok.err());
        let err = astro_io::load_image_from_bytes_with_limit(name, &bytes, Some(4_096))
            .unwrap_err()
            .to_string();
        assert!(
            err.to_lowercase().contains("limit") || err.to_lowercase().contains("pixel") || err.to_lowercase().contains("large"),
            "{name} pixel-cap error should mention size/pixel limit, got: {err}"
        );
    }
}

#[test]
fn dng_subifd_tag330_extracts_full_resolution_bayer_subifd() {
    // IFD0 = 12x8 thumbnail, Tag 330 SubIFDs -> 48x32 uncompressed 16-bit RGGB raw SubIFD.
    let tw = 12usize;
    let th = 8usize;
    let rw = 48usize;
    let rh = 32usize;

    let thumb_bytes = vec![64u8; tw * th * 3];
    let mut raw_bytes = Vec::with_capacity(rw * rh * 2);
    for y in 0..rh {
        for x in 0..rw {
            let is_star = ((x as isize - 24).abs() <= 2) && ((y as isize - 16).abs() <= 2);
            let dn: u16 = if is_star {
                32_000
            } else if x % 2 == 0 && y % 2 == 0 {
                3_000 // R elevated slightly
            } else {
                2_000
            };
            raw_bytes.extend_from_slice(&dn.to_le_bytes());
        }
    }

    let write_inline_ifd = |buf: &mut [u8], base: usize, entries: &[IfdField], next: u32| {
        buf[base..base + 2].copy_from_slice(&(entries.len() as u16).to_le_bytes());
        for (i, f) in entries.iter().enumerate() {
            let eo = base + 2 + i * 12;
            buf[eo..eo + 2].copy_from_slice(&f.tag.to_le_bytes());
            buf[eo + 2..eo + 4].copy_from_slice(&f.ty.to_le_bytes());
            buf[eo + 4..eo + 8].copy_from_slice(&f.count.to_le_bytes());
            buf[eo + 8..eo + 8 + f.bytes.len().min(4)]
                .copy_from_slice(&f.bytes[..f.bytes.len().min(4)]);
        }
        let next_pos = base + 2 + entries.len() * 12;
        buf[next_pos..next_pos + 4].copy_from_slice(&next.to_le_bytes());
    };

    let mut ifd0 = [
        IfdField::long(254, 1), // Reduced-resolution preview
        IfdField::long(256, tw as u32),
        IfdField::long(257, th as u32),
        IfdField::short(258, 8),
        IfdField::short(259, 1),
        IfdField::short(262, 2),
        IfdField::long(273, 0),
        IfdField::short(277, 3),
        IfdField::long(279, thumb_bytes.len() as u32),
        IfdField::long(330, 0), // SubIFDs offset
        IfdField::u8s(50706, &[1, 4, 0, 0]),
    ];
    let mut sub_ifd = [
        IfdField::long(254, 0), // Full-resolution primary image
        IfdField::long(256, rw as u32),
        IfdField::long(257, rh as u32),
        IfdField::short(258, 16),
        IfdField::short(259, 1),
        IfdField::short(262, 32803), // CFA
        IfdField::long(273, 0),
        IfdField::short(277, 1),
        IfdField::long(279, raw_bytes.len() as u32),
        IfdField::shorts(33421, &[2, 2]),
        IfdField::u8s(33422, &[0, 1, 1, 2]), // RGGB
        IfdField::long(50717, 65535),
    ];
    ifd0.sort_by_key(|f| f.tag);
    sub_ifd.sort_by_key(|f| f.tag);

    let ifd0_off = 8usize;
    let ifd0_size = 2 + ifd0.len() * 12 + 4;
    let thumb_off = ifd0_off + ifd0_size;
    let sub_ifd_off = thumb_off + thumb_bytes.len();
    let sub_ifd_size = 2 + sub_ifd.len() * 12 + 4;
    let raw_off = sub_ifd_off + sub_ifd_size;
    let mut dng_buf = vec![0_u8; raw_off + raw_bytes.len()];
    dng_buf[0..4].copy_from_slice(b"II*\0");
    dng_buf[4..8].copy_from_slice(&(ifd0_off as u32).to_le_bytes());

    if let Some(f) = ifd0.iter_mut().find(|f| f.tag == 273) {
        f.bytes = (thumb_off as u32).to_le_bytes().to_vec();
    }
    if let Some(f) = ifd0.iter_mut().find(|f| f.tag == 330) {
        f.bytes = (sub_ifd_off as u32).to_le_bytes().to_vec();
    }
    if let Some(f) = sub_ifd.iter_mut().find(|f| f.tag == 273) {
        f.bytes = (raw_off as u32).to_le_bytes().to_vec();
    }

    write_inline_ifd(&mut dng_buf, ifd0_off, &ifd0, 0);
    dng_buf[thumb_off..thumb_off + thumb_bytes.len()].copy_from_slice(&thumb_bytes);
    write_inline_ifd(&mut dng_buf, sub_ifd_off, &sub_ifd, 0);
    dng_buf[raw_off..raw_off + raw_bytes.len()].copy_from_slice(&raw_bytes);

    let loaded = load_image_from_bytes("subifd_raw.dng", &dng_buf).unwrap();
    assert_eq!(
        (loaded.image.width, loaded.image.height),
        (rw as u32, rh as u32),
        "DNG loader must extract full-resolution SubIFD rather than 12x8 IFD0 thumbnail"
    );
    let center = loaded.image.sample_pixel(24, 16).unwrap();
    let corner = loaded.image.sample_pixel(4, 4).unwrap();
    assert!(
        center[0] > corner[0] + 0.30,
        "SubIFD center star should decode brightly: center={center:?}, corner={corner:?}"
    );
    let capped = astro_io::load_image_from_bytes_with_limit("subifd_raw.dng", &dng_buf, Some(1000)).unwrap();
    assert_eq!(
        (capped.image.width, capped.image.height),
        ((rw / 2) as u32, (rh / 2) as u32),
        "CFA DNG over pixel cap must switch to 2x2 superpixel mode"
    );
}
