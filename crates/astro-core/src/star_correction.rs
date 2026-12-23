//! Step 5: Star Detection, 2D Second-Moment PSF Estimation & Masked Star Correction (Linear).

use serde::{Deserialize, Serialize};

use crate::color_space::{rec709_luma, smoothstep};
use crate::denoise::detail_scale0;
use crate::image::AstroImage;
use crate::stats::{strided_mad, strided_median};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StarCorrectionConfig {
    pub enabled: bool,
    pub threshold_sigma: f32,
    pub psf_radius: f32,
    pub strength: f32,
    pub iterations: u32,
    pub elongation_fix: f32,
    pub star_reduction: f32,
}

impl Default for StarCorrectionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            threshold_sigma: 6.0,
            psf_radius: 1.5,
            strength: 0.45,
            iterations: 5,
            elongation_fix: 0.35,
            star_reduction: 0.12,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DetectedStar {
    pub x: f32,
    pub y: f32,
    pub peak: f32,
    pub fwhm: f32,
    pub elongation: f32,
    pub theta_rad: f32,
}

#[derive(Debug, Clone)]
pub struct StarCorrectionResult {
    pub image: AstroImage,
    pub stars_detected: usize,
    pub fwhm_before: f32,
    pub fwhm_after: f32,
    pub elongation_before: f32,
    pub elongation_after: f32,
    pub stars: Vec<DetectedStar>,
}

fn extract_luma_and_stars_ex(
    img: &AstroImage,
    threshold_sigma: f32,
    saturation_ceiling: f32,
    min_dist: f32,
    max_stars: usize,
) -> (Vec<f32>, Vec<DetectedStar>, f32, f32, f32) {
    let w = img.width as usize;
    let h = img.height as usize;
    let lum: Vec<f32> = (0..img.pixel_count())
        .map(|i| rec709_luma([img.r[i], img.g[i], img.b[i]]))
        .collect();

    let sky_med = strided_median(&lum, 65_536);
    let sky_sigma = if w >= 8 && h >= 8 {
        (strided_mad(&detail_scale0(&lum, w, h), 16_384) / 0.890_796).max(1e-6)
    } else {
        strided_mad(&lum, 16_384).max(1e-6)
    };

    let k = threshold_sigma.max(2.0);
    let thresh = sky_med + k * sky_sigma;
    let min_net_peak = (k * sky_sigma).max(1e-5);
    let stars = detect_stars(
        &lum,
        w,
        h,
        thresh,
        saturation_ceiling,
        min_net_peak,
        min_dist,
        max_stars,
    );
    let psf_slice = &stars[..stars.len().min(80)];
    let (mean_fwhm, mean_elong) = mean_psf_metrics(psf_slice);
    (lum, stars, mean_fwhm, mean_elong, sky_sigma)
}

pub(crate) fn detect_stars_for_photometry(
    img: &AstroImage,
    threshold_sigma: f32,
    saturation_ceiling: f32,
    max_stars: usize,
) -> (Vec<DetectedStar>, f32) {
    let w = img.width as usize;
    let h = img.height as usize;
    if w < 15 || h < 15 {
        return (Vec::new(), 1e-6);
    }
    let (_, stars, _, _, sky_sigma) =
        extract_luma_and_stars_ex(img, threshold_sigma, saturation_ceiling, 5.0, max_stars);
    (stars, sky_sigma)
}

/// Fast PSF probe returning `(stars_detected, mean_fwhm, mean_elongation)` without modifying pixels.
pub fn measure_star_psf(img: &AstroImage, threshold_sigma: f32) -> (usize, f32, f32) {
    let w = img.width as usize;
    let h = img.height as usize;
    if w < 15 || h < 15 {
        return (0, 0.0, 1.0);
    }
    let (_, stars, fwhm, elong, _) =
        extract_luma_and_stars_ex(img, threshold_sigma, 0.90, 8.0, 80);
    (stars.len(), fwhm, elong)
}

