//! Inspects raw NASA/STScI MAST `BITPIX = -32` multi-band FITS downloads in `/tmp/astro_raw_sources/`
//! and packages strictly linear, aligned, full-bleed 3:2 unsigned 16-bit RGB `.fits.gz` samples
//! into `web/assets/samples/`:
//! - `m51.fits.gz` (Whirlpool Galaxy, HST ACS/WFC)
//! - `veil.fits.gz` (Veil Nebula NGC 6960, HST WFC3/UVIS)
//! - `m16.fits.gz` (Eagle Nebula / Pillars of Creation, HST WFC3/UVIS SHO)
//!
//! Run with:
//! - `cargo run --release -p astro-io --example build_real_samples -- inspect`
//! - `cargo run --release -p astro-io --example build_real_samples -- build`

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use astro_core::{
    AstroImage, ColorSpace, ImageMetadata, compute_stats, is_likely_pre_stretched,
    stats::median_in_place,
};
use astro_io::{encode_fits_u16, encode_jpeg_u8, load_image_from_bytes};
use flate2::Compression;
use flate2::write::GzEncoder;

struct RawFits {
    width: usize,
    height: usize,
    data: Vec<f32>,
}

fn parse_card_val(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('\'')
        && let Some(end_q) = rest.find('\'')
    {
        return rest[..end_q].trim().to_owned();
    }
    trimmed.split('/').next().unwrap_or(trimmed).trim().to_owned()
}

fn load_raw_fits_f32(path: &Path) -> RawFits {
    let bytes = fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let mut offset = 0usize;
    let mut bitpix = 0i32;
    let mut width = 0usize;
    let mut height = 0usize;
    let mut bzero = 0.0f64;
    let mut bscale = 1.0f64;
    let mut found_end = false;

    while offset + 2880 <= bytes.len() {
        let block = &bytes[offset..offset + 2880];
        let (cards, _) = block.as_chunks::<80>();
        for card in cards {
            let key = String::from_utf8_lossy(&card[..8]).trim().to_owned();
            if key == "END" {
                found_end = true;
                break;
            }
            if card.get(8..10) != Some(b"= ") {
                continue;
            }
            let val = parse_card_val(&String::from_utf8_lossy(&card[10..]));
            match key.as_str() {
                "BITPIX" => bitpix = val.parse().unwrap_or(0),
                "NAXIS1" => width = val.parse().unwrap_or(0),
                "NAXIS2" => height = val.parse().unwrap_or(0),
                "BZERO" => bzero = val.parse().unwrap_or(0.0),
                "BSCALE" => bscale = val.parse().unwrap_or(1.0),
                _ => {}
            }
        }
        offset += 2880;
        if found_end {
            break;
        }
    }
    assert!(found_end, "missing END in {}", path.display());
    assert_eq!(bitpix, -32, "expected BITPIX=-32 in {}", path.display());
    assert!(width > 0 && height > 0, "invalid dims in {}", path.display());
    let n = width * height;
    let need = n * 4;
    let slice = &bytes[offset..offset + need];
    let (quads, _) = slice.as_chunks::<4>();
    let mut data = Vec::with_capacity(n);
    for q in quads {
        let v = f32::from_be_bytes(*q) as f64;
        if v.is_finite() {
            data.push((v * bscale + bzero) as f32);
        } else {
            data.push(f32::NAN);
        }
    }
    RawFits {
        width,
        height,
        data,
    }
}

fn flip_vertical(plane: &mut [f32], w: usize, h: usize) {
    for y in 0..h / 2 {
        let top = y * w;
        let bot = (h - 1 - y) * w;
        for x in 0..w {
            plane.swap(top + x, bot + x);
        }
    }
}

fn rotate_90_ccw(src: &[f32], w: usize, h: usize) -> (Vec<f32>, usize, usize) {
    let nw = h;
    let nh = w;
    let mut dst = vec![0.0_f32; nw * nh];
    for y in 0..h {
        for x in 0..w {
            let nx = y;
            let ny = w - 1 - x;
            dst[ny * nw + nx] = src[y * w + x];
        }
    }
    (dst, nw, nh)
}

