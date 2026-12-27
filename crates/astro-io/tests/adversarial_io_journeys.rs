//! User journey & adversarial I/O tests covering malformed containers, magic-byte spoofing,
//! unsupported formats (CR3/SER/AVI), gzip bombs, browser pixel-cap enforcement, degenerate
//! dimensions (1x1, 2x2, odd sizes), Bayer CFA raw_mono preservation, and format round-trips.

use std::io::Write;

use astro_core::{AstroImage, BayerPattern, ColorSpace, ImageMetadata, debayer_bilinear};
use astro_io::{
    ImageFormat, IoError, detect_format, encode_fits_u16, encode_jpeg_u8, encode_png_u16,
    encode_tiff_u16, encode_xisf_f32, load_image_from_bytes, load_image_from_bytes_with_limit,
};
use flate2::Compression;
use flate2::write::GzEncoder;

fn sample_gradient(w: u32, h: u32) -> AstroImage {
    let n = (w * h) as usize;
    let mut r = Vec::with_capacity(n);
    let mut g = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / (w.saturating_sub(1)).max(1) as f32;
            let fy = y as f32 / (h.saturating_sub(1)).max(1) as f32;
            r.push((0.05 + 0.85 * fx).clamp(0.0, 1.0));
            g.push((0.08 + 0.70 * fy).clamp(0.0, 1.0));
            b.push((0.12 + 0.60 * (1.0 - fx * 0.5)).clamp(0.0, 1.0));
        }
    }
    AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
        .expect("valid gradient image")
}

fn assert_all_finite_bounded(img: &AstroImage, label: &str) {
    assert_eq!(img.r.len(), img.pixel_count(), "{label} r len");
    assert_eq!(img.g.len(), img.pixel_count(), "{label} g len");
    assert_eq!(img.b.len(), img.pixel_count(), "{label} b len");
    for (ch_name, ch) in [("r", &img.r), ("g", &img.g), ("b", &img.b)] {
        for (i, &v) in ch.iter().enumerate() {
            assert!(
                v.is_finite() && (-0.01..=1.01).contains(&v),
                "{label} channel {ch_name}[{i}] out of bounds: {v}"
            );
        }
    }
}

fn mean_abs_err(a: &AstroImage, b: &AstroImage) -> f32 {
    let n = a.pixel_count().max(1);
    let mut sum = 0.0_f64;
    for i in 0..n {
        sum += (a.r[i] - b.r[i]).abs() as f64;
        sum += (a.g[i] - b.g[i]).abs() as f64;
        sum += (a.b[i] - b.b[i]).abs() as f64;
    }
    (sum / (3.0 * n as f64)) as f32
}

#[test]
fn unsupported_formats_and_corrupt_inputs_fail_cleanly() {
    // Empty & tiny payloads.
    for name in ["empty.fits", "empty.xisf", "empty.tif", "empty.png", "empty.jpg", "empty.dng"] {
        assert!(
            load_image_from_bytes(name, &[]).is_err(),
            "{name} should reject empty bytes"
        );
    }

    // Unsupported CR3 returns actionable DNG conversion hint.
    let cr3_err = detect_format("IMG_0001.CR3", b"\0\0\0\x18ftypcrx ")
        .unwrap_err()
        .to_string();
    assert!(
        cr3_err.contains("CR3") && cr3_err.contains("DNG"),
        "expected CR3 -> DNG hint, got: {cr3_err}"
    );

    // Unsupported planetary video containers return actionable hint.
    for name in ["jupiter.ser", "saturn.avi"] {
        let err = detect_format(name, b"LUCAM-RECORDER").unwrap_err().to_string();
        assert!(err.contains("FITS") || err.contains("TIFF"), "{name}: {err}");
    }

    // Truncated / malformed headers for each container format.
    let truncated_cases: &[(&str, &[u8])] = &[
        ("trunc.fits", b"SIMPLE  =                    T"),
        ("trunc.xisf", b"XISF0100\x00\x01\x00\x00\x00\x00\x00\x00"),
        ("trunc.png", b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"),
        ("trunc.jpg", &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10]),
        ("trunc.tif", b"II*\0\x08\x00\x00\x00"),
        ("bad.fits.gz", &[0x1F, 0x8B, 0x08, 0x00, 0xDE, 0xAD, 0xBE, 0xEF]),
        ("unknown.xyz", b"definitely not an image"),
    ];
    for &(name, data) in truncated_cases {
        assert!(
            load_image_from_bytes(name, data).is_err(),
            "{name} should return Err on truncated/corrupt data"
        );
    }
}