/// Estimates unsaturated star PSFs and applies local masked deconvolution + star tightening.
pub fn correct_stars(img: &AstroImage, cfg: &StarCorrectionConfig) -> StarCorrectionResult {
    let w = img.width as usize;
    let h = img.height as usize;
    if !cfg.enabled || (cfg.strength <= 1e-4 && cfg.star_reduction <= 1e-4) || w < 8 || h < 8 {
        return StarCorrectionResult {
            image: img.clone(),
            stars_detected: 0,
            fwhm_before: 0.0,
            fwhm_after: 0.0,
            elongation_before: 1.0,
            elongation_after: 1.0,
            stars: Vec::new(),
        };
    }

    let (lum, stars_before, fwhm_before, elongation_before, sky_sigma) =
        extract_luma_and_stars_ex(img, cfg.threshold_sigma, 0.90, 8.0, 4096);

    if stars_before.is_empty() {
        return StarCorrectionResult {
            image: img.clone(),
            stars_detected: 0,
            fwhm_before,
            fwhm_after: fwhm_before,
            elongation_before,
            elongation_after: elongation_before,
            stars: stars_before,
        };
    }

    let mut out_lum = lum.clone();
    for star in &stars_before {
        process_star_patch(&lum, &mut out_lum, w, h, star, sky_sigma, cfg);
    }

    let min_net_peak = (cfg.threshold_sigma.max(2.0) * sky_sigma).max(1e-5);
    let psf_sample = &stars_before[..stars_before.len().min(80)];
    let stars_after = remeasure_stars(&out_lum, w, h, psf_sample, min_net_peak);
    let (fwhm_after, elongation_after) = mean_psf_metrics(&stars_after);

    let mut out = img.clone();
    for i in 0..out.pixel_count() {
        let base_l = lum[i];
        let new_l = out_lum[i];
        if (new_l - base_l).abs() > 1e-7 && base_l > 1e-6 {
            let scale = (new_l / base_l).clamp(0.15, 2.2);
            out.r[i] = (out.r[i] * scale).clamp(0.0, 1.0);
            out.g[i] = (out.g[i] * scale).clamp(0.0, 1.0);
            out.b[i] = (out.b[i] * scale).clamp(0.0, 1.0);
        }
    }

    StarCorrectionResult {
        image: out,
        stars_detected: stars_before.len(),
        fwhm_before,
        fwhm_after,
        elongation_before,
        elongation_after,
        stars: stars_before,
    }
}

#[allow(clippy::too_many_arguments)]
fn detect_stars(
    lum: &[f32],
    w: usize,
    h: usize,
    thresh: f32,
    saturation_ceiling: f32,
    min_net_peak: f32,
    min_dist: f32,
    max_stars: usize,
) -> Vec<DetectedStar> {
    if w < 15 || h < 15 {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    for y in 6..(h - 6) {
        let row = y * w;
        for x in 6..(w - 6) {
            let v = lum[row + x];
            if v < thresh || v > saturation_ceiling {
                continue;
            }
            if is_local_max_3x3(lum, w, x, y, v) {
                candidates.push((x, y, v));
            }
        }
    }

    candidates.sort_by(|a, b| b.2.total_cmp(&a.2));

    let cell_sz = min_dist.ceil().max(1.0) as usize;
    let grid_w = w.div_ceil(cell_sz);
    let grid_h = h.div_ceil(cell_sz);
    let mut grid: Vec<Vec<usize>> = vec![Vec::new(); grid_w * grid_h];
    let min_dist_sq = min_dist * min_dist;

    let mut stars: Vec<DetectedStar> = Vec::with_capacity(max_stars.min(candidates.len()));
    for (cx, cy, peak) in candidates {
        if stars.len() >= max_stars {
            break;
        }
        let gx = (cx / cell_sz).min(grid_w - 1) as isize;
        let gy = (cy / cell_sz).min(grid_h - 1) as isize;
        let mut too_close = false;
        'nbr: for dy in -1_isize..=1 {
            let ny = gy + dy;
            if ny < 0 || ny >= grid_h as isize {
                continue;
            }
            for dx in -1_isize..=1 {
                let nx = gx + dx;
                if nx < 0 || nx >= grid_w as isize {
                    continue;
                }
                for &idx in &grid[ny as usize * grid_w + nx as usize] {
                    let s = &stars[idx];
                    let fx = s.x - cx as f32;
                    let fy = s.y - cy as f32;
                    if fx * fx + fy * fy < min_dist_sq {
                        too_close = true;
                        break 'nbr;
                    }
                }
            }
        }
        if too_close {
            continue;
        }
        if let Some(m) = measure_star_moments(lum, w, cx, cy, peak, min_net_peak) {
            let idx = stars.len();
            let sgx = ((m.x.max(0.0) as usize) / cell_sz).min(grid_w - 1);
            let sgy = ((m.y.max(0.0) as usize) / cell_sz).min(grid_h - 1);
            grid[sgy * grid_w + sgx].push(idx);
            stars.push(m);
        }
    }
    stars
}

