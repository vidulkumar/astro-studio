//! Linear solvers, Huber-IRLS polynomial surface fits, Thin-Plate Spline RBF, and per-channel radial vignetting.

use super::{BackgroundConfig, BgSample, SurfaceModel};

pub(super) fn solve_linear_system(mut a: Vec<f64>, mut b: Vec<f64>, n: usize) -> Option<Vec<f64>> {
    for col in 0..n {
        let mut pivot_row = col;
        let mut pivot_abs = a[col * n + col].abs();
        for row in (col + 1)..n {
            let v = a[row * n + col].abs();
            if v > pivot_abs {
                pivot_abs = v;
                pivot_row = row;
            }
        }
        if pivot_abs < 1e-12 {
            return None;
        }
        if pivot_row != col {
            for k in col..n {
                a.swap(col * n + k, pivot_row * n + k);
            }
            b.swap(col, pivot_row);
        }

        let inv = 1.0 / a[col * n + col];
        for row in (col + 1)..n {
            let factor = a[row * n + col] * inv;
            if factor == 0.0 {
                continue;
            }
            for k in col..n {
                a[row * n + k] -= factor * a[col * n + k];
            }
            b[row] -= factor * b[col];
        }
    }

    let mut x = vec![0.0_f64; n];
    for row in (0..n).rev() {
        let mut sum = b[row];
        for k in (row + 1)..n {
            sum -= a[row * n + k] * x[k];
        }
        x[row] = sum / a[row * n + row];
    }
    Some(x)
}

pub(super) fn poly_basis(u: f64, v: f64, deg3: bool) -> [f64; 10] {
    let u2 = u * u;
    let v2 = v * v;
    let uv = u * v;
    if deg3 {
        [1.0, u, v, u2, uv, v2, u2 * u, u2 * v, u * v2, v2 * v]
    } else {
        [1.0, u, v, u2, uv, v2, 0.0, 0.0, 0.0, 0.0]
    }
}

/// Fits a robust Huber-weighted 2D polynomial (`4` IRLS passes) to normalized `(x, y, val)` points.
pub(super) fn fit_poly_huber_irls(pts: &[(f32, f32, f32)], deg3: bool, smoothing: f32) -> Vec<f64> {
    let m = if deg3 { 10 } else { 6 };
    let mut weights = vec![1.0_f64; pts.len()];
    let mut coeffs = vec![0.0_f64; m];
    let reg = 1e-5 + smoothing as f64 * 0.04;

    for iter in 0..4 {
        let mut ata = vec![0.0_f64; m * m];
        let mut aty = vec![0.0_f64; m];

        for (idx, &(x, y, val)) in pts.iter().enumerate() {
            let w = weights[idx];
            let phi = poly_basis(x as f64 - 0.5, y as f64 - 0.5, deg3);
            let yv = val as f64;
            for i in 0..m {
                aty[i] += w * phi[i] * yv;
                for j in 0..m {
                    ata[i * m + j] += w * phi[i] * phi[j];
                }
            }
        }
        for i in 1..m {
            ata[i * m + i] += reg;
        }

        coeffs = solve_linear_system(ata, aty, m).unwrap_or_else(|| {
            let mean = pts.iter().map(|p| p.2 as f64).sum::<f64>() / pts.len().max(1) as f64;
            let mut fallback = vec![0.0_f64; m];
            fallback[0] = mean;
            fallback
        });

        if iter < 3 && pts.len() >= m {
            let mut abs_res: Vec<f64> = pts
                .iter()
                .map(|&(x, y, val)| {
                    let phi = poly_basis(x as f64 - 0.5, y as f64 - 0.5, deg3);
                    let pred: f64 = coeffs.iter().zip(&phi[..m]).map(|(c, p)| c * p).sum();
                    (val as f64 - pred).abs()
                })
                .collect();
            let mut sorted = abs_res.clone();
            sorted.sort_by(f64::total_cmp);
            let scale = (sorted[sorted.len() / 2] * 1.4826).max(0.002) * 1.345;
            for (w, r) in weights.iter_mut().zip(abs_res.drain(..)) {
                *w = if r <= scale { 1.0 } else { (scale / r).max(0.08) };
            }
        }
    }

    coeffs
}

