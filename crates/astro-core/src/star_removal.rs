//! Step 9: Multi-Scale DoG Star Removal, SOR Harmonic Inpainting & Grain Restoration.

use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::color_space::rec709_luma;
use crate::image::AstroImage;
use crate::stats::strided_mad;

const B3_SCALE0_FACTOR: f32 = 0.890_796;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StarRemovalEngine {
    #[default]
    BuiltInTiledWavelet,
    CustomOnnx,
}

impl StarRemovalEngine {
    pub const ALL: [Self; 2] = [Self::BuiltInTiledWavelet, Self::CustomOnnx];

    pub const fn label(self) -> &'static str {
        match self {
            Self::BuiltInTiledWavelet => "Built-in Tiled Wavelet",
            Self::CustomOnnx => "Custom ONNX Slot (Local OPFS Cache)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StarRemovalPreview {
    #[default]
    Starless,
    StarsOnly,
    Original,
}

impl StarRemovalPreview {
    pub const ALL: [Self; 3] = [Self::Starless, Self::StarsOnly, Self::Original];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Starless => "Starless",
            Self::StarsOnly => "Stars Only",
            Self::Original => "Original",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StarRemovalConfig {
    pub enabled: bool,
    pub engine: StarRemovalEngine,
    pub preview: StarRemovalPreview,
    pub tile_overlap: u32,
    pub sensitivity: f32,
    pub star_radius: u32,
    pub halo_suppression: f32,
}

impl Default for StarRemovalConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            engine: StarRemovalEngine::BuiltInTiledWavelet,
            preview: StarRemovalPreview::Starless,
            tile_overlap: 64,
            sensitivity: 3.2,
            star_radius: 5,
            halo_suppression: 0.45,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StarRemovalResult {
    pub starless: AstroImage,
    pub stars_only: AstroImage,
    pub star_pixel_ratio: f32,
    pub tiles_processed: usize,
}

#[derive(Debug, Clone, Copy)]
struct StarCandidate {
    x: usize,
    y: usize,
    score: f32,
}

#[derive(Debug, Clone, Copy)]
struct DetectedStar {
    x: usize,
    y: usize,
    hwhm: f32,
    r_core: f32,
    feather: f32,
}

/// Multi-frame resumable state machine for tiled Hann-feathered star removal.
pub struct IncrementalStarRemoval {
    img: Option<AstroImage>,
    cfg: StarRemovalConfig,
    measured_fwhm: Option<f32>,
    tiles: Vec<(u32, u32)>,
    cursor: usize,
    tw: usize,
    th: usize,
    win: Vec<f32>,
    acc_r: Vec<f32>,
    acc_g: Vec<f32>,
    acc_b: Vec<f32>,
    weights: Vec<f32>,
    mask_votes: Vec<f32>,
    early_result: Option<StarRemovalResult>,
}

impl IncrementalStarRemoval {
    pub fn start(img: AstroImage, cfg: StarRemovalConfig) -> Self {
        Self::start_with_psf(img, cfg, None)
    }

    pub fn start_with_psf(
        img: AstroImage,
        cfg: StarRemovalConfig,
        measured_fwhm: Option<f32>,
    ) -> Self {
        let w = img.width as usize;
        let h = img.height as usize;
        let n = img.pixel_count();

        if !cfg.enabled || w < 8 || h < 8 {
            let stars_only = AstroImage::from_planes(
                img.width,
                img.height,
                vec![0.0; n],
                vec![0.0; n],
                vec![0.0; n],
                img.color_space,
                img.metadata.clone(),
            )
            .expect("empty stars_only valid");
            let early = StarRemovalResult {
                starless: img,
                stars_only,
                star_pixel_ratio: 0.0,
                tiles_processed: 0,
            };
            return Self {
                img: None,
                cfg,
                measured_fwhm,
                tiles: Vec::new(),
                cursor: 0,
                tw: 0,
                th: 0,
                win: Vec::new(),
                acc_r: Vec::new(),
                acc_g: Vec::new(),
                acc_b: Vec::new(),
                weights: Vec::new(),
                mask_votes: Vec::new(),
                early_result: Some(early),
            };
        }

        let tile_size = 512_u32;
        let overlap = cfg.tile_overlap.clamp(16, 128);
        let tw = tile_size.min(img.width) as usize;
        let th = tile_size.min(img.height) as usize;
        let xs = axis_starts(img.width, tw as u32, overlap.min((tw as u32).saturating_sub(1)));
        let ys = axis_starts(img.height, th as u32, overlap.min((th as u32).saturating_sub(1)));
        let mut tiles = Vec::with_capacity(xs.len() * ys.len());
        for &ty0 in &ys {
            for &tx0 in &xs {
                tiles.push((tx0, ty0));
            }
        }

        Self {
            img: Some(img),
            cfg,
            measured_fwhm,
            tiles,
            cursor: 0,
            tw,
            th,
            win: hann_window_2d(tw, th),
            acc_r: vec![0.0_f32; n],
            acc_g: vec![0.0_f32; n],
            acc_b: vec![0.0_f32; n],
            weights: vec![0.0_f32; n],
            mask_votes: vec![0.0_f32; n],
            early_result: None,
        }
    }

    pub fn progress(&self) -> (usize, usize) {
        (self.cursor, self.tiles.len())
    }