fn is_local_max_3x3(lum: &[f32], w: usize, x: usize, y: usize, center: f32) -> bool {
    for dy in -1_isize..=1 {
        let row = (y as isize + dy) as usize * w;
        for dx in -1_isize..=1 {
            if dx == 0 && dy == 0 {
                continue;
            }
            if lum[row + (x as isize + dx) as usize] > center {
                return false;
            }
        }
    }
    true
}

fn patch_bg_ring(lum: &[f32], w: usize, cx: usize, cy: usize, rad: isize) -> f32 {
    let mut ring = Vec::with_capacity((rad as usize * 8).max(8));
    for dy in -rad..=rad {
        for dx in -rad..=rad {
            if dx.abs() != rad && dy.abs() != rad {
                continue;
            }
            let px = (cx as isize + dx) as usize;
            let py = (cy as isize + dy) as usize;
            ring.push(lum[py * w + px]);
        }
    }
    let mid = ring.len() / 3;
    let (_, val, _) = ring.select_nth_unstable_by(mid, f32::total_cmp);
    *val
}

fn measure_star_moments(
    lum: &[f32],
    w: usize,
    cx: usize,
    cy: usize,
    peak: f32,
    min_net_peak: f32,
) -> Option<DetectedStar> {
    let bg = patch_bg_ring(lum, w, cx, cy, 5);
    let net_peak = peak - bg;
    if net_peak < min_net_peak {
        return None;
    }

    let cutoff = net_peak * 0.05;
    let mut sum_w = 0.0_f32;
    let mut sum_x = 0.0_f32;
    let mut sum_y = 0.0_f32;
    for dy in -5_isize..=5 {
        for dx in -5_isize..=5 {
            let ex = lum[(cy as isize + dy) as usize * w + (cx as isize + dx) as usize] - bg;
            if ex > cutoff {
                sum_w += ex;
                sum_x += ex * dx as f32;
                sum_y += ex * dy as f32;
            }
        }
    }
    if sum_w <= 1e-6 {
        return None;
    }

    let mx = sum_x / sum_w;
    let my = sum_y / sum_w;
    let mut ixx = 0.0_f32;
    let mut iyy = 0.0_f32;
    let mut ixy = 0.0_f32;
    for dy in -5_isize..=5 {
        for dx in -5_isize..=5 {
            let ex = lum[(cy as isize + dy) as usize * w + (cx as isize + dx) as usize] - bg;
            if ex > cutoff {
                let fx = dx as f32 - mx;
                let fy = dy as f32 - my;
                ixx += ex * fx * fx;
                iyy += ex * fy * fy;
                ixy += ex * fx * fy;
            }
        }
    }
    ixx = (ixx / sum_w).max(0.08);
    iyy = (iyy / sum_w).max(0.08);
    ixy /= sum_w;

    let trace = ixx + iyy;
    let disc = ((ixx - iyy).powi(2) + 4.0 * ixy * ixy).sqrt();
    let l1 = ((trace + disc) * 0.5).max(0.08);
    let l2 = ((trace - disc) * 0.5).max(0.08);
    let sigma_maj = l1.sqrt();
    let sigma_min = l2.sqrt();
    let fwhm = 2.3548 * ((l1 + l2) * 0.5).sqrt();
    if !(1.1..=14.0).contains(&fwhm) {
        return None;
    }

    Some(DetectedStar {
        x: cx as f32 + mx,
        y: cy as f32 + my,
        peak,
        fwhm,
        elongation: (sigma_maj / sigma_min).clamp(1.0, 4.0),
        theta_rad: 0.5 * (2.0 * ixy).atan2(ixx - iyy),
    })
}

fn remeasure_stars(
    lum: &[f32],
    w: usize,
    h: usize,
    prior: &[DetectedStar],
    min_net_peak: f32,
) -> Vec<DetectedStar> {
    prior
        .iter()
        .filter_map(|s| {
            let cx = (s.x.round() as isize).clamp(6, w as isize - 7) as usize;
            let cy = (s.y.round() as isize).clamp(6, h as isize - 7) as usize;
            measure_star_moments(lum, w, cx, cy, lum[cy * w + cx], min_net_peak)
        })
        .collect()
}

