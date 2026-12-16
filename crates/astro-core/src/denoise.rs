//! Step 9: 4-Scale À Trous Wavelet Transform Denoise with Linear Luma/Chroma Split (Starless).

use serde::{Deserialize, Serialize};

use crate::color_space::{rec709_luma, smoothstep};
use crate::image::AstroImage;
use crate::parallel::par_for_each_row_mut;
use crate::stats::{strided_mad, strided_median};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DenoiseEngine {
    #[default]
    ATrousWavelets,
    CustomOnnx,
}

impl DenoiseEngine {
    pub const ALL: [Self; 2] = [Self::ATrousWavelets, Self::CustomOnnx];

    pub const fn label(self) -> &'static str {
        match self {
            Self::ATrousWavelets => "4-Scale À Trous Wavelets",
            Self::CustomOnnx => "Custom ONNX (WebGPU/OPFS)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DenoiseConfig {
    pub enabled: bool,
    pub engine: DenoiseEngine,
    pub strength: f32,
    pub luma_strength: f32,
    pub chroma_strength: f32,
    pub detail_preserve: f32,
    pub chroma_coarse_scale: bool,
    pub shadow_boost: f32,
}

impl Default for DenoiseConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            engine: DenoiseEngine::ATrousWavelets,
            strength: 0.55,
            luma_strength: 0.65,
            chroma_strength: 0.85,
            detail_preserve: 0.55,
            chroma_coarse_scale: true,
            shadow_boost: 0.35,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DenoiseResult {
    pub image: AstroImage,
    pub noise_before: f32,
    pub noise_after: f32,
}

const SCALE_SIGMAS_4: &[f32] = &[3.2, 2.2, 1.35, 0.75];
const SCALE_SIGMAS_5: &[f32] = &[3.2, 2.2, 1.45, 0.95, 0.60];

/// Applies a 4/5-scale B3-spline À Trous wavelet transform with separate luminance & chrominance shrinkage.
pub fn denoise_wavelets(img: &AstroImage, cfg: &DenoiseConfig) -> DenoiseResult {
    let w = img.width as usize;
    let h = img.height as usize;
    let n = img.pixel_count();

    if !cfg.enabled || cfg.strength <= 1e-4 || w < 8 || h < 8 {
        return DenoiseResult {
            image: img.clone(),
            noise_before: 0.0,
            noise_after: 0.0,
        };
    }

    let (y_in, u_in, v_in) = rgb_to_yuv_linear(img);
    let y_w0 = detail_scale0(&y_in, w, h);
    let noise_before = strided_mad(&y_w0, 16_384);

    let sky_y_med = strided_median(&y_in, 16_384);
    let strength = cfg.strength.clamp(0.0, 1.0);
    let luma_gain = cfg.luma_strength.clamp(0.0, 1.5);
    let chroma_gain = cfg.chroma_strength.clamp(0.0, 1.5);
    let detail_preserve = cfg.detail_preserve.clamp(0.0, 1.0);
    let shadow_boost = cfg.shadow_boost.clamp(0.0, 1.0);

    let mut luma_weights = Vec::with_capacity(n);
    let mut chroma_weights = Vec::with_capacity(n);
    for &yv in &y_in {
        let ex = (yv - sky_y_med).max(0.0);
        let hi = smoothstep(noise_before * 2.5, (noise_before * 9.0).max(0.03), ex);
        let dark_t = 1.0 - smoothstep(0.0, (noise_before * 3.0).max(0.015), ex);
        let shadow_mult = 1.0 + shadow_boost * 0.85 * dark_t;
        luma_weights.push((shadow_mult * (1.0 - detail_preserve * 0.80 * hi)).max(0.15));
        chroma_weights.push((1.0 + shadow_boost * 0.70 * dark_t).min(1.85));
    }

    let chroma_sigmas = if cfg.chroma_coarse_scale && w >= 32 && h >= 32 {
        SCALE_SIGMAS_5
    } else {
        SCALE_SIGMAS_4
    };

    let y_out = denoise_plane_atrous(&y_in, w, h, strength * luma_gain, &luma_weights, SCALE_SIGMAS_4);
    let u_out = denoise_plane_atrous(&u_in, w, h, strength * chroma_gain, &chroma_weights, chroma_sigmas);
    let v_out = denoise_plane_atrous(&v_in, w, h, strength * chroma_gain, &chroma_weights, chroma_sigmas);

    let noise_after = strided_mad(&detail_scale0(&y_out, w, h), 16_384);
    let image = yuv_linear_to_rgb(img, &y_out, &u_out, &v_out);

    DenoiseResult {
        image,
        noise_before,
        noise_after,
    }
}

fn denoise_plane_atrous(
    plane: &[f32],
    w: usize,
    h: usize,
    gain: f32,
    weight_map: &[f32],
    scale_sigmas: &[f32],
) -> Vec<f32> {
    let n = plane.len();
    if gain <= 1e-5 {
        return plane.to_vec();
    }

    let mut current = plane.to_vec();
    let mut tmp = vec![0.0_f32; n];
    let mut smoothed = vec![0.0_f32; n];
    let mut detail = vec![0.0_f32; n];
    let mut kept_details = vec![0.0_f32; n];

    for (scale, &k_sigma) in scale_sigmas.iter().enumerate() {
        let stride = 1_usize << scale;
        convolve_b3_separable(&current, &mut tmp, &mut smoothed, w, h, stride);

        for i in 0..n {
            detail[i] = current[i] - smoothed[i];
        }
        let sigma = strided_mad(&detail, 16_384);
        let thr = sigma * k_sigma * gain;

        for i in 0..n {
            kept_details[i] += soft_shrink(detail[i], thr * weight_map[i]);
        }
        std::mem::swap(&mut current, &mut smoothed);
    }

    for i in 0..n {
        current[i] += kept_details[i];
    }
    current
}

#[inline]
fn soft_shrink(val: f32, thr: f32) -> f32 {
    if thr <= 0.0 {
        return val;
    }
    if val > thr {
        val - thr
    } else if val < -thr {
        val + thr
    } else {
        0.0
    }
}

fn detail_scale0(plane: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut tmp = vec![0.0_f32; plane.len()];
    let mut smoothed = vec![0.0_f32; plane.len()];
    convolve_b3_separable(plane, &mut tmp, &mut smoothed, w, h, 1);
    plane.iter().zip(&smoothed).map(|(&a, &b)| a - b).collect()
}

fn convolve_b3_separable(
    src: &[f32],
    tmp: &mut [f32],
    dst: &mut [f32],
    w: usize,
    h: usize,
    stride: usize,
) {
    const K: [f32; 5] = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];
    let s = stride as isize;
    let w_max = (w as isize - 1).max(0);
    let h_max = (h as isize - 1).max(0);

