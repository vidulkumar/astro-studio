//! Step 4: Linear Border Trim — pixel-exact border crop before background fitting.

use serde::{Deserialize, Serialize};

use crate::color_space::rec709_luma;
use crate::image::AstroImage;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LinearCropConfig {
    pub enabled: bool,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Default for LinearCropConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            left: 0.0,
            top: 0.0,
            right: 1.0,
            bottom: 1.0,
        }
    }
}

impl LinearCropConfig {
    pub fn is_identity(self) -> bool {
        self.left.abs() < 1e-4
            && self.top.abs() < 1e-4
            && (self.right - 1.0).abs() < 1e-4
            && (self.bottom - 1.0).abs() < 1e-4
    }
}

#[derive(Debug, Clone)]
pub struct LinearCropResult {
    pub image: AstroImage,
    /// `[left, top, right, bottom]` pixels trimmed from original dimensions.
    pub trimmed_px: [u32; 4],
}

/// Crops `[left, top, right, bottom]` using exact integer planar slices (no resampling blur).
pub fn apply_linear_crop(img: &AstroImage, cfg: &LinearCropConfig) -> LinearCropResult {
    let w = img.width as usize;
    let h = img.height as usize;
    if !cfg.enabled || cfg.is_identity() || w < 24 || h < 24 {
        return LinearCropResult {
            image: img.clone(),
            trimmed_px: [0, 0, 0, 0],
        };
    }

    let l = ((cfg.left.clamp(0.0, 0.35) * w as f32).round() as usize).min(w - 16);
    let t = ((cfg.top.clamp(0.0, 0.35) * h as f32).round() as usize).min(h - 16);
    let r = ((cfg.right.clamp(0.65, 1.0) * w as f32).round() as usize).clamp(l + 16, w);
    let b = ((cfg.bottom.clamp(0.65, 1.0) * h as f32).round() as usize).clamp(t + 16, h);

    if l == 0 && t == 0 && r == w && b == h {
        return LinearCropResult {
            image: img.clone(),
            trimmed_px: [0, 0, 0, 0],
        };
    }

    let out_w = (r - l) as u32;
    let out_h = (b - t) as u32;
    let n = out_w as usize * out_h as usize;
    let mut out_r = Vec::with_capacity(n);
    let mut out_g = Vec::with_capacity(n);
    let mut out_b = Vec::with_capacity(n);

    for y in t..b {
        let row_s = y * w + l;
        let row_e = y * w + r;
        out_r.extend_from_slice(&img.r[row_s..row_e]);
        out_g.extend_from_slice(&img.g[row_s..row_e]);
        out_b.extend_from_slice(&img.b[row_s..row_e]);
    }

    let image = AstroImage::from_planes(
        out_w,
        out_h,
        out_r,
        out_g,
        out_b,
        img.color_space,
        img.metadata.clone(),
    )
    .expect("linear cropped dimensions valid");

    LinearCropResult {
        image,
        trimmed_px: [l as u32, t as u32, (w - r) as u32, (h - b) as u32],
    }
}