fn mean_psf_metrics(stars: &[DetectedStar]) -> (f32, f32) {
    if stars.is_empty() {
        return (0.0, 1.0);
    }
    let n = stars.len() as f32;
    let mean_fwhm = stars.iter().map(|s| s.fwhm).sum::<f32>() / n;
    let mean_elong = stars.iter().map(|s| s.elongation).sum::<f32>() / n;
    (mean_fwhm, mean_elong)
}

fn process_star_patch(
    orig: &[f32],
    out: &mut [f32],
    w: usize,
    h: usize,
    star: &DetectedStar,
    sky_sigma: f32,
    cfg: &StarCorrectionConfig,
) {
    const PRAD: usize = 6;
    const PW: usize = PRAD * 2 + 1;
    let cx = star.x.round() as isize;
    let cy = star.y.round() as isize;
    if cx < PRAD as isize || cy < PRAD as isize || cx + PRAD as isize >= w as isize || cy + PRAD as isize >= h as isize {
        return;
    }

    let bg = patch_bg_ring(orig, w, cx as usize, cy as usize, PRAD as isize);
    let mut patch = [0.0_f32; PW * PW];
    let mut peak_ex = 0.0_f32;
    for py in 0..PW {
        let sy = (cy + py as isize - PRAD as isize) as usize;
        for px in 0..PW {
            let sx = (cx + px as isize - PRAD as isize) as usize;
            let signed_ex = orig[sy * w + sx] - bg;
            let pos_ex = signed_ex.max(0.0);
            patch[py * PW + px] = pos_ex;
            peak_ex = peak_ex.max(pos_ex);
        }
    }
    if peak_ex <= 1e-5 {
        return;
    }

    let de_trailed = de_elongate_patch(&patch, star, cfg.elongation_fix);
    let kernel = build_symmetric_psf_kernel(cfg.psf_radius);
    let mut est = de_trailed;
    let iters = cfg.iterations.clamp(1, 12);
    for _ in 0..iters {
        let conv = convolve_13x13(&est, &kernel);
        let mut ratio = [0.0_f32; PW * PW];
        for i in 0..(PW * PW) {
            ratio[i] = de_trailed[i] / conv[i].max(1e-6);
        }
        let corr = convolve_13x13(&ratio, &kernel);
        for i in 0..(PW * PW) {
            est[i] = (est[i] * corr[i]).clamp(0.0, peak_ex * 1.15);
        }
    }

    let strength = cfg.strength.clamp(0.0, 1.0);
    let erode = (1.0 - cfg.star_reduction.clamp(0.0, 0.5) * 0.45).max(0.65);
    let active_hi = (sky_sigma * 1.5).max(1e-5);
    for py in 0..PW {
        let dy = py as f32 - PRAD as f32;
        let sy = (cy + py as isize - PRAD as isize) as usize;
        for px in 0..PW {
            let dx = px as f32 - PRAD as f32;
            let r2 = dx * dx + dy * dy;
            if r2 > (PRAD as f32 * PRAD as f32) {
                continue;
            }
            let feather = (1.0 - r2 / (PRAD as f32 * PRAD as f32)).powi(2);
            let i = py * PW + px;
            let base = patch[i];
            let deconv = est[i];
            let tightened = if erode < 0.999 && base > 0.0 {
                peak_ex * (deconv / peak_ex.max(1e-6)).powf(1.0 / erode)
            } else {
                deconv
            };
            let delta = tightened - base;
            let active_w = smoothstep(0.0, active_hi, base);
            let dst_idx = sy * w + (cx + px as isize - PRAD as isize) as usize;
            out[dst_idx] = (orig[dst_idx] + strength * feather * active_w * delta).clamp(0.0, 1.0);
        }
    }
}

