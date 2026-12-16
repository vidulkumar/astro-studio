//! Step 15: Subtractive Chromatic Noise Reduction (SCNR Green, Magenta, Red, or Blue Cast Cleanup).

use serde::{Deserialize, Serialize};

use crate::color_space::{rec709_luma, smoothstep};
use crate::image::AstroImage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ScnrChannel {
    Red,
    #[default]
    Green,
    Blue,
    Magenta,
}

impl ScnrChannel {
    pub const ALL: [Self; 4] = [Self::Green, Self::Magenta, Self::Red, Self::Blue];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Red => "Red",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Magenta => "Magenta",
        }
    }

    pub const fn as_u32(self) -> u32 {
        match self {
            Self::Red => 0,
            Self::Green => 1,
            Self::Blue => 2,
            Self::Magenta => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ScnrMethod {
    #[default]
    AverageNeutral,
    MaxNeutral,
    MinNeutral,
}

impl ScnrMethod {
    pub const ALL: [Self; 3] = [Self::AverageNeutral, Self::MaxNeutral, Self::MinNeutral];

    pub const fn label(self) -> &'static str {
        match self {
            Self::AverageNeutral => "Average Neutral",
            Self::MaxNeutral => "Maximum Neutral",
            Self::MinNeutral => "Minimum Neutral",
        }
    }

    pub const fn as_u32(self) -> u32 {
        match self {
            Self::AverageNeutral => 0,
            Self::MaxNeutral => 1,
            Self::MinNeutral => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScnrConfig {
    pub enabled: bool,
    pub channel: ScnrChannel,
    pub method: ScnrMethod,
    pub amount: f32,
    pub preserve_lightness: bool,
    /// Weights SCNR stronger in shadows/background (`1.0`) while leaving bright cores (`0.0`).
    #[serde(default)]
    pub shadow_only: f32,
}

impl Default for ScnrConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            channel: ScnrChannel::Green,
            method: ScnrMethod::AverageNeutral,
            amount: 0.75,
            preserve_lightness: true,
            shadow_only: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScnrResult {
    pub image: AstroImage,
    pub mean_reduction: f32,
    pub pixels_affected: usize,
}

#[inline]
fn clamp_channel_mask(rgb: [f32; 3], idx: usize, a: f32, b: f32, method: ScnrMethod, amount: f32) -> [f32; 3] {
    let mask = match method {
        ScnrMethod::AverageNeutral => 0.5 * (a + b),
        ScnrMethod::MaxNeutral => a.max(b),
        ScnrMethod::MinNeutral => a.min(b),
    };
    let target_val = rgb[idx];
    if target_val <= mask {
        return rgb;
    }
    let mut out = rgb;
    out[idx] = target_val + amount * (target_val.min(mask) - target_val);
    out
}

/// Applies SCNR to a single pixel, matching `display_stf.wgsl` 1:1 (including Magenta = inverted Green SCNR).
#[inline]
pub fn apply_scnr_pixel(rgb: [f32; 3], cfg: &ScnrConfig) -> [f32; 3] {
    if !cfg.enabled || cfg.amount <= 1e-5 {
        return rgb;
    }

    let lum = rec709_luma(rgb);
    let shadow_weight = if cfg.shadow_only > 1e-4 {
        1.0 - cfg.shadow_only.clamp(0.0, 1.0) * smoothstep(0.18, 0.58, lum)
    } else {
        1.0
    };
    let amount = (cfg.amount.clamp(0.0, 1.0) * shadow_weight).clamp(0.0, 1.0);
    if amount <= 1e-5 {
        return rgb;
    }

    let mut out = match cfg.channel {
        ScnrChannel::Red => clamp_channel_mask(rgb, 0, rgb[1], rgb[2], cfg.method, amount),
        ScnrChannel::Green => clamp_channel_mask(rgb, 1, rgb[0], rgb[2], cfg.method, amount),
        ScnrChannel::Blue => clamp_channel_mask(rgb, 2, rgb[0], rgb[1], cfg.method, amount),
        ScnrChannel::Magenta => {
            let inv = [1.0 - rgb[0], 1.0 - rgb[1], 1.0 - rgb[2]];
            let clamped = clamp_channel_mask(inv, 1, inv[0], inv[2], cfg.method, amount);
            [
                (1.0 - clamped[0]).clamp(0.0, 1.0),
                (1.0 - clamped[1]).clamp(0.0, 1.0),
                (1.0 - clamped[2]).clamp(0.0, 1.0),
            ]
        }
    };

    if cfg.preserve_lightness {
        let l1 = rec709_luma(out);
        if l1 > 1e-6 && lum > l1 {
            let scale = (lum / l1).min(2.2);
            out = [
                (out[0] * scale).clamp(0.0, 1.0),
                (out[1] * scale).clamp(0.0, 1.0),
                (out[2] * scale).clamp(0.0, 1.0),
            ];
        } else if lum > 1e-6 && l1 > lum && cfg.channel == ScnrChannel::Magenta {
            let scale = (lum / l1).max(0.45);
            out = [
                (out[0] * scale).clamp(0.0, 1.0),
                (out[1] * scale).clamp(0.0, 1.0),
                (out[2] * scale).clamp(0.0, 1.0),
            ];
        }
    }

    out
}

/// Removes excess target chromatic noise across an entire planar image.
pub fn apply_scnr(img: &AstroImage, cfg: &ScnrConfig) -> ScnrResult {
    let n = img.pixel_count();
    if !cfg.enabled || cfg.amount <= 1e-5 {
        return ScnrResult {
            image: img.clone(),
            mean_reduction: 0.0,
            pixels_affected: 0,
        };
    }

    let mut r = Vec::with_capacity(n);
    let mut g = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);
    let mut sum_red = 0.0_f64;
    let mut affected = 0_usize;

    for i in 0..n {
        let inp = [img.r[i], img.g[i], img.b[i]];
        let out = apply_scnr_pixel(inp, cfg);
        let delta = match cfg.channel {
            ScnrChannel::Red => (inp[0] - out[0]).max(0.0),
            ScnrChannel::Green => (inp[1] - out[1]).max(0.0),
            ScnrChannel::Blue => (inp[2] - out[2]).max(0.0),
            ScnrChannel::Magenta => (out[1] - inp[1]).max(0.0),
        };
        if delta > 1e-5 {
            sum_red += delta as f64;
            affected += 1;
        }
        r.push(out[0]);
        g.push(out[1]);
        b.push(out[2]);
    }

    let image = AstroImage::from_planes(
        img.width,
        img.height,
        r,
        g,
        b,
        img.color_space,
        img.metadata.clone(),
    )
    .expect("scnr dimensions unchanged");

    ScnrResult {
        image,
        mean_reduction: (sum_red / n.max(1) as f64) as f32,
        pixels_affected: affected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{ColorSpace, ImageMetadata};

    #[test]
    fn scnr_clamps_green_and_magenta_and_respects_shadow_only() {
        let cfg_g = ScnrConfig {
            enabled: true,
            channel: ScnrChannel::Green,
            method: ScnrMethod::AverageNeutral,
            amount: 1.0,
            preserve_lightness: false,
            shadow_only: 0.0,
        };
        let px = apply_scnr_pixel([0.20, 0.65, 0.30], &cfg_g);
        assert!((px[1] - 0.25).abs() < 1e-6);

        let cfg_m = ScnrConfig {
            enabled: true,
            channel: ScnrChannel::Magenta,
            method: ScnrMethod::AverageNeutral,
            amount: 1.0,
            preserve_lightness: false,
            shadow_only: 0.0,
        };
        // Magenta pixel [0.42, 0.16, 0.42] -> g lifted to 0.42 (neutral grey) in inverted SCNR.
        let mag_out = apply_scnr_pixel([0.42, 0.16, 0.42], &cfg_m);
        assert!((mag_out[1] - 0.42).abs() < 1e-5, "mag_out={mag_out:?}");

        // Shadow-only preserves bright highlights while still cleaning dark shadow cast.
        let cfg_sh = ScnrConfig {
            shadow_only: 1.0,
            ..cfg_g
        };
        let dark_out = apply_scnr_pixel([0.08, 0.15, 0.08], &cfg_sh);
        let bright_out = apply_scnr_pixel([0.70, 0.90, 0.70], &cfg_sh);
        assert!(dark_out[1] < 0.09);
        assert!((bright_out[1] - 0.90).abs() < 1e-5);

        let img = AstroImage::from_planes(
            16,
            16,
            vec![0.25; 256],
            vec![0.52; 256],
            vec![0.25; 256],
            ColorSpace::NonLinear,
            ImageMetadata::default(),
        )
        .unwrap();
        let res = apply_scnr(
            &img,
            &ScnrConfig {
                preserve_lightness: true,
                amount: 1.0,
                ..Default::default()
            },
        );
        assert_eq!(res.pixels_affected, 256);
        assert!(res.mean_reduction > 0.05);
    }
}