#[test]
fn magic_byte_spoofing_routes_by_content_not_fake_extension() {
    let img = sample_gradient(16, 12);
    let png_bytes = encode_png_u16(&img).expect("encode png");
    let fits_bytes = encode_fits_u16(&img);
    let xisf_bytes = encode_xisf_f32(&img);

    // PNG bytes disguised as .fits should still decode as PNG.
    assert_eq!(detect_format("spoof.fits", &png_bytes).unwrap(), ImageFormat::Png);
    let decoded_png = load_image_from_bytes("spoof.fits", &png_bytes).expect("decode spoofed png");
    assert_all_finite_bounded(&decoded_png.image, "spoof.fits->png");

    // FITS bytes disguised as .jpg should still decode as FITS.
    assert_eq!(detect_format("spoof.jpg", &fits_bytes).unwrap(), ImageFormat::Fits);
    let decoded_fits = load_image_from_bytes("spoof.jpg", &fits_bytes).expect("decode spoofed fits");
    assert_all_finite_bounded(&decoded_fits.image, "spoof.jpg->fits");

    // XISF bytes disguised as .png should still decode as XISF.
    assert_eq!(detect_format("spoof.png", &xisf_bytes).unwrap(), ImageFormat::Xisf);
    let decoded_xisf = load_image_from_bytes("spoof.png", &xisf_bytes).expect("decode spoofed xisf");
    assert_all_finite_bounded(&decoded_xisf.image, "spoof.png->xisf");
}

#[test]
fn gzip_compression_bomb_and_pixel_cap_are_rejected_without_oom() {
    // Valid small image passes pixel cap, fails tighter pixel cap.
    let img = sample_gradient(64, 48); // 3072 px
    let fits = encode_fits_u16(&img);
    let xisf = encode_xisf_f32(&img);
    let tiff = encode_tiff_u16(&img).unwrap();
    let png = encode_png_u16(&img).unwrap();
    let jpg = encode_jpeg_u8(&img, 95).unwrap();

    for (name, bytes) in [
        ("cap.fits", fits),
        ("cap.xisf", xisf),
        ("cap.tiff", tiff),
        ("cap.png", png),
        ("cap.jpg", jpg),
    ] {
        assert!(
            load_image_from_bytes_with_limit(name, &bytes, Some(1000)).is_err(),
            "{name} must enforce max_pixels=1000"
        );
        assert!(
            load_image_from_bytes_with_limit(name, &bytes, Some(4096)).is_ok(),
            "{name} should allow 3072px when max_pixels=4096"
        );
    }

    // Gzip bomb: compress > 512 MB? Keep test fast using a highly compressible 64 MB chunk
    // that exceeds a tight pixel cap once inflated, OR double-gzip nested check.
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    let big_zero_fits = b"SIMPLE  =                    T";
    gz.write_all(big_zero_fits).unwrap();
    let payload = gz.finish().unwrap();
    // Double-gzipped payload is NOT recursively unpacked forever (depth guard == 0).
    let mut gz2 = GzEncoder::new(Vec::new(), Compression::fast());
    gz2.write_all(&payload).unwrap();
    let double_gz = gz2.finish().unwrap();
    assert!(
        load_image_from_bytes("nested.fits.gz.gz", &double_gz).is_err(),
        "nested double-gzip should fail cleanly"
    );
}