/// Compresses elongated star wings along the measured major axis toward minor-axis circularity.
fn de_elongate_patch(patch: &[f32; 169], star: &DetectedStar, elongation_fix: f32) -> [f32; 169] {
    let fix = elongation_fix.clamp(0.0, 1.0);
    if fix <= 1e-4 || star.elongation <= 1.04 {
        return *patch;
    }

    let pull = 1.0 + (star.elongation - 1.0) * fix * 0.85;
    let cos_t = star.theta_rad.cos();
    let sin_t = star.theta_rad.sin();
    let mut out = [0.0_f32; 169];

    for py in 0..13 {
        let dy = py as f32 - 6.0;
        for px in 0..13 {
            let dx = px as f32 - 6.0;
            let u = dx * cos_t + dy * sin_t;
            let v = -dx * sin_t + dy * cos_t;
            let u_src = u * pull;
            let sx = (6.0 + u_src * cos_t - v * sin_t).clamp(0.0, 12.0);
            let sy = (6.0 + u_src * sin_t + v * cos_t).clamp(0.0, 12.0);

            let x0 = sx.floor() as usize;
            let y0 = sy.floor() as usize;
            let x1 = (x0 + 1).min(12);
            let y1 = (y0 + 1).min(12);
            let fx = sx - x0 as f32;
            let fy = sy - y0 as f32;

            let v00 = patch[y0 * 13 + x0];
            let v10 = patch[y0 * 13 + x1];
            let v01 = patch[y1 * 13 + x0];
            let v11 = patch[y1 * 13 + x1];
            out[py * 13 + px] = (v00 + fx * (v10 - v00)) * (1.0 - fy) + (v01 + fx * (v11 - v01)) * fy;
        }
    }
    out
}

fn build_symmetric_psf_kernel(psf_radius: f32) -> [f32; 25] {
    let sigma = (psf_radius * 0.58).clamp(0.42, 2.4);
    let mut k = [0.0_f32; 25];
    let mut sum = 0.0_f32;
    for ky in -2_isize..=2 {
        for kx in -2_isize..=2 {
            let r2 = (kx * kx + ky * ky) as f32;
            let w = (-0.5 * r2 / (sigma * sigma)).exp();
            k[(ky + 2) as usize * 5 + (kx + 2) as usize] = w;
            sum += w;
        }
    }
    let inv = 1.0 / sum.max(1e-6);
    for w in &mut k {
        *w *= inv;
    }
    k
}

fn convolve_13x13(buf: &[f32; 169], k: &[f32; 25]) -> [f32; 169] {
    let mut out = [0.0_f32; 169];
    for y in 0..13_isize {
        for x in 0..13_isize {
            let mut acc = 0.0_f32;
            for ky in -2_isize..=2 {
                let yy = (y + ky).clamp(0, 12) as usize * 13;
                for kx in -2_isize..=2 {
                    let xx = (x + kx).clamp(0, 12) as usize;
                    acc += buf[yy + xx] * k[(ky + 2) as usize * 5 + (kx + 2) as usize];
                }
            }
            out[y as usize * 13 + x as usize] = acc;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{ColorSpace, ImageMetadata};

    #[test]
    fn star_correction_reduces_fwhm_and_elongation_without_touching_sky() {
        let w = 96_u32;
        let h = 96_u32;
        let n = (w * h) as usize;
        let bg = 0.025_f32;
        let mut r = vec![bg; n];
        let mut g = vec![bg; n];
        let mut b = vec![bg; n];

        // Plant several elongated stars across the frame.
        for &(sx, sy) in &[(24.0_f32, 24.0_f32), (68.0, 28.0), (45.0, 68.0)] {
            for y in 0..h {
                for x in 0..w {
                    let dx = x as f32 - sx;
                    let dy = y as f32 - sy;
                    let amp = 0.70 * (-0.5 * ((dx * dx) / 4.8 + (dy * dy) / 1.4)).exp();
                    let i = y as usize * w as usize + x as usize;
                    r[i] += amp;
                    g[i] += amp * 0.96;
                    b[i] += amp * 0.90;
                }
            }
        }

        let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let res = correct_stars(
            &img,
            &StarCorrectionConfig {
                strength: 0.75,
                elongation_fix: 0.70,
                iterations: 7,
                ..Default::default()
            },
        );
        assert_eq!(res.stars_detected, 3);
        assert!(
            res.fwhm_after < res.fwhm_before,
            "expected smaller FWHM: {} vs {}",
            res.fwhm_after,
            res.fwhm_before
        );
        assert!(
            res.elongation_after < res.elongation_before,
            "expected rounder stars: {} vs {}",
            res.elongation_after,
            res.elongation_before
        );

        // Background corner far from stars stays untouched.
        assert!((res.image.sample_pixel(3, 3).unwrap()[0] - bg).abs() < 1e-6);
    }
}