fn tps_kernel(dx: f64, dy: f64) -> f64 {
    let r2 = dx * dx + dy * dy;
    if r2 < 1e-12 {
        0.0
    } else {
        0.5 * r2 * r2.ln()
    }
}

fn fit_tps_channel(pts: &[&BgSample], ch: usize, smoothing: f32) -> Vec<f64> {
    let k = pts.len();
    let dim = k + 3;
    let mut mat = vec![0.0_f64; dim * dim];
    let mut rhs = vec![0.0_f64; dim];
    let reg = 1e-3 + smoothing.clamp(0.0, 2.0) as f64 * 0.20;

    for i in 0..k {
        let xi = pts[i].x as f64 - 0.5;
        let yi = pts[i].y as f64 - 0.5;
        rhs[i] = pts[i].rgb[ch] as f64;
        for j in 0..k {
            let xj = pts[j].x as f64 - 0.5;
            let yj = pts[j].y as f64 - 0.5;
            mat[i * dim + j] = if i == j {
                reg
            } else {
                tps_kernel(xi - xj, yi - yj)
            };
        }
        mat[i * dim + k] = 1.0;
        mat[i * dim + k + 1] = xi;
        mat[i * dim + k + 2] = yi;
        mat[k * dim + i] = 1.0;
        mat[(k + 1) * dim + i] = xi;
        mat[(k + 2) * dim + i] = yi;
    }

    solve_linear_system(mat, rhs, dim).unwrap_or_else(|| {
        let mean = pts.iter().map(|s| s.rgb[ch] as f64).sum::<f64>() / pts.len().max(1) as f64;
        let mut fallback = vec![0.0_f64; dim];
        fallback[k] = mean;
        fallback
    })
}

fn fit_radial_channel(active: &[&BgSample], ch: usize) -> Option<[f64; 3]> {
    let mut ata = vec![0.0_f64; 9];
    let mut aty = vec![0.0_f64; 3];
    for s in active {
        let dx = s.x as f64 - 0.5;
        let dy = s.y as f64 - 0.5;
        let r2 = dx * dx + dy * dy;
        let basis = [1.0, r2, r2 * r2];
        let y = s.rgb[ch] as f64;
        for i in 0..3 {
            aty[i] += basis[i] * y;
            for j in 0..3 {
                ata[i * 3 + j] += basis[i] * basis[j];
            }
        }
    }
    ata[4] += 1e-4;
    ata[8] += 1e-4;

    let c = solve_linear_system(ata, aty, 3)?;
    Some([c[0], c[1], c[2]])
}

/// Estimates per-channel symmetric radial vignetting + sensor color-shading `c0 + c1*r^2 + c2*r^4`.
/// Activates when edges fall off below center (>2.5%) OR inter-channel corner color ratio shifts (>3%).
pub(super) fn fit_radial_vignette_rgb(active: &[&BgSample]) -> Option<[[f64; 3]; 3]> {
    if active.len() < 8 {
        return None;
    }
    let chs = [
        fit_radial_channel(active, 0)?,
        fit_radial_channel(active, 1)?,
        fit_radial_channel(active, 2)?,
    ];

    let mut falloff = false;
    let mut min_ratio = f64::INFINITY;
    let mut max_ratio = f64::NEG_INFINITY;
    for c in chs {
        let center = c[0];
        let edge = c[0] + c[1] * 0.25 + c[2] * 0.0625;
        if center <= 1e-4 || edge <= 1e-4 {
            return None;
        }
        if (center - edge) > center * 0.025 {
            falloff = true;
        }
        let ratio = edge / center;
        min_ratio = min_ratio.min(ratio);
        max_ratio = max_ratio.max(ratio);
    }
    let color_shading = (max_ratio - min_ratio) > 0.03;
    if falloff || color_shading {
        Some(chs)
    } else {
        None
    }
}