    /// Processes up to `max_tiles` overlapping tiles, returning `true` while tiles remain.
    pub fn step_tiles(&mut self, max_tiles: usize) -> bool {
        if self.early_result.is_some() || self.cursor >= self.tiles.len() {
            return false;
        }
        let budget = max_tiles.max(1);
        let img = self.img.as_ref().expect("image present while running");
        let w = img.width as usize;
        let tw = self.tw;
        let th = self.th;
        let mut ran = 0_usize;

        while ran < budget && self.cursor < self.tiles.len() {
            let (tx0, ty0) = self.tiles[self.cursor];
            let (sr, sg, sb, tile_mask) = process_tile(
                img,
                tx0 as usize,
                ty0 as usize,
                tw,
                th,
                &self.cfg,
                self.measured_fwhm,
            );
            for ly in 0..th {
                let dst_row = (ty0 as usize + ly) * w + tx0 as usize;
                let src_row = ly * tw;
                for lx in 0..tw {
                    let si = src_row + lx;
                    let di = dst_row + lx;
                    let hw = self.win[si];
                    self.acc_r[di] += sr[si] * hw;
                    self.acc_g[di] += sg[si] * hw;
                    self.acc_b[di] += sb[si] * hw;
                    self.weights[di] += hw;
                    self.mask_votes[di] = self.mask_votes[di].max(tile_mask[si]);
                }
            }
            self.cursor += 1;
            ran += 1;
        }

        self.cursor < self.tiles.len()
    }

