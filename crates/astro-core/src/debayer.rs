#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;

use crate::image::{AstroImage, BayerPattern, ColorSpace, CoreError, ImageMetadata, checked_pixel_count};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CfaColor {
    Red,
    Green,
    Blue,
}

#[inline]
fn cfa_color_at(pattern: BayerPattern, x: usize, y: usize) -> CfaColor {
    match (pattern, x & 1, y & 1) {
        (BayerPattern::Rggb, 0, 0)
        | (BayerPattern::Bggr, 1, 1)
        | (BayerPattern::Grbg, 1, 0)
        | (BayerPattern::Gbrg, 0, 1) => CfaColor::Red,
        (BayerPattern::Rggb, 1, 1)
        | (BayerPattern::Bggr, 0, 0)
        | (BayerPattern::Grbg, 0, 1)
        | (BayerPattern::Gbrg, 1, 0) => CfaColor::Blue,
        _ => CfaColor::Green,
    }
}

/// Mirror index symmetrically at boundaries so offsets of `±1` and `±2` preserve Bayer parity.
#[inline]
fn mirror_idx(idx: isize, len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    if len == 2 {
        return idx.rem_euclid(2) as usize;
    }
    let last = len as isize - 1;
    let mirrored = if idx < 0 {
        -idx
    } else if idx > last {
        2 * last - idx
    } else {
        idx
    };
    mirrored.clamp(0, last) as usize
}

struct BayerGrid<'a> {
    raw: &'a [f32],
    w: usize,
    h: usize,
    pattern: BayerPattern,
}

/// Gradient-corrected Malvar-He-Cutler (2004) 5×5 HQ linear CFA demosaicing.
fn debayer_row(
    grid: &BayerGrid<'_>,
    y: usize,
    r_row: &mut [f32],
    g_row: &mut [f32],
    b_row: &mut [f32],
) {
    let raw = grid.raw;
    let w = grid.w;
    let h = grid.h;
    let pattern = grid.pattern;
    let yi = y as isize;
    let row_m2 = mirror_idx(yi - 2, h) * w;
    let row_m1 = mirror_idx(yi - 1, h) * w;
    let row = y * w;
    let row_p1 = mirror_idx(yi + 1, h) * w;
    let row_p2 = mirror_idx(yi + 2, h) * w;

    for x in 0..w {
        let xi = x as isize;
        let xm2 = mirror_idx(xi - 2, w);
        let xm1 = mirror_idx(xi - 1, w);
        let xp1 = mirror_idx(xi + 1, w);
        let xp2 = mirror_idx(xi + 2, w);

        let c = raw[row + x];
        let n = raw[row_m1 + x];
        let s = raw[row_p1 + x];
        let wt = raw[row + xm1];
        let e = raw[row + xp1];
        let n2 = raw[row_m2 + x];
        let s2 = raw[row_p2 + x];
        let w2 = raw[row + xm2];
        let e2 = raw[row + xp2];
        let nw = raw[row_m1 + xm1];
        let ne = raw[row_m1 + xp1];
        let sw = raw[row_p1 + xm1];
        let se = raw[row_p1 + xp1];

        let g_at_rb = ((4.0 * c + 2.0 * (n + s + e + wt) - (n2 + s2 + e2 + w2)) * 0.125)
            .clamp(0.0, 1.0);
        let rb_diag = ((6.0 * c + 2.0 * (nw + ne + sw + se) - 1.5 * (n2 + s2 + e2 + w2)) * 0.125)
            .clamp(0.0, 1.0);
        let rb_horiz = ((5.0 * c + 4.0 * (e + wt) - (nw + ne + sw + se + e2 + w2)
            + 0.5 * (n2 + s2))
            * 0.125)
            .clamp(0.0, 1.0);
        let rb_vert = ((5.0 * c + 4.0 * (n + s) - (nw + ne + sw + se + n2 + s2)
            + 0.5 * (e2 + w2))
            * 0.125)
            .clamp(0.0, 1.0);

        match cfa_color_at(pattern, x, y) {
            CfaColor::Red => {
                r_row[x] = c;
                g_row[x] = g_at_rb;
                b_row[x] = rb_diag;
            }
            CfaColor::Blue => {
                r_row[x] = rb_diag;
                g_row[x] = g_at_rb;
                b_row[x] = c;
            }
            CfaColor::Green => {
                g_row[x] = c;
                if cfa_color_at(pattern, xp1, y) == CfaColor::Red {
                    r_row[x] = rb_horiz;
                    b_row[x] = rb_vert;
                } else {
                    r_row[x] = rb_vert;
                    b_row[x] = rb_horiz;
                }
            }
        }
    }
}