/// Scans inward up to 18% from each frame edge to locate dead black stacking margins.
/// Returns `enabled: false` with `[0, 0, 1, 1]` when no dead borders are detected.
pub fn detect_black_borders(img: &AstroImage) -> LinearCropConfig {
    let w = img.width as usize;
    let h = img.height as usize;
    if w < 48 || h < 48 {
        return LinearCropConfig::default();
    }

    let n = img.pixel_count();
    let stride = (n / 32_768).max(1);
    let mut non_black: Vec<f32> = (0..n)
        .step_by(stride)
        .filter_map(|i| {
            let l = rec709_luma([img.r[i], img.g[i], img.b[i]]);
            (l > 1e-5).then_some(l)
        })
        .collect();
    if non_black.len() < 16 {
        return LinearCropConfig::default();
    }
    let p75_idx = (non_black.len() * 3 / 4).min(non_black.len() - 1);
    let (_, p75_ref, _) = non_black.select_nth_unstable_by(p75_idx, f32::total_cmp);
    let p75 = *p75_ref;
    if p75 < 0.0015 {
        return LinearCropConfig::default();
    }
    let dead_thresh = (p75 * 0.06).max(1e-4);

    let max_x = (w * 18 / 100).max(1);
    let max_y = (h * 18 / 100).max(1);
    let step_y = (h / 96).max(1);
    let step_x = (w / 96).max(1);

    let col_is_dead = |x: usize| -> bool {
        let mut dead = 0_usize;
        let mut total = 0_usize;
        for y in (0..h).step_by(step_y) {
            let i = y * w + x;
            let lum = rec709_luma([img.r[i], img.g[i], img.b[i]]);
            if lum < dead_thresh {
                dead += 1;
            }
            total += 1;
        }
        total > 0 && (dead as f32 / total as f32) > 0.55
    };

    let row_is_dead = |y: usize| -> bool {
        let row = y * w;
        let mut dead = 0_usize;
        let mut total = 0_usize;
        for x in (0..w).step_by(step_x) {
            let i = row + x;
            let lum = rec709_luma([img.r[i], img.g[i], img.b[i]]);
            if lum < dead_thresh {
                dead += 1;
            }
            total += 1;
        }
        total > 0 && (dead as f32 / total as f32) > 0.55
    };

    let mut left = 0_usize;
    while left < max_x && col_is_dead(left) {
        left += 1;
    }
    let mut right_trim = 0_usize;
    while right_trim < max_x && col_is_dead(w - 1 - right_trim) {
        right_trim += 1;
    }
    let mut top = 0_usize;
    while top < max_y && row_is_dead(top) {
        top += 1;
    }
    let mut bot_trim = 0_usize;
    while bot_trim < max_y && row_is_dead(h - 1 - bot_trim) {
        bot_trim += 1;
    }

    if left + right_trim + top + bot_trim == 0 {
        return LinearCropConfig::default();
    }

    let pad = 2_usize;
    let l = if left > 0 { (left + pad).min(max_x) } else { 0 };
    let r_trim = if right_trim > 0 {
        (right_trim + pad).min(max_x)
    } else {
        0
    };
    let t = if top > 0 { (top + pad).min(max_y) } else { 0 };
    let b_trim = if bot_trim > 0 {
        (bot_trim + pad).min(max_y)
    } else {
        0
    };

    LinearCropConfig {
        enabled: true,
        left: (l as f32 / w as f32).clamp(0.0, 0.25),
        top: (t as f32 / h as f32).clamp(0.0, 0.25),
        right: ((w - r_trim) as f32 / w as f32).clamp(0.75, 1.0),
        bottom: ((h - b_trim) as f32 / h as f32).clamp(0.75, 1.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{ColorSpace, ImageMetadata};

    #[test]
    fn detect_and_trim_black_stacking_borders_leaves_clean_frames_untouched() {
        let (w, h) = (128_u32, 96_u32);
        let n = (w * h) as usize;
        let clean = AstroImage::from_planes(
            w,
            h,
            vec![0.03; n],
            vec![0.03; n],
            vec![0.03; n],
            ColorSpace::Linear,
            ImageMetadata::default(),
        )
        .unwrap();
        let det_clean = detect_black_borders(&clean);
        assert!(!det_clean.enabled);
        assert!(det_clean.is_identity());

        let mut bordered = clean.clone();
        for y in 0..h as usize {
            for x in 0..w as usize {
                if x < 6 || y < 4 {
                    let i = y * w as usize + x;
                    bordered.r[i] = 0.0;
                    bordered.g[i] = 0.0;
                    bordered.b[i] = 0.0;
                }
            }
        }
        let det_b = detect_black_borders(&bordered);
        assert!(det_b.enabled);
        let res = apply_linear_crop(&bordered, &det_b);
        assert!(res.trimmed_px[0] >= 6 && res.trimmed_px[1] >= 4);
        assert!(res.image.sample_pixel(0, 0).unwrap()[0] > 0.02);
    }
}
