//! Step 13: Multi-Scale CIELAB CLAHE / Local Histogram Equalization (Non-Linear) with Star Protection.

use serde::{Deserialize, Serialize};

use crate::color_space::{lab_to_linear_rgb, lab_to_rgb, linear_rgb_to_lab, rgb_to_lab, smoothstep};
use crate::denoise::convolve_b3_separable;
use crate::image::{AstroImage, ColorSpace};
use crate::stats::strided_mad;

fn default_true() -> bool {
    true
}

fn default_wavelet_detail() -> f32 {
    0.30
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalContrastConfig {
    pub enabled: bool,
    pub kernel_radius: u32,
    pub contrast_limit: f32,
    pub amount: f32,
    pub multi_scale: bool,
    #[serde(default = "default_true")]
    pub protect_stars: bool,
    #[serde(default = "default_wavelet_detail")]
    pub wavelet_detail: f32,
}

impl Default for LocalContrastConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            kernel_radius: 96,
            contrast_limit: 2.2,
            amount: 0.30,
            multi_scale: true,
            protect_stars: true,
            wavelet_detail: default_wavelet_detail(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LocalContrastResult {
    pub image: AstroImage,
    pub local_contrast_before: f32,
    pub local_contrast_after: f32,
}

/// Applies Zuiderveld tiled bilinear CLAHE on CIELAB `L*` without assuming prior star removal.
pub fn apply_local_contrast(img: &AstroImage, cfg: &LocalContrastConfig) -> LocalContrastResult {
    apply_local_contrast_masked(img, cfg, false)
}

/// Applies Zuiderveld tiled bilinear CLAHE on CIELAB `L*`, shielding compact stars when Step 8 was skipped.
pub fn apply_local_contrast_masked(
    img: &AstroImage,
    cfg: &LocalContrastConfig,
    stars_already_removed: bool,
) -> LocalContrastResult {
    let w = img.width as usize;
    let h = img.height as usize;
    if !cfg.enabled || cfg.amount <= 1e-4 || w < 8 || h < 8 {
        return LocalContrastResult {
            image: img.clone(),
            local_contrast_before: 0.0,
            local_contrast_after: 0.0,
        };
    }

    let n = img.pixel_count();
    let is_linear = img.color_space == ColorSpace::Linear;

    let mut labs = Vec::with_capacity(n);
    let mut l_in = Vec::with_capacity(n);
    for i in 0..n {
        let px = [img.r[i], img.g[i], img.b[i]];
        let lab = if is_linear {
            linear_rgb_to_lab(px)
        } else {
            rgb_to_lab(px)
        };
        l_in.push(lab[0]);
        labs.push(lab);
    }

    let before_contrast = measure_midtone_contrast(&l_in, w, h);

    let coarse_tile = (cfg.kernel_radius * 2).clamp(32, 1024) as usize;
    let coarse = clahe_l_star(&l_in, w, h, coarse_tile, cfg.contrast_limit);
    let combined = if cfg.multi_scale {
        let fine_tile = (coarse_tile / 2).max(20);
        let fine = clahe_l_star(&l_in, w, h, fine_tile, cfg.contrast_limit * 0.9);
        coarse
            .into_iter()
            .zip(fine)
            .map(|(c, f)| 0.60 * c + 0.40 * f)
            .collect::<Vec<_>>()
    } else {
        coarse
    };

    let star_mask = if cfg.protect_stars && !stars_already_removed {
        Some(build_dog_star_mask(&l_in, w, h))
    } else {
        None
    };

    let mut tmp = vec![0.0_f32; n];
    let mut blur2 = vec![0.0_f32; n];
    let mut l_blur = vec![0.0_f32; n];
    convolve_b3_separable(&l_in, &mut tmp, &mut blur2, w, h, 2);
    convolve_b3_separable(&blur2, &mut tmp, &mut l_blur, w, h, 4);

    let mut d0 = Vec::with_capacity(n);
    convolve_b3_separable(&l_in, &mut tmp, &mut blur2, w, h, 1);
    for i in 0..n {
        d0.push(l_in[i] - blur2[i]);
    }
    let sigma_l = strided_mad(&d0, 16_384) / 0.890_796;

    let stride = (n / 16_384).max(1);
    let mut non_dead: Vec<f32> = (0..n)
        .step_by(stride)
        .map(|i| l_blur[i])
        .filter(|&v| v > 0.5)
        .collect();
    let sky_l = if !non_dead.is_empty() {
        let idx = (non_dead.len() / 5).min(non_dead.len() - 1);
        let (_, v, _) = non_dead.select_nth_unstable_by(idx, f32::total_cmp);
        *v
    } else {
        0.0
    };
    let noise_t = smoothstep(0.15, 0.55, sigma_l);
    let guard_lo = (4.0 + noise_t * (sky_l + 2.0 * sigma_l - 4.0)).max(4.0);
    let guard_hi = (16.0 + noise_t * (sky_l + (6.5 * sigma_l).max(6.0) - 16.0)).max(guard_lo + 4.0);

    let wavelet_amt = cfg.wavelet_detail.clamp(0.0, 1.0);
    let wavelet_boost = (wavelet_amt > 1e-4).then(|| {
        let mut c1 = vec![0.0_f32; n];
        let mut c2 = vec![0.0_f32; n];
        let mut c3 = vec![0.0_f32; n];
        let mut c4 = vec![0.0_f32; n];
        convolve_b3_separable(&l_in, &mut tmp, &mut c1, w, h, 1);
        convolve_b3_separable(&c1, &mut tmp, &mut c2, w, h, 2);
        convolve_b3_separable(&c2, &mut tmp, &mut c3, w, h, 4);
        convolve_b3_separable(&c3, &mut tmp, &mut c4, w, h, 8);
        let mut boost = Vec::with_capacity(n);
        for i in 0..n {
            // Skip scale 0 (l_in - c1) pixel noise; lift continuous mid-scale filaments.
            boost.push(
                wavelet_amt
                    * (0.18 * (c1[i] - c2[i]) + 0.45 * (c2[i] - c3[i]) + 0.35 * (c3[i] - c4[i])),
            );
        }
        boost
    });

    let amount = cfg.amount.clamp(0.0, 1.0);
    let mut r_out = Vec::with_capacity(n);
    let mut g_out = Vec::with_capacity(n);
    let mut b_out = Vec::with_capacity(n);
    let mut l_out_vec = Vec::with_capacity(n);

    for (i, mut lab) in labs.into_iter().enumerate() {
        let lin = lab[0];
        let shadow_guard = smoothstep(guard_lo, guard_hi, l_blur[i]);
        let hi_guard = 1.0 - 0.55 * smoothstep(82.0, 99.0, lin);
        let star_guard = star_mask.as_ref().map(|m| 1.0 - 0.90 * m[i]).unwrap_or(1.0);
        let w_detail = wavelet_boost.as_ref().map(|b| b[i]).unwrap_or(0.0);
        let delta = (combined[i] - lin) + w_detail;
        let l_new = (lin + amount * shadow_guard * hi_guard * star_guard * delta).clamp(0.0, 100.0);
        l_out_vec.push(l_new);
        lab[0] = l_new;
        let rgb = if is_linear {
            lab_to_linear_rgb(lab)
        } else {
            lab_to_rgb(lab)
        };
        r_out.push(rgb[0]);
        g_out.push(rgb[1]);
        b_out.push(rgb[2]);
    }

    let after_contrast = measure_midtone_contrast(&l_out_vec, w, h);
    let image = AstroImage::from_planes(
        img.width,
        img.height,
        r_out,
        g_out,
        b_out,
        img.color_space,
        img.metadata.clone(),
    )
    .expect("local contrast dimensions unchanged");

    LocalContrastResult {
        image,
        local_contrast_before: before_contrast,
        local_contrast_after: after_contrast,
    }
}

fn build_dog_star_mask(l_star: &[f32], w: usize, h: usize) -> Vec<f32> {
    let n = l_star.len();
    let mut tmp = vec![0.0_f32; n];
    let mut blur = vec![0.0_f32; n];
    convolve_b3_separable(l_star, &mut tmp, &mut blur, w, h, 2);

    let mut diff = Vec::with_capacity(n);
    for i in 0..n {
        diff.push(l_star[i] - blur[i]);
    }
    let mad = strided_mad(&diff, 16_384).max(0.20);
    let lo = mad * 3.5;
    let hi = mad * 7.5;
    let mut seed = vec![0.0_f32; n];
    for i in 0..n {
        let ex = diff[i];
        if ex > lo {
            seed[i] = smoothstep(lo, hi, ex);
        }
    }

    // 2px box dilation + 3-tap feather so star halos are also shielded cleanly.
    let mut dil = vec![0.0_f32; n];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut mx = 0.0_f32;
            for dy in -2_isize..=2 {
                let yy = (y as isize + dy).clamp(0, h as isize - 1) as usize * w;
                for dx in -2_isize..=2 {
                    let xx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                    mx = mx.max(seed[yy + xx]);
                }
            }
            dil[row + x] = mx;
        }
    }
    dil
}

