//! Step 8: Regularized Richardson-Lucy Deconvolution with Synthetic Moffat PSF (Linear).

use serde::{Deserialize, Serialize};

use crate::color_space::{rec709_luma, smoothstep};
use crate::denoise::{convolve_b3_separable, detail_scale0};
use crate::image::AstroImage;
use crate::parallel::par_for_each_row_mut;
use crate::star_correction::measure_star_psf;
use crate::stats::{strided_mad, strided_median};

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeconvolutionConfig {
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub auto_psf: bool,
    pub psf_sigma: f32,
    pub moffat_beta: f32,
    pub iterations: u32,
    pub regularization: f32,
    pub dering_threshold: f32,
    pub luminance_only: bool,
    pub amount: f32,
}

impl Default for DeconvolutionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_psf: true,
            psf_sigma: 1.15,
            moffat_beta: 2.5,
            iterations: 8,
            regularization: 0.18,
            dering_threshold: 3.0,
            luminance_only: true,
            amount: 0.65,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DeconvolutionResult {
    pub image: AstroImage,
    pub sharpness_before: f32,
    pub sharpness_after: f32,
    pub iterations_run: u32,
}

/// Applies TV-regularized Richardson-Lucy deconvolution with noise-protected deringing.
pub fn deconvolve_rl(img: &AstroImage, cfg: &DeconvolutionConfig) -> DeconvolutionResult {
    deconvolve_rl_with_psf(img, cfg, None)
}

/// Applies TV-regularized Richardson-Lucy deconvolution using an optional upstream measured star FWHM.
pub fn deconvolve_rl_with_psf(
    img: &AstroImage,
    cfg: &DeconvolutionConfig,
    measured_fwhm: Option<f32>,
) -> DeconvolutionResult {
    let w = img.width as usize;
    let h = img.height as usize;
    let lum: Vec<f32> = (0..img.pixel_count())
        .map(|i| rec709_luma([img.r[i], img.g[i], img.b[i]]))
        .collect();

    let sky_med = strided_median(&lum, 32_768);
    let sky_sigma = if w >= 8 && h >= 8 {
        (strided_mad(&detail_scale0(&lum, w, h), 16_384) / 0.890_796).max(1e-6)
    } else {
        strided_mad(&lum, 16_384).max(1e-6)
    };

    let sharpness_before = measure_sharpness(&lum, w, h, sky_med + sky_sigma);

    if !cfg.enabled || cfg.amount <= 1e-4 || cfg.iterations == 0 || w < 8 || h < 8 {
        return DeconvolutionResult {
            image: img.clone(),
            sharpness_before,
            sharpness_after: sharpness_before,
            iterations_run: 0,
        };
    }

    let effective_psf_sigma = if cfg.auto_psf {
        if let Some(fwhm) = measured_fwhm.filter(|&f| f > 0.5) {
            (fwhm / 2.3548).clamp(0.5, 4.0)
        } else {
            let (stars, fwhm, _) = measure_star_psf(img, 5.5);
            if stars >= 3 && fwhm > 0.5 {
                (fwhm / 2.3548).clamp(0.5, 4.0)
            } else {
                cfg.psf_sigma
            }
        }
    } else {
        cfg.psf_sigma
    };

    let (kernel, radius) = build_moffat_2d_kernel(effective_psf_sigma, cfg.moffat_beta);
    let mask = build_dering_mask(&lum, w, h, sky_med, sky_sigma, cfg.dering_threshold, radius);
    let iters = cfg.iterations.clamp(1, 30);

    let out = if cfg.luminance_only {
        let deconv_lum = rl_plane(&lum, w, h, &kernel, radius, &mask, iters, sky_sigma, cfg);
        let mut out_img = img.clone();
        for i in 0..out_img.pixel_count() {
            let l0 = lum[i];
            if l0 > 1e-6 {
                let scale = (deconv_lum[i] / l0).clamp(0.4, 2.2);
                out_img.r[i] = (out_img.r[i] * scale).clamp(0.0, 1.0);
                out_img.g[i] = (out_img.g[i] * scale).clamp(0.0, 1.0);
                out_img.b[i] = (out_img.b[i] * scale).clamp(0.0, 1.0);
            }
        }
        out_img
    } else {
        let r_out = rl_plane(&img.r, w, h, &kernel, radius, &mask, iters, sky_sigma, cfg);
        let g_out = rl_plane(&img.g, w, h, &kernel, radius, &mask, iters, sky_sigma, cfg);
        let b_out = rl_plane(&img.b, w, h, &kernel, radius, &mask, iters, sky_sigma, cfg);
        AstroImage::from_planes(
            img.width,
            img.height,
            r_out,
            g_out,
            b_out,
            img.color_space,
            img.metadata.clone(),
        )
        .expect("deconvolved dimensions unchanged")
    };

    let out_lum: Vec<f32> = (0..out.pixel_count())
        .map(|i| rec709_luma([out.r[i], out.g[i], out.b[i]]))
        .collect();
    let sharpness_after = measure_sharpness(&out_lum, w, h, sky_med + sky_sigma);

    DeconvolutionResult {
        image: out,
        sharpness_before,
        sharpness_after,
        iterations_run: iters,
    }
}

