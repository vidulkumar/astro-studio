//! Step 14: Subtractive Chromatic Noise Reduction (SCNR Colour Neutralization).

use serde::{Deserialize, Serialize};

use crate::color_space::rec709_luma;
use crate::image::AstroImage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ScnrChannel {
    Red,
    #[default]
    Green,
    Blue,
}

impl ScnrChannel {
    pub const ALL: [Self; 3] = [Self::Green, Self::Red, Self::Blue];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Red => "Red",
            Self::Green => "Green",
            Self::Blue => "Blue",
        }
    }

    pub const fn as_u32(self) -> u32 {
        match self {
            Self::Red => 0,
            Self::Green => 1,
            Self::Blue => 2,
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
pub struct ScnrConfig {
    pub enabled: bool,
    pub channel: ScnrChannel,
    pub method: ScnrMethod,
    pub amount: f32,
    pub preserve_lightness: bool,
}

impl Default for ScnrConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            channel: ScnrChannel::Green,
            method: ScnrMethod::AverageNeutral,
            amount: 0.75,
            preserve_lightness: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScnrResult {
    pub image: AstroImage,
    pub mean_reduction: f32,
    pub pixels_affected: usize,
}

/// Applies SCNR to a single pixel, matching the GPU fragment shader 1:1.
#[inline]
pub fn apply_scnr_pixel(rgb: [f32; 3], cfg: &ScnrConfig) -> [f32; 3] {
    if !cfg.enabled || cfg.amount <= 1e-5 {
        return rgb;
    }

    let (target_idx, a, b) = match cfg.channel {
        ScnrChannel::Red => (0, rgb[1], rgb[2]),
        ScnrChannel::Green => (1, rgb[0], rgb[2]),
        ScnrChannel::Blue => (2, rgb[0], rgb[1]),
    };

    let mask = match cfg.method {
        ScnrMethod::AverageNeutral => 0.5 * (a + b),
        ScnrMethod::MaxNeutral => a.max(b),
        ScnrMethod::MinNeutral => a.min(b),
    };

    let target_val = rgb[target_idx];
    if target_val <= mask {
        return rgb;
    }

    let amount = cfg.amount.clamp(0.0, 1.0);
    let clamped = target_val.min(mask);
    let mut out = rgb;
    out[target_idx] = target_val + amount * (clamped - target_val);

    if cfg.preserve_lightness {
        let l0 = rec709_luma(rgb);
        let l1 = rec709_luma(out);
        if l1 > 1e-6 && l0 > l1 {
            let scale = (l0 / l1).min(2.2);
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

    let ch_idx = match cfg.channel {
        ScnrChannel::Red => 0,
        ScnrChannel::Green => 1,
        ScnrChannel::Blue => 2,
    };

    for i in 0..n {
        let inp = [img.r[i], img.g[i], img.b[i]];
        let out = apply_scnr_pixel(inp, cfg);
        let delta = (inp[ch_idx] - out[ch_idx]).max(0.0);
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
    fn scnr_clamps_green_to_average_neutral_and_preserves_lightness() {
        let cfg = ScnrConfig {
            enabled: true,
            channel: ScnrChannel::Green,
            method: ScnrMethod::AverageNeutral,
            amount: 1.0,
            preserve_lightness: false,
        };
        let px = apply_scnr_pixel([0.20, 0.65, 0.30], &cfg);
        assert!((px[1] - 0.25).abs() < 1e-6);

        let w = 16_u32;
        let h = 16_u32;
        let img = AstroImage::from_planes(
            w,
            h,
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
        let l_before = rec709_luma([0.25, 0.52, 0.25]);
        let out_px = res.image.sample_pixel(4, 4).unwrap();
        let l_after = rec709_luma(out_px);
        assert!((l_after - l_before).abs() < 0.01);
        assert!((out_px[1] - 0.5 * (out_px[0] + out_px[2])).abs() < 1e-4);
    }
}
