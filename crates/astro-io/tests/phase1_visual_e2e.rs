use std::path::PathBuf;

use astro_core::{
    AstroImage, BayerPattern, Branch, ColorSpace, ImageMetadata, PipelinePhase, PipelineStep,
    StfConfig, StfParams, apply_stf_cpu, compute_auto_stf, compute_stats, debayer_bilinear,
    generate_synthetic_nebula,
};
use astro_io::{encode_fits_u16, encode_png_u16, encode_tiff_u16, load_image_from_bytes};

fn render_stf_image(img: &AstroImage, cfg: &StfConfig) -> (AstroImage, StfParams) {
    let stats = compute_stats(img);
    let params = compute_auto_stf(&stats, cfg);
    if !cfg.enabled {
        return (img.clone(), params);
    }

    let n = img.pixel_count();
    let mut r = Vec::with_capacity(n);
    let mut g = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);
    for i in 0..n {
        let out = apply_stf_cpu([img.r[i], img.g[i], img.b[i]], &params);
        r.push(out[0]);
        g.push(out[1]);
        b.push(out[2]);
    }
    let rendered = AstroImage::from_planes(
        img.width,
        img.height,
        r,
        g,
        b,
        ColorSpace::NonLinear,
        img.metadata.clone(),
    )
    .expect("rendered STF planes preserve dimensions");
    (rendered, params)
}

fn channel_medians(img: &AstroImage) -> [f32; 3] {
    let stats = compute_stats(img);
    [
        stats.channels[0].median,
        stats.channels[1].median,
        stats.channels[2].median,
    ]
}

fn region_mean_rgb(img: &AstroImage, x0: u32, y0: u32, x1: u32, y1: u32) -> [f32; 3] {
    let mut sum = [0.0_f64; 3];
    let mut count = 0_u64;
    for y in y0.min(img.height)..y1.min(img.height) {
        for x in x0.min(img.width)..x1.min(img.width) {
            if let Some(p) = img.sample_pixel(x, y) {
                sum[0] += p[0] as f64;
                sum[1] += p[1] as f64;
                sum[2] += p[2] as f64;
                count += 1;
            }
        }
    }
    let denom = count.max(1) as f64;
    [
        (sum[0] / denom) as f32,
        (sum[1] / denom) as f32,
        (sum[2] / denom) as f32,
    ]
}

fn luma_fraction_below(img: &AstroImage, threshold: f32) -> f32 {
    let mut hits = 0_usize;
    let n = img.pixel_count().max(1);
    for i in 0..img.pixel_count() {
        let luma = 0.2126 * img.r[i] + 0.7152 * img.g[i] + 0.0722 * img.b[i];
        if luma < threshold {
            hits += 1;
        }
    }
    hits as f32 / n as f32
}

fn compose_contact_sheet(panels: &[&AstroImage], cols: usize, gap: u32) -> AstroImage {
    assert!(!panels.is_empty());
    let pw = panels[0].width;
    let ph = panels[0].height;
    let rows = panels.len().div_ceil(cols);
    let total_w = cols as u32 * pw + (cols as u32 + 1) * gap;
    let total_h = rows as u32 * ph + (rows as u32 + 1) * gap;
    let total = total_w as usize * total_h as usize;

    let mut r = vec![0.07_f32; total];
    let mut g = vec![0.09_f32; total];
    let mut b = vec![0.13_f32; total];

    for (idx, panel) in panels.iter().enumerate() {
        assert_eq!(panel.width, pw);
        assert_eq!(panel.height, ph);
        let col = idx % cols;
        let row = idx / cols;
        let ox = gap + col as u32 * (pw + gap);
        let oy = gap + row as u32 * (ph + gap);

        for y in 0..ph {
            for x in 0..pw {
                let src_i = y as usize * pw as usize + x as usize;
                let dst_i = (oy + y) as usize * total_w as usize + (ox + x) as usize;
                r[dst_i] = panel.r[src_i];
                g[dst_i] = panel.g[src_i];
                b[dst_i] = panel.b[src_i];
            }
        }
    }

    AstroImage::from_planes(
        total_w,
        total_h,
        r,
        g,
        b,
        ColorSpace::NonLinear,
        ImageMetadata::default(),
    )
    .expect("contact sheet dimensions valid")
}