fn build_moffat_2d_kernel(psf_sigma: f32, beta: f32) -> (Vec<f32>, usize) {
    let fwhm = 2.3548 * psf_sigma.clamp(0.4, 6.0);
    let b = beta.clamp(1.5, 6.0);
    let alpha = (fwhm / (2.0 * (2.0_f32.powf(1.0 / b) - 1.0).sqrt())).max(0.35);
    let radius = (psf_sigma * 2.5).ceil().clamp(2.0, 7.0) as usize;
    let side = radius * 2 + 1;
    let inv_a2 = 1.0 / (alpha * alpha);

    let mut weights = Vec::with_capacity(side * side);
    let mut sum = 0.0_f32;
    let r = radius as isize;
    for dy in -r..=r {
        for dx in -r..=r {
            let r2 = (dx * dx + dy * dy) as f32;
            let w = (1.0 + r2 * inv_a2).powf(-b);
            weights.push(w);
            sum += w;
        }
    }
    let inv = 1.0 / sum.max(1e-6);
    for w in &mut weights {
        *w *= inv;
    }
    (weights, radius)
}

fn build_dering_mask(
    lum: &[f32],
    w: usize,
    h: usize,
    sky_med: f32,
    sky_sigma: f32,
    dering_sigma: f32,
    radius: usize,
) -> Vec<f32> {
    let n = w * h;
    let mut tmp = vec![0.0_f32; n];
    let mut lum_blur = vec![0.0_f32; n];
    convolve_b3_separable(lum, &mut tmp, &mut lum_blur, w, h, 2);

    let guard_r = radius.clamp(2, 7);
    let sq_max = separable_sliding_max(lum, w, h, guard_r);
    let gr = guard_r as isize;
    let r2_max = (guard_r as f32 + 0.5).powi(2);

    let thresh_k = dering_sigma.clamp(2.5, 8.0);
    let low = sky_med + thresh_k * sky_sigma;
    let high = sky_med + (thresh_k + 3.0) * sky_sigma;
    let mut mask = vec![0.0_f32; n];

    par_for_each_row_mut(&mut mask, w, |y, row| {
        for (x, dst) in row.iter_mut().enumerate() {
            let idx = y * w + x;
            let snr = smoothstep(low, high, lum_blur[idx].min(lum[idx]));
            if snr <= 1e-4 {
                *dst = 0.0;
                continue;
            }
            let mut peak = 0.0_f32;
            let mut trough = 1.0_f32;
            for dy in -1_isize..=1 {
                let yy = (y as isize + dy).clamp(0, h as isize - 1) as usize * w;
                for dx in -1_isize..=1 {
                    let xx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                    let v = lum[yy + xx];
                    peak = peak.max(v);
                    trough = trough.min(v);
                }
            }
            let mut circ_peak = peak;
            if sq_max[idx] > 0.55 || sq_max[idx] > lum[idx] * 3.0 + sky_sigma * 4.0 {
                for dy in -gr..=gr {
                    let yy = (y as isize + dy).clamp(0, h as isize - 1) as usize * w;
                    for dx in -gr..=gr {
                        if ((dx * dx + dy * dy) as f32) > r2_max {
                            continue;
                        }
                        let xx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                        circ_peak = circ_peak.max(lum[yy + xx]);
                    }
                }
            }
            let step_ratio = (peak - trough) / (peak + sky_sigma * 2.0).max(1e-5);
            let ring_guard = 1.0 - 0.65 * smoothstep(0.55, 0.92, step_ratio);
            let sat_guard = 1.0 - smoothstep(0.72, 0.90, circ_peak);
            let contrast_ratio =
                (circ_peak - sky_med).max(0.0) / (lum[idx] - sky_med).max(sky_sigma);
            let edge_moat_guard = 1.0 - 0.88 * smoothstep(3.2, 7.5, contrast_ratio);
            *dst = (snr * ring_guard * sat_guard * edge_moat_guard).clamp(0.0, 1.0);
        }
    });
    let mut mask_blur = vec![0.0_f32; n];
    convolve_b3_separable(&mask, &mut tmp, &mut mask_blur, w, h, 1);
    for i in 0..n {
        mask[i] = mask[i].min(mask_blur[i]);
    }
    mask
}

