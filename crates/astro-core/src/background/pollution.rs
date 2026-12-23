//! Low-resolution Pollution & Signal Mask (`96x96`) separating smooth horizon/color pollution
//! from high-variance star fields, Milky Way dust lanes, and structured emission nebulae.

use crate::color_space::{rec709_luma, smoothstep};
use crate::image::AstroImage;
use crate::stats::{MAD_SCALE, median_in_place};

pub const MASK_GRID_W: usize = 96;
pub const MASK_GRID_H: usize = 96;
const CELL_COLS: usize = 24;
const CELL_ROWS: usize = 18;

#[derive(Debug, Clone)]
pub struct PollutionMask {
    pub width: u32,
    pub height: u32,
    /// Normalized light-pollution intensity per grid point (`0.0` = clean, `1.0` = heavy glow/shading).
    pub scores: Vec<f32>,
    /// Protected celestial structure weight (`0.0` = pure smooth sky, `1.0` = dense nebula/Milky Way).
    pub protected: Vec<f32>,
    pub max_score: f32,
    pub mean_score: f32,
}

impl Default for PollutionMask {
    fn default() -> Self {
        Self {
            width: MASK_GRID_W as u32,
            height: MASK_GRID_H as u32,
            scores: vec![0.0; MASK_GRID_W * MASK_GRID_H],
            protected: vec![0.0; MASK_GRID_W * MASK_GRID_H],
            max_score: 0.0,
            mean_score: 0.0,
        }
    }
}

impl PollutionMask {
    pub fn is_active(&self) -> bool {
        self.max_score > 0.02 && self.scores.len() == self.width as usize * self.height as usize
    }

    #[inline]
    pub fn sample_score(&self, nx: f32, ny: f32) -> f32 {
        sample_bilinear(&self.scores, self.width as usize, self.height as usize, nx, ny)
    }

    #[inline]
    pub fn sample_protected(&self, nx: f32, ny: f32) -> f32 {
        sample_bilinear(&self.protected, self.width as usize, self.height as usize, nx, ny)
    }
}

#[derive(Clone, Copy)]
struct CellStats {
    rgb: [f32; 3],
    luma: f32,
    local_mad: f32,
    nx: f32,
    ny: f32,
    valid: bool,
}

