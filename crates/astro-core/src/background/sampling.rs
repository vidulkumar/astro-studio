//! Local-trend 2-pass sky sampling with optional perimeter edge anchors and center protection.

use crate::color_space::rec709_luma;
use crate::image::AstroImage;
use crate::stats::median_in_place;

use super::surface::fit_poly_huber_irls;
use super::{BackgroundConfig, BgSample};

pub(super) fn measure_box_sample(
    img: &AstroImage,
    nx: f32,
    ny: f32,
    radius: u32,
) -> ([f32; 3], f32) {
    let cx = ((nx.clamp(0.0, 1.0) * (img.width - 1) as f32).round()) as i32;
    let cy = ((ny.clamp(0.0, 1.0) * (img.height - 1) as f32).round()) as i32;
    let rad = radius.max(1) as i32;
    let x0 = (cx - rad).max(0) as u32;
    let x1 = (cx + rad).min(img.width as i32 - 1) as u32;
    let y0 = (cy - rad).max(0) as u32;
    let y1 = (cy + rad).min(img.height as i32 - 1) as u32;

    let cap = ((x1 - x0 + 1) * (y1 - y0 + 1)) as usize;
    let mut rs = Vec::with_capacity(cap);
    let mut gs = Vec::with_capacity(cap);
    let mut bs = Vec::with_capacity(cap);
    let mut ls = Vec::with_capacity(cap);

    let w = img.width as usize;
    for py in y0..=y1 {
        let row = py as usize * w;
        for px in x0..=x1 {
            let idx = row + px as usize;
            let rv = img.r[idx];
            let gv = img.g[idx];
            let bv = img.b[idx];
            rs.push(rv);
            gs.push(gv);
            bs.push(bv);
            ls.push(rec709_luma([rv, gv, bv]));
        }
    }

    let mr = median_in_place(&mut rs);
    let mg = median_in_place(&mut gs);
    let mb = median_in_place(&mut bs);
    let ml = median_in_place(&mut ls);
    for v in &mut ls {
        *v = (*v - ml).abs();
    }
    let mad = median_in_place(&mut ls) * 1.4826;
    ([mr, mg, mb], mad)
}

pub(super) fn measure_sky_gradient_span(img: &AstroImage) -> f32 {
    let mut lumas = Vec::with_capacity(48);
    for gy in 0..6 {
        let ny = 0.04 + (gy as f32 / 5.0) * 0.92;
        for gx in 0..8 {
            let nx = 0.04 + (gx as f32 / 7.0) * 0.92;
            let (rgb, _) = measure_box_sample(img, nx, ny, 5);
            lumas.push(rec709_luma(rgb));
        }
    }
    lumas.sort_by(f32::total_cmp);
    // Span across the darker half of sky tiles (avoids central stars/galaxy core while reading edges).
    let dark_count = (lumas.len() / 2).max(2);
    lumas[dark_count - 1] - lumas[0]
}

fn is_removed(nx: f32, ny: f32, removed: &[[f32; 2]]) -> bool {
    removed.iter().any(|&[rx, ry]| {
        let dx = rx - nx;
        let dy = ry - ny;
        dx * dx + dy * dy < 0.03 * 0.03
    })
}

pub(super) fn build_and_filter_samples(img: &AstroImage, cfg: &BackgroundConfig) -> Vec<BgSample> {
    let cols = cfg.grid_cols.clamp(3, 16);
    let rows = cfg.grid_rows.clamp(3, 16);
    let mut samples = Vec::with_capacity(cols as usize * rows as usize + 20 + cfg.manual_samples.len());

    let mut push_auto = |nx: f32, ny: f32| {
        if is_removed(nx, ny, &cfg.removed_auto_points) {
            return;
        }
        let (rgb, local_mad) = measure_box_sample(img, nx, ny, cfg.box_radius);
        samples.push(BgSample {
            x: nx,
            y: ny,
            manual: false,
            rejected: false,
            rgb,
            local_mad,
        });
    };

    for gy in 0..rows {
        let ny = 0.06 + (gy as f32 / (rows - 1) as f32) * 0.88;
        for gx in 0..cols {
            let nx = 0.06 + (gx as f32 / (cols - 1) as f32) * 0.88;
            push_auto(nx, ny);
        }
    }

    // Perimeter sample ring anchors steep city light pollution domes entering from frame borders.
    if cfg.edge_boost {
        for &nx in &[0.025_f32, 0.19, 0.38, 0.62, 0.81, 0.975] {
            push_auto(nx, 0.025);
            push_auto(nx, 0.975);
        }
        for &ny in &[0.19_f32, 0.38, 0.62, 0.81] {
            push_auto(0.025, ny);
            push_auto(0.975, ny);
        }
    }

    if !samples.is_empty() {
        filter_auto_samples(&mut samples, cfg);
    }

    for &[mx, my] in &cfg.manual_samples {
        let (rgb, local_mad) = measure_box_sample(img, mx, my, cfg.box_radius);
        samples.push(BgSample {
            x: mx.clamp(0.0, 1.0),
            y: my.clamp(0.0, 1.0),
            manual: true,
            rejected: false,
            rgb,
            local_mad,
        });
    }

    samples
}