fn separable_sliding_max(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    let n = w * h;
    let mut row_max = vec![0.0_f32; n];
    let mut sq_max = vec![0.0_f32; n];
    let mut dq = std::collections::VecDeque::<(usize, f32)>::with_capacity(radius * 2 + 2);

    let init_x = radius.min(w.saturating_sub(1));
    for y in 0..h {
        let row = y * w;
        dq.clear();
        for x in 0..=init_x {
            let v = src[row + x];
            while dq.back().is_some_and(|&(_, bv)| bv <= v) {
                dq.pop_back();
            }
            dq.push_back((x, v));
        }
        for x in 0..w {
            if let Some(&(fx, _)) = dq.front()
                && fx + radius < x
            {
                dq.pop_front();
            }
            let rx = x + radius;
            if rx > init_x && rx < w {
                let v = src[row + rx];
                while dq.back().is_some_and(|&(_, bv)| bv <= v) {
                    dq.pop_back();
                }
                dq.push_back((rx, v));
            }
            row_max[row + x] = dq.front().map_or(src[row + x], |&(_, v)| v);
        }
    }

    let init_y = radius.min(h.saturating_sub(1));
    for x in 0..w {
        dq.clear();
        for y in 0..=init_y {
            let v = row_max[y * w + x];
            while dq.back().is_some_and(|&(_, bv)| bv <= v) {
                dq.pop_back();
            }
            dq.push_back((y, v));
        }
        for y in 0..h {
            if let Some(&(fy, _)) = dq.front()
                && fy + radius < y
            {
                dq.pop_front();
            }
            let ry = y + radius;
            if ry > init_y && ry < h {
                let v = row_max[ry * w + x];
                while dq.back().is_some_and(|&(_, bv)| bv <= v) {
                    dq.pop_back();
                }
                dq.push_back((ry, v));
            }
            sq_max[y * w + x] = dq.front().map_or(row_max[y * w + x], |&(_, v)| v);
        }
    }

    sq_max
}

