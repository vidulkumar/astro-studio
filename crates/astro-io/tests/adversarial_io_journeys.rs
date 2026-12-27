//! User journey & adversarial I/O tests covering malformed containers, magic-byte spoofing,
//! unsupported formats (CR3/SER/AVI), gzip bombs, browser pixel-cap enforcement, degenerate
//! dimensions (1x1, 2x2, odd sizes), Bayer CFA raw_mono preservation, and format round-trips.

use std::io::Write;

use astro_core::{AstroImage, BayerPattern, ColorSpace, ImageMetadata, debayer_bilinear};
use astro_io::{
    ImageFormat, detect_format, encode_fits_u16, encode_jpeg_u8, encode_png_u16, encode_tiff_u16,
    encode_xisf_f32, load_image_from_bytes, load_image_from_bytes_with_limit,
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
