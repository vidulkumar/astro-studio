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

/// Mirror index by `-1` or `+1` at boundaries so the Bayer parity matches the opposite side.
#[inline]
fn mirror_prev(idx: usize, len: usize) -> usize {
    if idx == 0 { 1.min(len - 1) } else { idx - 1 }
}

#[inline]
fn mirror_next(idx: usize, len: usize) -> usize {
    if idx + 1 >= len {
        len.saturating_sub(2)
    } else {
        idx + 1
    }
}

struct BayerGrid<'a> {
    raw: &'a [f32],
    w: usize,
    h: usize,
    pattern: BayerPattern,
}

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
    let ym = mirror_prev(y, h);
    let yp = mirror_next(y, h);
    let row = y * w;
    let row_m = ym * w;
    let row_p = yp * w;

    for x in 0..w {
        let xm = mirror_prev(x, w);
        let xp = mirror_next(x, w);
        let c = raw[row + x];

        let h_avg = 0.5 * (raw[row + xm] + raw[row + xp]);
        let v_avg = 0.5 * (raw[row_m + x] + raw[row_p + x]);
        let cross_avg = 0.25 * (raw[row + xm] + raw[row + xp] + raw[row_m + x] + raw[row_p + x]);
        let diag_avg =
            0.25 * (raw[row_m + xm] + raw[row_m + xp] + raw[row_p + xm] + raw[row_p + xp]);

        match cfa_color_at(pattern, x, y) {
            CfaColor::Red => {
                r_row[x] = c;
                g_row[x] = cross_avg;
                b_row[x] = diag_avg;
            }
            CfaColor::Blue => {
                r_row[x] = diag_avg;
                g_row[x] = cross_avg;
                b_row[x] = c;
            }
            CfaColor::Green => {
                g_row[x] = c;
                if cfa_color_at(pattern, xp, y) == CfaColor::Red {
                    r_row[x] = h_avg;
                    b_row[x] = v_avg;
                } else {
                    r_row[x] = v_avg;
                    b_row[x] = h_avg;
                }
            }
        }
    }
}

/// Row-sliced bilinear CFA debayering into pre-allocated planar slices for rows `y_start..y_end`.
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

/// Bilinear CFA debayering from single-plane linear mosaic into planar RGB `AstroImage`.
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
}