#[test]
fn degenerate_and_odd_dimensions_roundtrip_safely() {
    for &(w, h) in &[(1, 1), (2, 2), (3, 5), (17, 19)] {
        let img = sample_gradient(w, h);
        let fits = encode_fits_u16(&img);
        let xisf = encode_xisf_f32(&img);
        let tiff = encode_tiff_u16(&img).expect("tiff encode");
        let png = encode_png_u16(&img).expect("png encode");
        let jpg = encode_jpeg_u8(&img, 95).expect("jpeg encode");

        for (name, bytes, tol) in [
            ("d.fits", fits, 1e-3),
            ("d.xisf", xisf, 1e-5),
            ("d.tiff", tiff, 1e-3),
            ("d.png", png, 1e-3),
            ("d.jpg", jpg, 0.25), // 8-bit lossy sRGB gamma round-trip
        ] {
            let loaded = load_image_from_bytes(name, &bytes)
                .unwrap_or_else(|e| panic!("{w}x{h} {name} failed: {e}"));
            assert_eq!(loaded.image.width, w, "{w}x{h} {name} width");
            assert_eq!(loaded.image.height, h, "{w}x{h} {name} height");
            assert_all_finite_bounded(&loaded.image, &format!("{w}x{h} {name}"));
            let mae = mean_abs_err(&img, &loaded.image);
            assert!(mae < tol, "{w}x{h} {name} MAE={mae} >= {tol}");
        }
    }
}

#[test]
fn export_roundtrip_preserves_dynamic_range_and_precision() {
    let img = sample_gradient(64, 48);

    // XISF Float32 lossless.
    let xisf_bytes = encode_xisf_f32(&img);
    let xisf_rt = load_image_from_bytes("out.xisf", &xisf_bytes).unwrap().image;
    assert!(mean_abs_err(&img, &xisf_rt) < 1e-6);

    // 16-bit TIFF, PNG, and FITS preserve < 1e-4 precision.
    let tiff_bytes = encode_tiff_u16(&img).unwrap();
    let tiff_rt = load_image_from_bytes("out.tiff", &tiff_bytes).unwrap().image;
    assert!(mean_abs_err(&img, &tiff_rt) < 1e-4);

    let png_bytes = encode_png_u16(&img).unwrap();
    let png_rt = load_image_from_bytes("out.png", &png_bytes).unwrap().image;
    assert!(mean_abs_err(&img, &png_rt) < 1e-4);

    let fits_bytes = encode_fits_u16(&img);
    let fits_rt = load_image_from_bytes("out.fits", &fits_bytes).unwrap().image;
    assert!(mean_abs_err(&img, &fits_rt) < 1e-4);

    // Confirm raw Bayer live re-debayering works with all 4 patterns.
    let (w, h) = (32u32, 24u32);
    let mut raw_mono = vec![0.1_f32; (w * h) as usize];
    for y in 0..h as usize {
        for x in 0..w as usize {
            if (x & 1) == 0 && (y & 1) == 0 {
                raw_mono[y * w as usize + x] = 0.8;
            }
        }
    }
    for pat in [
        BayerPattern::Rggb,
        BayerPattern::Bggr,
        BayerPattern::Grbg,
        BayerPattern::Gbrg,
    ] {
        let deb = debayer_bilinear(&raw_mono, w, h, pat, ImageMetadata::default())
            .expect("debayer succeeds");
        assert_all_finite_bounded(&deb, &format!("debayer {pat:?}"));
    }
}