/// Row-sliced Malvar-He-Cutler (5×5 HQ linear) CFA debayering into pre-allocated planar slices
/// for rows `y_start..y_end`.
#[allow(clippy::too_many_arguments)]
pub fn debayer_bilinear_rows(
    raw: &[f32],
    width: u32,
    height: u32,
    pattern: BayerPattern,
    y_start: u32,
    y_end: u32,
    r_dst: &mut [f32],
    g_dst: &mut [f32],
    b_dst: &mut [f32],
) -> Result<(), CoreError> {
    let expected = checked_pixel_count(width, height)?;
    if raw.len() != expected {
        return Err(CoreError::ChannelLengthMismatch {
            expected,
            actual: raw.len(),
        });
    }
    let y0 = y_start.min(height) as usize;
    let y1 = y_end.min(height).max(y_start.min(height)) as usize;
    let w = width as usize;
    let h = height as usize;
    let slice_len = (y1 - y0) * w;
    for actual in [r_dst.len(), g_dst.len(), b_dst.len()] {
        if actual != slice_len {
            return Err(CoreError::ChannelLengthMismatch {
                expected: slice_len,
                actual,
            });
        }
    }

    if pattern == BayerPattern::None {
        let src = &raw[y0 * w..y1 * w];
        r_dst.copy_from_slice(src);
        g_dst.copy_from_slice(src);
        b_dst.copy_from_slice(src);
        return Ok(());
    }

    let grid = BayerGrid {
        raw,
        w,
        h,
        pattern,
    };

    #[cfg(not(target_arch = "wasm32"))]
    {
        r_dst
            .par_chunks_exact_mut(w)
            .zip(g_dst.par_chunks_exact_mut(w))
            .zip(b_dst.par_chunks_exact_mut(w))
            .enumerate()
            .for_each(|(rel_y, ((rr, gr), br))| {
                debayer_row(&grid, y0 + rel_y, rr, gr, br);
            });
    }

    #[cfg(target_arch = "wasm32")]
    {
        for rel_y in 0..(y1 - y0) {
            let start = rel_y * w;
            let end = start + w;
            debayer_row(
                &grid,
                y0 + rel_y,
                &mut r_dst[start..end],
                &mut g_dst[start..end],
                &mut b_dst[start..end],
            );
        }
    }

    Ok(())
}