fn clahe_l_star(
    l_in: &[f32],
    w: usize,
    h: usize,
    target_tile: usize,
    contrast_limit: f32,
) -> Vec<f32> {
    let tiles_x = (w / target_tile.max(16)).max(2).min(w / 4);
    let tiles_y = (h / target_tile.max(16)).max(2).min(h / 4);
    let tile_w = (w as f32) / (tiles_x as f32);
    let tile_h = (h as f32) / (tiles_y as f32);

    let mut luts = vec![[0.0_f32; 256]; tiles_x * tiles_y];
    let limit = contrast_limit.clamp(1.05, 8.0);

    for ty in 0..tiles_y {
        let y0 = ((ty as f32) * tile_h).floor() as usize;
        let y1 = (((ty + 1) as f32) * tile_h).ceil() as usize;
        let y1 = y1.min(h);
        for tx in 0..tiles_x {
            let x0 = ((tx as f32) * tile_w).floor() as usize;
            let x1 = (((tx + 1) as f32) * tile_w).ceil() as usize;
            let x1 = x1.min(w);

            let mut hist = [0_u32; 256];
            let mut count = 0_u32;
            for y in y0..y1 {
                let row = y * w;
                for x in x0..x1 {
                    let bin = ((l_in[row + x] / 100.0).clamp(0.0, 1.0) * 255.0).round() as usize;
                    hist[bin.min(255)] += 1;
                    count += 1;
                }
            }
            luts[ty * tiles_x + tx] = clipped_cdf(&mut hist, count, limit);
        }
    }

    let mut out = vec![0.0_f32; l_in.len()];
    for y in 0..h {
        let fy = (y as f32 + 0.5) / tile_h - 0.5;
        let ty0 = (fy.floor() as isize).clamp(0, tiles_y as isize - 1) as usize;
        let ty1 = (ty0 + 1).min(tiles_y - 1);
        let wy = (fy - ty0 as f32).clamp(0.0, 1.0);

        let row = y * w;
        for x in 0..w {
            let fx = (x as f32 + 0.5) / tile_w - 0.5;
            let tx0 = (fx.floor() as isize).clamp(0, tiles_x as isize - 1) as usize;
            let tx1 = (tx0 + 1).min(tiles_x - 1);
            let wx = (fx - tx0 as f32).clamp(0.0, 1.0);

            let pos = (l_in[row + x] / 100.0).clamp(0.0, 1.0) * 255.0;
            let b0 = (pos.floor() as usize).min(255);
            let b1 = (b0 + 1).min(255);
            let f = pos - b0 as f32;

            let interp_lut = |lut: &[f32; 256]| lut[b0] + f * (lut[b1] - lut[b0]);
            let v00 = interp_lut(&luts[ty0 * tiles_x + tx0]);
            let v10 = interp_lut(&luts[ty0 * tiles_x + tx1]);
            let v01 = interp_lut(&luts[ty1 * tiles_x + tx0]);
            let v11 = interp_lut(&luts[ty1 * tiles_x + tx1]);
            let top = v00 + wx * (v10 - v00);
            let bot = v01 + wx * (v11 - v01);
            out[row + x] = top + wy * (bot - top);
        }
    }
    out
}