    par_for_each_row_mut(tmp, w, |y, row| {
        let base = y * w;
        for (x, out) in row.iter_mut().enumerate() {
            let xi = x as isize;
            let mut acc = 0.0_f32;
            for (ki, &kw) in K.iter().enumerate() {
                let off = (ki as isize - 2) * s;
                let sx = (xi + off).clamp(0, w_max) as usize;
                acc += src[base + sx] * kw;
            }
            *out = acc;
        }
    });

    par_for_each_row_mut(dst, w, |y, row| {
        let yi = y as isize;
        let ys = [
            (yi - 2 * s).clamp(0, h_max) as usize * w,
            (yi - s).clamp(0, h_max) as usize * w,
            (yi.clamp(0, h_max) as usize) * w,
            (yi + s).clamp(0, h_max) as usize * w,
            (yi + 2 * s).clamp(0, h_max) as usize * w,
        ];
        for (x, out) in row.iter_mut().enumerate() {
            *out = tmp[ys[0] + x] * K[0]
                + tmp[ys[1] + x] * K[1]
                + tmp[ys[2] + x] * K[2]
                + tmp[ys[3] + x] * K[3]
                + tmp[ys[4] + x] * K[4];
        }
    });
}

fn rgb_to_yuv_linear(img: &AstroImage) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let n = img.pixel_count();
    let mut y = Vec::with_capacity(n);
    let mut u = Vec::with_capacity(n);
    let mut v = Vec::with_capacity(n);
    for i in 0..n {
        let rv = img.r[i];
        let gv = img.g[i];
        let bv = img.b[i];
        let lum = rec709_luma([rv, gv, bv]);
        y.push(lum);
        u.push(rv - lum);
        v.push(bv - lum);
    }
    (y, u, v)
}

