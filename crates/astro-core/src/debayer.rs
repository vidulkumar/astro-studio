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

    let w = width as usize;
    let h = height as usize;
    let grid = BayerGrid {
        raw,
        w,
        h,
        pattern,
    };
    let mut r = vec![0.0_f32; expected];
    let mut g = vec![0.0_f32; expected];
    let mut b = vec![0.0_f32; expected];

    #[cfg(not(target_arch = "wasm32"))]
    {
        r.par_chunks_exact_mut(w)
            .zip(g.par_chunks_exact_mut(w))
            .zip(b.par_chunks_exact_mut(w))
            .enumerate()
            .for_each(|(y, ((rr, gr), br))| {
                debayer_row(&grid, y, rr, gr, br);
            });
    }

    #[cfg(target_arch = "wasm32")]
    {
        for y in 0..h {
            let start = y * w;
            let end = start + w;
            debayer_row(
                &grid,
                y,
                &mut r[start..end],
                &mut g[start..end],
                &mut b[start..end],
            );
        }
    }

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
}
