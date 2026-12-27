use serde::{Deserialize, Serialize};

use crate::background::PollutionMask;
use crate::color_space::{rec709_luma, smoothstep};
use crate::image::{AstroImage, ColorSpace};
use crate::stats::ImageStats;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GhsConfig {
    pub enabled: bool,
    /// Stretch Factor `D` (`0.0..=10.0`). `0.0` is identity.
    pub stretch_factor: f32,
    /// Local Intensity `b` (`-5.0..=15.0`). Higher values concentrate contrast near `SP`.
    pub local_intensity: f32,
    /// Symmetry Point `SP` (`0.0..=1.0`), typically placed on the linear sky/nebula peak.
    pub symmetry_point: f32,
    /// Shadow Protection `LP` (`0.0..=SP`) linear tail limit.
    pub shadow_protection: f32,
    /// Highlight Protection `HP` (`SP..=1.0`) linear tail limit.
    pub highlight_protection: f32,
    /// Black point clip prior to stretching (`0.0..=0.2`).
    pub black_point: f32,
    /// Blend between independent RGB stretch (`0.0`) and luminance-ratio color-preserving stretch (`1.0`).
    pub color_blend: f32,
    /// Softly rolls off stretch lift & chroma in polluted low-SNR edges flagged by Step 5 (`0.0..=1.0`).
    #[serde(default)]
    pub pollution_rolloff: f32,
}

impl Default for GhsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            stretch_factor: 4.2,
            local_intensity: 2.2,
            symmetry_point: 0.015,
            shadow_protection: 0.0,
            highlight_protection: 0.92,
            black_point: 0.0,
            color_blend: 0.75,
            pollution_rolloff: 0.0,
        }
    }
}

#[inline]
fn sanitize_unit_or(v: f32, fallback: f32, lo: f32, hi: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}

#[inline]
fn ghs_shape(t: f64, d: f64, b: f64) -> f64 {
    if t <= 0.0 {
        return 0.0;
    }
    let val = if b.abs() < 1e-4 {
        1.0 - (-d * t).exp()
    } else if b > 0.0 {
        let base = 1.0 + b * d * t;
        if base.is_finite() && base >= 1.0 {
            1.0 - base.powf(-1.0 / b)
        } else {
            1.0
        }
    } else if (b + 1.0).abs() < 1e-4 {
        let base = 1.0 + d * t;
        if base.is_finite() && base >= 1.0 {
            base.ln()
        } else {
            0.0
        }
    } else {
        let abs_b = -b;
        let exp = 1.0 + 1.0 / b;
        let base = 1.0 + abs_b * d * t;
        let denom = abs_b * exp;
        if base.is_finite() && base >= 1.0 && denom.abs() > 1e-12 {
            (base.powf(exp) - 1.0) / denom
        } else {
            0.0
        }
    };
    if val.is_finite() { val } else { 0.0 }
}

#[inline]
fn ghs_slope(t: f64, d: f64, b: f64) -> f64 {
    if t <= 0.0 {
        return if d.is_finite() { d } else { 0.0 };
    }
    let val = if b.abs() < 1e-4 {
        d * (-d * t).exp()
    } else if b > 0.0 {
        let base = 1.0 + b * d * t;
        if base.is_finite() && base >= 1.0 {
            d * base.powf(-1.0 - 1.0 / b)
        } else {
            0.0
        }
    } else {
        let abs_b = -b;
        let base = 1.0 + abs_b * d * t;
        if base.is_finite() && base >= 1.0 {
            d * base.powf(1.0 / b)
        } else {
            0.0
        }
    };
    if val.is_finite() { val } else { 0.0 }
}