fn maybe_export_png(filename: &str, img: &AstroImage) {
    let Ok(dir) = std::env::var("ASTRO_E2E_OUT") else {
        return;
    };
    let out_dir = PathBuf::from(dir);
    std::fs::create_dir_all(&out_dir).expect("create ASTRO_E2E_OUT directory");
    let bytes = encode_png_u16(img).expect("encode E2E proof PNG");
    std::fs::write(out_dir.join(filename), bytes).expect("write E2E proof PNG");
}

fn build_mono_bayer_fits_u16(width: u32, height: u32, pattern: BayerPattern) -> Vec<u8> {
    const FITS_BLOCK: usize = 2880;
    const CARD: usize = 80;

    fn push_card(out: &mut Vec<u8>, card: &str) {
        let mut bytes = [b' '; CARD];
        let src = card.as_bytes();
        let n = src.len().min(CARD);
        bytes[..n].copy_from_slice(&src[..n]);
        out.extend_from_slice(&bytes);
    }

    let mut out = Vec::new();
    push_card(&mut out, "SIMPLE  =                    T / Standard FITS");
    push_card(&mut out, "BITPIX  =                   16 / Unsigned 16-bit");
    push_card(&mut out, "NAXIS   =                    2 / 2D Bayer Mosaic");
    push_card(&mut out, &format!("NAXIS1  = {:>20}", width));
    push_card(&mut out, &format!("NAXIS2  = {:>20}", height));
    push_card(&mut out, "BSCALE  =                  1.0");
    push_card(&mut out, "BZERO   =              32768.0");
    push_card(
        &mut out,
        &format!("BAYERPAT= '{:<8}'           / CFA pattern", pattern.label()),
    );
    push_card(&mut out, "ROWORDER= 'TOP-DOWN'");
    push_card(&mut out, "END");
    while out.len() % FITS_BLOCK != 0 {
        out.push(b' ');
    }

    let cx = width as f32 * 0.5;
    let cy = height as f32 * 0.5;
    for y in 0..height {
        for x in 0..width {
            let mut rgb = if y < height / 2 {
                [0.48_f32, 0.08, 0.05] // Crimson Ha region
            } else {
                [0.05_f32, 0.14, 0.50] // Blue reflection region
            };

            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let glow = (-((dx * dx + dy * dy) / (width as f32 * 2.5))).exp();
            rgb[0] = (rgb[0] + 0.42 * glow).min(1.0);
            rgb[1] = (rgb[1] + 0.34 * glow).min(1.0);
            rgb[2] = (rgb[2] + 0.12 * glow).min(1.0);

            let val = match (pattern, x & 1, y & 1) {
                (BayerPattern::Rggb, 0, 0)
                | (BayerPattern::Bggr, 1, 1)
                | (BayerPattern::Grbg, 1, 0)
                | (BayerPattern::Gbrg, 0, 1) => rgb[0],
                (BayerPattern::Rggb, 1, 1)
                | (BayerPattern::Bggr, 0, 0)
                | (BayerPattern::Grbg, 0, 1)
                | (BayerPattern::Gbrg, 1, 0) => rgb[2],
                _ => rgb[1],
            };
            let u = (val.clamp(0.0, 1.0) * 65535.0).round() as u16;
            let signed = (u as i32 - 32768) as i16;
            out.extend_from_slice(&signed.to_be_bytes());
        }
    }
    while out.len() % FITS_BLOCK != 0 {
        out.push(0);
    }
    out
}