/// Row-sliced 2x2 super-pixel debayering producing `(width / 2) x (height / 2)` full RGB output.
///
/// Used when full-resolution debayering would exceed browser memory budgets on large DSLR/phone RAWs.
#[allow(clippy::too_many_arguments)]
pub fn debayer_superpixel_2x2_rows(
    raw: &[f32],
    width: u32,
    height: u32,
    pattern: BayerPattern,
    out_y_start: u32,
    out_y_end: u32,
    r_dst: &mut [f32],
    g_dst: &mut [f32],
    b_dst: &mut [f32],
) -> Result<(), CoreError> {
    let expected = checked_pixel_count(width, height)?;
    if raw.len() != expected {
        return Err(CoreError::ChannelLengthMismatch {
            expected,
            actual: raw.len(),
        });
    }
    let out_w = (width / 2).max(1) as usize;
    let out_h = (height / 2).max(1);
    let y0 = out_y_start.min(out_h) as usize;
    let y1 = out_y_end.min(out_h).max(out_y_start.min(out_h)) as usize;
    let slice_len = (y1 - y0) * out_w;
    for actual in [r_dst.len(), g_dst.len(), b_dst.len()] {
        if actual != slice_len {
            return Err(CoreError::ChannelLengthMismatch {
                expected: slice_len,
                actual,
            });
        }
    }

    let src_w = width as usize;
    let src_h = height as usize;
    for (rel_y, oy) in (y0..y1).enumerate() {
        let sy0 = (oy * 2).min(src_h - 1);
        let sy1 = (sy0 + 1).min(src_h - 1);
        let row_out = rel_y * out_w;
        for ox in 0..out_w {
            let sx0 = (ox * 2).min(src_w - 1);
            let sx1 = (sx0 + 1).min(src_w - 1);
            let dst_idx = row_out + ox;

            if pattern == BayerPattern::None {
                let avg = 0.25
                    * (raw[sy0 * src_w + sx0]
                        + raw[sy0 * src_w + sx1]
                        + raw[sy1 * src_w + sx0]
                        + raw[sy1 * src_w + sx1]);
                r_dst[dst_idx] = avg;
                g_dst[dst_idx] = avg;
                b_dst[dst_idx] = avg;
                continue;
            }

            let mut sum_r = 0.0_f32;
            let mut sum_g = 0.0_f32;
            let mut sum_b = 0.0_f32;
            let mut cnt_r = 0.0_f32;
            let mut cnt_g = 0.0_f32;
            let mut cnt_b = 0.0_f32;
            for &sy in &[sy0, sy1] {
                for &sx in &[sx0, sx1] {
                    let v = raw[sy * src_w + sx];
                    match cfa_color_at(pattern, sx, sy) {
                        CfaColor::Red => {
                            sum_r += v;
                            cnt_r += 1.0;
                        }
                        CfaColor::Green => {
                            sum_g += v;
                            cnt_g += 1.0;
                        }
                        CfaColor::Blue => {
                            sum_b += v;
                            cnt_b += 1.0;
                        }
                    }
                }
            }
            r_dst[dst_idx] = if cnt_r > 0.0 { sum_r / cnt_r } else { 0.0 };
            g_dst[dst_idx] = if cnt_g > 0.0 { sum_g / cnt_g } else { 0.0 };
            b_dst[dst_idx] = if cnt_b > 0.0 { sum_b / cnt_b } else { 0.0 };
        }
    }

    Ok(())
}