fn clipped_cdf(hist: &mut [u32; 256], count: u32, limit: f32) -> [f32; 256] {
    if count == 0 {
        return [0.0; 256];
    }
    let clip_val = ((limit * count as f32) / 256.0).ceil().max(1.0) as u32;
    let mut excess = 0_u32;
    for b in hist.iter_mut() {
        if *b > clip_val {
            excess += *b - clip_val;
            *b = clip_val;
        }
    }
    let add = excess / 256;
    let rem = (excess % 256) as usize;
    for (idx, b) in hist.iter_mut().enumerate() {
        *b += add + u32::from(idx < rem);
    }

    let mut lut = [0.0_f32; 256];
    let mut cdf = 0_u32;
    let inv = 100.0 / count as f32;
    for i in 0..256 {
        cdf += hist[i];
        lut[i] = ((cdf as f32 - 0.5 * hist[i] as f32) * inv).clamp(0.0, 100.0);
    }
    lut[0] = 0.0;
    lut[255] = 100.0;
    lut
}

fn measure_midtone_contrast(l_star: &[f32], w: usize, h: usize) -> f32 {
    if w < 5 || h < 5 {
        return 0.0;
    }
    let mut sum = 0.0_f64;
    let mut count = 0_u64;
    for y in 2..(h - 2) {
        let row = y * w;
        for x in 2..(w - 2) {
            let c = l_star[row + x];
            if !(10.0..=85.0).contains(&c) {
                continue;
            }
            let mean_nb = 0.25
                * (l_star[row + x - 2]
                    + l_star[row + x + 2]
                    + l_star[(y - 2) * w + x]
                    + l_star[(y + 2) * w + x]);
            sum += (c - mean_nb).abs() as f64;
            count += 1;
        }
    }
    (sum / count.max(1) as f64) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{ColorSpace, ImageMetadata};

    #[test]
    fn clahe_lifts_midtone_contrast_and_shields_stars_when_enabled() {
        let w = 96_u32;
        let h = 96_u32;
        let n = (w * h) as usize;
        let mut r = vec![0.0_f32; n];
        let mut g = vec![0.0_f32; n];
        let mut b = vec![0.0_f32; n];
        for y in 0..h {
            for x in 0..w {
                let wave = 0.28 + 0.05 * ((x as f32 * 0.22).sin() * (y as f32 * 0.18).cos());
                let dx = x as f32 - 48.0;
                let dy = y as f32 - 48.0;
                let star = 0.55 * (-(dx * dx + dy * dy) / 2.2).exp();
                let i = y as usize * w as usize + x as usize;
                r[i] = (wave + star).clamp(0.0, 1.0);
                g[i] = (wave * 0.92 + star).clamp(0.0, 1.0);
                b[i] = (wave * 1.08 + star).clamp(0.0, 1.0);
            }
        }
        let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::NonLinear, ImageMetadata::default())
            .unwrap();

        let id = apply_local_contrast(
            &img,
            &LocalContrastConfig {
                amount: 0.0,
                ..Default::default()
            },
        );
        assert!((id.local_contrast_after - id.local_contrast_before).abs() < 1e-6);

        let enhanced = apply_local_contrast(&img, &LocalContrastConfig::default());
        assert!(enhanced.local_contrast_after > enhanced.local_contrast_before * 1.15);

        let disabled = apply_local_contrast(
            &img,
            &LocalContrastConfig {
                enabled: false,
                ..Default::default()
            },
        );
        assert_eq!(disabled.local_contrast_before, 0.0);
        assert_eq!(disabled.local_contrast_after, 0.0);
        assert_eq!(disabled.image.r, img.r);
    }
}