    pub fn finish(mut self) -> StarRemovalResult {
        if let Some(early) = self.early_result {
            return early;
        }
        while self.step_tiles(usize::MAX) {}

        let img = self.img.take().expect("image present at finish");
        let n = img.pixel_count();
        let mut star_r = Vec::with_capacity(n);
        let mut star_g = Vec::with_capacity(n);
        let mut star_b = Vec::with_capacity(n);
        let mut masked_px = 0_usize;

        for i in 0..n {
            let inv = 1.0 / self.weights[i].max(1e-12);
            let sl_r = (self.acc_r[i] * inv).clamp(0.0, img.r[i]);
            let sl_g = (self.acc_g[i] * inv).clamp(0.0, img.g[i]);
            let sl_b = (self.acc_b[i] * inv).clamp(0.0, img.b[i]);
            self.acc_r[i] = sl_r;
            self.acc_g[i] = sl_g;
            self.acc_b[i] = sl_b;
            star_r.push((img.r[i] - sl_r).clamp(0.0, 1.0));
            star_g.push((img.g[i] - sl_g).clamp(0.0, 1.0));
            star_b.push((img.b[i] - sl_b).clamp(0.0, 1.0));
            if self.mask_votes[i] > 0.15 {
                masked_px += 1;
            }
        }

        let starless = AstroImage::from_planes(
            img.width,
            img.height,
            self.acc_r,
            self.acc_g,
            self.acc_b,
            img.color_space,
            img.metadata.clone(),
        )
        .expect("starless dimensions valid");
        let stars_only = AstroImage::from_planes(
            img.width,
            img.height,
            star_r,
            star_g,
            star_b,
            img.color_space,
            img.metadata,
        )
        .expect("stars_only dimensions valid");

        StarRemovalResult {
            starless,
            stars_only,
            star_pixel_ratio: masked_px as f32 / n.max(1) as f32,
            tiles_processed: self.cursor,
        }
    }
}

/// Forks the linear image into `starless` and `stars_only = Orig - Starless` across
/// overlapping `512x512` Hann-feathered tiles so tile boundaries remain invisible.
pub fn remove_stars(img: &AstroImage, cfg: &StarRemovalConfig) -> StarRemovalResult {
    remove_stars_with_psf(img, cfg, None)
}

/// Forks the linear image into `starless` and `stars_only = Orig - Starless`, optionally
/// constraining star sizing with the upstream measured FWHM from Step 6.
pub fn remove_stars_with_psf(
    img: &AstroImage,
    cfg: &StarRemovalConfig,
    measured_fwhm: Option<f32>,
) -> StarRemovalResult {
    let mut job = IncrementalStarRemoval::start_with_psf(img.clone(), cfg.clone(), measured_fwhm);
    while job.step_tiles(usize::MAX) {}
    job.finish()
}

fn process_tile(
    img: &AstroImage,
    x0: usize,
    y0: usize,
    tw: usize,
    th: usize,
    cfg: &StarRemovalConfig,
    measured_fwhm: Option<f32>,
) -> (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>) {
    let w = img.width as usize;
    let tn = tw * th;
    let mut r = Vec::with_capacity(tn);
    let mut g = Vec::with_capacity(tn);
    let mut b = Vec::with_capacity(tn);
    let mut lum = Vec::with_capacity(tn);

    for ly in 0..th {
        let row = (y0 + ly) * w + x0;
        for lx in 0..tw {
            let i = row + lx;
            let rv = img.r[i];
            let gv = img.g[i];
            let bv = img.b[i];
            r.push(rv);
            g.push(gv);
            b.push(bv);
            lum.push(rec709_luma([rv, gv, bv]));
        }
    }

    // Build multi-scale B3-spline À Trous pyramid (up to 5 blurs when tile fits).
    let c1 = atrous_blur_b3(&lum, tw, th, 1);
    let c2 = atrous_blur_b3(&c1, tw, th, 2);
    let c3 = atrous_blur_b3(&c2, tw, th, 4);
    let c4 = atrous_blur_b3(&c3, tw, th, 8);
    let has_c5 = tw.min(th) >= 48;
    let c5 = has_c5.then(|| atrous_blur_b3(&c4, tw, th, 16));

    // Estimate true sky noise σ from scale-0 high-pass detail (no fixed absolute floor).
    let d0: Vec<f32> = (0..tn).map(|i| lum[i] - c1[i]).collect();
    let sigma = (strided_mad(&d0, 16_384) / B3_SCALE0_FACTOR).max(1e-6);
    let tile_sky_med = crate::stats::strided_median(&lum, 16_384).max(1e-5);

    let sens = cfg.sensitivity.clamp(1.5, 8.0);
    let k1 = (sens * 1.45).clamp(2.8, 9.0) * 0.38 * sigma;
    let k2 = (sens * 2.4).clamp(5.0, 14.0) * 0.28 * sigma;
    let k3 = (sens * 5.0).clamp(12.0, 30.0) * 0.14 * sigma;

    let dog1: Vec<f32> = (0..tn).map(|i| c1[i] - c3[i]).collect();
    let dog2: Vec<f32> = (0..tn).map(|i| c2[i] - c4[i]).collect();

    let mut candidates = Vec::new();
    collect_local_maxima(&dog1, tw, th, k1, 1.0, &mut candidates);
    collect_local_maxima(&dog2, tw, th, k2, 0.9, &mut candidates);
    if let Some(ref c5_plane) = c5 {
        let dog3: Vec<f32> = (0..tn).map(|i| c3[i] - c5_plane[i]).collect();
        collect_local_maxima(&dog3, tw, th, k3, 0.85, &mut candidates);
    }

    if candidates.is_empty() {
        return (r, g, b, vec![0.0_f32; tn]);
    }

    candidates.sort_by(|a, b| b.score.total_cmp(&a.score));

    let r_max = (cfg.star_radius as usize * 5 + 14).clamp(20, 44).min(tw.min(th).saturating_sub(2) / 2);
    let base_hwhm_max = if let Some(fwhm) = measured_fwhm.filter(|&f| f > 0.5) {
        (fwhm * 0.5 * 2.1).clamp(2.8, 6.0)
    } else {
        (cfg.star_radius as f32 * 0.85 + 1.5).clamp(3.0, 6.5)
    };
    let halo_scale = 0.85 + 0.55 * cfg.halo_suppression.clamp(0.0, 1.0);

    let mut detected: Vec<DetectedStar> = Vec::new();
    for cand in candidates {
        // Quick skip before profile analysis if right on top of an already validated star core.
        if detected.iter().any(|s| {
            let dx = cand.x as f32 - s.x as f32;
            let dy = cand.y as f32 - s.y as f32;
            let sep = (s.hwhm * 1.5).max(3.0);
            dx * dx + dy * dy <= sep * sep
        }) {
            continue;
        }
        if let Some(star) = validate_and_size_star(
            &lum,
            tw,
            th,
            cand.x,
            cand.y,
            r_max,
            base_hwhm_max,
            sens,
            sigma,
            tile_sky_med,
            halo_scale,
        ) && !detected.iter().any(|s| {
            let dx = star.x as f32 - s.x as f32;
            let dy = star.y as f32 - s.y as f32;
            let sep = (s.hwhm * 1.5).max(3.0);
            dx * dx + dy * dy <= sep * sep
        }) {
            detected.push(star);
        }
    }

    if detected.is_empty() {
        return (r, g, b, vec![0.0_f32; tn]);
    }

    // Build single smooth radial mask applied exactly once.
    let mut mask = vec![0.0_f32; tn];
    for s in &detected {
        let r_out = s.r_core + s.feather;
        let ri = r_out.ceil() as isize;
        let sx = s.x as isize;
        let sy = s.y as isize;
        for dy in -ri..=ri {
            let y = sy + dy;
            if y < 0 || y >= th as isize {
                continue;
            }
            for dx in -ri..=ri {
                let x = sx + dx;
                if x < 0 || x >= tw as isize {
                    continue;
                }
                let dist = ((dx * dx + dy * dy) as f32).sqrt();
                if dist >= r_out {
                    continue;
                }
                let m = if dist <= s.r_core {
                    1.0
                } else {
                    1.0 - smoothstep(s.r_core, r_out, dist)
                };
                let idx = y as usize * tw + x as usize;
                if m > mask[idx] {
                    mask[idx] = m;
                }
            }
        }
    }

    // Sort largest-to-smallest so annulus plane initialization fills wide halos first.
    detected.sort_by(|a, b| b.r_core.total_cmp(&a.r_core));

    let masked_indices: Vec<usize> = (0..tn)
        .filter(|&i| {
            let x = i % tw;
            let y = i / tw;
            mask[i] > 0.05 && x > 0 && x + 1 < tw && y > 0 && y + 1 < th
        })
        .collect();

    let out_r = inpaint_channel(&r, &mask, &detected, &masked_indices, tw, th, x0, y0, 0);
    let out_g = inpaint_channel(&g, &mask, &detected, &masked_indices, tw, th, x0, y0, 1);
    let out_b = inpaint_channel(&b, &mask, &detected, &masked_indices, tw, th, x0, y0, 2);

    (out_r, out_g, out_b, mask)
}

fn collect_local_maxima(
    dog: &[f32],
    w: usize,
    h: usize,
    threshold: f32,
    scale_weight: f32,
    out: &mut Vec<StarCandidate>,
) {
    for y in 0..h {
        let y0 = y.saturating_sub(1);
        let y1 = (y + 1).min(h - 1);
        for x in 0..w {
            let v = dog[y * w + x];
            if v <= threshold {
                continue;
            }
            let x0 = x.saturating_sub(1);
            let x1 = (x + 1).min(w - 1);
            let mut is_max = true;
            'nbr: for ny in y0..=y1 {
                for nx in x0..=x1 {
                    if nx == x && ny == y {
                        continue;
                    }
                    let nv = dog[ny * w + nx];
                    if nv > v || (nv == v && (ny < y || (ny == y && nx < x))) {
                        is_max = false;
                        break 'nbr;
                    }
                }
            }
            if is_max {
                out.push(StarCandidate {
                    x,
                    y,
                    score: v * scale_weight,
                });
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_and_size_star(
    lum: &[f32],
    w: usize,
    h: usize,
    cx: usize,
    cy: usize,
    r_max: usize,
    hwhm_max: f32,
    sens: f32,
    sigma: f32,
    tile_sky_med: f32,
    halo_scale: f32,
) -> Option<DetectedStar> {
    if r_max < 6 {
        return None;
    }
    let mut ring_vals: Vec<Vec<f32>> = (0..=r_max).map(|_| Vec::new()).collect();
    let ri = r_max as isize;
    let sx = cx as isize;
    let sy = cy as isize;

    for dy in -ri..=ri {
        let y = sy + dy;
        if y < 0 || y >= h as isize {
            continue;
        }
        for dx in -ri..=ri {
            let x = sx + dx;
            if x < 0 || x >= w as isize {
                continue;
            }
            let dist = ((dx * dx + dy * dy) as f32).sqrt();
            let bin = dist.round() as usize;
            if bin <= r_max {
                ring_vals[bin].push(lum[y as usize * w + x as usize]);
            }
        }
    }

    let mut prof = vec![0.0_f32; r_max + 1];
    let mut has_bin = vec![false; r_max + 1];
    for r in 0..=r_max {
        if !ring_vals[r].is_empty() {
            prof[r] = median_in_place(&mut ring_vals[r]);
            has_bin[r] = true;
        }
    }
    if !has_bin[0] {
        return None;
    }

    // Fill any empty radial bin with nearest valid bin value.
    for r in 1..=r_max {
        if !has_bin[r] {
            prof[r] = prof[r - 1];
        }
    }

    // Estimate local sky background from the outer radial bins using median (rejects neighbors).
    let bg_start = r_max.saturating_sub(5).max(4);
    let mut bg_samples = Vec::with_capacity(r_max - bg_start + 1);
    for v in &prof[bg_start..=r_max] {
        bg_samples.push(*v);
    }
    let bg = median_in_place(&mut bg_samples);
    let peak_val = lum[cy * w + cx].max(prof[0]);
    let peak_net = peak_val - bg;
    if peak_net <= sens * sigma {
        return None;
    }

    // Measure half-width at half-maximum from the radial median profile.
    let half = 0.5 * peak_net;
    let mut hwhm = r_max as f32;
    let mut prev_r = 0.0_f32;
    let mut prev_net = peak_net;
    for (r, &pv) in prof.iter().enumerate().skip(1) {
        let net = pv - bg;
        if net <= half {
            let denom = (prev_net - net).max(1e-6);
            let frac = ((prev_net - half) / denom).clamp(0.0, 1.0);
            hwhm = prev_r + frac * (r as f32 - prev_r);
            break;
        }
        prev_r = r as f32;
        prev_net = net;
    }

    let peak_snr = peak_net / sigma;
    let effective_hwhm_max = if peak_snr < 25.0 {
        hwhm_max.min(3.8)
    } else if peak_snr > 120.0 {
        hwhm_max * 1.35
    } else {
        hwhm_max
    };
    if hwhm > effective_hwhm_max {
        return None;
    }

    // Verify radial profile decays steeply enough to reject compact nebula knots and galaxy cores.
    let r_check = ((hwhm * 2.8).ceil() as usize).clamp(4, r_max);
    let max_decay_ratio = if peak_snr < 25.0 { 0.22 } else { 0.30 };
    if prof[r_check] - bg > max_decay_ratio * peak_net {
        return None;
    }

    // Local Poisson-aware prominence gate: reject noise spikes and bumps riding on nebula plateaus.
    let size_bg = if peak_snr < 35.0 {
        let r_loc = ((hwhm * 2.8).ceil() as usize).clamp(5, 12).min(r_max);
        let bg_local = prof[r_loc];
        let local_excess = peak_val - bg_local;
        let sigma_local = sigma * (bg_local / tile_sky_med).max(1.0).sqrt();
        let local_gate = (sens * 1.65).clamp(5.2, 8.5);
        if local_excess < local_gate * sigma_local || local_excess < 0.45 * peak_net {
            return None;
        }
        // Reject single-pixel spikes whose immediate neighbors sit near background.
        if prof[1] - bg_local < 1.8 * sigma_local {
            return None;
        }
        bg_local
    } else {
        bg
    };

    // Azimuthal consistency check: ridges and filament edges drop to background on one side.
    if peak_snr < 40.0 {
        let r_sym = (hwhm.round() as usize).clamp(1, 4).min(r_max);
        let ring = &mut ring_vals[r_sym];
        if ring.len() >= 5 {
            let idx20 = ring.len() / 5;
            let (_, q20, _) = ring.select_nth_unstable_by(idx20, f32::total_cmp);
            if *q20 - bg < 0.12 * peak_net {
                return None;
            }
        }
    }

    // Reject thin filaments, nebula rims, and elongated galaxy cores via 8-octant azimuthal decay.
    let r_ann_in = (hwhm * 1.75).max(2.0);
    let r_ann_out = (hwhm * 3.0).max(r_ann_in + 1.5).min(r_max as f32);
    let r_ann_i = r_ann_out.ceil() as isize;
    let mut oct_vals: [Vec<f32>; 8] = std::array::from_fn(|_| Vec::new());
    let oct_step = TAU / 8.0;

    for dy in -r_ann_i..=r_ann_i {
        let y = sy + dy;
        if y < 0 || y >= h as isize {
            continue;
        }
        let fdy = dy as f32;
        let row = y as usize * w;
        for dx in -r_ann_i..=r_ann_i {
            let x = sx + dx;
            if x < 0 || x >= w as isize {
                continue;
            }
            let fdx = dx as f32;
            let dist = (fdx * fdx + fdy * fdy).sqrt();
            if dist >= r_ann_in && dist <= r_ann_out {
                let ang = fdy.atan2(fdx) + std::f32::consts::PI;
                let oct = ((ang / oct_step).floor() as usize).min(7);
                oct_vals[oct].push(lum[row + x as usize]);
            }
        }
    }

    let oct_thresh = (0.28 * peak_net).max(3.0 * sigma);
    let mut bright_octs = 0_usize;
    for vals in &mut oct_vals {
        if !vals.is_empty() {
            let q_idx = (vals.len() * 3) / 4;
            let (_, q75, _) = vals.select_nth_unstable_by(q_idx, f32::total_cmp);
            if *q75 - bg > oct_thresh {
                bright_octs += 1;
            }
        }
    }
    if bright_octs >= 2 {
        return None;
    }

    // 2D second-moment elongation check rejects narrow nebula ridges/filaments.
    let r_mom = (hwhm * 2.0).ceil().clamp(3.0, 8.0) as isize;
    let mom_floor = bg + 0.15 * peak_net;
    let mut sum_w = 0.0_f32;
    let mut sum_x = 0.0_f32;
    let mut sum_y = 0.0_f32;
    for dy in -r_mom..=r_mom {
        let y = sy + dy;
        if y < 0 || y >= h as isize {
            continue;
        }
        let row = y as usize * w;
        for dx in -r_mom..=r_mom {
            let x = sx + dx;
            if x < 0 || x >= w as isize {
                continue;
            }
            let ex = (lum[row + x as usize] - mom_floor).max(0.0);
            if ex > 0.0 {
                sum_w += ex;
                sum_x += ex * dx as f32;
                sum_y += ex * dy as f32;
            }
        }
    }
    if sum_w > 1e-6 {
        let mx = sum_x / sum_w;
        let my = sum_y / sum_w;
        let mut ixx = 0.0_f32;
        let mut iyy = 0.0_f32;
        let mut ixy = 0.0_f32;
        for dy in -r_mom..=r_mom {
            let y = sy + dy;
            if y < 0 || y >= h as isize {
                continue;
            }
            let row = y as usize * w;
            for dx in -r_mom..=r_mom {
                let x = sx + dx;
                if x < 0 || x >= w as isize {
                    continue;
                }
                let ex = (lum[row + x as usize] - mom_floor).max(0.0);
                if ex > 0.0 {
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
        let elongation = (l1 / l2).sqrt();
        let max_elong = if hwhm < 1.5 { 2.0 } else { 1.75 };
        if elongation > max_elong {
            return None;
        }
    }

    let sigma_star = (hwhm / 1.177_41).clamp(0.7, 10.0);
    let size_net = (peak_val - size_bg).max(sigma);
    let snr = (size_net / (0.20 * sigma)).max(2.0);
    let r_gauss = sigma_star * (2.0 * snr.ln()).sqrt();
    let r_prof_cap = (r_gauss * 1.7 + 2.0).min(r_max as f32);

    let mut r_prof = hwhm;
    let wing_stop = 0.35 * sigma;
    let r_start = (hwhm.ceil() as usize).max(1);
    for (r, &pv) in prof.iter().enumerate().take(r_max + 1).skip(r_start) {
        let rf = r as f32;
        if rf > r_prof_cap {
            r_prof = r_prof_cap;
            break;
        }
        if pv - size_bg <= wing_stop {
            r_prof = rf;
            break;
        }
        r_prof = rf;
    }

    let r_core = (r_gauss.max(r_prof) * halo_scale).clamp(2.5, (r_max as f32 + 2.0).min(46.0));
    let feather = (r_core * 0.25).clamp(1.5, 4.0);

    Some(DetectedStar {
        x: cx,
        y: cy,
        hwhm,
        r_core,
        feather,
    })
}

#[allow(clippy::too_many_arguments)]
fn inpaint_channel(
    orig: &[f32],
    mask: &[f32],
    stars: &[DetectedStar],
    masked_indices: &[usize],
    tw: usize,
    th: usize,
    x0: usize,
    y0: usize,
    ch_idx: u32,
) -> Vec<f32> {
    let sigma_ch = estimate_unmasked_sigma(orig, mask, tw, th);
    let mut bg_fill = orig.to_vec();

    // Initialize each masked star disk with a robust local plane fit (or annulus median).
    for s in stars {
        let r_out = s.r_core + s.feather;
        let ann_in = r_out + 1.0;
        let ann_out = r_out + 5.0;
        let ri_ann = ann_out.ceil() as isize;
        let sx = s.x as isize;
        let sy = s.y as isize;

        let mut samples = Vec::new();
        let mut vals = Vec::new();
        for dy in -ri_ann..=ri_ann {
            let y = sy + dy;
            if y < 0 || y >= th as isize {
                continue;
            }
            for dx in -ri_ann..=ri_ann {
                let x = sx + dx;
                if x < 0 || x >= tw as isize {
                    continue;
                }
                let dist = ((dx * dx + dy * dy) as f32).sqrt();
                if dist < ann_in || dist > ann_out {
                    continue;
                }
                let idx = y as usize * tw + x as usize;
                if mask[idx] < 0.05 {
                    let v = orig[idx];
                    samples.push((dx as f32, dy as f32, v));
                    vals.push(v);
                }
            }
        }
        if vals.is_empty() {
            continue;
        }
        let ann_min = vals.iter().copied().fold(f32::INFINITY, f32::min);
        let ann_max = vals.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let ann_med = median_in_place(&mut vals);
        let plane = (samples.len() >= 6)
            .then(|| fit_plane_3x3(&samples))
            .flatten()
            .unwrap_or((0.0, 0.0, ann_med));

        let clamp_lo = (ann_min - 2.0 * sigma_ch.max(1e-4)).max(0.0);
        let clamp_hi = (ann_max + 2.0 * sigma_ch.max(1e-4)).min(1.0);
        let ri_fill = r_out.ceil() as isize;
        for dy in -ri_fill..=ri_fill {
            let y = sy + dy;
            if y < 0 || y >= th as isize {
                continue;
            }
            for dx in -ri_fill..=ri_fill {
                let x = sx + dx;
                if x < 0 || x >= tw as isize {
                    continue;
                }
                let dist = ((dx * dx + dy * dy) as f32).sqrt();
                if dist >= r_out {
                    continue;
                }
                let idx = y as usize * tw + x as usize;
                if mask[idx] > 0.05 {
                    let est = plane.0 * dx as f32 + plane.1 * dy as f32 + plane.2;
                    bg_fill[idx] = est.clamp(clamp_lo, clamp_hi);
                }
            }
        }
    }

    // Converge harmonic fill across masked star interiors using SOR (ω = 1.65).
    const OMEGA: f32 = 1.65;
    for _ in 0..45 {
        for &i in masked_indices {
            let avg4 = 0.25 * (bg_fill[i - 1] + bg_fill[i + 1] + bg_fill[i - tw] + bg_fill[i + tw]);
            bg_fill[i] = (bg_fill[i] + OMEGA * (avg4 - bg_fill[i])).clamp(0.0, 1.0);
        }
    }

    // Single-pass mask blend preserving real sky noise in faint wings while synthesizing
    // variance-matched deterministic grain in removed star cores.
    let diff: Vec<f32> = (0..orig.len()).map(|i| orig[i] - bg_fill[i]).collect();
    let smooth_excess = atrous_blur_b3(&diff, tw, th, 1);

    let mut out = orig.to_vec();
    for ly in 0..th {
        let gy = (y0 + ly) as u32;
        let row = ly * tw;
        for lx in 0..tw {
            let i = row + lx;
            let t = mask[i];
            if t <= 1e-4 {
                continue;
            }
            let gx = (x0 + lx) as u32;
            let core_t = if sigma_ch > 1e-5 {
                smoothstep(1.5 * sigma_ch, 3.2 * sigma_ch, smooth_excess[i]) * t
            } else {
                t
            };
            let wing_sub = (smooth_excess[i] - 0.15 * sigma_ch).max(0.0);
            let wing_val = orig[i] - t * wing_sub;
            let n_wing = wing_val - bg_fill[i];
            let n_core = deterministic_gauss(gx, gy, ch_idx).clamp(-2.6, 2.6) * sigma_ch;
            let inv_norm = 1.0 / ((1.0 - core_t) * (1.0 - core_t) + core_t * core_t).sqrt();
            let blended = bg_fill[i] + ((1.0 - core_t) * n_wing + core_t * n_core) * inv_norm;
            out[i] = blended.clamp(0.0, orig[i]);
        }
    }
    out
}

fn estimate_unmasked_sigma(ch: &[f32], mask: &[f32], tw: usize, th: usize) -> f32 {
    let blurred = atrous_blur_b3(ch, tw, th, 1);
    let mut d = Vec::with_capacity(ch.len());
    for i in 0..ch.len() {
        if mask[i] < 0.05 {
            d.push(ch[i] - blurred[i]);
        }
    }
    if d.len() < 64 {
        d.clear();
        for i in 0..ch.len() {
            d.push(ch[i] - blurred[i]);
        }
    }
    strided_mad(&d, 16_384) / B3_SCALE0_FACTOR
}

fn fit_plane_3x3(samples: &[(f32, f32, f32)]) -> Option<(f32, f32, f32)> {
    let mut sxx = 0.0_f64;
    let mut sxy = 0.0_f64;
    let mut sx = 0.0_f64;
    let mut syy = 0.0_f64;
    let mut sy = 0.0_f64;
    let mut szx = 0.0_f64;
    let mut szy = 0.0_f64;
    let mut sz = 0.0_f64;
    let n = samples.len() as f64;

    for &(dx, dy, v) in samples {
        let x = dx as f64;
        let y = dy as f64;
        let z = v as f64;
        sxx += x * x;
        sxy += x * y;
        sx += x;
        syy += y * y;
        sy += y;
        szx += z * x;
        szy += z * y;
        sz += z;
    }

    let m = [
        [sxx, sxy, sx],
        [sxy, syy, sy],
        [sx, sy, n],
    ];
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if det.abs() < 1e-6 {
        return None;
    }
    let rhs = [szx, szy, sz];
    let det_col = |col: usize| -> f64 {
        let mut c = m;
        c[0][col] = rhs[0];
        c[1][col] = rhs[1];
        c[2][col] = rhs[2];
        c[0][0] * (c[1][1] * c[2][2] - c[1][2] * c[2][1])
            - c[0][1] * (c[1][0] * c[2][2] - c[1][2] * c[2][0])
            + c[0][2] * (c[1][0] * c[2][1] - c[1][1] * c[2][0])
    };
    let a = (det_col(0) / det) as f32;
    let b = (det_col(1) / det) as f32;
    let c = (det_col(2) / det) as f32;
    (a.is_finite() && b.is_finite() && c.is_finite()).then_some((a, b, c))
}

fn atrous_blur_b3(src: &[f32], w: usize, h: usize, step: usize) -> Vec<f32> {
    let mut tmp = vec![0.0_f32; src.len()];
    let s = step as isize;
    let wi = w as isize - 1;
    let hi = h as isize - 1;

    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let xi = x as isize;
            let xm2 = (xi - 2 * s).clamp(0, wi) as usize;
            let xm1 = (xi - s).clamp(0, wi) as usize;
            let xp1 = (xi + s).clamp(0, wi) as usize;
            let xp2 = (xi + 2 * s).clamp(0, wi) as usize;
            tmp[row + x] = (src[row + xm2] + 4.0 * src[row + xm1] + 6.0 * src[row + x] + 4.0 * src[row + xp1] + src[row + xp2]) * (1.0 / 16.0);
        }
    }

    let mut dst = vec![0.0_f32; src.len()];
    for y in 0..h {
        let yi = y as isize;
        let ym2 = (yi - 2 * s).clamp(0, hi) as usize * w;
        let ym1 = (yi - s).clamp(0, hi) as usize * w;
        let y0 = y * w;
        let yp1 = (yi + s).clamp(0, hi) as usize * w;
        let yp2 = (yi + 2 * s).clamp(0, hi) as usize * w;
        for x in 0..w {
            dst[y0 + x] = (tmp[ym2 + x] + 4.0 * tmp[ym1 + x] + 6.0 * tmp[y0 + x] + 4.0 * tmp[yp1 + x] + tmp[yp2 + x]) * (1.0 / 16.0);
        }
    }
    dst
}

/// Deterministic Box-Muller standard normal keyed on global pixel coordinates and channel
/// so overlapping Hann tiles synthesize identical grain across seams.
fn deterministic_gauss(gx: u32, gy: u32, ch: u32) -> f32 {
    let seed = (gx.wrapping_mul(0x9E37_79B1))
        ^ (gy.wrapping_mul(0x85EB_CA6B))
        ^ (ch.wrapping_mul(0xC2B2_AE35));
    let mut s = splitmix64(seed as u64);
    let u1 = ((s >> 40) as f32 + 1.0) / ((1u32 << 24) as f32 + 1.0);
    s = splitmix64(s);
    let u2 = ((s >> 40) as f32) / ((1u32 << 24) as f32);
    (-2.0 * u1.ln()).sqrt() * (TAU * u2).cos()
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn median_in_place(vals: &mut [f32]) -> f32 {
    let n = vals.len();
    if n == 0 {
        return 0.0;
    }
    let mid = n / 2;
    let (_, m, _) = vals.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
    let m_val = *m;
    if n.is_multiple_of(2) {
        let lo = vals[..mid].iter().copied().fold(f32::NEG_INFINITY, f32::max);
        0.5 * (lo + m_val)
    } else {
        m_val
    }
}

fn axis_starts(total: u32, tile: u32, overlap: u32) -> Vec<u32> {
    if total <= tile {
        return vec![0];
    }
    let stride = (tile - overlap).max(1);
    let mut starts = Vec::new();
    let mut pos = 0_u32;
    loop {
        if pos + tile >= total {
            starts.push(total - tile);
            break;
        }
        starts.push(pos);
        pos += stride;
    }
    starts.dedup();
    starts
}

fn hann_window_2d(w: usize, h: usize) -> Vec<f32> {
    let wx: Vec<f32> = (0..w)
        .map(|i| (0.5 * (1.0 - (TAU * (i as f32 + 0.5) / w.max(1) as f32).cos())).max(1e-3))
        .collect();
    let wy: Vec<f32> = (0..h)
        .map(|j| (0.5 * (1.0 - (TAU * (j as f32 + 0.5) / h.max(1) as f32).cos())).max(1e-3))
        .collect();
    let mut out = Vec::with_capacity(w * h);
    for &vy in &wy {
        for &vx in &wx {
            out.push(vx * vy);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{ColorSpace, ImageMetadata};

    #[test]
    fn star_removal_forks_starless_and_stars_only_with_energy_conservation() {
        let w = 128_u32;
        let h = 128_u32;
        let n = (w * h) as usize;
        let mut r = vec![0.0_f32; n];
        let mut g = vec![0.0_f32; n];
        let mut b = vec![0.0_f32; n];

        for y in 0..h {
            for x in 0..w {
                let dx = x as f32 - 64.0;
                let dy = y as f32 - 64.0;
                let neb = 0.02 + 0.22 * (-(dx * dx + dy * dy) / (2.0 * 32.0 * 32.0)).exp();
                let sx = x as f32 - 28.0;
                let sy = y as f32 - 36.0;
                let star = 0.72 * (-(sx * sx + sy * sy) / (2.0 * 1.9 * 1.9)).exp();
                let i = y as usize * w as usize + x as usize;
                r[i] = neb + star;
                g[i] = neb * 0.8 + star * 0.9;
                b[i] = neb * 0.9 + star * 1.05;
            }
        }

        let orig = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let res = remove_stars(&orig, &StarRemovalConfig::default());

        assert_eq!(res.tiles_processed, 1);
        assert!(res.star_pixel_ratio > 0.001 && res.star_pixel_ratio < 0.20);
        // Star peak removed cleanly while nebula center stays bright.
        let star_px_orig = orig.sample_pixel(28, 36).unwrap()[0];
        let star_px_less = res.starless.sample_pixel(28, 36).unwrap()[0];
        let star_px_only = res.stars_only.sample_pixel(28, 36).unwrap()[0];
        assert!(star_px_less < star_px_orig * 0.25, "star={star_px_orig} starless={star_px_less}");
        assert!(star_px_only > 0.55);
        assert!(res.starless.sample_pixel(64, 64).unwrap()[0] > 0.20);
        assert!(((star_px_less + star_px_only) - star_px_orig).abs() < 1e-5);
    }

    #[test]
    fn tiled_star_removal_covers_multi_tile_seam_smoothly() {
        let w = 600_u32;
        let h = 560_u32;
        let n = (w * h) as usize;
        let img = AstroImage::from_planes(
            w,
            h,
            vec![0.18; n],
            vec![0.18; n],
            vec![0.18; n],
            ColorSpace::Linear,
            ImageMetadata::default(),
        )
        .unwrap();
        let res = remove_stars(&img, &StarRemovalConfig::default());
        assert_eq!(res.tiles_processed, 4);
        assert!((res.starless.sample_pixel(512, 300).unwrap()[0] - 0.18).abs() < 1e-5);
    }

    #[test]
    fn star_removal_preserves_thin_filament_while_removing_star() {
        let w = 128_u32;
        let h = 128_u32;
        let n = (w * h) as usize;
        let sky = 0.015_f32;
        let inv_s2 = std::f32::consts::FRAC_1_SQRT_2;
        let mut r = vec![sky; n];
        let mut g = vec![sky; n];
        let mut b = vec![sky; n];

        for y in 0..h {
            for x in 0..w {
                let dx = x as f32 - 64.0;
                let dy = y as f32 - 64.0;
                let d_par = (dx + dy) * inv_s2;
                let d_perp = (dx - dy) * inv_s2;
                let end_taper = 1.0 - smoothstep(32.0, 44.0, d_par.abs());
                let fil = 0.25 * (-(d_perp * d_perp) / (2.0 * 2.2 * 2.2)).exp() * end_taper;

                let sx = x as f32 - 24.0;
                let sy = y as f32 - 96.0;
                let star = 0.50 * (-(sx * sx + sy * sy) / (2.0 * 1.8 * 1.8)).exp();

                let i = y as usize * w as usize + x as usize;
                let v = (sky + fil + star).clamp(0.0, 1.0);
                r[i] = v;
                g[i] = v;
                b[i] = v;
            }
        }

        let orig = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let res = remove_stars(&orig, &StarRemovalConfig::default());

        let star_orig = orig.sample_pixel(24, 96).unwrap()[0];
        let star_less = res.starless.sample_pixel(24, 96).unwrap()[0];
        assert!(
            star_less < star_orig * 0.25,
            "star peak not removed: orig={star_orig:.4} starless={star_less:.4}"
        );

        let fil_orig = orig.sample_pixel(64, 64).unwrap()[0];
        let fil_less = res.starless.sample_pixel(64, 64).unwrap()[0];
        assert!(
            fil_less > fil_orig * 0.85,
            "filament center eroded: orig={fil_orig:.4} starless={fil_less:.4}"
        );
    }

    #[test]
    fn incremental_star_removal_matches_full_run() {
        let img = crate::sample::generate_sample_target(crate::sample::SampleTarget::RhoOphiuchi, 600, 96);
        let cfg = StarRemovalConfig {
            tile_overlap: 48,
            ..Default::default()
        };
        let full = remove_stars(&img, &cfg);
        let mut inc = IncrementalStarRemoval::start(img, cfg);
        let mut calls = 0_usize;
        while inc.step_tiles(1) {
            calls += 1;
            let (done, total) = inc.progress();
            assert!(done < total && total > 1);
        }
        assert!(calls >= 1, "expected multi-tile chunking");
        let chunked = inc.finish();
        assert_eq!(chunked.starless.r, full.starless.r);
        assert_eq!(chunked.starless.g, full.starless.g);
        assert_eq!(chunked.starless.b, full.starless.b);
        assert_eq!(chunked.stars_only.r, full.stars_only.r);
        assert_eq!(chunked.tiles_processed, full.tiles_processed);
    }
}