fn filter_auto_samples(samples: &mut [BgSample], cfg: &BackgroundConfig) {
    let mut lumas: Vec<f32> = samples.iter().map(|s| rec709_luma(s.rgb)).collect();
    let global_med = median_in_place(&mut lumas);

    let mut mads: Vec<f32> = samples.iter().map(|s| s.local_mad).collect();
    let noise_med = median_in_place(&mut mads).max(0.0008);
    let protect_r2 = if cfg.center_protect > 0.01 {
        Some((cfg.center_protect.clamp(0.0, 0.55)).powi(2))
    } else {
        None
    };

    // Pass 1: reject black stacking margins, protected centered objects, and high-texture star/nebula boxes.
    let mut trend_pts: Vec<(f32, f32, f32)> = Vec::with_capacity(samples.len());
    for s in samples.iter_mut() {
        let l = rec709_luma(s.rgb);
        let dead_border = global_med > 0.003 && l < 1e-4;
        let in_center = protect_r2.is_some_and(|r2| {
            let dx = s.x - 0.5;
            let dy = s.y - 0.5;
            dx * dx + dy * dy < r2
        });
        let textured = s.local_mad > noise_med * (1.35 + cfg.tolerance_sigma);

        if dead_border || in_center || textured {
            s.rejected = true;
        } else {
            trend_pts.push((s.x, s.y, l));
        }
    }

    // Pass 2: fit robust quadratic sky trend across smooth survivors so bright side LP is kept,
    // while isolated blobs (nebulae/galaxies) sitting above the smooth trend are rejected.
    if trend_pts.len() >= 6 {
        let trend_coeffs = fit_poly_huber_irls(&trend_pts, false, cfg.smoothing.max(0.15));
        let mut residuals = Vec::with_capacity(trend_pts.len());
        let mut indices = Vec::with_capacity(trend_pts.len());

        for (idx, s) in samples.iter().enumerate() {
            if s.rejected {
                continue;
            }
            let u = s.x as f64 - 0.5;
            let v = s.y as f64 - 0.5;
            let pred = eval_poly_deg2(&trend_coeffs, u, v) as f32;
            let res = rec709_luma(s.rgb) - pred;
            residuals.push(res);
            indices.push((idx, res));
        }

        let mut res_copy = residuals.clone();
        let res_med = median_in_place(&mut res_copy);
        let mut res_dev: Vec<f32> = residuals.iter().map(|r| (r - res_med).abs()).collect();
        let res_mad = (median_in_place(&mut res_dev) * 1.4826).max(0.0015);
        let cutoff = res_med + cfg.tolerance_sigma * res_mad;

        for (idx, res) in indices {
            if res > cutoff {
                samples[idx].rejected = true;
            }
        }
    }

    // Safety floor: ensure at least 6 lowest-MAD/residual samples stay active for well-conditioned fits.
    let active_count = samples.iter().filter(|s| !s.rejected).count();
    if active_count < 6 {
        let mut order: Vec<usize> = (0..samples.len()).collect();
        order.sort_by(|&a, &b| {
            let la = rec709_luma(samples[a].rgb) + samples[a].local_mad * 2.0;
            let lb = rec709_luma(samples[b].rgb) + samples[b].local_mad * 2.0;
            la.total_cmp(&lb)
        });
        for idx in order.into_iter().take(6) {
            samples[idx].rejected = false;
        }
    }
}

fn eval_poly_deg2(c: &[f64], u: f64, v: f64) -> f64 {
    c[0] + c[1] * u + c[2] * v + c[3] * u * u + c[4] * u * v + c[5] * v * v
}
