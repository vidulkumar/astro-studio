use std::f32::consts::TAU;

use astro_core::AstroImage;

use crate::AiError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileSpec {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

fn axis_starts(total: u32, tile: u32, overlap: u32) -> Vec<u32> {
    if total <= tile {
        return vec![0];
    }
    let stride = (tile - overlap).max(1);
    let mut starts = Vec::new();
    let mut pos = 0_u32;
    loop {
        if pos + tile >= total {
            starts.push(total - tile);
            break;
        }
        starts.push(pos);
        pos += stride;
    }
    starts.dedup();
    starts
}

/// Computes overlapping tile coordinates covering `[0, img_w) x [0, img_h)`.
pub fn compute_tiles(
    img_w: u32,
    img_h: u32,
    tile_size: u32,
    overlap: u32,
) -> Result<Vec<TileSpec>, AiError> {
    if tile_size == 0 || overlap >= tile_size {
        return Err(AiError::InvalidTileConfig { tile_size, overlap });
    }
    let tw = tile_size.min(img_w.max(1));
    let th = tile_size.min(img_h.max(1));
    let xs = axis_starts(img_w, tw, overlap.min(tw.saturating_sub(1)));
    let ys = axis_starts(img_h, th, overlap.min(th.saturating_sub(1)));

    let mut tiles = Vec::with_capacity(xs.len() * ys.len());
    for &y in &ys {
        for &x in &xs {
            tiles.push(TileSpec {
                x,
                y,
                width: tw,
                height: th,
            });
        }
    }
    Ok(tiles)
}

/// Computes a 2D separable midpoint-Hann feathering window with strictly positive weights.
pub fn hann_window_2d(width: u32, height: u32) -> Vec<f32> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 {
        return Vec::new();
    }

    let wx: Vec<f32> = if w == 1 {
        vec![1.0]
    } else {
        (0..w)
            .map(|i| {
                let t = (i as f32 + 0.5) / w as f32;
                (0.5 * (1.0 - (TAU * t).cos())).max(1e-3)
            })
            .collect()
    };

    let wy: Vec<f32> = if h == 1 {
        vec![1.0]
    } else {
        (0..h)
            .map(|j| {
                let t = (j as f32 + 0.5) / h as f32;
                (0.5 * (1.0 - (TAU * t).cos())).max(1e-3)
            })
            .collect()
    };

    let mut out = vec![0.0_f32; w * h];
    for (y, &wy_val) in wy.iter().enumerate() {
        let row = y * w;
        for (x, &wx_val) in wx.iter().enumerate() {
            out[row + x] = wx_val * wy_val;
        }
    }
    out
}

/// Runs a tile-based RGB transform and seamlessly blends overlapping tiles via 2D Hann weights.
pub fn run_tiled_rgb_transform<F>(
    input: &AstroImage,
    tile_size: u32,
    overlap: u32,
    mut transform: F,
) -> Result<AstroImage, AiError>
where
    F: FnMut(&[f32], &[f32], &[f32], u32, u32) -> crate::RgbTileResult,
{
    let tiles = compute_tiles(input.width, input.height, tile_size, overlap)?;
    let n = input.pixel_count();
    let mut acc_r = vec![0.0_f32; n];
    let mut acc_g = vec![0.0_f32; n];
    let mut acc_b = vec![0.0_f32; n];
    let mut weights = vec![0.0_f32; n];

    let img_w = input.width as usize;

    for tile in tiles {
        let tw = tile.width as usize;
        let th = tile.height as usize;
        let tile_len = tw * th;
        let mut tr = Vec::with_capacity(tile_len);
        let mut tg = Vec::with_capacity(tile_len);
        let mut tb = Vec::with_capacity(tile_len);

        for ty in 0..th {
            let row = (tile.y as usize + ty) * img_w + tile.x as usize;
            tr.extend_from_slice(&input.r[row..row + tw]);
            tg.extend_from_slice(&input.g[row..row + tw]);
            tb.extend_from_slice(&input.b[row..row + tw]);
        }

        let (or, og, ob) = transform(&tr, &tg, &tb, tile.width, tile.height)?;
        let win = hann_window_2d(tile.width, tile.height);

        for ty in 0..th {
            let dst_row = (tile.y as usize + ty) * img_w + tile.x as usize;
            let src_row = ty * tw;
            for tx in 0..tw {
                let si = src_row + tx;
                let di = dst_row + tx;
                let w = win[si];
                acc_r[di] += or[si] * w;
                acc_g[di] += og[si] * w;
                acc_b[di] += ob[si] * w;
                weights[di] += w;
            }
        }
    }

    for i in 0..n {
        let inv = 1.0 / weights[i].max(1e-12);
        acc_r[i] *= inv;
        acc_g[i] *= inv;
        acc_b[i] *= inv;
    }

    Ok(AstroImage::from_planes(
        input.width,
        input.height,
        acc_r,
        acc_g,
        acc_b,
        input.color_space,
        input.metadata.clone(),
    )
    .expect("tile accumulator preserves image dimensions"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use astro_core::{ColorSpace, ImageMetadata};

    #[test]
    fn tiled_hann_stitch_covers_all_pixels_without_seams() {
        let w = 130_u32;
        let h = 95_u32;
        let mut img = AstroImage::new_zeros(w, h, ColorSpace::Linear).unwrap();
        img.metadata = ImageMetadata::default();
        for y in 0..h as usize {
            for x in 0..w as usize {
                let i = y * w as usize + x;
                img.r[i] = x as f32 / w as f32;
                img.g[i] = y as f32 / h as f32;
                img.b[i] = 0.42;
            }
        }

        let stitched = run_tiled_rgb_transform(&img, 64, 16, |r, g, b, _, _| {
            Ok((r.to_vec(), g.to_vec(), b.to_vec()))
        })
        .unwrap();

        for i in 0..img.pixel_count() {
            assert!((stitched.r[i] - img.r[i]).abs() < 1e-5);
            assert!((stitched.g[i] - img.g[i]).abs() < 1e-5);
            assert!((stitched.b[i] - img.b[i]).abs() < 1e-5);
        }
    }
}
