use serde::{Deserialize, Serialize};

use crate::image::{AstroImage, ColorSpace};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BackgroundMode {
    #[default]
    Subtraction,
    Division,
}

impl BackgroundMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Subtraction => "Subtraction",
            Self::Division => "Division",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SurfaceModel {
    PolyDegree2,
    #[default]
    PolyDegree3,
    RbfThinPlate,
}

impl SurfaceModel {
    pub const ALL: [Self; 3] = [Self::PolyDegree2, Self::PolyDegree3, Self::RbfThinPlate];

    pub const fn label(self) -> &'static str {
        match self {
            Self::PolyDegree2 => "Polynomial (Deg 2)",
            Self::PolyDegree3 => "Polynomial (Deg 3)",
            Self::RbfThinPlate => "Thin-Plate RBF",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BgSample {
    pub x: f32,
    pub y: f32,
    pub manual: bool,
    pub rejected: bool,
    pub rgb: [f32; 3],
    pub local_mad: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackgroundConfig {
    pub enabled: bool,
    pub mode: BackgroundMode,
    pub model_kind: SurfaceModel,
    pub grid_cols: u8,
    pub grid_rows: u8,
    pub box_radius: u32,
    pub tolerance_sigma: f32,
    pub smoothing: f32,
    pub show_model_only: bool,
    pub manual_samples: Vec<[f32; 2]>,
    pub removed_auto_points: Vec<[f32; 2]>,
}

impl Default for BackgroundConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: BackgroundMode::Subtraction,
            model_kind: SurfaceModel::PolyDegree3,
            grid_cols: 8,
            grid_rows: 6,
            box_radius: 8,
            tolerance_sigma: 1.5,
            smoothing: 0.25,
            show_model_only: false,
            manual_samples: Vec::new(),
            removed_auto_points: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BackgroundResult {
    pub image: AstroImage,
    pub model_image: AstroImage,
    pub samples: Vec<BgSample>,
    pub gradient_before: f32,
    pub gradient_after: f32,
}

fn median_sorted_in_place(vals: &mut [f32]) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    let mid = vals.len() / 2;
    let (_, m, _) = vals.select_nth_unstable_by(mid, f32::total_cmp);
    *m
}

fn measure_box_sample(img: &AstroImage, nx: f32, ny: f32, radius: u32) -> ([f32; 3], f32) {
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
            ls.push(0.2126 * rv + 0.7152 * gv + 0.0722 * bv);
        }
    }

    let mr = median_sorted_in_place(&mut rs);
    let mg = median_sorted_in_place(&mut gs);
    let mb = median_sorted_in_place(&mut bs);
    let ml = median_sorted_in_place(&mut ls);
    for v in &mut ls {
        *v = (*v - ml).abs();
    }
    let mad = median_sorted_in_place(&mut ls) * 1.4826;
    ([mr, mg, mb], mad)
}

fn solve_linear_system(mut a: Vec<f64>, mut b: Vec<f64>, n: usize) -> Option<Vec<f64>> {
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

fn poly_basis(u: f64, v: f64, deg3: bool) -> [f64; 10] {
    let u2 = u * u;
    let v2 = v * v;
    let uv = u * v;
    if deg3 {
        [1.0, u, v, u2, uv, v2, u2 * u, u2 * v, u * v2, v2 * v]
    } else {
        [1.0, u, v, u2, uv, v2, 0.0, 0.0, 0.0, 0.0]
    }
}

fn fit_poly_channel(samples: &[&BgSample], ch: usize, deg3: bool, smoothing: f32) -> Vec<f64> {
    let m = if deg3 { 10 } else { 6 };
    let mut ata = vec![0.0_f64; m * m];
    let mut aty = vec![0.0_f64; m];

    for s in samples {
        let u = s.x as f64 - 0.5;
        let v = s.y as f64 - 0.5;
        let phi = poly_basis(u, v, deg3);
        let y = s.rgb[ch] as f64;
        for i in 0..m {
            aty[i] += phi[i] * y;
            for j in 0..m {
                ata[i * m + j] += phi[i] * phi[j];
            }
        }
    }

    let reg = 1e-5 + smoothing as f64 * 0.04;
    for i in 1..m {
        ata[i * m + i] += reg;
    }

    solve_linear_system(ata, aty, m).unwrap_or_else(|| {
        let mean = samples.iter().map(|s| s.rgb[ch] as f64).sum::<f64>()
            / samples.len().max(1) as f64;
        let mut fallback = vec![0.0_f64; m];
        fallback[0] = mean;
        fallback
    })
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
            let val = if i == j {
                reg
            } else {
                tps_kernel(xi - xj, yi - yj)
            };
            mat[i * dim + j] = val;
        }
        mat[i * dim + k] = 1.0;
        mat[i * dim + k + 1] = xi;
        mat[i * dim + k + 2] = yi;
        mat[k * dim + i] = 1.0;
        mat[(k + 1) * dim + i] = xi;
        mat[(k + 2) * dim + i] = yi;
    }

    solve_linear_system(mat, rhs, dim).unwrap_or_else(|| {
        let mean =
            pts.iter().map(|s| s.rgb[ch] as f64).sum::<f64>() / pts.len().max(1) as f64;
        let mut fallback = vec![0.0_f64; dim];
        fallback[k] = mean;
        fallback
    })
}