#[test]
fn e2e_all_15_steps_dag_contract() {
    assert_eq!(PipelineStep::ALL.len(), 17);
    for (idx, &step) in PipelineStep::ALL.iter().enumerate() {
        assert_eq!(step.number() as usize, idx + 1);
        assert!(!step.name().is_empty());
        assert!(!step.summary().is_empty());
    }

    // Steps 1..=10 operate in Linear space; Steps 11..=17 operate in Non-Linear space.
    for step in PipelineStep::ALL {
        let expected_space = if step.number() <= 10 {
            ColorSpace::Linear
        } else {
            ColorSpace::NonLinear
        };
        assert_eq!(step.color_space(), expected_space, "step {}", step.number());

        let expected_branch = match step.number() {
            1..=9 => Branch::Linear,
            10..=13 => Branch::Starless,
            _ => Branch::Merged,
        };
        assert_eq!(step.branch(), expected_branch, "step {}", step.number());

        let expected_phase1 = matches!(step, PipelineStep::SingleExposure | PipelineStep::AutoStretch);
        assert_eq!(step.is_active_phase1(), expected_phase1);
        if expected_phase1 {
            assert_eq!(step.phase(), PipelinePhase::Phase1);
        }
    }

    // Verify 512x512 Hann tiling used by Steps 7 & 9 reconstructs a full nebula without seams.
    let nebula = generate_synthetic_nebula(640, 427);
    let stitched = astro_ai::run_tiled_rgb_transform(&nebula, 512, 64, |r, g, b, _, _| {
        Ok((r.to_vec(), g.to_vec(), b.to_vec()))
    })
    .expect("512x512 Hann tiling succeeds");

    for i in 0..nebula.pixel_count() {
        assert!((stitched.r[i] - nebula.r[i]).abs() < 1e-5);
        assert!((stitched.g[i] - nebula.g[i]).abs() < 1e-5);
        assert!((stitched.b[i] - nebula.b[i]).abs() < 1e-5);
    }
}

#[test]
fn e2e_step1_single_exposure_bayer_and_proxy_visual_changes() {
    // 1. Load raw 16-bit Bayer RGGB FITS -> auto-debayers to RGGB.
    let raw_fits = build_mono_bayer_fits_u16(240, 160, BayerPattern::Rggb);
    let loaded = load_image_from_bytes("osc_bayer_rggb.fits", &raw_fits).expect("load Bayer FITS");
    let raw_mono = loaded
        .raw_mono
        .as_ref()
        .expect("mono FITS preserves raw CFA mosaic");

    // 2. Compare visual channel output across BayerPattern::None vs Rggb vs Bggr.
    let img_none = debayer_bilinear(
        raw_mono,
        240,
        160,
        BayerPattern::None,
        loaded.image.metadata.clone(),
    )
    .unwrap();
    let img_rggb = &loaded.image;
    let img_bggr = debayer_bilinear(
        raw_mono,
        240,
        160,
        BayerPattern::Bggr,
        loaded.image.metadata.clone(),
    )
    .unwrap();

    // Mono (None) has identical R=G=B channels and high 2x2 mosaic step variation.
    for i in 0..img_none.pixel_count() {
        assert_eq!(img_none.r[i], img_none.g[i]);
        assert_eq!(img_none.g[i], img_none.b[i]);
    }
    let mosaic_jump = (img_none.sample_pixel(10, 10).unwrap()[0]
        - img_none.sample_pixel(11, 10).unwrap()[0])
        .abs();
    assert!(mosaic_jump > 0.25, "raw CFA should exhibit strong Bayer checkerboard jump");

    // Correct RGGB recovers crimson top half and blue bottom half cleanly.
    let top_rggb = region_mean_rgb(img_rggb, 16, 12, 224, 62);
    let bot_rggb = region_mean_rgb(img_rggb, 16, 98, 224, 148);
    assert!(
        top_rggb[0] > top_rggb[2] * 2.5,
        "expected crimson top with RGGB, got {top_rggb:?}"
    );
    assert!(
        bot_rggb[2] > bot_rggb[0] * 2.5,
        "expected blue bottom with RGGB, got {bot_rggb:?}"
    );
    let debayered_jump = (img_rggb.sample_pixel(10, 10).unwrap()[0]
        - img_rggb.sample_pixel(11, 10).unwrap()[0])
        .abs();
    assert!(debayered_jump < 0.02, "debayering eliminates checkerboard jump");

    // Wrong BGGR swaps Red and Blue visually.
    let top_bggr = region_mean_rgb(&img_bggr, 16, 12, 224, 62);
    let bot_bggr = region_mean_rgb(&img_bggr, 16, 98, 224, 148);
    assert!(
        top_bggr[2] > top_bggr[0] * 2.5,
        "expected inverted blue top with BGGR, got {top_bggr:?}"
    );
    assert!(
        bot_bggr[0] > bot_bggr[2] * 2.5,
        "expected inverted red bottom with BGGR, got {bot_bggr:?}"
    );

    let bayer_sheet = compose_contact_sheet(&[&img_none, img_rggb, &img_bggr], 3, 8);
    maybe_export_png("step1_bayer_comparison.png", &bayer_sheet);

    // 3. Cross-format 16-bit FITS / TIFF / PNG parity check.
    let fits_bytes = encode_fits_u16(img_rggb);
    let tiff_bytes = encode_tiff_u16(img_rggb).unwrap();
    let png_bytes = encode_png_u16(img_rggb).unwrap();
    let from_fits = load_image_from_bytes("parity.fits", &fits_bytes).unwrap().image;
    let from_tiff = load_image_from_bytes("parity.tiff", &tiff_bytes).unwrap().image;
    let from_png = load_image_from_bytes("parity.png", &png_bytes).unwrap().image;
    for i in 0..img_rggb.pixel_count() {
        assert!((from_fits.r[i] - from_tiff.r[i]).abs() < 2.0 / 65535.0);
        assert!((from_tiff.g[i] - from_png.g[i]).abs() < 2.0 / 65535.0);
        assert!((from_png.b[i] - from_fits.b[i]).abs() < 2.0 / 65535.0);
    }

    // 4. Proxy downscale preserves aspect ratio, flux, and stays <= 34 MB.
    let large = generate_synthetic_nebula(2560, 1706);
    let proxy = large.downscale_proxy(2048);
    assert_eq!(proxy.width, 2048);
    assert_eq!(proxy.height, 1365);
    assert!(proxy.memory_bytes() <= 34 * 1024 * 1024);
    let large_mean = region_mean_rgb(&large, 0, 0, large.width, large.height);
    let proxy_mean = region_mean_rgb(&proxy, 0, 0, proxy.width, proxy.height);
    for c in 0..3 {
        assert!((large_mean[c] - proxy_mean[c]).abs() < 5e-4);
    }
}