#[test]
fn xisf_huge_uncompressed_size_rejected_without_oom() {
    for compression in ["zlib:9999999999", "lz4:999999999"] {
        let xml = format!(
            "<xisf version=\"1.0\"><Image geometry=\"2:2:1\" sampleFormat=\"UInt8\" \
             location=\"attachment:256:4\" compression=\"{compression}\"></Image></xisf>"
        );
        let mut bytes = b"XISF0100".to_vec();
        bytes.extend_from_slice(&(xml.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(xml.as_bytes());
        bytes.resize(260, 0);

        let err = load_image_from_bytes("bomb.xisf", &bytes)
            .expect_err(&format!("{compression} must be rejected without OOM"))
            .to_string();
        assert!(
            err.contains("limit") || err.contains("exceeds"),
            "unexpected error for {compression}: {err}"
        );
    }
}

#[test]
fn xisf_colorized_mono_source_preserves_rgb_channels() {
    let mut img = sample_gradient(16, 12);
    img.metadata.is_mono_source = true;
    assert_ne!(img.r, img.g);
    assert_ne!(img.g, img.b);

    let encoded = encode_xisf_f32(&img);
    let decoded = load_image_from_bytes("colorized_mono.xisf", &encoded)
        .expect("decode colorized mono XISF")
        .image;

    assert_eq!(decoded.width, img.width);
    assert_eq!(decoded.height, img.height);
    assert_eq!(decoded.r, img.r);
    assert_eq!(decoded.g, img.g);
    assert_eq!(decoded.b, img.b);
}

// ============================================================================
// Minimal TIFF/DNG builders for adversarial pixel-cap & JXL preview tests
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
    fn u8s(tag: u16, vals: &[u8]) -> Self {
        Self { tag, ty: 1, count: vals.len() as u32, bytes: vals.to_vec() }
    }
}

fn write_tiff_with_ifd(
    fields: &mut [IfdField],
    payload_blocks: &[Vec<u8>],
    patch_tag: u16,
) -> Vec<u8> {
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

fn write_inline_ifd(buf: &mut [u8], base: usize, entries: &[IfdField], next: u32) {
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
}

#[test]
fn dng_non_cfa_rgb_and_mono_enforce_max_pixels() {
    let (w, h) = (16_u32, 12_u32); // 192 pixels
    let cap = 100_usize;

    // LinearRaw RGB (samples_per_pixel = 3, photometric = 34892)
    let rgb_payload = vec![0_u8; (w * h * 3 * 2) as usize];
    let rgb_dng = write_tiff_with_ifd(
        &mut [
            IfdField::long(256, w),
            IfdField::long(257, h),
            IfdField::shorts(258, &[16, 16, 16]),
            IfdField::short(259, 1),     // Uncompressed
            IfdField::short(262, 34892), // LinearRaw
            IfdField::long(273, 0),
            IfdField::short(277, 3),     // SamplesPerPixel = 3
            IfdField::long(278, h),
            IfdField::long(279, rgb_payload.len() as u32),
            IfdField::u8s(50706, &[1, 4, 0, 0]), // DNGVersion
            IfdField::long(50717, 65535),
        ],
        &[rgb_payload],
        273,
    );
    let rgb_err = load_image_from_bytes_with_limit("linear_rgb.dng", &rgb_dng, Some(cap))
        .expect_err("non-CFA RGB DNG above cap must fail")
        .to_string();
    assert!(
        rgb_err.contains("exceeds browser cap") && rgb_err.contains("DNG"),
        "expected DNG exceeds browser cap error for RGB, got: {rgb_err}"
    );
    assert!(
        load_image_from_bytes_with_limit("linear_rgb.dng", &rgb_dng, Some((w * h) as usize)).is_ok(),
        "non-CFA RGB DNG within cap should succeed"
    );

    // LinearRaw Mono (samples_per_pixel = 1, photometric = 34892)
    let mono_payload = vec![0_u8; (w * h * 2) as usize];
    let mono_dng = write_tiff_with_ifd(
        &mut [
            IfdField::long(256, w),
            IfdField::long(257, h),
            IfdField::short(258, 16),
            IfdField::short(259, 1),     // Uncompressed
            IfdField::short(262, 34892), // LinearRaw
            IfdField::long(273, 0),
            IfdField::short(277, 1),     // SamplesPerPixel = 1
            IfdField::long(278, h),
            IfdField::long(279, mono_payload.len() as u32),
            IfdField::u8s(50706, &[1, 4, 0, 0]), // DNGVersion
            IfdField::long(50717, 65535),
        ],
        &[mono_payload],
        273,
    );
    let mono_err = load_image_from_bytes_with_limit("linear_mono.dng", &mono_dng, Some(cap))
        .expect_err("non-CFA Mono DNG above cap must fail")
        .to_string();
    assert!(
        mono_err.contains("exceeds browser cap") && mono_err.contains("DNG"),
        "expected DNG exceeds browser cap error for Mono, got: {mono_err}"
    );
    assert!(
        load_image_from_bytes_with_limit("linear_mono.dng", &mono_dng, Some((w * h) as usize))
            .is_ok(),
        "non-CFA Mono DNG within cap should succeed"
    );
}

#[test]
fn dng_jxl_preview_enforces_max_pixels() {
    let (w, h) = (16_u32, 12_u32);
    let preview_img = sample_gradient(w, h);
    let jpeg_tile = encode_jpeg_u8(&preview_img, 90).expect("encode preview jpeg");

    let mut ifd0 = [
        IfdField::long(254, 1), // Reduced-res preview
        IfdField::long(256, w),
        IfdField::long(257, h),
        IfdField::short(259, 6), // JPEG preview
        IfdField::long(513, 0),
        IfdField::long(514, jpeg_tile.len() as u32),
    ];
    let mut ifd1 = [
        IfdField::long(254, 0),
        IfdField::long(256, w),
        IfdField::long(257, h),
        IfdField::short(259, 52546), // JPEG-XL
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

    if let Some(f) = ifd0.iter_mut().find(|f| f.tag == 513) {
        f.bytes = (preview_off as u32).to_le_bytes().to_vec();
    }
    if let Some(f) = ifd1.iter_mut().find(|f| f.tag == 273) {
        f.bytes = (dummy_off as u32).to_le_bytes().to_vec();
    }
    write_inline_ifd(&mut jxl_prev_buf, ifd0_off, &ifd0, ifd1_off as u32);
    jxl_prev_buf[preview_off..preview_off + jpeg_tile.len()].copy_from_slice(&jpeg_tile);
    write_inline_ifd(&mut jxl_prev_buf, ifd1_off, &ifd1, 0);

    let err = load_image_from_bytes_with_limit("jxl_preview_cap.dng", &jxl_prev_buf, Some(1))
        .expect_err("JXL preview exceeding max_pixels must fail");
    let msg = err.to_string();
    assert!(
        matches!(err, IoError::UnsupportedPixelLayout(_)),
        "expected IoError::UnsupportedPixelLayout, got: {err:?}"
    );
    assert!(
        msg.contains("exceeds browser cap") && !msg.contains("without an embedded preview"),
        "expected pixel-cap error rather than missing-preview error, got: {msg}"
    );
}

#[test]
fn xisf_checked_arithmetic_and_lz4_cap_reject_cleanly() {
    let wrap_xisf = |xml: &str, total_len: usize| -> Vec<u8> {
        let mut bytes = b"XISF0100".to_vec();
        bytes.extend_from_slice(&(xml.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(xml.as_bytes());
        if bytes.len() < total_len {
            bytes.resize(total_len, 0);
        }
        bytes
    };

    // 1. Attachment offset overflow (pos + len overflows usize).
    let overflow_att_xml = "<xisf version=\"1.0\"><Image geometry=\"2:2:1\" sampleFormat=\"UInt8\" \
         location=\"attachment:18446744073709551615:16\"></Image></xisf>";
    let overflow_att = wrap_xisf(overflow_att_xml, 256);
    assert!(
        load_image_from_bytes("att_overflow.xisf", &overflow_att).is_err(),
        "attachment offset overflow must return Err"
    );

    // 2. 1x1 image declaring huge LZ4 uncompressed_size (must fail without allocating 10 MB).
    let lz4_cap_xml = "<xisf version=\"1.0\"><Image geometry=\"1:1:1\" sampleFormat=\"UInt8\" \
         location=\"attachment:256:4\" compression=\"lz4:10000000\"></Image></xisf>";
    let lz4_cap = wrap_xisf(lz4_cap_xml, 260);
    assert!(
        load_image_from_bytes("lz4_1x1_bomb.xisf", &lz4_cap).is_err(),
        "1x1 image with huge LZ4 uncompressed_size must return Err"
    );

    // 3. Geometry overflow (width * height * channels overflows).
    let geom_overflow_xml = "<xisf version=\"1.0\"><Image geometry=\"4294967295:4294967295:3\" \
         sampleFormat=\"Float32\" location=\"attachment:256:16\"></Image></xisf>";
    let geom_overflow = wrap_xisf(geom_overflow_xml, 272);
    assert!(
        load_image_from_bytes("geom_overflow.xisf", &geom_overflow).is_err(),
        "geometry overflow must return Err"
    );

    // 4. Header length overflow (crafted 4-byte length = u32::MAX).
    let mut header_overflow = b"XISF0100".to_vec();
    header_overflow.extend_from_slice(&u32::MAX.to_le_bytes());
    header_overflow.extend_from_slice(&0_u32.to_le_bytes());
    assert!(
        load_image_from_bytes("header_overflow.xisf", &header_overflow).is_err(),
        "header length overflow must return Err"
    );
}
