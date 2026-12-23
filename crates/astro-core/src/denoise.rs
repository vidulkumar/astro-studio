//! Step 10: 4–6 Scale À Trous Wavelet Transform Denoise with Linear Luma/Chroma Split (Starless).

use serde::{Deserialize, Serialize};

use crate::background::PollutionMask;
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
            Self::ATrousWavelets => "Multi-Scale À Trous Wavelets",
            Self::CustomOnnx => "Custom ONNX Slot (Local OPFS Cache)",
        }
    }
}

fn default_chroma_scales() -> u8 {
    5
}

fn default_pollution_boost() -> f32 {
    0.45
}

fn default_grain_preserve() -> f32 {
    0.15
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DenoiseConfig {
    pub enabled: bool,
    pub engine: DenoiseEngine,
    pub strength: f32,
    pub luma_strength: f32,
    pub chroma_strength: f32,
    pub detail_preserve: f32,
    #[serde(default = "default_chroma_scales")]
    pub chroma_scales: u8,
    pub shadow_boost: f32,
    #[serde(default = "default_pollution_boost")]
    pub pollution_boost: f32,
    #[serde(default = "default_grain_preserve")]
    pub grain_preserve: f32,
}

impl Default for DenoiseConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            engine: DenoiseEngine::ATrousWavelets,
            strength: 0.68,
            luma_strength: 0.85,
            chroma_strength: 0.90,
            detail_preserve: 0.55,
            chroma_scales: 5,
            shadow_boost: 0.55,
            pollution_boost: 0.45,
            grain_preserve: default_grain_preserve(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DenoiseResult {
    pub image: AstroImage,
    pub noise_before: f32,
    pub noise_after: f32,
}

pub(crate) const B3_NOISE_FACTORS: [f32; 6] = [
    0.890_796, 0.200_664, 0.085_507, 0.041_217, 0.020_425, 0.010_185,
];

const LUMA_SCALE_SIGMAS_4: &[f32] = &[3.6, 2.2, 1.15, 0.55];
const SCALE_SIGMAS_4: &[f32] = &[3.8, 2.6, 1.8, 1.1];
const SCALE_SIGMAS_5: &[f32] = &[3.8, 2.6, 1.8, 1.2, 0.75];
const SCALE_SIGMAS_6: &[f32] = &[3.8, 2.6, 1.8, 1.2, 0.85, 0.60];

pub(crate) fn scale_sigmas_for_count(scales: u8, w: usize, h: usize) -> &'static [f32] {
    let min_dim = w.min(h);
    let max_safe = if min_dim >= 64 {
        scales.clamp(4, 6)
    } else if min_dim >= 32 {
        scales.clamp(4, 5)
    } else {
        4
    };
    match max_safe {
        6 => SCALE_SIGMAS_6,
        5 => SCALE_SIGMAS_5,
        _ => SCALE_SIGMAS_4,
    }
}

/// Applies multi-scale B3-spline À Trous wavelet denoising without a pollution mask.
pub fn denoise_wavelets(img: &AstroImage, cfg: &DenoiseConfig) -> DenoiseResult {
    denoise_wavelets_with_mask(img, cfg, None)
}

/// Applies multi-scale B3-spline À Trous wavelet denoising guided by blurred inverse-luminance
/// and Step 5's optional `PollutionMask`.
pub fn denoise_wavelets_with_mask(
    img: &AstroImage,
    cfg: &DenoiseConfig,
    mask: Option<&PollutionMask>,
) -> DenoiseResult {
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
    let noise_sigma = (noise_before / B3_NOISE_FACTORS[0]).max(1e-6);

    // Smooth guide luminance prevents isolated bright noise spikes in dust lanes from dodging smoothing.
    let mut tmp = vec![0.0_f32; n];
    let mut y_guide = vec![0.0_f32; n];
    convolve_b3_separable(&y_in, &mut tmp, &mut y_guide, w, h, 4);

    let sky_y_med = strided_median(&y_guide, 16_384);
    let sky_floor = sky_y_med.max(noise_sigma * 2.0).max(1e-5);
    let strength = cfg.strength.clamp(0.0, 1.0);
    let luma_gain = cfg.luma_strength.clamp(0.0, 1.5);
    let chroma_gain = cfg.chroma_strength.clamp(0.0, 1.5);
    let detail_preserve = cfg.detail_preserve.clamp(0.0, 1.0);
    let shadow_boost = cfg.shadow_boost.clamp(0.0, 1.0);
    let poll_boost = cfg.pollution_boost.clamp(0.0, 1.0);
    let grain_preserve = cfg.grain_preserve.clamp(0.0, 0.5);
    let active_mask = mask.filter(|m| m.is_active());

    let mut luma_weights = Vec::with_capacity(n);
    let mut chroma_weights = Vec::with_capacity(n);
    let mut hi_map = Vec::with_capacity(n);
    let inv_w = 1.0 / (w.saturating_sub(1)).max(1) as f32;
    let inv_h = 1.0 / (h.saturating_sub(1)).max(1) as f32;

    for y in 0..h {
        let ny = y as f32 * inv_h;
        let row = y * w;
        for x in 0..w {
            let i = row + x;
            let ex = (y_guide[i] - sky_y_med).max(0.0);
            let hi = smoothstep(noise_sigma * 1.4, (noise_sigma * 6.5).max(1e-4), ex);
            let dark_t = 1.0 - smoothstep(0.0, (noise_sigma * 3.0).max(1e-4), ex);
            let p_score = active_mask
                .map(|m| m.sample_score(x as f32 * inv_w, ny))
                .unwrap_or(0.0);
            let shadow_mult = 1.0 + shadow_boost * 0.85 * dark_t + poll_boost * 0.45 * p_score;
            let poisson = (1.0 + (ex / sky_floor).min(3.0) * 0.25).sqrt();
            let lw = (shadow_mult * poisson * (1.0 - detail_preserve * 0.80 * hi)).max(0.15);
            let cw = (1.0 + shadow_boost * 0.70 * dark_t + poll_boost * 0.90 * p_score).min(2.35);
            luma_weights.push(lw);
            chroma_weights.push(cw);
            hi_map.push(hi);
        }
    }

    let chroma_sigmas = scale_sigmas_for_count(cfg.chroma_scales, w, h);
    let mut y_out = denoise_plane_atrous(
        &y_in,
        w,
        h,
        strength * luma_gain,
        &luma_weights,
        LUMA_SCALE_SIGMAS_4,
        true,
    );
    if grain_preserve > 1e-4 {
        for i in 0..n {
            let gp = grain_preserve * (0.35 + 0.65 * hi_map[i]);
            y_out[i] = y_out[i] * (1.0 - gp) + y_in[i] * gp;
        }
    }
    let u_out = denoise_plane_atrous(
        &u_in,
        w,
        h,
        strength * chroma_gain,
        &chroma_weights,
        chroma_sigmas,
        false,
    );
    let v_out = denoise_plane_atrous(
        &v_in,
        w,
        h,
        strength * chroma_gain,
        &chroma_weights,
        chroma_sigmas,
        false,
    );

    let noise_after = strided_mad(&detail_scale0(&y_out, w, h), 16_384);
    let image = yuv_linear_to_rgb(img, &y_out, &u_out, &v_out);

    DenoiseResult {
        image,
        noise_before,
        noise_after,
    }
}

pub(crate) fn denoise_plane_atrous(
    plane: &[f32],
    w: usize,
    h: usize,
    gain: f32,
    weight_map: &[f32],
    scale_sigmas: &[f32],
    white_noise_scaling: bool,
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
    let mut sigma_0 = 0.0_f32;

    for (scale, &k_sigma) in scale_sigmas.iter().enumerate() {
        let stride = 1_usize << scale;
        convolve_b3_separable(&current, &mut tmp, &mut smoothed, w, h, stride);

        for i in 0..n {
            detail[i] = current[i] - smoothed[i];
        }
        if scale == 0 {
            sigma_0 = strided_mad(&detail, 16_384) / B3_NOISE_FACTORS[0];
        }
        let expected = sigma_0 * B3_NOISE_FACTORS[scale.min(5)];
        let sigma = if white_noise_scaling {
            expected
        } else {
            expected.max(strided_mad(&detail, 16_384))
        };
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

pub(crate) fn detail_scale0(plane: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut tmp = vec![0.0_f32; plane.len()];
    let mut smoothed = vec![0.0_f32; plane.len()];
    convolve_b3_separable(plane, &mut tmp, &mut smoothed, w, h, 1);
    plane.iter().zip(&smoothed).map(|(&a, &b)| a - b).collect()
}

pub(crate) fn convolve_b3_separable(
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
    use crate::background::pollution::build_pollution_mask;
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
        assert!(y_out.noise_after < y_out.noise_before * 0.65);
        assert!(y_out.image.sample_pixel(64, 64).unwrap()[0] > 0.30);

        let disabled = DenoiseConfig {
            enabled: false,
            ..Default::default()
        };
        let noop = denoise_wavelets(&noisy, &disabled);
        assert_eq!(noop.image.r, noisy.r);
    }

    #[test]
    fn six_scale_and_pollution_mask_smooth_large_blotches() {
        let (w, h) = (128_u32, 128_u32);
        let n = (w * h) as usize;
        let mut r = vec![0.04_f32; n];
        let mut g = vec![0.04_f32; n];
        let mut b = vec![0.04_f32; n];

        for y in 0..h as usize {
            let yn = y as f32 / (h - 1) as f32;
            for x in 0..w as usize {
                let bot_lp = yn.powi(2) * 0.20;
                let blotch = (((x as f32 * 0.25).sin()) * ((y as f32 * 0.25).cos())) * 0.030;
                let i = y * w as usize + x;
                r[i] = (0.04 + bot_lp + blotch).clamp(0.0, 1.0);
                g[i] = (0.04 + bot_lp * 0.65 - blotch * 0.8).clamp(0.0, 1.0);
                b[i] = (0.04 + bot_lp * 0.35 + blotch * 1.1).clamp(0.0, 1.0);
            }
        }
        let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default()).unwrap();
        let mask = build_pollution_mask(&img, 0.2);
        let res = denoise_wavelets_with_mask(
            &img,
            &DenoiseConfig {
                chroma_scales: 6,
                chroma_strength: 1.35,
                pollution_boost: 0.85,
                shadow_boost: 0.75,
                strength: 0.85,
                ..Default::default()
            },
            Some(&mask),
        );
        let row_diff_sum = |target: &AstroImage| -> f32 {
            let mut acc = 0.0_f32;
            let y = 116_usize;
            for x in 8..112 {
                let i = y * 128 + x;
                let j = i + 4;
                let c0 = target.r[i] - target.b[i];
                let c1 = target.r[j] - target.b[j];
                acc += (c0 - c1).abs();
            }
            acc
        };
        let bot_in = row_diff_sum(&img);
        let bot_out = row_diff_sum(&res.image);
        assert!(bot_out < bot_in * 0.55, "blotch variation {bot_in} -> {bot_out}");
    }

    #[test]
    fn heavy_denoise_preserves_monotonic_gaussian_peak_and_stf_thumbnail() {
        let (w, h) = (192_u32, 128_u32);
        let n = (w * h) as usize;
        let mut r = vec![0.0_f32; n];
        let mut g = vec![0.0_f32; n];
        let mut b = vec![0.0_f32; n];
        let mut seed = 0x517c_c1b7_2722_0a95_u64;
        for y in 0..h as usize {
            let yn = y as f32 / (h - 1) as f32;
            for x in 0..w as usize {
                let xn = x as f32 / (w - 1) as f32;
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let grain = ((seed >> 40) as f32 / 16_777_216.0 - 0.5) * 0.032;
                let dx = xn - 0.5;
                let dy = yn - 0.5;
                let neb = 0.16 * (-(dx * dx + dy * dy) / (2.0 * 0.13 * 0.13)).exp();
                let i = y * w as usize + x;
                r[i] = (0.02 + neb * 0.95 + grain).clamp(0.0, 1.0);
                g[i] = (0.02 + neb * 0.72 + grain).clamp(0.0, 1.0);
                b[i] = (0.02 + neb * 0.88 + grain).clamp(0.0, 1.0);
            }
        }
        let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default()).unwrap();
        let res = denoise_wavelets_with_mask(
            &img,
            &DenoiseConfig {
                strength: 0.78,
                luma_strength: 1.05,
                chroma_strength: 1.25,
                chroma_scales: 6,
                shadow_boost: 0.65,
                detail_preserve: 0.50,
                ..Default::default()
            },
            None,
        );
        let c = res.image.sample_pixel(96, 64).unwrap();
        let ring = res.image.sample_pixel(72, 64).unwrap();
        let sky = res.image.sample_pixel(20, 20).unwrap();
        assert!(c[0] > ring[0] && ring[0] > sky[0], "non-monotonic peak: c={c:?} ring={ring:?} sky={sky:?}");

        let st = crate::stats::compute_stats(&res.image);
        let stf = crate::stf::compute_auto_stf(&st, &crate::stf::StfConfig::default());
        let sc = crate::stf::apply_stf_cpu(c, &stf);
        let sring = crate::stf::apply_stf_cpu(ring, &stf);
        assert!(sc[0] >= sring[0] * 0.98, "stf inverted: sc={sc:?} sring={sring:?} stf={stf:?} st={st:?}");
    }
}