fn build_surface_planes(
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
            let coeffs = [
                fit_poly_channel(active, 0, deg3, cfg.smoothing),
                fit_poly_channel(active, 1, deg3, cfg.smoothing),
                fit_poly_channel(active, 2, deg3, cfg.smoothing),
            ];
            let inv_w = 1.0 / width.max(1) as f64;
            let inv_h = 1.0 / height.max(1) as f64;

            for y in 0..height as usize {
                let v = (y as f64 + 0.5) * inv_h - 0.5;
                let row = y * width as usize;
                for x in 0..width as usize {
                    let u = (x as f64 + 0.5) * inv_w - 0.5;
                    let phi = poly_basis(u, v, deg3);
                    for c in 0..3 {
                        let mut sum = 0.0_f64;
                        for k in 0..m {
                            sum += coeffs[c][k] * phi[k];
                        }
                        planes[c][row + x] = sum.clamp(0.0, 1.0) as f32;
                    }
                }
            }
        }
        SurfaceModel::RbfThinPlate => {
            let step = (active.len() / 96).max(1);
            let pts: Vec<&BgSample> = active.iter().copied().step_by(step).take(96).collect();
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

fn measure_sky_gradient_span(img: &AstroImage) -> f32 {
    let mut lumas = Vec::with_capacity(48);
    for gy in 0..6 {
        let ny = 0.08 + (gy as f32 / 5.0) * 0.84;
        for gx in 0..8 {
            let nx = 0.08 + (gx as f32 / 7.0) * 0.84;
            let (rgb, _) = measure_box_sample(img, nx, ny, 6);
            lumas.push(0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]);
        }
    }
    lumas.sort_by(f32::total_cmp);
    // Span across the darker half of sky tiles (avoids stars/galaxy core).
    let dark_count = (lumas.len() / 2).max(2);
    lumas[dark_count - 1] - lumas[0]
}