#[allow(clippy::too_many_arguments)]
fn rl_plane(
    orig: &[f32],
    w: usize,
    h: usize,
    kernel: &[f32],
    radius: usize,
    mask: &[f32],
    iters: u32,
    sky_sigma: f32,
    cfg: &DeconvolutionConfig,
) -> Vec<f32> {
    let n = orig.len();
    let mut est = orig.to_vec();
    let mut conv = vec![0.0_f32; n];
    let mut ratio = vec![0.0_f32; n];
    let mut corr = vec![0.0_f32; n];
    let mut nx = vec![0.0_f32; n];
    let mut ny = vec![0.0_f32; n];

    let lambda_tv = cfg.regularization.clamp(0.0, 0.9) * 0.08;
    let eps = (sky_sigma * 0.75).max(1e-5);
    let eps2 = eps * eps;
    let amount = cfg.amount.clamp(0.0, 1.0);

    for _ in 0..iters {
        convolve_2d(&est, &mut conv, w, h, kernel, radius);
        for i in 0..n {
            let raw_ratio = (orig[i] / conv[i].max(1e-4)).clamp(0.25, 4.0);
            ratio[i] = 1.0 + mask[i] * (raw_ratio - 1.0);
        }
        convolve_2d(&ratio, &mut corr, w, h, kernel, radius);

        if lambda_tv > 1e-6 {
            for y in 0..h {
                let row = y * w;
                let yd = (y + 1).min(h - 1) * w;
                for x in 0..w {
                    let i = row + x;
                    let xr = (x + 1).min(w - 1);
                    let gx = est[row + xr] - est[i];
                    let gy = est[yd + x] - est[i];
                    let inv_norm = 1.0 / (gx * gx + gy * gy + eps2).sqrt();
                    nx[i] = gx * inv_norm;
                    ny[i] = gy * inv_norm;
                }
            }
            for y in 0..h {
                let row = y * w;
                for x in 0..w {
                    let i = row + x;
                    let dx_n = if x > 0 { nx[i] - nx[i - 1] } else { nx[i] };
                    let dy_n = if y > 0 { ny[i] - ny[i - w] } else { ny[i] };
                    let div_u = (dx_n + dy_n).clamp(-4.0, 4.0);
                    let tv_denom = (1.0 - lambda_tv * div_u).clamp(0.65, 1.45);
                    let est_rltv = (est[i] * corr[i] / tv_denom).clamp(0.0, 1.0);
                    est[i] += mask[i] * (est_rltv - est[i]);
                }
            }
        } else {
            for i in 0..n {
                let est_next = (est[i] * corr[i]).clamp(0.0, 1.0);
                est[i] += mask[i] * (est_next - est[i]);
            }
        }
    }

    if amount < 0.999 {
        for i in 0..n {
            est[i] = orig[i] + amount * (est[i] - orig[i]);
        }
    }
    est
}

fn convolve_2d(src: &[f32], dst: &mut [f32], w: usize, h: usize, kernel: &[f32], radius: usize) {
    let side = radius * 2 + 1;
    let r = radius as isize;
    let w_max = w as isize - 1;
    let h_max = h as isize - 1;

    par_for_each_row_mut(dst, w, |y, row| {
        let yi = y as isize;
        for (x, out) in row.iter_mut().enumerate() {
            let xi = x as isize;
            let mut acc = 0.0_f32;
            for ky in 0..side {
                let sy = (yi + ky as isize - r).clamp(0, h_max) as usize * w;
                let krow = ky * side;
                for kx in 0..side {
                    let sx = (xi + kx as isize - r).clamp(0, w_max) as usize;
                    acc += src[sy + sx] * kernel[krow + kx];
                }
            }
            *out = acc;
        }
    });
}

