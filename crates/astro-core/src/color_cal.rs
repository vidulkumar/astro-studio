use serde::{Deserialize, Serialize};

use crate::image::AstroImage;
use crate::stats::compute_stats;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorCalConfig {
    pub enabled: bool,
    pub neutralize_background: bool,
    pub white_balance_stars: bool,
    pub white_ref_sigma: f32,
    pub saturation_ceiling: f32,
    pub manual_gains: [f32; 3],
    /// Optional normalized `[x0, y0, x1, y1]` background reference box.
    pub bg_roi: Option<[f32; 4]>,
}

impl Default for ColorCalConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            neutralize_background: true,
            white_balance_stars: true,
            white_ref_sigma: 4.5,
            saturation_ceiling: 0.90,
            manual_gains: [1.0, 1.0, 1.0],
            bg_roi: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ColorCalResult {
    pub image: AstroImage,
    pub bg_before: [f32; 3],
    pub bg_after: [f32; 3],
    pub applied_gains: [f32; 3],
    pub star_pixel_count: usize,
}

fn roi_medians(img: &AstroImage, roi: [f32; 4]) -> [f32; 3] {
    let x0 = ((roi[0].min(roi[2]).clamp(0.0, 1.0)) * (img.width - 1) as f32) as u32;
    let x1 = ((roi[0].max(roi[2]).clamp(0.0, 1.0)) * (img.width - 1) as f32) as u32;
    let y0 = ((roi[1].min(roi[3]).clamp(0.0, 1.0)) * (img.height - 1) as f32) as u32;
    let y1 = ((roi[1].max(roi[3]).clamp(0.0, 1.0)) * (img.height - 1) as f32) as u32;

    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    for y in y0..=y1 {
        let row = y as usize * img.width as usize;
        for x in x0..=x1 {
            let i = row + x as usize;
            rs.push(img.r[i]);
            gs.push(img.g[i]);
            bs.push(img.b[i]);
        }
    }
    if rs.is_empty() {
        return [0.0; 3];
    }
    let mid = rs.len() / 2;
    let mr = *rs.select_nth_unstable_by(mid, f32::total_cmp).1;
    let mg = *gs.select_nth_unstable_by(mid, f32::total_cmp).1;
    let mb = *bs.select_nth_unstable_by(mid, f32::total_cmp).1;
    [mr, mg, mb]
}

/// Runs Step 6 Colour Calibration: sky median neutralization + unsaturated star white balancing.
pub fn calibrate_colors(img: &AstroImage, cfg: &ColorCalConfig) -> ColorCalResult {
    let stats = compute_stats(img);
    let bg_before = match cfg.bg_roi {
        Some(roi) => roi_medians(img, roi),
        None => [
            stats.channels[0].median,
            stats.channels[1].median,
            stats.channels[2].median,
        ],
    };

    if !cfg.enabled {
        return ColorCalResult {
            image: img.clone(),
            bg_before,
            bg_after: bg_before,
            applied_gains: [1.0, 1.0, 1.0],
            star_pixel_count: 0,
        };
    }

    let target_bg = (bg_before[0] + bg_before[1] + bg_before[2]) / 3.0;
    let bg_offsets = if cfg.neutralize_background {
        [
            target_bg - bg_before[0],
            target_bg - bg_before[1],
            target_bg - bg_before[2],
        ]
    } else {
        [0.0, 0.0, 0.0]
    };

    let avg_mad =
        ((stats.channels[0].mad + stats.channels[1].mad + stats.channels[2].mad) / 3.0).max(0.001);
    let star_thresh = target_bg + cfg.white_ref_sigma * avg_mad;

    let mut star_sums = [0.0_f64; 3];
    let mut star_pixel_count = 0_usize;

    if cfg.white_balance_stars {
        let stride = (img.pixel_count() / 200_000).max(1);
        for i in (0..img.pixel_count()).step_by(stride) {
            let rv = (img.r[i] + bg_offsets[0]).max(0.0);
            let gv = (img.g[i] + bg_offsets[1]).max(0.0);
            let bv = (img.b[i] + bg_offsets[2]).max(0.0);
            let luma = 0.2126 * rv + 0.7152 * gv + 0.0722 * bv;
            let peak = rv.max(gv).max(bv);
            if luma > star_thresh && peak < cfg.saturation_ceiling {
                star_sums[0] += (rv - target_bg).max(0.0) as f64;
                star_sums[1] += (gv - target_bg).max(0.0) as f64;
                star_sums[2] += (bv - target_bg).max(0.0) as f64;
                star_pixel_count += 1;
            }
        }
    }

    let auto_gains = if cfg.white_balance_stars && star_pixel_count >= 16 {
        let avg = (star_sums[0] + star_sums[1] + star_sums[2]) / 3.0;
        if avg > 1e-6 {
            [
                (avg / star_sums[0].max(1e-6)).clamp(0.5, 2.0) as f32,
                (avg / star_sums[1].max(1e-6)).clamp(0.5, 2.0) as f32,
                (avg / star_sums[2].max(1e-6)).clamp(0.5, 2.0) as f32,
            ]
        } else {
            [1.0, 1.0, 1.0]
        }
    } else {
        [1.0, 1.0, 1.0]
    };

    let applied_gains = [
        auto_gains[0] * cfg.manual_gains[0],
        auto_gains[1] * cfg.manual_gains[1],
        auto_gains[2] * cfg.manual_gains[2],
    ];

    let n = img.pixel_count();
    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];

    let pivot = if cfg.neutralize_background {
        [target_bg, target_bg, target_bg]
    } else {
        bg_before
    };

    for i in 0..n {
        r[i] = (pivot[0] + (img.r[i] + bg_offsets[0] - pivot[0]) * applied_gains[0]).clamp(0.0, 1.0);
        g[i] = (pivot[1] + (img.g[i] + bg_offsets[1] - pivot[1]) * applied_gains[1]).clamp(0.0, 1.0);
        b[i] = (pivot[2] + (img.b[i] + bg_offsets[2] - pivot[2]) * applied_gains[2]).clamp(0.0, 1.0);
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
    .expect("calibrated planes valid");

    let after_stats = compute_stats(&image);
    let bg_after = [
        after_stats.channels[0].median,
        after_stats.channels[1].median,
        after_stats.channels[2].median,
    ];

    ColorCalResult {
        image,
        bg_before,
        bg_after,
        applied_gains,
        star_pixel_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{ColorSpace, ImageMetadata};

    #[test]
    fn color_calibration_neutralizes_cast_sky_and_balances_stars() {
        let w = 64_u32;
        let h = 64_u32;
        let n = (w * h) as usize;
        // Simulated uncalibrated image with strong green sky bias and warm-shifted stars.
        let mut r = vec![0.010_f32; n];
        let mut g = vec![0.024_f32; n];
        let mut b = vec![0.014_f32; n];

        for y in (8..56).step_by(8) {
            for x in (8..56).step_by(8) {
                for dy in 0..=1 {
                    for dx in 0..=1 {
                        let i = (y + dy) * w as usize + (x + dx);
                        r[i] = 0.55;
                        g[i] = 0.42;
                        b[i] = 0.25;
                    }
                }
            }
        }

        let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let res = calibrate_colors(&img, &ColorCalConfig::default());
        let spread = res.bg_after.into_iter().fold(0.0_f32, f32::max)
            - res.bg_after.into_iter().fold(1.0_f32, f32::min);
        assert!(spread < 0.002, "expected neutral bg, got {:?}", res.bg_after);
        assert!(res.star_pixel_count >= 16);
        assert!(res.applied_gains[2] > res.applied_gains[0]);
    }
}