fn eval_unnormalized_ghs(x: f64, d: f64, b: f64, sp: f64, lp: f64, hp: f64) -> f64 {
    let val = if x < lp {
        let t_lp = sp - lp;
        let val_lp = -ghs_shape(t_lp, d, b);
        let slope_lp = ghs_slope(t_lp, d, b);
        val_lp + slope_lp * (x - lp)
    } else if x <= sp {
        -ghs_shape(sp - x, d, b)
    } else if x <= hp {
        ghs_shape(x - sp, d, b)
    } else {
        let t_hp = hp - sp;
        let val_hp = ghs_shape(t_hp, d, b);
        let slope_hp = ghs_slope(t_hp, d, b);
        val_hp + slope_hp * (x - hp)
    };
    if val.is_finite() { val } else { 0.0 }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn ghs_scalar_post_bp(
    x_bp: f64,
    d: f64,
    b: f64,
    sp: f64,
    lp: f64,
    hp: f64,
    y0: f64,
    inv_span: f64,
) -> f32 {
    let y = (eval_unnormalized_ghs(x_bp, d, b, sp, lp, hp) - y0) * inv_span;
    if y.is_finite() {
        y.clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

/// Evaluates the normalized C¹ Generalized Hyperbolic Stretch transfer curve at `x in [0, 1]`.
pub fn ghs_scalar(x: f32, cfg: &GhsConfig) -> f32 {
    let bp = sanitize_unit_or(cfg.black_point, 0.0, 0.0, 0.5);
    let x_safe = if x.is_finite() { x } else { 0.0 };
    let x_bp = ((x_safe - bp) / (1.0 - bp).max(1e-6)).clamp(0.0, 1.0) as f64;
    let raw_d = sanitize_unit_or(cfg.stretch_factor, 0.0, 0.0, 20.0) as f64;
    if raw_d < 1e-5 {
        return x_bp as f32;
    }
    let d = (raw_d * 1.15).exp() - 1.0;

    let b = sanitize_unit_or(cfg.local_intensity, 0.0, -5.0, 15.0) as f64;
    let sp = sanitize_unit_or(cfg.symmetry_point, 0.015, 1e-5, 0.999) as f64;
    let lp = sanitize_unit_or(cfg.shadow_protection, 0.0, 0.0, sp as f32) as f64;
    let hp = sanitize_unit_or(cfg.highlight_protection, 1.0, sp as f32, 1.0) as f64;

    let y0 = eval_unnormalized_ghs(0.0, d, b, sp, lp, hp);
    let y1 = eval_unnormalized_ghs(1.0, d, b, sp, lp, hp);
    let span = y1 - y0;
    let inv_span = if span.is_finite() && span > 1e-9 {
        1.0 / span
    } else {
        0.0
    };
    ghs_scalar_post_bp(x_bp, d, b, sp, lp, hp, y0, inv_span)
}

/// Bisects `cfg.stretch_factor` so `ghs_scalar(linear_anchor, cfg)` lands near `target_bg`
/// while capping the stretched `±1σ` sky noise span at `max_sigma_span`.
pub fn bisect_ghs_stretch_with_noise_cap(
    cfg: &mut GhsConfig,
    linear_anchor: f32,
    sigma: f32,
    target_bg: f32,
    max_sigma_span: f32,
) {
    let target = target_bg.clamp(0.06, 0.30);
    let anchor = linear_anchor.clamp(0.0, 0.85);
    let mut lo = 0.0_f32;
    let mut hi = 8.8_f32;

    cfg.stretch_factor = hi;
    let y_hi = ghs_scalar(anchor, cfg);
    cfg.stretch_factor = lo;
    let y_lo = ghs_scalar(anchor, cfg);

    if y_hi >= target && y_lo <= target {
        for _ in 0..22 {
            let mid = 0.5 * (lo + hi);
            cfg.stretch_factor = mid;
            let y = ghs_scalar(anchor, cfg);
            if y < target {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        cfg.stretch_factor = 0.5 * (lo + hi);
    } else {
        // Non-monotonic or unreachable target (e.g. caller placed SP above anchor): pick closest D.
        let mut best_d = 0.0_f32;
        let mut best_err = f32::INFINITY;
        for step in 0..=44 {
            let d = step as f32 * 0.2;
            cfg.stretch_factor = d;
            let err = (ghs_scalar(anchor, cfg) - target).abs();
            if err < best_err {
                best_err = err;
                best_d = d;
            }
        }
        cfg.stretch_factor = best_d;
    }

    if sigma > 1e-7 && max_sigma_span > 0.0 {
        let lo_x = (anchor - sigma).max(0.0);
        let hi_x = (anchor + sigma).min(1.0);
        let span = ghs_scalar(hi_x, cfg) - ghs_scalar(lo_x, cfg);
        if span > max_sigma_span {
            let mut n_lo = 0.0_f32;
            let mut n_hi = cfg.stretch_factor;
            for _ in 0..20 {
                let mid = 0.5 * (n_lo + n_hi);
                cfg.stretch_factor = mid;
                let s = ghs_scalar(hi_x, cfg) - ghs_scalar(lo_x, cfg);
                if s > max_sigma_span {
                    n_hi = mid;
                } else {
                    n_lo = mid;
                }
            }
            cfg.stretch_factor = n_lo;
        }
    }
}

/// Bisects `cfg.stretch_factor` so `ghs_scalar(linear_anchor, cfg)` lands near `target_bg`.
pub fn bisect_ghs_stretch_to_target(cfg: &mut GhsConfig, linear_anchor: f32, target_bg: f32) {
    bisect_ghs_stretch_with_noise_cap(cfg, linear_anchor, 0.0, target_bg, 0.0);
}

/// Computes an automatic GHS configuration anchored on the linear image's background peak
/// targeting a stretched sky floor around `target_bg`.
pub fn suggest_auto_ghs_with_target(stats: &ImageStats, target_bg: f32) -> GhsConfig {
    let raw_med =
        (stats.channels[0].median + stats.channels[1].median + stats.channels[2].median) / 3.0;
    let avg_mad =
        (stats.channels[0].mad + stats.channels[1].mad + stats.channels[2].mad) / 3.0;
    let avg_med = if raw_med <= 1e-5 {
        avg_mad.max(1e-4)
    } else {
        raw_med
    };
    let bp = if avg_mad > 1e-7 {
        (avg_med - 3.6 * avg_mad).clamp(0.0, avg_med * 0.70)
    } else {
        (avg_med * 0.5).clamp(0.0, avg_med * 0.70)
    };
    let x_med_bp = ((avg_med - bp) / (1.0 - bp).max(1e-6)).clamp(1e-5, 0.95);
    let sp = (x_med_bp * 0.65).clamp(1e-5, 0.45);
    let mut cfg = GhsConfig {
        enabled: true,
        stretch_factor: 4.5,
        local_intensity: 2.0,
        symmetry_point: sp,
        shadow_protection: 0.0,
        highlight_protection: 0.92,
        black_point: bp,
        color_blend: 0.75,
        pollution_rolloff: 0.0,
    };

    let sigma_cap = avg_mad.min(avg_med * 0.30);
    bisect_ghs_stretch_with_noise_cap(&mut cfg, avg_med, sigma_cap, target_bg, 0.065);
    cfg
}

/// Computes an automatic GHS configuration anchored on the linear image's background peak.
pub fn suggest_auto_ghs(stats: &ImageStats) -> GhsConfig {
    suggest_auto_ghs_with_target(stats, 0.125)
}

/// Generates sampled `(x, y)` curve points for the live interactive histogram overlay.
pub fn sample_ghs_curve(cfg: &GhsConfig, points: usize) -> Vec<(f32, f32)> {
    let n = points.max(2);
    (0..n)
        .map(|i| {
            let x = i as f32 / (n - 1) as f32;
            (x, ghs_scalar(x, cfg))
        })
        .collect()
}

/// Applies Step 11 Generalized Hyperbolic Stretch without a pollution mask.
pub fn apply_ghs(img: &AstroImage, cfg: &GhsConfig) -> AstroImage {
    apply_ghs_with_mask(img, cfg, None)
}

/// Applies Step 11 Generalized Hyperbolic Stretch via a 16,384-entry sqrt-spaced post-BP LUT,
/// with optional polluted-edge stretch & chroma roll-off guided by Step 5's `PollutionMask`.
pub fn apply_ghs_with_mask(
    img: &AstroImage,
    cfg: &GhsConfig,
    mask: Option<&PollutionMask>,
) -> AstroImage {
    if !cfg.enabled {
        return img.clone();
    }

    let bp = sanitize_unit_or(cfg.black_point, 0.0, 0.0, 0.5);
    let inv_bp_span = 1.0 / (1.0 - bp).max(1e-6);
    let raw_d = sanitize_unit_or(cfg.stretch_factor, 0.0, 0.0, 20.0) as f64;
    let is_identity = raw_d < 1e-5;
    let d = if is_identity {
        0.0
    } else {
        (raw_d * 1.15).exp() - 1.0
    };
    let b_param = sanitize_unit_or(cfg.local_intensity, 0.0, -5.0, 15.0) as f64;
    let sp = sanitize_unit_or(cfg.symmetry_point, 0.015, 1e-5, 0.999) as f64;
    let lp = sanitize_unit_or(cfg.shadow_protection, 0.0, 0.0, sp as f32) as f64;
    let hp = sanitize_unit_or(cfg.highlight_protection, 1.0, sp as f32, 1.0) as f64;
    let y0 = if is_identity {
        0.0
    } else {
        eval_unnormalized_ghs(0.0, d, b_param, sp, lp, hp)
    };
    let y1 = if is_identity {
        1.0
    } else {
        eval_unnormalized_ghs(1.0, d, b_param, sp, lp, hp)
    };
    let span = y1 - y0;
    let inv_span = if span.is_finite() && span > 1e-9 {
        1.0 / span
    } else {
        0.0
    };

    const LUT_SIZE: usize = 16_384;
    let mut lut = vec![0.0_f32; LUT_SIZE];
    for (i, slot) in lut.iter_mut().enumerate() {
        let t = i as f32 / (LUT_SIZE - 1) as f32;
        let x_bp = (t * t) as f64;
        *slot = if is_identity {
            x_bp as f32
        } else {
            ghs_scalar_post_bp(x_bp, d, b_param, sp, lp, hp, y0, inv_span)
        };
    }

    let lookup = |x: f32| -> f32 {
        let x_safe = if x.is_finite() { x } else { 0.0 };
        let x_bp = ((x_safe - bp) * inv_bp_span).clamp(0.0, 1.0);
        let pos = x_bp.sqrt() * (LUT_SIZE - 1) as f32;
        let idx = (pos as usize).min(LUT_SIZE - 2);
        let frac = pos - idx as f32;
        lut[idx] + (lut[idx + 1] - lut[idx]) * frac
    };

    let blend = sanitize_unit_or(cfg.color_blend, 0.0, 0.0, 1.0);
    let rolloff = sanitize_unit_or(cfg.pollution_rolloff, 0.0, 0.0, 1.0);
    let active_mask = (rolloff > 1e-4)
        .then(|| mask.filter(|m| m.is_active()))
        .flatten();

    let w = img.width as usize;
    let h = img.height as usize;
    let n = img.pixel_count();
    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];
    let inv_w = 1.0 / (w.saturating_sub(1)).max(1) as f32;
    let inv_h = 1.0 / (h.saturating_sub(1)).max(1) as f32;

    for y in 0..h {
        let ny = y as f32 * inv_h;
        let row = y * w;
        for x in 0..w {
            let i = row + x;
            let rv = if img.r[i].is_finite() { img.r[i] } else { 0.0 };
            let gv = if img.g[i].is_finite() { img.g[i] } else { 0.0 };
            let bv = if img.b[i].is_finite() { img.b[i] } else { 0.0 };

            let r_ind = lookup(rv);
            let g_ind = lookup(gv);
            let b_ind = lookup(bv);

            let (mut ro, mut go, mut bo) = if blend <= 1e-4 {
                (r_ind, g_ind, b_ind)
            } else {
                let r_sub = (rv - bp).max(0.0);
                let g_sub = (gv - bp).max(0.0);
                let b_sub = (bv - bp).max(0.0);
                let lum_sub = rec709_luma([r_sub, g_sub, b_sub]);
                let (r_lum, g_lum, b_lum) = if lum_sub > 1e-7 {
                    let lum_out = lookup(bp + lum_sub);
                    let gain = lum_out / lum_sub;
                    let r_s = r_sub * gain;
                    let g_s = g_sub * gain;
                    let b_s = b_sub * gain;
                    let max_s = r_s.max(g_s).max(b_s);
                    if max_s > 1.0 {
                        let t = ((1.0 - lum_out) / (max_s - lum_out).max(1e-6)).clamp(0.0, 1.0);
                        (
                            (lum_out + (r_s - lum_out) * t).clamp(0.0, 1.0),
                            (lum_out + (g_s - lum_out) * t).clamp(0.0, 1.0),
                            (lum_out + (b_s - lum_out) * t).clamp(0.0, 1.0),
                        )
                    } else {
                        (r_s.clamp(0.0, 1.0), g_s.clamp(0.0, 1.0), b_s.clamp(0.0, 1.0))
                    }
                } else {
                    (0.0, 0.0, 0.0)
                };
                (
                    (r_ind * (1.0 - blend) + r_lum * blend).clamp(0.0, 1.0),
                    (g_ind * (1.0 - blend) + g_lum * blend).clamp(0.0, 1.0),
                    (b_ind * (1.0 - blend) + b_lum * blend).clamp(0.0, 1.0),
                )
            };

            if let Some(m) = active_mask {
                let p = m.sample_score(x as f32 * inv_w, ny);
                if p > 0.12 {
                    let l_out = rec709_luma([ro, go, bo]);
                    let glow_band = 1.0 - smoothstep(0.35, 0.85, l_out);
                    let w_poll = (rolloff * p * glow_band).clamp(0.0, 0.90);
                    // Damp chroma in destroyed-SNR sky glow so shadows never turn into rainbow bands.
                    let chroma_keep = 1.0 - 0.65 * w_poll;
                    ro = (l_out + (ro - l_out) * chroma_keep).clamp(0.0, 1.0);
                    go = (l_out + (go - l_out) * chroma_keep).clamp(0.0, 1.0);
                    bo = (l_out + (bo - l_out) * chroma_keep).clamp(0.0, 1.0);
                    // Gently roll off excess sky-floor brightness toward clean charcoal.
                    let lift_damp = 1.0 - 0.35 * w_poll;
                    if ro > 0.05 {
                        ro = 0.05 + (ro - 0.05) * lift_damp;
                    }
                    if go > 0.05 {
                        go = 0.05 + (go - 0.05) * lift_damp;
                    }
                    if bo > 0.05 {
                        bo = 0.05 + (bo - 0.05) * lift_damp;
                    }
                }
            }

            r[i] = ro;
            g[i] = go;
            b[i] = bo;
        }
    }

    AstroImage::from_planes(
        img.width,
        img.height,
        r,
        g,
        b,
        ColorSpace::NonLinear,
        img.metadata.clone(),
    )
    .expect("GHS planes valid")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::background::pollution::MASK_GRID_W;
    use crate::image::ImageMetadata;

    #[test]
    fn ghs_is_monotonic_and_bounded_across_all_b_regimes() {
        for b in [-3.0, -1.0, -0.4, 0.0, 1.5, 6.0] {
            let cfg = GhsConfig {
                enabled: true,
                stretch_factor: 3.5,
                local_intensity: b,
                symmetry_point: 0.08,
                shadow_protection: 0.01,
                highlight_protection: 0.90,
                black_point: 0.0,
                color_blend: 0.7,
                pollution_rolloff: 0.0,
            };
            assert!(ghs_scalar(0.0, &cfg).abs() < 1e-6);
            assert!((ghs_scalar(1.0, &cfg) - 1.0).abs() < 1e-5);
            let mut prev = -1.0_f32;
            for step in 0..=100 {
                let x = step as f32 / 100.0;
                let y = ghs_scalar(x, &cfg);
                assert!(y >= prev && y <= 1.0, "non-monotonic at b={b}, x={x}: {prev} -> {y}");
                prev = y;
            }
        }
    }

    #[test]
    fn ghs_zero_stretch_is_identity_and_pollution_rolloff_calms_polluted_chroma() {
        let cfg = GhsConfig {
            stretch_factor: 0.0,
            black_point: 0.0,
            ..Default::default()
        };
        for x in [0.0, 0.12, 0.45, 0.89, 1.0] {
            assert!((ghs_scalar(x, &cfg) - x).abs() < 1e-6);
        }

        let n = 64 * 64;
        let img = AstroImage::from_planes(
            64,
            64,
            vec![0.04; n],
            vec![0.025; n],
            vec![0.02; n],
            ColorSpace::Linear,
            ImageMetadata::default(),
        )
        .unwrap();
        let mask = PollutionMask {
            width: MASK_GRID_W as u32,
            height: MASK_GRID_W as u32,
            scores: vec![0.9; MASK_GRID_W * MASK_GRID_W],
            protected: vec![0.0; MASK_GRID_W * MASK_GRID_W],
            max_score: 0.9,
            mean_score: 0.9,
        };
        let auto_cfg = suggest_auto_ghs(&crate::stats::compute_stats(&img));
        let plain = apply_ghs(&img, &auto_cfg);
        let calmed = apply_ghs_with_mask(
            &img,
            &GhsConfig {
                pollution_rolloff: 0.85,
                ..auto_cfg
            },
            Some(&mask),
        );
        let spread_plain = (plain.r[0] - plain.b[0]).abs();
        let spread_calmed = (calmed.r[0] - calmed.b[0]).abs();
        assert!(
            spread_calmed < spread_plain * 0.65,
            "spread {spread_plain} -> {spread_calmed}"
        );
    }

    #[test]
    fn lower_highlight_protection_compresses_highlights_more() {
        let base = GhsConfig {
            enabled: true,
            stretch_factor: 2.5,
            local_intensity: 2.0,
            symmetry_point: 0.08,
            shadow_protection: 0.01,
            highlight_protection: 0.99,
            black_point: 0.0,
            color_blend: 0.7,
            pollution_rolloff: 0.0,
        };
        let protected = GhsConfig {
            highlight_protection: 0.65,
            ..base
        };
        let y_unprotected = ghs_scalar(0.75, &base);
        let y_protected = ghs_scalar(0.75, &protected);
        assert!(
            y_protected < y_unprotected && y_protected < 0.98,
            "lower HP must reserve linear headroom above HP and lower y(0.75): unprotected={y_unprotected}, protected={y_protected}"
        );
    }
}