/// Computes a fast `24x18` sigma-clipped pollution & protection map upsampled smoothly to `96x96`.
pub fn build_pollution_mask(img: &AstroImage, center_protect: f32) -> PollutionMask {
    let w = img.width as usize;
    let h = img.height as usize;
    if w < 16 || h < 16 {
        return PollutionMask::default();
    }

    let mut cells = Vec::with_capacity(CELL_COLS * CELL_ROWS);
    let mut valid_lumas = Vec::with_capacity(CELL_COLS * CELL_ROWS);
    let mut valid_mads = Vec::with_capacity(CELL_COLS * CELL_ROWS);

    for cy in 0..CELL_ROWS {
        let y0 = cy * h / CELL_ROWS;
        let y1 = ((cy + 1) * h / CELL_ROWS).max(y0 + 1);
        let ny = (cy as f32 + 0.5) / CELL_ROWS as f32;
        for cx in 0..CELL_COLS {
            let x0 = cx * w / CELL_COLS;
            let x1 = ((cx + 1) * w / CELL_COLS).max(x0 + 1);
            let nx = (cx as f32 + 0.5) / CELL_COLS as f32;

            let (rgb, mad, valid) = measure_sigma_clipped_cell(img, x0, y0, x1, y1);
            let luma = rec709_luma(rgb);
            if valid {
                valid_lumas.push(luma);
                valid_mads.push(mad);
            }
            cells.push(CellStats {
                rgb,
                luma,
                local_mad: mad,
                nx,
                ny,
                valid,
            });
        }
    }

    if valid_lumas.len() < 8 {
        return PollutionMask::default();
    }

    let global_med = median_in_place(&mut valid_lumas.clone());
    let mad_med = median_in_place(&mut valid_mads).max(1e-5);

    // Cleanest 15% sky cells define baseline neutral-sky brightness and R/G, B/G chromaticity.
    let mut ranked: Vec<usize> = cells
        .iter()
        .enumerate()
        .filter(|(_, c)| c.valid && !(global_med > 0.003 && c.luma < 1e-4))
        .map(|(idx, _)| idx)
        .collect();
    if ranked.len() < 6 {
        return PollutionMask::default();
    }
    ranked.sort_by(|&a, &b| {
        let sa = cells[a].luma + cells[a].local_mad * 1.5;
        let sb = cells[b].luma + cells[b].local_mad * 1.5;
        sa.total_cmp(&sb)
    });
    let base_count = (ranked.len() * 15 / 100).max(3).min(ranked.len());
    let mut base_rs = Vec::with_capacity(base_count);
    let mut base_gs = Vec::with_capacity(base_count);
    let mut base_bs = Vec::with_capacity(base_count);
    for &idx in &ranked[..base_count] {
        base_rs.push(cells[idx].rgb[0]);
        base_gs.push(cells[idx].rgb[1]);
        base_bs.push(cells[idx].rgb[2]);
    }
    let r0 = median_in_place(&mut base_rs);
    let g0 = median_in_place(&mut base_gs);
    let b0 = median_in_place(&mut base_bs);
    let l0 = rec709_luma([r0, g0, b0]);
    let g_floor = (l0 * 0.2).max(1e-4);
    let rg0 = r0 / g0.max(g_floor);
    let bg0 = b0 / g0.max(g_floor);
    let bright_norm = (l0 * 0.65 + mad_med * 4.0).max(1e-4);
    let protect_r = center_protect.clamp(0.0, 0.55);

    let mut raw_scores = vec![0.0_f32; CELL_COLS * CELL_ROWS];
    let mut raw_prot = vec![0.0_f32; CELL_COLS * CELL_ROWS];

    for (i, c) in cells.iter().enumerate() {
        if !c.valid || (global_med > 0.003 && c.luma < 1e-4) {
            continue;
        }
        let dx = c.nx - 0.5;
        let dy = c.ny - 0.5;
        let dist = (dx * dx + dy * dy).sqrt();

        // High-frequency structure protects stars/dust/nebulae so bright red nebulae aren't misclassified.
        let tex_prot = smoothstep(mad_med * 1.55, mad_med * 3.4, c.local_mad);
        let cen_prot = if protect_r > 0.01 {
            1.0 - smoothstep(protect_r * 0.55, protect_r * 1.05, dist)
        } else {
            0.0
        };
        let prot = tex_prot.max(cen_prot).clamp(0.0, 1.0);
        raw_prot[i] = prot;

        let bright_ex = ((c.luma - l0) / bright_norm).max(0.0);
        let rg = c.rgb[0] / c.rgb[1].max(g_floor);
        let bg = c.rgb[2] / c.rgb[1].max(g_floor);
        let chroma_dev = ((rg - rg0).abs() + (bg - bg0).abs() - 0.08).max(0.0);
        let edge_prior = 0.72 + 0.58 * smoothstep(0.18, 0.52, dist);
        let smooth_factor = 1.0 - 0.85 * prot;

        let score = (bright_ex * 0.55 + chroma_dev * 0.65) * smooth_factor * edge_prior;
        raw_scores[i] = smoothstep(0.06, 0.95, score);
    }

    let smooth_scores = blur_grid_3tap(&raw_scores, CELL_COLS, CELL_ROWS);
    let smooth_prot = blur_grid_3tap(&raw_prot, CELL_COLS, CELL_ROWS);

    let scores = upsample_bilinear(&smooth_scores, CELL_COLS, CELL_ROWS, MASK_GRID_W, MASK_GRID_H);
    let protected = upsample_bilinear(&smooth_prot, CELL_COLS, CELL_ROWS, MASK_GRID_W, MASK_GRID_H);
    let max_score = scores.iter().copied().fold(0.0_f32, f32::max);
    let mean_score = scores.iter().sum::<f32>() / scores.len().max(1) as f32;

    PollutionMask {
        width: MASK_GRID_W as u32,
        height: MASK_GRID_H as u32,
        scores,
        protected,
        max_score,
        mean_score,
    }
}

