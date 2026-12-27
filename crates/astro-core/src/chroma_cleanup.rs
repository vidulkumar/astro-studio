//! Step 12: Post-Stretch CIELAB Chroma-Only Multi-Scale À Trous Wavelet Cleanup (Starless).
//! Crushes 10–30px chromatic blotches in dark shadows & polluted zones, with optional sky-masked `L*` denoising (default `luma_denoise = 0.35`).

use serde::{Deserialize, Serialize};

use crate::background::PollutionMask;
use crate::color_space::{lab_to_linear_rgb, lab_to_rgb, linear_rgb_to_lab, rgb_to_lab, smoothstep};
use crate::denoise::{
    B3_NOISE_FACTORS, convolve_b3_separable, denoise_plane_atrous, detail_scale0,
    scale_sigmas_for_count,
};
use crate::image::{AstroImage, ColorSpace};
use crate::stats::strided_mad;

fn default_luma_denoise() -> f32 {
    0.35
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChromaCleanupConfig {
    pub enabled: bool,
    pub strength: f32,
    pub scales: u8,
    pub shadow_focus: f32,
    pub pollution_boost: f32,
    pub protect_bright: f32,
    #[serde(default = "default_luma_denoise")]
    pub luma_denoise: f32,
}

impl Default for ChromaCleanupConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            strength: 0.65,
            scales: 5,
            shadow_focus: 0.65,
            pollution_boost: 0.60,
            protect_bright: 0.55,
            luma_denoise: default_luma_denoise(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChromaCleanupResult {
    pub image: AstroImage,
    pub chroma_noise_before: f32,
    pub chroma_noise_after: f32,
}

/// Applies mask-guided multi-scale CIELAB `a*/b*` chroma denoising plus an optional
/// strictly sky-masked `L*` post-stretch luminance noise reduction pass.
pub fn apply_chroma_cleanup(
    img: &AstroImage,
    cfg: &ChromaCleanupConfig,
    mask: Option<&PollutionMask>,
) -> ChromaCleanupResult {
    let w = img.width as usize;
    let h = img.height as usize;
    let n = img.pixel_count();

    if !cfg.enabled || (cfg.strength <= 1e-4 && cfg.luma_denoise <= 1e-4) || w < 8 || h < 8 {
        return ChromaCleanupResult {
            image: img.clone(),
            chroma_noise_before: 0.0,
            chroma_noise_after: 0.0,
        };
    }

    let is_linear = img.color_space == ColorSpace::Linear;
    let mut l_plane = Vec::with_capacity(n);
    let mut a_plane = Vec::with_capacity(n);
    let mut b_plane = Vec::with_capacity(n);

    for i in 0..n {
        let px = [img.r[i], img.g[i], img.b[i]];
        let lab = if is_linear {
            linear_rgb_to_lab(px)
        } else {
            rgb_to_lab(px)
        };
        l_plane.push(lab[0]);
        a_plane.push(lab[1]);
        b_plane.push(lab[2]);
    }

    let before_a = strided_mad(&detail_scale0(&a_plane, w, h), 16_384);
    let before_b = strided_mad(&detail_scale0(&b_plane, w, h), 16_384);
    let chroma_noise_before = 0.5 * (before_a + before_b);

    let mut tmp = vec![0.0_f32; n];
    let mut l_blur = vec![0.0_f32; n];
    convolve_b3_separable(&l_plane, &mut tmp, &mut l_blur, w, h, 4);

    let active_mask = mask.filter(|m| m.is_active());
    let shadow_focus = cfg.shadow_focus.clamp(0.0, 1.0);
    let poll_boost = cfg.pollution_boost.clamp(0.0, 1.0);
    let protect_bright = cfg.protect_bright.clamp(0.0, 1.0);

    let mut weights = Vec::with_capacity(n);
    let inv_w = 1.0 / (w.saturating_sub(1)).max(1) as f32;
    let inv_h = 1.0 / (h.saturating_sub(1)).max(1) as f32;

    for y in 0..h {
        let ny = y as f32 * inv_h;
        let row = y * w;
        for x in 0..w {
            let lb = l_blur[row + x];
            let bright_guard = 1.0 - protect_bright * 0.80 * smoothstep(28.0, 78.0, lb);
            let dark_t = 1.0 - smoothstep(6.0, 34.0, lb);
            let p_score = active_mask
                .map(|m| m.sample_score(x as f32 * inv_w, ny))
                .unwrap_or(0.0);
            let w_val = (bright_guard
                * (1.0 + shadow_focus * 0.90 * dark_t + poll_boost * 0.95 * p_score))
                .clamp(0.15, 2.6);
            weights.push(w_val);
        }
    }

    let (a_out, b_out) = if cfg.strength > 1e-4 {
        let gain = cfg.strength.clamp(0.0, 1.0) * 1.45;
        let sigmas = scale_sigmas_for_count(cfg.scales, w, h);
        (
            denoise_plane_atrous(&a_plane, w, h, gain, &weights, sigmas, false),
            denoise_plane_atrous(&b_plane, w, h, gain, &weights, sigmas, false),
        )
    } else {
        (a_plane, b_plane)
    };

    let l_out = if cfg.luma_denoise > 1e-4 {
        let sigma_l = (strided_mad(&detail_scale0(&l_plane, w, h), 16_384) / B3_NOISE_FACTORS[0])
            .max(1e-4);
        let stride = (n / 16_384).max(1);
        let mut non_dead: Vec<f32> = (0..n)
            .step_by(stride)
            .map(|i| l_blur[i])
            .filter(|&v| v > 0.5)
            .collect();
        let sky_l = if !non_dead.is_empty() {
            let idx = (non_dead.len() / 4).min(non_dead.len() - 1);
            let (_, v, _) = non_dead.select_nth_unstable_by(idx, f32::total_cmp);
            *v
        } else {
            0.0
        };
        let lo = sky_l + 1.0 * sigma_l;
        let hi = sky_l + (4.0 * sigma_l).max(5.5);
        let mut l_weights = Vec::with_capacity(n);
        for y in 0..h {
            let ny = y as f32 * inv_h;
            let row = y * w;
            for x in 0..w {
                let i = row + x;
                let sky_mask = 1.0 - smoothstep(lo, hi, l_blur[i]);
                let p_score = active_mask
                    .map(|m| m.sample_score(x as f32 * inv_w, ny))
                    .unwrap_or(0.0);
                l_weights.push(sky_mask * (1.0 + 0.5 * poll_boost * p_score));
            }
        }
        denoise_plane_atrous(
            &l_plane,
            w,
            h,
            cfg.luma_denoise.clamp(0.0, 1.0) * 0.95,
            &l_weights,
            &[2.8, 1.6, 0.8],
            true,
        )
    } else {
        l_plane
    };

    let after_a = strided_mad(&detail_scale0(&a_out, w, h), 16_384);
    let after_b = strided_mad(&detail_scale0(&b_out, w, h), 16_384);
    let chroma_noise_after = 0.5 * (after_a + after_b);

    let mut r_out = Vec::with_capacity(n);
    let mut g_out = Vec::with_capacity(n);
    let mut b_out_vec = Vec::with_capacity(n);
    for i in 0..n {
        let lab = [l_out[i], a_out[i], b_out[i]];
        let rgb = if is_linear {
            lab_to_linear_rgb(lab)
        } else {
            lab_to_rgb(lab)
        };
        r_out.push(rgb[0]);
        g_out.push(rgb[1]);
        b_out_vec.push(rgb[2]);
    }

    let image = AstroImage::from_planes(
        img.width,
        img.height,
        r_out,
        g_out,
        b_out_vec,
        img.color_space,
        img.metadata.clone(),
    )
    .expect("chroma cleanup dimensions valid");

    ChromaCleanupResult {
        image,
        chroma_noise_before,
        chroma_noise_after,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color_space::rec709_luma;
    use crate::image::ImageMetadata;

    #[test]
    fn chroma_cleanup_crushes_color_mottling_without_smearing_luminance() {
        let (w, h) = (128_u32, 128_u32);
        let n = (w * h) as usize;
        let mut r = vec![0.0_f32; n];
        let mut g = vec![0.0_f32; n];
        let mut b = vec![0.0_f32; n];

        for y in 0..h as usize {
            for x in 0..w as usize {
                let dx = x as f32 - 64.0;
                let dy = y as f32 - 64.0;
                let base_l = 0.14 + 0.42 * (-(dx * dx + dy * dy) / 220.0).exp();
                let blotch = 0.06 * (x as f32 * 0.35).sin() * (y as f32 * 0.35).cos();
                let i = y * w as usize + x;
                r[i] = (base_l + blotch).clamp(0.0, 1.0);
                g[i] = (base_l - blotch * 0.85).clamp(0.0, 1.0);
                b[i] = (base_l + blotch * 1.1).clamp(0.0, 1.0);
            }
        }
        let blotchy =
            AstroImage::from_planes(w, h, r, g, b, ColorSpace::NonLinear, ImageMetadata::default())
                .unwrap();

        let res = apply_chroma_cleanup(
            &blotchy,
            &ChromaCleanupConfig {
                strength: 0.85,
                scales: 5,
                ..Default::default()
            },
            None,
        );
        assert!(
            res.chroma_noise_after < res.chroma_noise_before * 0.55,
            "before={} after={}",
            res.chroma_noise_before,
            res.chroma_noise_after
        );
        // Bright core luminance stays intact within a tight tolerance.
        let l_in = rec709_luma(blotchy.sample_pixel(64, 64).unwrap());
        let l_out = rec709_luma(res.image.sample_pixel(64, 64).unwrap());
        assert!((l_in - l_out).abs() < 0.015, "luma shifted: {l_in} -> {l_out}");

        let noop = apply_chroma_cleanup(
            &blotchy,
            &ChromaCleanupConfig {
                enabled: false,
                ..Default::default()
            },
            None,
        );
        assert_eq!(noop.image.r, blotchy.r);
    }
}