#[test]
fn e2e_step3_stf_visual_progression_every_change() {
    let synthetic = generate_synthetic_nebula(640, 427);
    let fits_bytes = encode_fits_u16(&synthetic);
    let loaded = load_image_from_bytes("rho_ophiuchi_640.fits", &fits_bytes).expect("decode FITS");
    let raw = &loaded.image;
    let orig_checksum_r: f64 = raw.r.iter().map(|&v| v as f64).sum();

    // State 1: STF OFF -> raw linear scene is near-black except bright star peaks.
    let cfg_off = StfConfig {
        enabled: false,
        ..Default::default()
    };
    let (img_off, _) = render_stf_image(raw, &cfg_off);
    assert!(luma_fraction_below(&img_off, 0.08) > 0.90);
    let raw_stats = compute_stats(&img_off);
    assert!(raw_stats.channels[0].median < 0.02);
    assert!(raw_stats.channels[0].max > 0.85);

    // State 2: STF ON + Linked RGB (0.25) -> lifts image cleanly while preserving green sky bias.
    let cfg_linked = StfConfig {
        enabled: true,
        linked: true,
        target_background: 0.25,
        shadows_clipping: -2.8,
    };
    let (img_linked, _) = render_stf_image(raw, &cfg_linked);
    let med_linked = channel_medians(&img_linked);
    let avg_linked = (med_linked[0] + med_linked[1] + med_linked[2]) / 3.0;
    assert!((avg_linked - 0.25).abs() < 0.03, "linked avg med {avg_linked}");
    let sky_linked = region_mean_rgb(&img_linked, 16, 16, 110, 90);
    assert!(
        sky_linked[1] > sky_linked[0] + 0.03 && med_linked[1] > med_linked[0],
        "linked mode should preserve raw green sky cast: sky={sky_linked:?} med={med_linked:?}"
    );

    // State 3: STF ON + Unlinked RGB (0.25) -> neutralizes background while revealing nebula colors.
    let cfg_unlinked = StfConfig {
        enabled: true,
        linked: false,
        target_background: 0.25,
        shadows_clipping: -2.8,
    };
    let (img_unlinked, _) = render_stf_image(raw, &cfg_unlinked);
    let med_unlinked = channel_medians(&img_unlinked);
    for (c, &m) in med_unlinked.iter().enumerate() {
        assert!((m - 0.25).abs() < 0.03, "ch {c} median {m} != ~0.25");
    }
    let spread = med_unlinked.into_iter().fold(0.0_f32, f32::max)
        - med_unlinked.into_iter().fold(1.0_f32, f32::min);
    assert!(spread < 0.03, "unlinked background not neutral: {med_unlinked:?}");

    // Verify warm golden dust around Antares (0.36, 0.56) and blue reflection around (0.64, 0.38).
    let warm_patch = region_mean_rgb(&img_unlinked, 200, 215, 260, 265);
    let blue_patch = region_mean_rgb(&img_unlinked, 380, 140, 440, 185);
    assert!(
        warm_patch[0] > warm_patch[2] + 0.08,
        "warm dust should be red/amber dominant: {warm_patch:?}"
    );
    assert!(
        blue_patch[2] > blue_patch[0] + 0.05,
        "blue reflection should be blue dominant: {blue_patch:?}"
    );

    // State 4 & 5: Target background monotonicity (0.15 < 0.25 < 0.35).
    let (img_dark_bg, _) = render_stf_image(
        raw,
        &StfConfig {
            target_background: 0.15,
            ..cfg_unlinked
        },
    );
    let (img_bright_bg, _) = render_stf_image(
        raw,
        &StfConfig {
            target_background: 0.35,
            ..cfg_unlinked
        },
    );
    let med_dark = channel_medians(&img_dark_bg)[0];
    let med_mid = med_unlinked[0];
    let med_bright = channel_medians(&img_bright_bg)[0];
    assert!(
        med_dark < med_mid && med_mid < med_bright,
        "expected monotonic target_bg medians: {med_dark} < {med_mid} < {med_bright}"
    );

    // State 6: Shadows clipping tightening (-4.0 -> -2.8 -> -1.0) increases clipped dark fraction.
    let (img_clip_loose, _) = render_stf_image(
        raw,
        &StfConfig {
            shadows_clipping: -4.0,
            ..cfg_unlinked
        },
    );
    let (img_clip_tight, _) = render_stf_image(
        raw,
        &StfConfig {
            shadows_clipping: -1.0,
            ..cfg_unlinked
        },
    );
    let dark_loose = luma_fraction_below(&img_clip_loose, 0.05);
    let dark_mid = luma_fraction_below(&img_unlinked, 0.05);
    let dark_tight = luma_fraction_below(&img_clip_tight, 0.05);
    assert!(
        dark_loose <= dark_mid && dark_mid < dark_tight,
        "expected tightening clipping sigma to clip more shadows: {dark_loose} <= {dark_mid} < {dark_tight}"
    );
    assert!(compute_stats(&img_clip_tight).channels[0].max > 0.85);

    // Non-destructive guarantee: source linear data never mutated.
    let after_checksum_r: f64 = raw.r.iter().map(|&v| v as f64).sum();
    assert_eq!(orig_checksum_r, after_checksum_r);

    maybe_export_png("01_raw_linear_stf_off.png", &img_off);
    maybe_export_png("02_stf_linked_bg025.png", &img_linked);
    maybe_export_png("03_stf_unlinked_bg025.png", &img_unlinked);
    maybe_export_png("04_stf_unlinked_bg015.png", &img_dark_bg);
    maybe_export_png("05_stf_unlinked_bg035.png", &img_bright_bg);
    maybe_export_png("06_stf_clip_tight.png", &img_clip_tight);
    let sheet = compose_contact_sheet(
        &[
            &img_off,
            &img_linked,
            &img_unlinked,
            &img_dark_bg,
            &img_bright_bg,
            &img_clip_tight,
        ],
        3,
        10,
    );
    maybe_export_png("phase1_stf_contact_sheet.png", &sheet);
}