fn robust_stats(vals: &[f32], stride: usize) -> (f32, f32, f32, f32, f32) {
    let mut sample: Vec<f32> = vals
        .iter()
        .step_by(stride.max(1))
        .copied()
        .filter(|v| v.is_finite() && *v != 0.0)
        .collect();
    if sample.is_empty() {
        return (0.0, 0.0, 0.0, 0.0, 0.0);
    }
    let med = median_in_place(&mut sample);
    let mut devs: Vec<f32> = sample.iter().map(|v| (*v - med).abs()).collect();
    let mad = median_in_place(&mut devs);
    let sigma = mad * 1.4826;
    sample.sort_by(|a, b| a.total_cmp(b));
    let p99 = sample[((sample.len() - 1) as f64 * 0.99) as usize];
    let p999 = sample[((sample.len() - 1) as f64 * 0.999) as usize];
    let p9995 = sample[((sample.len() - 1) as f64 * 0.9995) as usize];
    (med, sigma, p99, p999, p9995)
}

fn save_coverage_preview(mask: &[f32], w: usize, h: usize, out_w: usize, out_h: usize, out_path: &Path) {
    let mut pr = vec![0.0_f32; out_w * out_h];
    let mut pg = vec![0.0_f32; out_w * out_h];
    let mut pb = vec![0.0_f32; out_w * out_h];
    let (m, s, _, p999, _) = robust_stats(mask, (mask.len() / 200_000).max(1));
    for oy in 0..out_h {
        let sy0 = (oy * h) / out_h;
        let sy1 = (((oy + 1) * h) / out_h).max(sy0 + 1).min(h);
        for ox in 0..out_w {
            let sx0 = (ox * w) / out_w;
            let sx1 = (((ox + 1) * w) / out_w).max(sx0 + 1).min(w);
            let mut sum = 0.0_f32;
            let mut cnt = 0usize;
            let mut inv = 0usize;
            let step_y = ((sy1 - sy0) / 3).max(1);
            let step_x = ((sx1 - sx0) / 3).max(1);
            let mut y = sy0;
            while y < sy1 {
                let mut x = sx0;
                while x < sx1 {
                    let v = mask[y * w + x];
                    if v.is_finite() && v != 0.0 {
                        sum += v;
                        cnt += 1;
                    } else {
                        inv += 1;
                    }
                    x += step_x;
                }
                y += step_y;
            }
            let oi = oy * out_w + ox;
            if inv > 0 && cnt == 0 {
                pr[oi] = 0.85;
                pg[oi] = 0.0;
                pb[oi] = 0.0;
            } else if inv > 0 {
                pr[oi] = 0.9;
                pg[oi] = 0.4;
                pb[oi] = 0.0;
            } else {
                let avg = sum / cnt as f32;
                let lo = m - 1.5 * s.max(1e-6);
                let hi = p999.max(lo + 1e-4);
                let t = ((avg - lo) / (hi - lo)).clamp(0.0, 1.0);
                let v = (t * 30.0).asinh() / 30.0_f32.asinh();
                pr[oi] = v;
                pg[oi] = v;
                pb[oi] = v;
            }
        }
    }
    let img = AstroImage::from_planes(
        out_w as u32,
        out_h as u32,
        pr,
        pg,
        pb,
        ColorSpace::NonLinear,
        ImageMetadata::default(),
    )
    .unwrap();
    fs::write(out_path, encode_jpeg_u8(&img, 85).unwrap()).unwrap();
}

fn find_largest_valid_3x2_rect(planes: &[&[f32]], w: usize, h: usize, step: usize) -> (usize, usize, usize, usize) {
    let gw = w / step;
    let gh = h / step;
    let mut grid = vec![false; gw * gh];
    for gy in 0..gh {
        for gx in 0..gw {
            let mut ok = true;
            'cell: for dy in (0..step).step_by((step / 4).max(1)) {
                for dx in (0..step).step_by((step / 4).max(1)) {
                    let idx = (gy * step + dy) * w + (gx * step + dx);
                    for p in planes {
                        let v = p[idx];
                        if !v.is_finite() || v == 0.0 {
                            ok = false;
                            break 'cell;
                        }
                    }
                }
            }
            grid[gy * gw + gx] = ok;
        }
    }
    let mut ps = vec![0usize; (gw + 1) * (gh + 1)];
    for gy in 0..gh {
        let mut row = 0usize;
        for gx in 0..gw {
            if !grid[gy * gw + gx] {
                row += 1;
            }
            ps[(gy + 1) * (gw + 1) + (gx + 1)] = ps[gy * (gw + 1) + (gx + 1)] + row;
        }
    }
    let bad = |x0: usize, y0: usize, x1: usize, y1: usize| -> usize {
        ps[y1 * (gw + 1) + x1] + ps[y0 * (gw + 1) + x0]
            - ps[y0 * (gw + 1) + x1]
            - ps[y1 * (gw + 1) + x0]
    };
    for ch in (1..=gh).rev() {
        let cw = (ch * 3) / 2;
        if cw > gw || cw == 0 {
            continue;
        }
        for y0 in 0..=(gh - ch) {
            for x0 in 0..=(gw - cw) {
                if bad(x0, y0, x0 + cw, y0 + ch) == 0 {
                    return (x0 * step, y0 * step, cw * step, ch * step);
                }
            }
        }
    }
    (0, 0, 0, 0)
}

