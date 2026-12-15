//! Step 7: Tiled Morphological/Hann-Feathered Star Removal & Linear DAG Fork.

use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::color_space::rec709_luma;
use crate::image::AstroImage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StarRemovalEngine {
    #[default]
    BuiltInTiledWavelet,
    CustomOnnx,
}

impl StarRemovalEngine {
    pub const ALL: [Self; 2] = [Self::BuiltInTiledWavelet, Self::CustomOnnx];

    pub const fn label(self) -> &'static str {
        match self {
            Self::BuiltInTiledWavelet => "Built-in Tiled Wavelet",
            Self::CustomOnnx => "Custom ONNX (WebGPU/OPFS)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StarRemovalPreview {
    #[default]
    Starless,
    StarsOnly,
    Original,
}

impl StarRemovalPreview {
    pub const ALL: [Self; 3] = [Self::Starless, Self::StarsOnly, Self::Original];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Starless => "Starless",
            Self::StarsOnly => "Stars Only",
            Self::Original => "Original",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StarRemovalConfig {
    pub enabled: bool,
    pub engine: StarRemovalEngine,
    pub preview: StarRemovalPreview,
    pub tile_overlap: u32,
    pub sensitivity: f32,
    pub star_radius: u32,
    pub halo_suppression: f32,
}

impl Default for StarRemovalConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            engine: StarRemovalEngine::BuiltInTiledWavelet,
            preview: StarRemovalPreview::Starless,
            tile_overlap: 64,
            sensitivity: 3.2,
            star_radius: 5,
            halo_suppression: 0.45,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StarRemovalResult {
    pub starless: AstroImage,
    pub stars_only: AstroImage,
    pub star_pixel_ratio: f32,
    pub tiles_processed: usize,
}

/// Forks the linear image into `starless` and `stars_only = Orig - Starless` across
/// overlapping `512x512` Hann-feathered tiles so tile boundaries remain invisible.
pub fn remove_stars(img: &AstroImage, cfg: &StarRemovalConfig) -> StarRemovalResult {
    let w = img.width as usize;
    let h = img.height as usize;
    let n = img.pixel_count();

    if !cfg.enabled || w < 8 || h < 8 {
        let stars_only = AstroImage::from_planes(
            img.width,
            img.height,
            vec![0.0; n],
            vec![0.0; n],
            vec![0.0; n],
            img.color_space,
            img.metadata.clone(),
        )
        .expect("empty stars_only valid");
        return StarRemovalResult {
            starless: img.clone(),
            stars_only,
            star_pixel_ratio: 0.0,
            tiles_processed: 0,
        };
    }

    let tile_size = 512_u32;
    let overlap = cfg.tile_overlap.clamp(16, 128);
    let tw = tile_size.min(img.width) as usize;
    let th = tile_size.min(img.height) as usize;
    let xs = axis_starts(img.width, tw as u32, overlap.min((tw as u32).saturating_sub(1)));
    let ys = axis_starts(img.height, th as u32, overlap.min((th as u32).saturating_sub(1)));

    let mut acc_r = vec![0.0_f32; n];
    let mut acc_g = vec![0.0_f32; n];
    let mut acc_b = vec![0.0_f32; n];
    let mut weights = vec![0.0_f32; n];
    let mut mask_votes = vec![0.0_f32; n];

    let win = hann_window_2d(tw, th);
    let mut tiles_processed = 0_usize;

    for &ty0 in &ys {
        for &tx0 in &xs {
            tiles_processed += 1;
            let (sr, sg, sb, tile_mask) = process_tile(img, tx0 as usize, ty0 as usize, tw, th, cfg);
            for ly in 0..th {
                let dst_row = (ty0 as usize + ly) * w + tx0 as usize;
                let src_row = ly * tw;
                for lx in 0..tw {
                    let si = src_row + lx;
                    let di = dst_row + lx;
                    let hw = win[si];
                    acc_r[di] += sr[si] * hw;
                    acc_g[di] += sg[si] * hw;
                    acc_b[di] += sb[si] * hw;
                    weights[di] += hw;
                    mask_votes[di] = mask_votes[di].max(tile_mask[si]);
                }
            }
        }
    }

    let mut star_r = Vec::with_capacity(n);
    let mut star_g = Vec::with_capacity(n);
    let mut star_b = Vec::with_capacity(n);
    let mut masked_px = 0_usize;

    for i in 0..n {
        let inv = 1.0 / weights[i].max(1e-12);
        let sl_r = (acc_r[i] * inv).clamp(0.0, img.r[i]);
        let sl_g = (acc_g[i] * inv).clamp(0.0, img.g[i]);
        let sl_b = (acc_b[i] * inv).clamp(0.0, img.b[i]);
        acc_r[i] = sl_r;
        acc_g[i] = sl_g;
        acc_b[i] = sl_b;
        star_r.push((img.r[i] - sl_r).clamp(0.0, 1.0));
        star_g.push((img.g[i] - sl_g).clamp(0.0, 1.0));
        star_b.push((img.b[i] - sl_b).clamp(0.0, 1.0));
        if mask_votes[i] > 0.15 {
            masked_px += 1;
        }
    }

    let starless = AstroImage::from_planes(
        img.width,
        img.height,
        acc_r,
        acc_g,
        acc_b,
        img.color_space,
        img.metadata.clone(),
    )
    .expect("starless dimensions valid");
    let stars_only = AstroImage::from_planes(
        img.width,
        img.height,
        star_r,
        star_g,
        star_b,
        img.color_space,
        img.metadata.clone(),
    )
    .expect("stars_only dimensions valid");

    StarRemovalResult {
        starless,
        stars_only,
        star_pixel_ratio: masked_px as f32 / n.max(1) as f32,
        tiles_processed,
    }
}

fn process_tile(
    img: &AstroImage,
    x0: usize,
    y0: usize,
    tw: usize,
    th: usize,
    cfg: &StarRemovalConfig,
) -> (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>) {
    let w = img.width as usize;
    let tn = tw * th;
    let mut r = Vec::with_capacity(tn);
    let mut g = Vec::with_capacity(tn);
    let mut b = Vec::with_capacity(tn);
    let mut lum = Vec::with_capacity(tn);

    for ly in 0..th {
        let row = (y0 + ly) * w + x0;
        for lx in 0..tw {
            let i = row + lx;
            let rv = img.r[i];
            let gv = img.g[i];
            let bv = img.b[i];
            r.push(rv);
            g.push(gv);
            b.push(bv);
            lum.push(rec709_luma([rv, gv, bv]));
        }
    }

    let rad = cfg.star_radius.clamp(3, 9) as usize;
    let bg_r = morph_open_1d(&r, tw, th, rad);
    let bg_g = morph_open_1d(&g, tw, th, rad);
    let bg_b = morph_open_1d(&b, tw, th, rad);
    let bg_lum = morph_open_1d(&lum, tw, th, rad);

    let excess: Vec<f32> = (0..tn).map(|i| (lum[i] - bg_lum[i]).max(0.0)).collect();
    let exc_mad = positive_mad(&excess).max(0.0015);
    let thresh = (exc_mad * cfg.sensitivity.clamp(1.5, 8.0)).max(0.012);

    // Compactness check prevents broad bright nebula cores from being eroded as stars.
    let broad_rad = (rad * 2 + 2).min(18);
    let broad_lum = morph_open_1d(&lum, tw, th, broad_rad);
    let mut seed_mask = vec![0.0_f32; tn];
    for i in 0..tn {
        let local_ex = excess[i];
        if local_ex > thresh {
            let core_ratio = local_ex / (lum[i] - broad_lum[i] + 0.012).max(1e-4);
            let m = ((local_ex - thresh) / (thresh * 1.1)).clamp(0.0, 1.0);
            let compact = (core_ratio * 1.45).clamp(0.0, 1.0);
            seed_mask[i] = (m * compact).clamp(0.0, 1.0);
        }
    }

    // Dilate aggressively enough to cover faint exponential star wings without ringing,
    // keeping only pixels where star-excess above opening actually exists.
    let halo_r = ((cfg.halo_suppression.clamp(0.0, 1.0) * 5.0).round() as usize).max(2);
    let dilated = separable_extreme(&seed_mask, tw, th, halo_r, false);
    let soft_mask = blur_mask_twice(&dilated, tw, th);

    let out_r = inpaint_masked_channel(&r, &bg_r, &soft_mask, tw, th);
    let out_g = inpaint_masked_channel(&g, &bg_g, &soft_mask, tw, th);
    let out_b = inpaint_masked_channel(&b, &bg_b, &soft_mask, tw, th);
    (out_r, out_g, out_b, soft_mask)
}

fn inpaint_masked_channel(
    orig: &[f32],
    bg_ref: &[f32],
    mask: &[f32],
    w: usize,
    h: usize,
) -> Vec<f32> {
    let n = orig.len();
    let mut buf = vec![0.0_f32; n];
    for i in 0..n {
        buf[i] = orig[i] + mask[i] * (bg_ref[i] - orig[i]);
    }

    let mut next = buf.clone();
    for _ in 0..10 {
        for y in 1..(h - 1) {
            let row = y * w;
            for x in 1..(w - 1) {
                let i = row + x;
                let m = mask[i];
                if m < 0.02 {
                    next[i] = orig[i];
                    continue;
                }
                let avg4 = 0.25 * (buf[i - 1] + buf[i + 1] + buf[i - w] + buf[i + w]);
                next[i] = (buf[i] + 0.85 * m * (avg4 - buf[i])).min(orig[i]);
            }
        }
        buf.copy_from_slice(&next);
    }
    for i in 0..n {
        buf[i] = orig[i] + mask[i] * (buf[i] - orig[i]);
    }
    buf
}

fn morph_open_1d(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    let eroded = separable_extreme(src, w, h, radius, true);
    separable_extreme(&eroded, w, h, radius, false)
}

fn separable_extreme(src: &[f32], w: usize, h: usize, radius: usize, is_min: bool) -> Vec<f32> {
    let r = radius as isize;
    let mut tmp = vec![0.0_f32; src.len()];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut ext = if is_min { f32::INFINITY } else { f32::NEG_INFINITY };
            for dx in -r..=r {
                let sx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                let v = src[row + sx];
                ext = if is_min { ext.min(v) } else { ext.max(v) };
            }
            tmp[row + x] = ext;
        }
    }