/// Malvar-He-Cutler (5×5 HQ linear) CFA debayering from single-plane linear mosaic into planar RGB `AstroImage`.
pub fn debayer_bilinear(
    raw: &[f32],
    width: u32,
    height: u32,
    pattern: BayerPattern,
    mut metadata: ImageMetadata,
) -> Result<AstroImage, CoreError> {
    let expected = checked_pixel_count(width, height)?;
    if raw.len() != expected {
        return Err(CoreError::ChannelLengthMismatch {
            expected,
            actual: raw.len(),
        });
    }

    metadata.bayer = pattern;
    if pattern == BayerPattern::None {
        return AstroImage::from_mono(width, height, raw.to_vec(), ColorSpace::Linear, metadata);
    }

    let mut r = vec![0.0_f32; expected];
    let mut g = vec![0.0_f32; expected];
    let mut b = vec![0.0_f32; expected];
    debayer_bilinear_rows(raw, width, height, pattern, 0, height, &mut r, &mut g, &mut b)?;

    metadata.is_mono_source = true;
    AstroImage::from_planes(width, height, r, g, b, ColorSpace::Linear, metadata)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_solid_cfa(w: u32, h: u32, pattern: BayerPattern, rgb: [f32; 3]) -> Vec<f32> {
        let mut raw = vec![0.0_f32; (w * h) as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                raw[y * w as usize + x] = match cfa_color_at(pattern, x, y) {
                    CfaColor::Red => rgb[0],
                    CfaColor::Green => rgb[1],
                    CfaColor::Blue => rgb[2],
                };
            }
        }
        raw
    }

    #[test]
    fn debayer_recovers_pure_color_for_all_patterns() {
        let color = [0.8_f32, 0.35, 0.15];
        for pattern in [
            BayerPattern::Rggb,
            BayerPattern::Bggr,
            BayerPattern::Grbg,
            BayerPattern::Gbrg,
        ] {
            let raw = make_solid_cfa(16, 16, pattern, color);
            let img = debayer_bilinear(&raw, 16, 16, pattern, ImageMetadata::default()).unwrap();
            for y in 0..16 {
                for x in 0..16 {
                    let p = img.sample_pixel(x, y).unwrap();
                    assert!((p[0] - color[0]).abs() < 1e-5, "{pattern:?} at ({x},{y})");
                    assert!((p[1] - color[1]).abs() < 1e-5, "{pattern:?} at ({x},{y})");
                    assert!((p[2] - color[2]).abs() < 1e-5, "{pattern:?} at ({x},{y})");
                }
            }
        }
    }

    #[test]
    fn debayer_bilinear_rows_matches_full_pass_across_chunks() {
        let raw: Vec<f32> = (0..(18 * 14))
            .map(|i| ((i * 37) % 100) as f32 / 100.0)
            .collect();
        let full = debayer_bilinear(&raw, 18, 14, BayerPattern::Rggb, ImageMetadata::default()).unwrap();
        let mut r = vec![0.0_f32; 18 * 14];
        let mut g = vec![0.0_f32; 18 * 14];
        let mut b = vec![0.0_f32; 18 * 14];
        for (y0, y1) in [(0_u32, 5_u32), (5, 11), (11, 14)] {
            let s = y0 as usize * 18;
            let e = y1 as usize * 18;
            debayer_bilinear_rows(
                &raw,
                18,
                14,
                BayerPattern::Rggb,
                y0,
                y1,
                &mut r[s..e],
                &mut g[s..e],
                &mut b[s..e],
            )
            .unwrap();
        }
        assert_eq!(r, full.r);
        assert_eq!(g, full.g);
        assert_eq!(b, full.b);
    }

    #[test]
    fn debayer_superpixel_2x2_preserves_color_for_all_patterns() {
        let color = [0.65_f32, 0.42, 0.18];
        for pattern in [
            BayerPattern::Rggb,
            BayerPattern::Bggr,
            BayerPattern::Grbg,
            BayerPattern::Gbrg,
        ] {
            let raw = make_solid_cfa(16, 12, pattern, color);
            let mut r = [0.0_f32; 8 * 6];
            let mut g = [0.0_f32; 8 * 6];
            let mut b = [0.0_f32; 8 * 6];
            debayer_superpixel_2x2_rows(&raw, 16, 12, pattern, 0, 3, &mut r[..24], &mut g[..24], &mut b[..24]).unwrap();
            debayer_superpixel_2x2_rows(&raw, 16, 12, pattern, 3, 6, &mut r[24..], &mut g[24..], &mut b[24..]).unwrap();
            for i in 0..(8 * 6) {
                assert!((r[i] - color[0]).abs() < 1e-5, "{pattern:?} r[{i}]={}", r[i]);
                assert!((g[i] - color[1]).abs() < 1e-5, "{pattern:?} g[{i}]={}", g[i]);
                assert!((b[i] - color[2]).abs() < 1e-5, "{pattern:?} b[{i}]={}", b[i]);
            }
        }
    }

    #[test]
    fn debayer_mhc_preserves_linear_ramp_and_sharp_edges() {
        let (w, h) = (24_u32, 24_u32);
        let mut ramp = vec![0.0_f32; (w * h) as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                ramp[y * w as usize + x] = 0.1 + 0.02 * x as f32 + 0.015 * y as f32;
            }
        }
        let img = debayer_bilinear(&ramp, w, h, BayerPattern::Rggb, ImageMetadata::default()).unwrap();
        for y in 2..(h - 2) {
            for x in 2..(w - 2) {
                let expected = 0.1 + 0.02 * x as f32 + 0.015 * y as f32;
                let p = img.sample_pixel(x, y).unwrap();
                for c in p {
                    assert!((c - expected).abs() < 1e-4, "ramp mismatch at ({x},{y}): {p:?} vs {expected}");
                }
            }
        }

        // Neutral vertical step edge: MHC recovers steeper edge transition than naive bilinear.
        let mut edge = vec![0.1_f32; (w * h) as usize];
        for y in 0..h as usize {
            for x in 12..w as usize {
                edge[y * w as usize + x] = 0.9;
            }
        }
        let mhc = debayer_bilinear(&edge, w, h, BayerPattern::Rggb, ImageMetadata::default()).unwrap();
        // Compare red channel at x=12, y=10 (R site = 0.9) and green reconstruction at x=12, y=10:
        // Bilinear green at (12,10) = (0.1 + 0.9 + 0.9 + 0.9)/4 = 0.70.
        // MHC green at (12,10) = (4*0.9 + 2*(0.1+0.9+0.9+0.9) - (0.1+0.9+0.9+0.9))/8 = 0.80.
        let g_mhc = mhc.sample_pixel(12, 10).unwrap()[1];
        assert!(g_mhc > 0.78, "expected MHC green edge >= 0.78 (vs bilinear 0.70), got {g_mhc}");
    }
}
