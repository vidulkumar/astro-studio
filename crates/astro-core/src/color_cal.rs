use serde::{Deserialize, Serialize};

use crate::color_space::rec709_luma;
use crate::image::AstroImage;
use crate::star_correction::detect_stars_for_photometry;
use crate::stats::{MAD_SCALE, compute_stats, median_in_place};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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
    [
        median_in_place(&mut rs),
        median_in_place(&mut gs),
        median_in_place(&mut bs),
    ]
}

/// Runs Step 7 Colour Calibration: sky median neutralization + aperture photometry white balancing on compact stars.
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

    let n = img.pixel_count();
    let w = img.width as usize;
    let h = img.height as usize;

    let mut ratio_r = Vec::new();
    let mut ratio_g = Vec::new();
    let mut ratio_b = Vec::new();
    let mut star_pixel_count = 0_usize;

    if cfg.white_balance_stars && w >= 15 && h >= 15 {
        let mut nr = Vec::with_capacity(n);
        let mut ng = Vec::with_capacity(n);
        let mut nb = Vec::with_capacity(n);
        for i in 0..n {
            nr.push((img.r[i] + bg_offsets[0]).max(0.0));
            ng.push((img.g[i] + bg_offsets[1]).max(0.0));
            nb.push((img.b[i] + bg_offsets[2]).max(0.0));
        }
        let neutral = AstroImage::from_planes(
            img.width,
            img.height,
            nr,
            ng,
            nb,
            img.color_space,
            img.metadata.clone(),
        )
        .expect("neutral planes valid");

        let (stars, sky_sigma) = detect_stars_for_photometry(
            &neutral,
            cfg.white_ref_sigma,
            cfg.saturation_ceiling,
            512,
        );

        let mut ann_r = Vec::with_capacity(128);
        let mut ann_g = Vec::with_capacity(128);
        let mut ann_b = Vec::with_capacity(128);
        let mut ann_l = Vec::with_capacity(128);

        for star in &stars {
            if star.elongation > 1.85 || star.fwhm > 10.0 {
                continue;
            }
            let cx = star.x.round() as isize;
            let cy = star.y.round() as isize;
            let r_ap = (star.fwhm * 0.9).clamp(1.5, 4.0);
            let r_in = (r_ap + 1.5).clamp(3.0, 6.0);
            let r_out = (r_in + 2.0).clamp(5.0, 8.0);
            let r_ap2 = r_ap * r_ap;
            let r_in2 = r_in * r_in;
            let r_out2 = r_out * r_out;
            let box_r = r_out.ceil() as isize;

            ann_r.clear();
            ann_g.clear();
            ann_b.clear();
            ann_l.clear();

            let mut saturated = false;
            for dy in -box_r..=box_r {
                let py = cy + dy;
                if py < 0 || py >= h as isize {
                    continue;
                }
                let row = py as usize * w;
                for dx in -box_r..=box_r {
                    let px = cx + dx;
                    if px < 0 || px >= w as isize {
                        continue;
                    }
                    let d2 = (dx * dx + dy * dy) as f32;
                    let idx = row + px as usize;
                    let rv = neutral.r[idx];
                    let gv = neutral.g[idx];
                    let bv = neutral.b[idx];
                    if d2 <= r_ap2 {
                        if rv.max(gv).max(bv) >= cfg.saturation_ceiling {
                            saturated = true;
                        }
                    } else if d2 >= r_in2 && d2 <= r_out2 {
                        ann_r.push(rv);
                        ann_g.push(gv);
                        ann_b.push(bv);
                        ann_l.push(rec709_luma([rv, gv, bv]));
                    }
                }
            }
            if saturated || ann_r.len() < 8 {
                continue;
            }

            let med_r = median_in_place(&mut ann_r);
            let med_g = median_in_place(&mut ann_g);
            let med_b = median_in_place(&mut ann_b);
            let med_l = median_in_place(&mut ann_l);
            for v in &mut ann_l {
                *v = (*v - med_l).abs();
            }
            let ann_mad = median_in_place(&mut ann_l) * MAD_SCALE;
            if sky_sigma > 1e-4 && ann_mad > sky_sigma.max(1e-4) * 5.0 {
                continue;
            }

            let mut fr = 0.0_f64;
            let mut fg = 0.0_f64;
            let mut fb = 0.0_f64;
            let mut ap_px = 0_usize;
            let ap_box = r_ap.ceil() as isize;
            for dy in -ap_box..=ap_box {
                let py = cy + dy;
                if py < 0 || py >= h as isize {
                    continue;
                }
                let row = py as usize * w;
                for dx in -ap_box..=ap_box {
                    let px = cx + dx;
                    if px < 0 || px >= w as isize {
                        continue;
                    }
                    if ((dx * dx + dy * dy) as f32) <= r_ap2 {
                        let idx = row + px as usize;
                        fr += (neutral.r[idx] - med_r) as f64;
                        fg += (neutral.g[idx] - med_g) as f64;
                        fb += (neutral.b[idx] - med_b) as f64;
                        ap_px += 1;
                    }
                }
            }
            if fr <= 0.0 || fg <= 0.0 || fb <= 0.0 || ap_px == 0 {
                continue;
            }
            let max_f = fr.max(fg).max(fb);
            let min_f = fr.min(fg).min(fb);
            if max_f / min_f.max(1e-9) >= 6.0 {
                continue;
            }
            let mean_f = (fr + fg + fb) / 3.0;
            ratio_r.push((fr / mean_f) as f32);
            ratio_g.push((fg / mean_f) as f32);
            ratio_b.push((fb / mean_f) as f32);
            star_pixel_count += ap_px;
        }
    }

    let auto_gains = if cfg.white_balance_stars && ratio_r.len() >= 3 && star_pixel_count >= 12 {
        let mr = median_in_place(&mut ratio_r);
        let mg = median_in_place(&mut ratio_g);
        let mb = median_in_place(&mut ratio_b);
        let avg = (mr + mg + mb) / 3.0;
        if avg > 1e-6 {
            [
                (avg / mr.max(1e-6)).clamp(0.5, 2.0),
                (avg / mg.max(1e-6)).clamp(0.5, 2.0),
                (avg / mb.max(1e-6)).clamp(0.5, 2.0),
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