    let mut dst = vec![0.0_f32; src.len()];
    for y in 0..h {
        for x in 0..w {
            let mut ext = if is_min { f32::INFINITY } else { f32::NEG_INFINITY };
            for dy in -r..=r {
                let sy = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                let v = tmp[sy * w + x];
                ext = if is_min { ext.min(v) } else { ext.max(v) };
            }
            dst[y * w + x] = ext;
        }
    }
    dst
}

fn blur_mask_twice(dilated: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut cur = dilated.to_vec();
    let mut tmp = vec![0.0_f32; cur.len()];
    for _ in 0..2 {
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                let xl = x.saturating_sub(1);
                let xr = (x + 1).min(w - 1);
                tmp[row + x] = 0.25 * cur[row + xl] + 0.5 * cur[row + x] + 0.25 * cur[row + xr];
            }
        }
        for y in 0..h {
            let yu = y.saturating_sub(1);
            let yd = (y + 1).min(h - 1);
            for x in 0..w {
                let i = y * w + x;
                cur[i] = (0.25 * tmp[yu * w + x] + 0.5 * tmp[i] + 0.25 * tmp[yd * w + x]).clamp(0.0, 1.0);
            }
        }
    }
    cur
}

fn positive_mad(vals: &[f32]) -> f32 {
    let stride = (vals.len() / 16_384).max(1);
    let mut sample: Vec<f32> = vals.iter().step_by(stride).copied().collect();
    if sample.is_empty() {
        return 0.0;
    }
    let mid = sample.len() / 2;
    let (_, med_ref, _) = sample.select_nth_unstable_by(mid, f32::total_cmp);
    let med = *med_ref;
    let mut dev: Vec<f32> = sample.into_iter().map(|v| (v - med).abs()).collect();
    let (_, mad_ref, _) = dev.select_nth_unstable_by(mid, f32::total_cmp);
    *mad_ref * 1.4826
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

fn hann_window_2d(w: usize, h: usize) -> Vec<f32> {
    let wx: Vec<f32> = (0..w)
        .map(|i| (0.5 * (1.0 - (TAU * (i as f32 + 0.5) / w.max(1) as f32).cos())).max(1e-3))
        .collect();
    let wy: Vec<f32> = (0..h)
        .map(|j| (0.5 * (1.0 - (TAU * (j as f32 + 0.5) / h.max(1) as f32).cos())).max(1e-3))
        .collect();
    let mut out = Vec::with_capacity(w * h);
    for &vy in &wy {
        for &vx in &wx {
            out.push(vx * vy);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{ColorSpace, ImageMetadata};

    #[test]
    fn star_removal_forks_starless_and_stars_only_with_energy_conservation() {
        let w = 128_u32;
        let h = 128_u32;
        let n = (w * h) as usize;
        let mut r = vec![0.0_f32; n];
        let mut g = vec![0.0_f32; n];
        let mut b = vec![0.0_f32; n];

        for y in 0..h {
            for x in 0..w {
                let dx = x as f32 - 64.0;
                let dy = y as f32 - 64.0;
                let neb = 0.02 + 0.22 * (-(dx * dx + dy * dy) / (2.0 * 32.0 * 32.0)).exp();
                let sx = x as f32 - 28.0;
                let sy = y as f32 - 36.0;
                let star = 0.72 * (-(sx * sx + sy * sy) / (2.0 * 1.9 * 1.9)).exp();
                let i = y as usize * w as usize + x as usize;
                r[i] = neb + star;
                g[i] = neb * 0.8 + star * 0.9;
                b[i] = neb * 0.9 + star * 1.05;
            }
        }

        let orig = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let res = remove_stars(&orig, &StarRemovalConfig::default());

        assert_eq!(res.tiles_processed, 1);
        assert!(res.star_pixel_ratio > 0.001 && res.star_pixel_ratio < 0.20);
        // Star peak removed cleanly while nebula center stays bright.
        let star_px_orig = orig.sample_pixel(28, 36).unwrap()[0];
        let star_px_less = res.starless.sample_pixel(28, 36).unwrap()[0];
        let star_px_only = res.stars_only.sample_pixel(28, 36).unwrap()[0];
        assert!(star_px_less < star_px_orig * 0.25, "star={star_px_orig} starless={star_px_less}");
        assert!(star_px_only > 0.55);
        assert!(res.starless.sample_pixel(64, 64).unwrap()[0] > 0.20);
        assert!(((star_px_less + star_px_only) - star_px_orig).abs() < 1e-5);
    }

    #[test]
    fn tiled_star_removal_covers_multi_tile_seam_smoothly() {
        let w = 600_u32;
        let h = 560_u32;
        let n = (w * h) as usize;
        let img = AstroImage::from_planes(
            w,
            h,
            vec![0.18; n],
            vec![0.18; n],
            vec![0.18; n],
            ColorSpace::Linear,
            ImageMetadata::default(),
        )
        .unwrap();
        let res = remove_stars(&img, &StarRemovalConfig::default());
        assert_eq!(res.tiles_processed, 4);
        assert!((res.starless.sample_pixel(512, 300).unwrap()[0] - 0.18).abs() < 1e-5);
    }
}