pub(super) fn build_surface_planes(
    width: u32,
    height: u32,
    active: &[&BgSample],
    cfg: &BackgroundConfig,
) -> [Vec<f32>; 3] {
    let n = width as usize * height as usize;
    let mut planes = [vec![0.0_f32; n], vec![0.0_f32; n], vec![0.0_f32; n]];
    if active.is_empty() {
        return planes;
    }

    match cfg.model_kind {
        SurfaceModel::PolyDegree2 | SurfaceModel::PolyDegree3 => {
            let deg3 = cfg.model_kind == SurfaceModel::PolyDegree3;
            let m = if deg3 { 10 } else { 6 };
            let pts_ch = |ch: usize| -> Vec<(f32, f32, f32)> {
                active.iter().map(|s| (s.x, s.y, s.rgb[ch])).collect()
            };
            let coeffs = [
                fit_poly_huber_irls(&pts_ch(0), deg3, cfg.smoothing),
                fit_poly_huber_irls(&pts_ch(1), deg3, cfg.smoothing),
                fit_poly_huber_irls(&pts_ch(2), deg3, cfg.smoothing),
            ];
            let inv_w = 1.0 / width.max(1) as f64;
            let inv_h = 1.0 / height.max(1) as f64;

            for y in 0..height as usize {
                let v = (y as f64 + 0.5) * inv_h - 0.5;
                let row = y * width as usize;
                for x in 0..width as usize {
                    let u = (x as f64 + 0.5) * inv_w - 0.5;
                    let phi = poly_basis(u, v, deg3);
                    for (c, plane) in planes.iter_mut().enumerate() {
                        let sum: f64 = (0..m).map(|k| coeffs[c][k] * phi[k]).sum();
                        plane[row + x] = sum.clamp(0.0, 1.0) as f32;
                    }
                }
            }
        }
        SurfaceModel::RbfThinPlate => {
            let step = (active.len() / 128).max(1);
            let pts: Vec<&BgSample> = active.iter().copied().step_by(step).take(128).collect();
            let k = pts.len();
            let coeffs = [
                fit_tps_channel(&pts, 0, cfg.smoothing),
                fit_tps_channel(&pts, 1, cfg.smoothing),
                fit_tps_channel(&pts, 2, cfg.smoothing),
            ];

            // Evaluate smooth TPS surface on a 96x96 coarse grid and bilinearly interpolate.
            const GW: usize = 96;
            const GH: usize = 96;
            let mut coarse = [vec![0.0_f32; GW * GH], vec![0.0_f32; GW * GH], vec![0.0_f32; GW * GH]];
            for gy in 0..GH {
                let py = gy as f64 / (GH - 1) as f64 - 0.5;
                for gx in 0..GW {
                    let px = gx as f64 / (GW - 1) as f64 - 0.5;
                    for c in 0..3 {
                        let w_vec = &coeffs[c];
                        let mut sum = w_vec[k] + w_vec[k + 1] * px + w_vec[k + 2] * py;
                        for i in 0..k {
                            let sx = pts[i].x as f64 - 0.5;
                            let sy = pts[i].y as f64 - 0.5;
                            sum += w_vec[i] * tps_kernel(px - sx, py - sy);
                        }
                        coarse[c][gy * GW + gx] = sum.clamp(0.0, 1.0) as f32;
                    }
                }
            }

            let w_max = (width - 1).max(1) as f32;
            let h_max = (height - 1).max(1) as f32;
            for y in 0..height as usize {
                let fy = (y as f32 / h_max) * (GH - 1) as f32;
                let y0 = (fy.floor() as usize).min(GH - 2);
                let ty = fy - y0 as f32;
                let row = y * width as usize;
                for x in 0..width as usize {
                    let fx = (x as f32 / w_max) * (GW - 1) as f32;
                    let x0 = (fx.floor() as usize).min(GW - 2);
                    let tx = fx - x0 as f32;
                    for c in 0..3 {
                        let g00 = coarse[c][y0 * GW + x0];
                        let g10 = coarse[c][y0 * GW + x0 + 1];
                        let g01 = coarse[c][(y0 + 1) * GW + x0];
                        let g11 = coarse[c][(y0 + 1) * GW + x0 + 1];
                        let top = g00 + (g10 - g00) * tx;
                        let bot = g01 + (g11 - g01) * tx;
                        planes[c][row + x] = top + (bot - top) * ty;
                    }
                }
            }
        }
    }

    planes
}