fn measure_sharpness(lum: &[f32], w: usize, h: usize, signal_floor: f32) -> f32 {
    if w < 3 || h < 3 {
        return 0.0;
    }
    let mut sum = 0.0_f64;
    let mut count = 0_u64;
    for y in 1..(h - 1) {
        let row = y * w;
        for x in 1..(w - 1) {
            let c = lum[row + x];
            if c <= signal_floor {
                continue;
            }
            let gx = (lum[row + x + 1] - lum[row + x - 1]).abs();
            let gy = (lum[(y + 1) * w + x] - lum[(y - 1) * w + x]).abs();
            sum += (gx * gx + gy * gy).sqrt() as f64;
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
    fn deconvolution_sharpens_blurred_nebula_without_sky_ringing() {
        let w = 96_u32;
        let h = 96_u32;
        let n = (w * h) as usize;
        let sky = 0.02_f32;
        let mut r = vec![sky; n];
        let mut g = vec![sky; n];
        let mut b = vec![sky; n];

        for y in 0..h {
            for x in 0..w {
                let dx = x as f32 - 48.0;
                let dy = y as f32 - 48.0;
                let ridge = 0.32 * (-(dx * dx) / 14.0 - (dy * dy) / 220.0).exp();
                let knot = 0.28 * (-((dx - 6.0).powi(2) + (dy + 4.0).powi(2)) / 5.0).exp();
                let i = y as usize * w as usize + x as usize;
                r[i] += ridge + knot;
                g[i] += ridge * 0.75 + knot * 0.9;
                b[i] += ridge * 0.9 + knot * 1.05;
            }
        }

        let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let res = deconvolve_rl(&img, &DeconvolutionConfig::default());

        assert!(
            res.sharpness_after > res.sharpness_before,
            "expected sharpness increase: {} vs {}",
            res.sharpness_after,
            res.sharpness_before
        );
        assert!((res.image.sample_pixel(3, 3).unwrap()[0] - sky).abs() < 1e-4);
    }

    #[test]
    fn deconvolution_pinpoint_bright_star_has_no_dark_ringing_moat() {
        let w = 96_u32;
        let h = 96_u32;
        let n = (w * h) as usize;
        let sky = 0.015_f32;
        let mut r = vec![sky; n];
        let mut g = vec![sky; n];
        let mut b = vec![sky; n];

        for y in 0..h {
            for x in 0..w {
                let dx = x as f32 - 48.0;
                let dy = y as f32 - 48.0;
                let star = 0.95 * (-(dx * dx + dy * dy) / (2.0 * 0.9 * 0.9)).exp();
                let i = y as usize * w as usize + x as usize;
                r[i] = (sky + star).clamp(0.0, 1.0);
                g[i] = (sky + star).clamp(0.0, 1.0);
                b[i] = (sky + star).clamp(0.0, 1.0);
            }
        }

        let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let cfg = DeconvolutionConfig {
            auto_psf: false,
            psf_sigma: 1.6,
            iterations: 10,
            amount: 0.75,
            ..Default::default()
        };
        let res = deconvolve_rl(&img, &cfg);

        for y in 36..=60_u32 {
            for x in 36..=60_u32 {
                let dx = x as f32 - 48.0;
                let dy = y as f32 - 48.0;
                let dist = (dx * dx + dy * dy).sqrt();
                if (2.5..=8.0).contains(&dist) {
                    let v = res.image.sample_pixel(x, y).unwrap()[0];
                    assert!(
                        v >= 0.85 * sky,
                        "dark moat at ({x},{y}) r={dist:.2}: {v:.5} < {:.5}",
                        0.85 * sky
                    );
                }
            }
        }
    }

    #[test]
    fn deconvolution_bright_star_on_nebula_has_no_dark_ring() {
        let w = 96_u32;
        let h = 96_u32;
        let n = (w * h) as usize;
        let sky = 0.015_f32;
        let neb = 0.15_f32;
        let mut r = vec![sky; n];
        let mut g = vec![sky; n];
        let mut b = vec![sky; n];

        for y in 0..h {
            for x in 0..w {
                let base = if x < 32 { sky } else { neb };
                let dx = x as f32 - 64.0;
                let dy = y as f32 - 48.0;
                let star = 0.85 * (-(dx * dx + dy * dy) / (2.0 * 0.9 * 0.9)).exp();
                let i = y as usize * w as usize + x as usize;
                let v = (base + star).clamp(0.0, 1.0);
                r[i] = v;
                g[i] = v;
                b[i] = v;
            }
        }

        let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let cfg = DeconvolutionConfig {
            auto_psf: false,
            psf_sigma: 2.2,
            iterations: 10,
            amount: 0.75,
            ..Default::default()
        };
        let res = deconvolve_rl(&img, &cfg);

        for y in 34..=62_u32 {
            for x in 50..=78_u32 {
                let dx = x as f32 - 64.0;
                let dy = y as f32 - 48.0;
                let dist = (dx * dx + dy * dy).sqrt();
                if (2.5..=12.0).contains(&dist) {
                    let v = res.image.sample_pixel(x, y).unwrap()[0];
                    assert!(
                        v >= 0.90 * neb,
                        "dark ring on nebula at ({x},{y}) r={dist:.2}: {v:.5} < {:.5}",
                        0.90 * neb
                    );
                }
            }
        }
    }
}