/// 2-pass sigma-clipped cell stats (`median + 2.5*MAD` rejection) stripping bright stars from sky floor.
pub(super) fn measure_sigma_clipped_cell(
    img: &AstroImage,
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
) -> ([f32; 3], f32, bool) {
    let w = img.width as usize;
    let sx = ((x1 - x0) / 10).max(1);
    let sy = ((y1 - y0) / 10).max(1);
    let mut px: Vec<[f32; 4]> = Vec::with_capacity(121);

    for y in (y0..y1).step_by(sy) {
        let row = y * w;
        for x in (x0..x1).step_by(sx) {
            let i = row + x;
            let r = img.r[i];
            let g = img.g[i];
            let b = img.b[i];
            let l = rec709_luma([r, g, b]);
            if l.is_finite() {
                px.push([r, g, b, l]);
            }
        }
    }
    if px.is_empty() {
        return ([0.0; 3], 0.0, false);
    }

    let min_keep = (px.len() * 30 / 100).max(4).min(px.len());
    for _ in 0..2 {
        let mut lums: Vec<f32> = px.iter().map(|p| p[3]).collect();
        let med = median_in_place(&mut lums);
        for v in &mut lums {
            *v = (*v - med).abs();
        }
        let mad = (median_in_place(&mut lums) * MAD_SCALE).max(1e-5);
        let cap = med + 2.5 * mad;
        let kept: Vec<[f32; 4]> = px.iter().copied().filter(|p| p[3] <= cap).collect();
        if kept.len() >= min_keep {
            px = kept;
        }
    }

    let mut rs: Vec<f32> = px.iter().map(|p| p[0]).collect();
    let mut gs: Vec<f32> = px.iter().map(|p| p[1]).collect();
    let mut bs: Vec<f32> = px.iter().map(|p| p[2]).collect();
    let mut ls: Vec<f32> = px.iter().map(|p| p[3]).collect();

    let mr = median_in_place(&mut rs);
    let mg = median_in_place(&mut gs);
    let mb = median_in_place(&mut bs);
    let ml = median_in_place(&mut ls);
    for v in &mut ls {
        *v = (*v - ml).abs();
    }
    let mad = median_in_place(&mut ls) * MAD_SCALE;
    ([mr, mg, mb], mad, true)
}

fn blur_grid_3tap(src: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut tmp = vec![0.0_f32; src.len()];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let xl = x.saturating_sub(1);
            let xr = (x + 1).min(w - 1);
            tmp[row + x] = 0.25 * src[row + xl] + 0.5 * src[row + x] + 0.25 * src[row + xr];
        }
    }
    let mut dst = vec![0.0_f32; src.len()];
    for y in 0..h {
        let yu = y.saturating_sub(1);
        let yd = (y + 1).min(h - 1);
        for x in 0..w {
            let i = y * w + x;
            dst[i] = (0.25 * tmp[yu * w + x] + 0.5 * tmp[i] + 0.25 * tmp[yd * w + x]).clamp(0.0, 1.0);
        }
    }
    dst
}

fn upsample_bilinear(src: &[f32], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(dw * dh);
    for y in 0..dh {
        let ny = y as f32 / (dh.saturating_sub(1)).max(1) as f32;
        for x in 0..dw {
            let nx = x as f32 / (dw.saturating_sub(1)).max(1) as f32;
            out.push(sample_bilinear(src, sw, sh, nx, ny));
        }
    }
    out
}

#[inline]
fn sample_bilinear(grid: &[f32], w: usize, h: usize, nx: f32, ny: f32) -> f32 {
    if grid.is_empty() || w < 2 || h < 2 {
        return 0.0;
    }
    let fx = nx.clamp(0.0, 1.0) * (w - 1) as f32;
    let fy = ny.clamp(0.0, 1.0) * (h - 1) as f32;
    let x0 = (fx.floor() as usize).min(w - 2);
    let y0 = (fy.floor() as usize).min(h - 2);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let g00 = grid[y0 * w + x0];
    let g10 = grid[y0 * w + x0 + 1];
    let g01 = grid[(y0 + 1) * w + x0];
    let g11 = grid[(y0 + 1) * w + x0 + 1];
    let top = g00 + (g10 - g00) * tx;
    let bot = g01 + (g11 - g01) * tx;
    (top + (bot - top) * ty).clamp(0.0, 1.0)
}