fn check_rect_invalid(planes: &[&[f32]], w: usize, x0: usize, y0: usize, cw: usize, ch: usize) -> usize {
    let mut bad = 0usize;
    for y in y0..(y0 + ch) {
        let row = y * w;
        for x in x0..(x0 + cw) {
            let idx = row + x;
            for p in planes {
                let v = p[idx];
                if !v.is_finite() || v == 0.0 {
                    bad += 1;
                    break;
                }
            }
        }
    }
    bad
}

fn downsample_crop_box(
    src: &[f32],
    w: usize,
    crop: (usize, usize, usize, usize),
    out_dims: (usize, usize),
) -> Vec<f32> {
    let (x0, y0, cw, ch) = crop;
    let (out_w, out_h) = out_dims;
    let mut out = vec![0.0_f32; out_w * out_h];
    for oy in 0..out_h {
        let sy0 = y0 + (oy * ch) / out_h;
        let sy1 = (y0 + ((oy + 1) * ch) / out_h).max(sy0 + 1);
        for ox in 0..out_w {
            let sx0 = x0 + (ox * cw) / out_w;
            let sx1 = (x0 + ((ox + 1) * cw) / out_w).max(sx0 + 1);
            let mut sum = 0.0_f64;
            let mut cnt = 0usize;
            for sy in sy0..sy1 {
                let row = sy * w;
                for sx in sx0..sx1 {
                    let v = src[row + sx];
                    if v.is_finite() {
                        sum += v as f64;
                        cnt += 1;
                    }
                }
            }
            out[oy * out_w + ox] = if cnt > 0 { (sum / cnt as f64) as f32 } else { 0.0 };
        }
    }
    out
}

fn normalize_linear_band(band: &[f32], pedestal: f32, white_pct: f64, sigma_floor_guard: f32) -> (Vec<f32>, f32, f32, f32) {
    let mut sorted: Vec<f32> = band.iter().copied().filter(|v| v.is_finite()).collect();
    let med = median_in_place(&mut sorted);
    let mut devs: Vec<f32> = sorted.iter().map(|v| (*v - med).abs()).collect();
    let mad = median_in_place(&mut devs);
    let sigma = mad * 1.4826;
    sorted.sort_by(|a, b| a.total_cmp(b));
    let white = sorted[((sorted.len() - 1) as f64 * white_pct) as usize];
    let raw_scale = (white - med).max(sigma * 20.0).max(1e-6);
    // Guarantee `med - sigma_floor_guard * sigma` maps strictly above 0.002 so sky noise never clips to zero.
    let min_scale_for_noise = if sigma > 0.0 {
        (sigma_floor_guard * sigma) / (pedestal - 0.0025).max(0.004)
    } else {
        raw_scale
    };
    let scale = raw_scale.max(min_scale_for_noise);
    let out: Vec<f32> = band
        .iter()
        .map(|&v| {
            let x = if v.is_finite() { v } else { med };
            (pedestal + (x - med) / scale).clamp(0.0, 1.0)
        })
        .collect();
    let mean = out.iter().map(|&x| x as f64).sum::<f64>() / out.len() as f64;
    (out, med, sigma / scale, mean as f32)
}

fn band_unit_normalize(band: &[f32], white_pct: f64) -> Vec<f32> {
    let mut sorted: Vec<f32> = band.iter().copied().filter(|v| v.is_finite()).collect();
    let med = median_in_place(&mut sorted);
    sorted.sort_by(|a, b| a.total_cmp(b));
    let white = sorted[((sorted.len() - 1) as f64 * white_pct) as usize];
    let denom = (white - med).max(1e-6);
    band.iter()
        .map(|&v| if v.is_finite() { (v - med) / denom } else { 0.0 })
        .collect()
}

