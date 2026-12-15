//! Step 13: Adaptive CIELAB/HSL Vibrance & Selective Cosmic Hue Boost (Non-Linear).

use serde::{Deserialize, Serialize};

use crate::color_space::{hsl_to_rgb, rec709_luma, rgb_to_hsl, smoothstep};
use crate::image::{AstroImage, ColorSpace};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VibranceConfig {
    pub enabled: bool,
    pub vibrance: f32,
    pub saturation: f32,
    pub cool_boost: f32,
    pub warm_boost: f32,
    pub protect_shadows: bool,
}

impl Default for VibranceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            vibrance: 0.16,
            saturation: 0.02,
            cool_boost: 0.06,
            warm_boost: 0.05,
            protect_shadows: true,
        }
    }
}

#[inline]
fn hue_bell(hue_01: f32, center_deg: f32, half_width_deg: f32) -> f32 {
    let mut dist = (hue_01 * 360.0 - center_deg).abs();
    if dist > 180.0 {
        dist = 360.0 - dist;
    }
    if dist >= half_width_deg {
        0.0
    } else {
        let phase = (dist / half_width_deg) * std::f32::consts::FRAC_PI_2;
        phase.cos().powi(2)
    }
}

/// Applies vibrance, global saturation, and selective blue-reflection / warm-dust boost to one pixel.
#[inline]
pub fn apply_vibrance_pixel(rgb: [f32; 3], cfg: &VibranceConfig) -> [f32; 3] {
    apply_vibrance_pixel_in_space(rgb, cfg, false)
}

#[inline]
fn apply_vibrance_pixel_in_space(rgb: [f32; 3], cfg: &VibranceConfig, is_linear: bool) -> [f32; 3] {
    if !cfg.enabled {
        return rgb;
    }

    let mut hsl = rgb_to_hsl(rgb);
    if hsl[1] < 1e-4 {
        return rgb;
    }

    let lum = rec709_luma(rgb);
    let perceptual_lum = if is_linear {
        lum.clamp(0.0, 1.0).powf(1.0 / 2.2)
    } else {
        lum
    };
    let shadow_guard = if cfg.protect_shadows {
        smoothstep(0.08, 0.30, perceptual_lum)
    } else {
        1.0
    };
    let neutral_guard = smoothstep(0.02, 0.12, hsl[1]);

    let cool_w = hue_bell(hsl[0], 220.0, 55.0);
    let warm_w = hue_bell(hsl[0], 18.0, 48.0);
    let selective = cfg.cool_boost * cool_w + cfg.warm_boost * warm_w;

    let mut s = hsl[1];
    let delta_vib = (cfg.vibrance + selective) * (1.0 - s) * neutral_guard * shadow_guard;
    s = (s + delta_vib).clamp(0.0, 1.0);
    s = (s * (1.0 + cfg.saturation)).clamp(0.0, 1.0);
    hsl[1] = s;
    hsl_to_rgb(hsl)
}

/// Applies adaptive vibrance across the entire planar image.
pub fn apply_vibrance(img: &AstroImage, cfg: &VibranceConfig) -> AstroImage {
    if !cfg.enabled {
        return img.clone();
    }

    let is_linear = img.color_space == ColorSpace::Linear;
    let n = img.pixel_count();
    let mut r = Vec::with_capacity(n);
    let mut g = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);

    for i in 0..n {
        let p = apply_vibrance_pixel_in_space([img.r[i], img.g[i], img.b[i]], cfg, is_linear);
        r.push(p[0]);
        g.push(p[1]);
        b.push(p[2]);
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
    .expect("vibrance dimensions unchanged")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vibrance_boosts_low_saturation_more_than_high_and_spares_gray() {
        let cfg = VibranceConfig {
            vibrance: 0.60,
            saturation: 0.0,
            cool_boost: 0.0,
            warm_boost: 0.0,
            protect_shadows: false,
            enabled: true,
        };

        let gray = apply_vibrance_pixel([0.45, 0.45, 0.45], &cfg);
        assert!((gray[0] - gray[1]).abs() < 1e-6);

        let low_sat = [0.50, 0.42, 0.42];
        let high_sat = [0.75, 0.20, 0.20];
        let low_out = apply_vibrance_pixel(low_sat, &cfg);
        let high_out = apply_vibrance_pixel(high_sat, &cfg);

        let low_gain = rgb_to_hsl(low_out)[1] - rgb_to_hsl(low_sat)[1];
        let high_gain = rgb_to_hsl(high_out)[1] - rgb_to_hsl(high_sat)[1];
        assert!(low_gain > high_gain * 1.3, "low={low_gain} high={high_gain}");
    }

    #[test]
    fn selective_hue_boost_targets_blue_reflection_over_warm_dust() {
        let cfg = VibranceConfig {
            enabled: true,
            vibrance: 0.0,
            saturation: 0.0,
            cool_boost: 0.45,
            warm_boost: 0.0,
            protect_shadows: false,
        };

        let blue = [0.28, 0.38, 0.56];
        let red = [0.56, 0.32, 0.28];
        let blue_gain = rgb_to_hsl(apply_vibrance_pixel(blue, &cfg))[1] - rgb_to_hsl(blue)[1];
        let red_gain = rgb_to_hsl(apply_vibrance_pixel(red, &cfg))[1] - rgb_to_hsl(red)[1];
        assert!(blue_gain > 0.05 && red_gain < 1e-3);
    }
}