fn yuv_linear_to_rgb(img: &AstroImage, y: &[f32], u: &[f32], v: &[f32]) -> AstroImage {
    let n = img.pixel_count();
    let mut r = Vec::with_capacity(n);
    let mut g = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);
    for i in 0..n {
        let yv = y[i];
        let rv = (yv + u[i]).clamp(0.0, 1.0);
        let bv = (yv + v[i]).clamp(0.0, 1.0);
        let gv = ((yv - 0.2126 * rv - 0.0722 * bv) / 0.7152).clamp(0.0, 1.0);
        r.push(rv);
        g.push(gv);
        b.push(bv);
    }
    AstroImage::from_planes(
        img.width,
        img.height,
        r,
        g,
        b,
        img.color_space,
        img.metadata.clone(),
    )
    .expect("denoised dimensions valid")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{ColorSpace, ImageMetadata};

    #[test]
    fn wavelet_denoise_reduces_sky_noise_while_preserving_nebula_signal() {
        let w = 128_u32;
        let h = 128_u32;
        let n = (w * h) as usize;
        let mut r = vec![0.0_f32; n];
        let mut g = vec![0.0_f32; n];
        let mut b = vec![0.0_f32; n];

        let mut seed = 0x1234_5678_9abc_def0_u64;
        for y in 0..h {
            for x in 0..w {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let noise = ((seed >> 40) as f32 / (1_u32 << 24) as f32 - 0.5) * 0.04;
                let dx = x as f32 - 64.0;
                let dy = y as f32 - 64.0;
                let neb = 0.05 + 0.30 * (-(dx * dx + dy * dy) / (2.0 * 24.0 * 24.0)).exp();
                let i = y as usize * w as usize + x as usize;
                r[i] = (neb + noise).clamp(0.0, 1.0);
                g[i] = (neb * 0.9 - noise * 0.8).clamp(0.0, 1.0);
                b[i] = (neb * 1.05 + noise * 0.9).clamp(0.0, 1.0);
            }
        }

        let noisy = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
    let y_out = denoise_wavelets(&noisy, &DenoiseConfig::default());
        assert!(
            y_out.noise_after < y_out.noise_before * 0.65,
            "before={} after={}",
            y_out.noise_before,
            y_out.noise_after
        );
        // Bright nebula center stays bright.
        assert!(y_out.image.sample_pixel(64, 64).unwrap()[0] > 0.30);

        let disabled = DenoiseConfig {
            enabled: false,
            ..Default::default()
        };
        let noop = denoise_wavelets(&noisy, &disabled);
        assert_eq!(noop.image.r, noisy.r);
        assert_eq!(noop.image.g, noisy.g);
        assert_eq!(noop.image.b, noisy.b);
    }

    #[test]
    fn coarse_chroma_scale_and_shadow_boost_smooth_color_blotches() {
        let w = 128_u32;
        let h = 128_u32;
        let n = (w * h) as usize;
        let mut r = vec![0.04_f32; n];
        let mut g = vec![0.04_f32; n];
        let mut b = vec![0.04_f32; n];

        for y in 0..h as usize {
            for x in 0..w as usize {
                // Broad ~10px chromatic blotch pattern in shadows + centered nebula.
                let blotch = (((x as f32 * 0.45).sin()) * ((y as f32 * 0.45).cos())) * 0.025;
                let dx = x as f32 - 64.0;
                let dy = y as f32 - 64.0;
                let neb = 0.35 * (-(dx * dx + dy * dy) / (2.0 * 16.0 * 16.0)).exp();
                let i = y * w as usize + x;
                r[i] = (0.04 + neb + blotch).clamp(0.0, 1.0);
                g[i] = (0.04 + neb - blotch * 0.8).clamp(0.0, 1.0);
                b[i] = (0.04 + neb + blotch * 1.1).clamp(0.0, 1.0);
            }
        }
        let blotchy = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default()).unwrap();
        let cfg = DenoiseConfig {
            enabled: true,
            strength: 0.80,
            luma_strength: 0.70,
            chroma_strength: 1.35,
            detail_preserve: 0.50,
            chroma_coarse_scale: true,
            shadow_boost: 0.75,
            ..Default::default()
        };
        let res = denoise_wavelets(&blotchy, &cfg);
        assert!(res.noise_after < res.noise_before * 0.55);
        // Shadow chroma spread shrinks significantly.
        let spread_in: f32 = (0..32)
            .map(|x| (blotchy.r[10 * 128 + x] - blotchy.b[10 * 128 + x]).abs())
            .sum();
        let spread_out: f32 = (0..32)
            .map(|x| (res.image.r[10 * 128 + x] - res.image.b[10 * 128 + x]).abs())
            .sum();
        assert!(spread_out < spread_in * 0.65, "spread {spread_in} -> {spread_out}");
        assert!(res.image.sample_pixel(64, 64).unwrap()[0] > 0.32);
    }
}