fn save_and_verify_fits_gz(path: &Path, img: &AstroImage) {
    let fits = encode_fits_u16(img);
    let mut enc = GzEncoder::new(Vec::new(), Compression::best());
    enc.write_all(&fits).unwrap();
    let gz_bytes = enc.finish().unwrap();
    let mb = gz_bytes.len() as f64 / 1_048_576.0;
    assert!(
        mb < 4.5,
        "{} exceeded 4.5 MB limit ({mb:.2} MB) — downsample before shipping",
        path.display()
    );
    let mut file = File::create(path).unwrap();
    file.write_all(&gz_bytes).unwrap();

    // Round-trip verification through astro-io and astro-core.
    let fname = path.file_name().unwrap().to_string_lossy();
    let reloaded = load_image_from_bytes(&fname, &gz_bytes)
        .unwrap_or_else(|e| panic!("round-trip reload failed for {fname}: {e}"));
    let rimg = reloaded.image;
    let non_finite = rimg
        .r
        .iter()
        .chain(&rimg.g)
        .chain(&rimg.b)
        .filter(|v| !v.is_finite())
        .count();
    assert_eq!(non_finite, 0, "{fname} contains non-finite values");
    let stats = compute_stats(&rimg);
    let stretched = is_likely_pre_stretched(&rimg, &stats);
    let n = rimg.pixel_count().max(1) as f64;
    let mean_r = (rimg.r.iter().map(|&v| v as f64).sum::<f64>() / n) as f32;
    let mean_g = (rimg.g.iter().map(|&v| v as f64).sum::<f64>() / n) as f32;
    let mean_b = (rimg.b.iter().map(|&v| v as f64).sum::<f64>() / n) as f32;
    println!(
        "Wrote {} ({mb:.2} MB gz, {:.2} MB raw) | {}x{} mean=({mean_r:.4},{mean_g:.4},{mean_b:.4}) med=({:.4},{:.4},{:.4}) pre_stretched={stretched}",
        path.display(),
        fits.len() as f64 / 1_048_576.0,
        rimg.width,
        rimg.height,
        stats.channels[0].median,
        stats.channels[1].median,
        stats.channels[2].median,
    );
    assert!(
        !stretched,
        "{fname} was flagged as pre-stretched — adjust pedestal/white_pct"
    );
    assert!(
        mean_r < 0.08 && mean_g < 0.08 && mean_b < 0.08,
        "{fname} mean RGB too bright for honest linear raw ({mean_r:.4}, {mean_g:.4}, {mean_b:.4})"
    );
}

fn parse_crop(env_name: &str, fallback: (usize, usize, usize, usize)) -> (usize, usize, usize, usize) {
    if let Ok(s) = std::env::var(env_name) {
        let parts: Vec<usize> = s.split(',').filter_map(|p| p.trim().parse().ok()).collect();
        if parts.len() == 4 {
            return (parts[0], parts[1], parts[2], parts[3]);
        }
    }
    fallback
}

fn inspect_veil(src_dir: &Path, out_dir: &Path) {
    fs::create_dir_all(out_dir).unwrap();
    println!("=== INSPECT VEIL NEBULA NGC 6960 (HST WFC3/UVIS HOO) ===");
    let f502 = load_raw_fits_f32(&src_dir.join("veil_f502n.fits"));
    let f657 = load_raw_fits_f32(&src_dir.join("veil_f657n.fits"));
    for (name, f) in [("OIII_502", &f502), ("Ha_657", &f657)] {
        let (m, s, p99, p999, p9995) = robust_stats(&f.data, 100);
        let nans = f.data.iter().filter(|x| !x.is_finite()).count();
        let zeros = f.data.iter().filter(|x| **x == 0.0).count();
        println!(
            "  {name}: {}x{} med={m:.5} sig={s:.5} p99={p99:.4} p999={p999:.4} p9995={p9995:.4} nan={nans} zero={zeros}",
            f.width, f.height
        );
    }
    let (w, h) = (f657.width, f657.height);
    let mut b_f = f502.data;
    let mut g_f = f657.data;
    flip_vertical(&mut b_f, w, h);
    flip_vertical(&mut g_f, w, h);
    save_coverage_preview(&g_f, w, h, 960, 628, &out_dir.join("inspect_veil_full.jpg"));
    let rect = find_largest_valid_3x2_rect(&[&g_f, &b_f], w, h, 64);
    println!("  Veil {w}x{h}, largest valid 3:2 rect (top-down): {rect:?}");
    let bad = check_rect_invalid(&[&g_f, &b_f], w, rect.0, rect.1, rect.2, rect.3);
    println!("  Verify rect invalid_px={bad}");

    // Also inspect proposed M16 crop framing.
    let m16_h = load_raw_fits_f32(&src_dir.join("m16_f657n.fits"));
    let (ew, eh) = (m16_h.width, m16_h.height);
    let mut mh = m16_h.data;
    flip_vertical(&mut mh, ew, eh);
    let m16_crop = parse_crop("M16_CROP", (448, 1000, 7168, 4778));
    let m16_sub = downsample_crop_box(&mh, ew, m16_crop, (900, 600));
    save_coverage_preview(&m16_sub, 900, 600, 900, 600, &out_dir.join("inspect_m16_crop.jpg"));
    println!("  M16 preview crop={m16_crop:?} written to inspect_m16_crop.jpg");
}