/// Runs Step 4 Background Extraction (variance-filtered grid + RBF/polynomial surface removal).
pub fn extract_background(img: &AstroImage, cfg: &BackgroundConfig) -> BackgroundResult {
    let gradient_before = measure_sky_gradient_span(img);
    let cols = cfg.grid_cols.clamp(3, 16);
    let rows = cfg.grid_rows.clamp(3, 16);

    let mut samples = Vec::with_capacity(cols as usize * rows as usize + cfg.manual_samples.len());
    for gy in 0..rows {
        let ny = 0.06 + (gy as f32 / (rows - 1) as f32) * 0.88;
        for gx in 0..cols {
            let nx = 0.06 + (gx as f32 / (cols - 1) as f32) * 0.88;
            let deleted = cfg.removed_auto_points.iter().any(|&[rx, ry]| {
                let dx = rx - nx;
                let dy = ry - ny;
                dx * dx + dy * dy < 0.03 * 0.03
            });
            if deleted {
                continue;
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
        }
    }

    if !samples.is_empty() {
        let mut lumas: Vec<f32> = samples
            .iter()
            .map(|s| 0.2126 * s.rgb[0] + 0.7152 * s.rgb[1] + 0.0722 * s.rgb[2])
            .collect();
        let mut mads: Vec<f32> = samples.iter().map(|s| s.local_mad).collect();
        let sky_med = median_sorted_in_place(&mut lumas);
        for v in &mut lumas {
            *v = (*v - sky_med).abs();
        }
        let sky_mad = (median_sorted_in_place(&mut lumas) * 1.4826).max(0.0015);
        let noise_med = median_sorted_in_place(&mut mads).max(0.0008);

        for s in &mut samples {
            let l = 0.2126 * s.rgb[0] + 0.7152 * s.rgb[1] + 0.0722 * s.rgb[2];
            if l > sky_med + cfg.tolerance_sigma * sky_mad
                || s.local_mad > noise_med * (1.2 + cfg.tolerance_sigma)
            {
                s.rejected = true;
            }
        }

        // Ensure at least 6 darkest auto samples stay active so the fit is well-conditioned.
        let active_count = samples.iter().filter(|s| !s.rejected).count();
        if active_count < 6 {
            let mut order: Vec<usize> = (0..samples.len()).collect();
            order.sort_by(|&a, &b| {
                let la = 0.2126 * samples[a].rgb[0]
                    + 0.7152 * samples[a].rgb[1]
                    + 0.0722 * samples[a].rgb[2];
                let lb = 0.2126 * samples[b].rgb[0]
                    + 0.7152 * samples[b].rgb[1]
                    + 0.0722 * samples[b].rgb[2];
                la.total_cmp(&lb)
            });
            for idx in order.into_iter().take(6) {
                samples[idx].rejected = false;
            }
        }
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

    let active: Vec<&BgSample> = samples.iter().filter(|s| !s.rejected).collect();
    let [mr, mg, mb] = build_surface_planes(img.width, img.height, &active, cfg);

    let model_image = AstroImage::from_planes(
        img.width,
        img.height,
        mr,
        mg,
        mb,
        ColorSpace::Linear,
        img.metadata.clone(),
    )
    .expect("model planes valid");

    if !cfg.enabled {
        return BackgroundResult {
            image: img.clone(),
            model_image,
            samples,
            gradient_before,
            gradient_after: gradient_before,
        };
    }

    let n = img.pixel_count();
    let mut out_r = vec![0.0_f32; n];
    let mut out_g = vec![0.0_f32; n];
    let mut out_b = vec![0.0_f32; n];

    let apply_channel = |src: &[f32], model: &[f32], dst: &mut [f32]| {
        let mut sum_m = 0.0_f64;
        for &m in model {
            sum_m += m as f64;
        }
        let mean_m = (sum_m / model.len().max(1) as f64).max(1e-5) as f32;
        let anchor = mean_m.clamp(0.010, 0.025);

        match cfg.mode {
            BackgroundMode::Subtraction => {
                for i in 0..src.len() {
                    dst[i] = (src[i] - (model[i] - anchor)).clamp(0.0, 1.0);
                }
            }
            BackgroundMode::Division => {
                for i in 0..src.len() {
                    dst[i] = (src[i] * (mean_m / model[i].max(1e-4))).clamp(0.0, 1.0);
                }
            }
        }
    };

    apply_channel(&img.r, &model_image.r, &mut out_r);
    apply_channel(&img.g, &model_image.g, &mut out_g);
    apply_channel(&img.b, &model_image.b, &mut out_b);

    let image = AstroImage::from_planes(
        img.width,
        img.height,
        out_r,
        out_g,
        out_b,
        img.color_space,
        img.metadata.clone(),
    )
    .expect("extracted planes valid");
    let gradient_after = measure_sky_gradient_span(&image);

    BackgroundResult {
        image,
        model_image,
        samples,
        gradient_before,
        gradient_after,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::{SampleTarget, generate_sample_target};

    #[test]
    fn background_extraction_flattens_linear_gradient_on_m31() {
        let m31 = generate_sample_target(SampleTarget::AndromedaM31, 320, 214);
        let poly_res = extract_background(&m31, &BackgroundConfig::default());
        assert!(
            poly_res.gradient_after < poly_res.gradient_before * 0.25,
            "expected >75% gradient reduction: before={} after={}",
            poly_res.gradient_before,
            poly_res.gradient_after
        );

        let rbf_cfg = BackgroundConfig {
            model_kind: SurfaceModel::RbfThinPlate,
            ..Default::default()
        };
        let rbf_res = extract_background(&m31, &rbf_cfg);
        assert!(
            rbf_res.gradient_after < rbf_res.gradient_before * 0.25,
            "expected RBF >75% gradient reduction: before={} after={}",
            rbf_res.gradient_before,
            rbf_res.gradient_after
        );
    }
}
