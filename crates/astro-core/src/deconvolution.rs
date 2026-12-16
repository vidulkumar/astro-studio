//! Step 8: Regularized Richardson-Lucy Deconvolution with Synthetic Moffat PSF (Linear).

use serde::{Deserialize, Serialize};

use crate::color_space::{rec709_luma, smoothstep};
use crate::image::AstroImage;
use crate::parallel::par_for_each_row_mut;
use crate::stats::compute_stats;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeconvolutionConfig {
    pub enabled: bool,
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
            psf_sigma: 1.15,
            moffat_beta: 2.5,
            iterations: 8,
            regularization: 0.18,
            dering_threshold: 1.8,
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

/// Applies regularized Richardson-Lucy deconvolution with noise-protected deringing.
pub fn deconvolve_rl(img: &AstroImage, cfg: &DeconvolutionConfig) -> DeconvolutionResult {
    let w = img.width as usize;
    let h = img.height as usize;
    let lum: Vec<f32> = (0..img.pixel_count())
        .map(|i| rec709_luma([img.r[i], img.g[i], img.b[i]]))
        .collect();

    let stats = compute_stats(img);
    let sky_med = rec709_luma([
        stats.channels[0].median,
        stats.channels[1].median,
        stats.channels[2].median,
    ]);
    let sky_mad = rec709_luma([
        stats.channels[0].mad,
        stats.channels[1].mad,
        stats.channels[2].mad,
    ])
    .max(1e-5);

    let sharpness_before = measure_sharpness(&lum, w, h, sky_med + sky_mad);

    if !cfg.enabled || cfg.amount <= 1e-4 || cfg.iterations == 0 || w < 4 || h < 4 {
        return DeconvolutionResult {
            image: img.clone(),
            sharpness_before,
            sharpness_after: sharpness_before,
            iterations_run: 0,
        };
    }

    let kernel = build_moffat_1d_kernel(cfg.psf_sigma, cfg.moffat_beta);
    let mask = build_dering_mask(&lum, w, h, sky_med, sky_mad, cfg.dering_threshold);
    let iters = cfg.iterations.clamp(1, 30);

    let out = if cfg.luminance_only {
        let deconv_lum = rl_plane(&lum, w, h, &kernel, &mask, iters, cfg);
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
        let r_out = rl_plane(&img.r, w, h, &kernel, &mask, iters, cfg);
        let g_out = rl_plane(&img.g, w, h, &kernel, &mask, iters, cfg);
        let b_out = rl_plane(&img.b, w, h, &kernel, &mask, iters, cfg);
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
    let sharpness_after = measure_sharpness(&out_lum, w, h, sky_med + sky_mad);

    DeconvolutionResult {
        image: out,
        sharpness_before,
        sharpness_after,
        iterations_run: iters,
    }
}

fn build_moffat_1d_kernel(psf_sigma: f32, beta: f32) -> Vec<f32> {
    let sigma = psf_sigma.clamp(0.4, 6.0);
    let b = beta.clamp(1.5, 6.0);
    let alpha = sigma * (1.28 + 0.08 * b);
    let radius = (sigma * 2.5).ceil().clamp(2.0, 12.0) as isize;

    let mut weights = Vec::with_capacity((radius * 2 + 1) as usize);
    let mut sum = 0.0_f32;
    for d in -radius..=radius {
        let x = d as f32 / alpha;
        let w = (1.0 + x * x).powf(-b);
        weights.push(w);
        sum += w;
    }
    let inv = 1.0 / sum.max(1e-6);
    for w in &mut weights {
        *w *= inv;
    }
    weights
}

fn build_dering_mask(
    lum: &[f32],
    w: usize,
    h: usize,
    sky_med: f32,
    sky_mad: f32,
    dering_sigma: f32,
) -> Vec<f32> {
    let low = sky_med + 0.6 * sky_mad;
    let high = sky_med + (dering_sigma.clamp(0.3, 6.0) + 1.2) * sky_mad;
    let mut mask = vec![0.0_f32; w * h];

    par_for_each_row_mut(&mut mask, w, |y, row| {
        for (x, dst) in row.iter_mut().enumerate() {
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
            let snr = smoothstep(low, high, lum[y * w + x]);
            let step_ratio = (peak - trough) / (peak + sky_mad * 2.0).max(1e-5);
            let ring_guard = 1.0 - 0.55 * smoothstep(0.55, 0.92, step_ratio);
            *dst = (snr * ring_guard).clamp(0.0, 1.0);
        }
    });
    mask
}

fn rl_plane(
    orig: &[f32],
    w: usize,
    h: usize,
    kernel: &[f32],
    mask: &[f32],
    iters: u32,
    cfg: &DeconvolutionConfig,
) -> Vec<f32> {
    let n = orig.len();
    let mut est = orig.to_vec();
    let mut tmp = vec![0.0_f32; n];
    let mut conv = vec![0.0_f32; n];
    let mut ratio = vec![0.0_f32; n];
    let mut corr = vec![0.0_f32; n];

    let damp = 1.0 - cfg.regularization.clamp(0.0, 0.9) * 0.55;
    let amount = cfg.amount.clamp(0.0, 1.0);

    for _ in 0..iters {
        convolve_separable(&est, &mut tmp, &mut conv, w, h, kernel);
        for i in 0..n {
            ratio[i] = orig[i] / conv[i].max(1e-4);
        }
        convolve_separable(&ratio, &mut tmp, &mut corr, w, h, kernel);
        for i in 0..n {
            let weight = (mask[i] * damp).clamp(0.0, 1.0);
            let mult = 1.0 + weight * (corr[i] - 1.0);
            est[i] = (est[i] * mult).clamp(0.0, 1.0);
        }
    }

    if amount < 0.999 {
        for i in 0..n {
            est[i] = orig[i] + amount * (est[i] - orig[i]);
        }
    }
    est
}

fn convolve_separable(
    src: &[f32],
    tmp: &mut [f32],
    dst: &mut [f32],
    w: usize,
    h: usize,
    kernel: &[f32],
) {
    let radius = (kernel.len() / 2) as isize;
    par_for_each_row_mut(tmp, w, |y, row| {
        let base = y * w;
        for (x, out) in row.iter_mut().enumerate() {
            let mut acc = 0.0_f32;
            for (ki, &kw) in kernel.iter().enumerate() {
                let sx = (x as isize + ki as isize - radius).clamp(0, w as isize - 1) as usize;
                acc += src[base + sx] * kw;
            }
            *out = acc;
        }
    });

    par_for_each_row_mut(dst, w, |y, row| {
        for (x, out) in row.iter_mut().enumerate() {
            let mut acc = 0.0_f32;
            for (ki, &kw) in kernel.iter().enumerate() {
                let sy = (y as isize + ki as isize - radius).clamp(0, h as isize - 1) as usize;
                acc += tmp[sy * w + x] * kw;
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
}