fn build_all(src_dir: &Path, samples_dir: &Path) {
    fs::create_dir_all(samples_dir).unwrap();
    let out_w = std::env::var("SAMPLE_W").ok().and_then(|s| s.parse().ok()).unwrap_or(1200usize);
    let out_h = (out_w * 2) / 3;
    let out_dims = (out_w, out_h);
    println!("Building linear 3:2 FITS.GZ samples at {out_w}x{out_h}");

    // 1. M51 Whirlpool Galaxy — HST ACS/WFC
    let b = load_raw_fits_f32(&src_dir.join("h_m51_b_s20_drz_sci.fits"));
    let v = load_raw_fits_f32(&src_dir.join("h_m51_v_s20_drz_sci.fits"));
    let i = load_raw_fits_f32(&src_dir.join("h_m51_i_s20_drz_sci.fits"));
    let h = load_raw_fits_f32(&src_dir.join("h_m51_h_s20_drz_sci.fits"));
    let (mut br, mw, mh) = rotate_90_ccw(&b.data, b.width, b.height);
    let (mut vr, _, _) = rotate_90_ccw(&v.data, v.width, v.height);
    let (mut ir, _, _) = rotate_90_ccw(&i.data, i.width, i.height);
    let (mut hr, _, _) = rotate_90_ccw(&h.data, h.width, h.height);
    flip_vertical(&mut br, mw, mh);
    flip_vertical(&mut vr, mw, mh);
    flip_vertical(&mut ir, mw, mh);
    flip_vertical(&mut hr, mw, mh);
    let m51_crop = parse_crop("M51_CROP", find_largest_valid_3x2_rect(&[&br, &vr, &ir, &hr], mw, mh, 16));
    let m51_bad = check_rect_invalid(&[&br, &vr, &ir, &hr], mw, m51_crop.0, m51_crop.1, m51_crop.2, m51_crop.3);
    println!("M51 crop={m51_crop:?} invalid_px={m51_bad}");
    assert_eq!(m51_bad, 0, "M51 crop has invalid pixels");
    let cb = downsample_crop_box(&br, mw, m51_crop, out_dims);
    let cv = downsample_crop_box(&vr, mw, m51_crop, out_dims);
    let ci = downsample_crop_box(&ir, mw, m51_crop, out_dims);
    let ch = downsample_crop_box(&hr, mw, m51_crop, out_dims);
    let ni = band_unit_normalize(&ci, 0.9995);
    let nh = band_unit_normalize(&ch, 0.9995);
    let cr: Vec<f32> = ni.iter().zip(&nh).map(|(&vi, &vh)| 0.72 * vi + 0.28 * vh).collect();
    let (nr, _, sr, mean_r) = normalize_linear_band(&cr, 0.012, 0.9995, 3.2);
    let (ng, _, sg, mean_g) = normalize_linear_band(&cv, 0.013, 0.9995, 3.2);
    let (nb, _, sb, mean_b) = normalize_linear_band(&cb, 0.012, 0.9995, 3.2);
    println!("M51 linear mean RGB=({mean_r:.4},{mean_g:.4},{mean_b:.4}) sig=({sr:.4},{sg:.4},{sb:.4})");
    let m51_img = AstroImage::from_planes(
        out_w as u32,
        out_h as u32,
        nr,
        ng,
        nb,
        ColorSpace::Linear,
        ImageMetadata {
            name: "m51_whirlpool_hst_acs.fits.gz".to_owned(),
            bit_depth_label: "16-bit FITS (Linear)".to_owned(),
            bayer: astro_core::BayerPattern::None,
            fits_headers: vec![
                ("OBJECT".to_owned(), "Whirlpool Galaxy (M51 / NGC 5194)".to_owned()),
                ("TELESCOP".to_owned(), "HST".to_owned()),
                ("INSTRUME".to_owned(), "ACS/WFC".to_owned()),
                ("FILTER".to_owned(), "R=0.72*F814W+0.28*F658N, G=F555W, B=F435W".to_owned()),
                ("ORIGIN".to_owned(), "NASA/STScI MAST Hubble Heritage HLSP".to_owned()),
                ("CREDIT".to_owned(), "NASA/ESA Hubble Heritage Team (Beckwith/Mutchler 2005)".to_owned()),
                ("LICENSE".to_owned(), "Public Domain".to_owned()),
                ("RA".to_owned(), "13h 29m 53s".to_owned()),
                ("DEC".to_owned(), "+47d 11m 43s".to_owned()),
            ],
            is_mono_source: false,
        },
    )
    .unwrap();
    save_and_verify_fits_gz(&samples_dir.join("m51.fits.gz"), &m51_img);

    // 2. Veil Nebula (NGC 6960) — HST WFC3/UVIS Dual-Band HOO (F657N + F502N)
    let f502 = load_raw_fits_f32(&src_dir.join("veil_f502n.fits"));
    let f657 = load_raw_fits_f32(&src_dir.join("veil_f657n.fits"));
    let (vw, vh) = (f657.width, f657.height);
    let mut oiii = f502.data;
    let mut ha = f657.data;
    flip_vertical(&mut oiii, vw, vh);
    flip_vertical(&mut ha, vw, vh);
    let veil_crop = parse_crop("VEIL_CROP", find_largest_valid_3x2_rect(&[&oiii, &ha], vw, vh, 64));
    let veil_bad = check_rect_invalid(&[&oiii, &ha], vw, veil_crop.0, veil_crop.1, veil_crop.2, veil_crop.3);
    println!("Veil crop={veil_crop:?} invalid_px={veil_bad}");
    assert_eq!(veil_bad, 0, "Veil crop has invalid pixels");
    let co = downsample_crop_box(&oiii, vw, veil_crop, out_dims);
    let ch = downsample_crop_box(&ha, vw, veil_crop, out_dims);
    let no = band_unit_normalize(&co, 0.9990);
    let nh = band_unit_normalize(&ch, 0.9990);
    let cg: Vec<f32> = no.iter().zip(&nh).map(|(&o, &h)| 0.72 * o + 0.28 * h).collect();
    let (nr, _, sr, mean_r) = normalize_linear_band(&nh, 0.012, 0.9992, 3.2);
    let (ng, _, sg, mean_g) = normalize_linear_band(&cg, 0.012, 0.9992, 3.2);
    let (nb, _, sb, mean_b) = normalize_linear_band(&no, 0.012, 0.9992, 3.2);
    println!("Veil HOO linear mean RGB=({mean_r:.4},{mean_g:.4},{mean_b:.4}) sig=({sr:.4},{sg:.4},{sb:.4})");
    let veil_img = AstroImage::from_planes(
        out_w as u32,
        out_h as u32,
        nr,
        ng,
        nb,
        ColorSpace::Linear,
        ImageMetadata {
            name: "veil_ngc6960_hst_wfc3.fits.gz".to_owned(),
            bit_depth_label: "16-bit FITS (Linear)".to_owned(),
            bayer: astro_core::BayerPattern::None,
            fits_headers: vec![
                ("OBJECT".to_owned(), "Veil Nebula (NGC 6960)".to_owned()),
                ("TELESCOP".to_owned(), "HST".to_owned()),
                ("INSTRUME".to_owned(), "WFC3/UVIS".to_owned()),
                ("FILTER".to_owned(), "HOO: R=F657N Ha+[NII], G=0.72*F502N+0.28*F657N, B=F502N [OIII]".to_owned()),
                ("ORIGIN".to_owned(), "NASA/STScI MAST Hubble Heritage HLSP".to_owned()),
                ("CREDIT".to_owned(), "NASA/ESA Hubble Heritage Team (Levay/Mack 2015)".to_owned()),
                ("LICENSE".to_owned(), "Public Domain".to_owned()),
                ("RA".to_owned(), "20h 45m 38s".to_owned()),
                ("DEC".to_owned(), "+30d 42m 30s".to_owned()),
            ],
            is_mono_source: false,
        },
    )
    .unwrap();
    save_and_verify_fits_gz(&samples_dir.join("veil.fits.gz"), &veil_img);

    // 3. M16 Eagle Nebula — HST WFC3/UVIS (SHO)
    let f502 = load_raw_fits_f32(&src_dir.join("m16_f502n.fits"));
    let f657 = load_raw_fits_f32(&src_dir.join("m16_f657n.fits"));
    let f673 = load_raw_fits_f32(&src_dir.join("m16_f673n.fits"));
    let (ew, eh) = (f657.width, f657.height);
    let mut bf = f502.data;
    let mut gf = f657.data;
    let mut rf = f673.data;
    flip_vertical(&mut bf, ew, eh);
    flip_vertical(&mut gf, ew, eh);
    flip_vertical(&mut rf, ew, eh);
    let m16_crop = parse_crop("M16_CROP", (448, 1000, 7168, 4778));
    let m16_bad = check_rect_invalid(&[&rf, &gf, &bf], ew, m16_crop.0, m16_crop.1, m16_crop.2, m16_crop.3);
    println!("M16 crop={m16_crop:?} invalid_px={m16_bad}");
    assert_eq!(m16_bad, 0, "M16 crop has invalid pixels");
    let cr = downsample_crop_box(&rf, ew, m16_crop, out_dims);
    let cg = downsample_crop_box(&gf, ew, m16_crop, out_dims);
    let cb = downsample_crop_box(&bf, ew, m16_crop, out_dims);
    // Keep genuine stronger H-alpha flux in Green (natural SHO linear response; p9988 avoids cosmic-ray spikes crushing pillars)
    let (nr, _, sr, mean_r) = normalize_linear_band(&cr, 0.011, 0.9988, 3.2);
    let (ng, _, sg, mean_g) = normalize_linear_band(&cg, 0.022, 0.9985, 3.2);
    let (nb, _, sb, mean_b) = normalize_linear_band(&cb, 0.011, 0.9988, 3.2);
    println!("M16 linear mean RGB=({mean_r:.4},{mean_g:.4},{mean_b:.4}) sig=({sr:.4},{sg:.4},{sb:.4})");
    let m16_img = AstroImage::from_planes(
        out_w as u32,
        out_h as u32,
        nr,
        ng,
        nb,
        ColorSpace::Linear,
        ImageMetadata {
            name: "m16_eagle_hst_wfc3.fits.gz".to_owned(),
            bit_depth_label: "16-bit FITS (Linear)".to_owned(),
            bayer: astro_core::BayerPattern::None,
            fits_headers: vec![
                ("OBJECT".to_owned(), "Eagle Nebula (M16 / Pillars of Creation)".to_owned()),
                ("TELESCOP".to_owned(), "HST".to_owned()),
                ("INSTRUME".to_owned(), "WFC3/UVIS".to_owned()),
                ("FILTER".to_owned(), "SHO: R=F673N [SII], G=F657N Ha+[NII], B=F502N [OIII]".to_owned()),
                ("ORIGIN".to_owned(), "NASA/STScI MAST Hubble Heritage HLSP".to_owned()),
                ("CREDIT".to_owned(), "NASA/ESA Hubble Heritage Team (Levay/Mack 2015)".to_owned()),
                ("LICENSE".to_owned(), "Public Domain".to_owned()),
                ("RA".to_owned(), "18h 18m 48s".to_owned()),
                ("DEC".to_owned(), "-13d 49m 00s".to_owned()),
            ],
            is_mono_source: false,
        },
    )
    .unwrap();
    save_and_verify_fits_gz(&samples_dir.join("m16.fits.gz"), &m16_img);
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "inspect".to_owned());
    let src_dir = PathBuf::from("/tmp/astro_raw_sources");
    let samples_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/assets/samples");
    match mode.as_str() {
        "inspect" => inspect_veil(&src_dir, &PathBuf::from("/tmp/astro_inspect")),
        "build" => build_all(&src_dir, &samples_dir),
        other => panic!("unknown mode {other}; use inspect or build"),
    }
}
