use serde::{Deserialize, Serialize};

use crate::color_space::rec709_luma;
use crate::image::{AstroImage, ColorSpace};
use crate::stats::ImageStats;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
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
        }
    }
}

#[inline]
fn ghs_shape(t: f64, d: f64, b: f64) -> f64 {
    if t <= 0.0 {
        return 0.0;
    }
    if b.abs() < 1e-4 {
        1.0 - (-d * t).exp()
    } else if b > 0.0 {
        1.0 - (1.0 + b * d * t).powf(-1.0 / b)
    } else if (b + 1.0).abs() < 1e-4 {
        (1.0 + d * t).ln()
    } else {
        let abs_b = -b;
        let exp = 1.0 + 1.0 / b;
        ((1.0 + abs_b * d * t).powf(exp) - 1.0) / (abs_b * exp)
    }
}

#[inline]
fn ghs_slope(t: f64, d: f64, b: f64) -> f64 {
    if t <= 0.0 {
        return d;
    }
    if b.abs() < 1e-4 {
        d * (-d * t).exp()
    } else if b > 0.0 {
        d * (1.0 + b * d * t).powf(-1.0 - 1.0 / b)
    } else {
        let abs_b = -b;
        d * (1.0 + abs_b * d * t).powf(1.0 / b)
    }
}

fn eval_unnormalized_ghs(x: f64, d: f64, b: f64, sp: f64, lp: f64, hp: f64) -> f64 {
    if x < lp {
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
    }
}

/// Evaluates the normalized C¹ Generalized Hyperbolic Stretch transfer curve at `x in [0, 1]`.
pub fn ghs_scalar(x: f32, cfg: &GhsConfig) -> f32 {
    let bp = cfg.black_point.clamp(0.0, 0.5);
    let x_bp = ((x - bp) / (1.0 - bp).max(1e-6)).clamp(0.0, 1.0) as f64;
    let raw_d = cfg.stretch_factor.max(0.0) as f64;
    if raw_d < 1e-5 {
        return x_bp as f32;
    }
    let d = (raw_d * 1.15).exp() - 1.0;

    let b = cfg.local_intensity.clamp(-5.0, 15.0) as f64;
    let sp = cfg.symmetry_point.clamp(0.001, 0.999) as f64;
    let lp = (cfg.shadow_protection as f64).clamp(0.0, sp);
    let hp = (cfg.highlight_protection as f64).clamp(sp, 1.0);

    let y0 = eval_unnormalized_ghs(0.0, d, b, sp, lp, hp);
    let y1 = eval_unnormalized_ghs(1.0, d, b, sp, lp, hp);
    let span = (y1 - y0).max(1e-9);
    ((eval_unnormalized_ghs(x_bp, d, b, sp, lp, hp) - y0) / span).clamp(0.0, 1.0) as f32
}

/// Computes an automatic GHS configuration anchored on the linear image's background peak.
pub fn suggest_auto_ghs(stats: &ImageStats) -> GhsConfig {
    let avg_med =
        (stats.channels[0].median + stats.channels[1].median + stats.channels[2].median) / 3.0;
    let avg_mad =
        (stats.channels[0].mad + stats.channels[1].mad + stats.channels[2].mad) / 3.0;
    let bp = (avg_med - 2.8 * avg_mad).clamp(0.0, avg_med * 0.70);
    let sp = ((avg_med - bp) / (1.0 - bp).max(1e-6)).clamp(0.002, 0.45);
    let mut cfg = GhsConfig {
        enabled: true,
        stretch_factor: 4.5,
        local_intensity: 2.2,
        symmetry_point: sp,
        shadow_protection: 0.0,
        highlight_protection: 0.92,
        black_point: bp,
        color_blend: 0.75,
    };

    // Bisect stretch_factor so the linear background median maps near 0.22.
    let mut lo = 0.5_f32;
    let mut hi = 8.5_f32;
    for _ in 0..18 {
        let mid = 0.5 * (lo + hi);
        cfg.stretch_factor = mid;
        let y = ghs_scalar(avg_med, &cfg);
        if y < 0.22 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    cfg.stretch_factor = 0.5 * (lo + hi);
    cfg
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

/// Applies Step 10 Generalized Hyperbolic Stretch via 4096-entry LUT with color-preserving blend.
pub fn apply_ghs(img: &AstroImage, cfg: &GhsConfig) -> AstroImage {
    if !cfg.enabled {
        return img.clone();
    }

    const LUT_SIZE: usize = 4096;
    let mut lut = vec![0.0_f32; LUT_SIZE];
    for (i, slot) in lut.iter_mut().enumerate() {
        *slot = ghs_scalar(i as f32 / (LUT_SIZE - 1) as f32, cfg);
    }

    let lookup = |x: f32| -> f32 {
        let pos = x.clamp(0.0, 1.0) * (LUT_SIZE - 1) as f32;
        let idx = (pos as usize).min(LUT_SIZE - 2);
        let frac = pos - idx as f32;
        lut[idx] + (lut[idx + 1] - lut[idx]) * frac
    };

    let blend = cfg.color_blend.clamp(0.0, 1.0);
    let n = img.pixel_count();
    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];

    for i in 0..n {
        let rv = img.r[i];
        let gv = img.g[i];
        let bv = img.b[i];

        let r_ind = lookup(rv);
        let g_ind = lookup(gv);
        let b_ind = lookup(bv);

        if blend <= 1e-4 {
            r[i] = r_ind;
            g[i] = g_ind;
            b[i] = b_ind;
            continue;
        }

        let lum = rec709_luma([rv, gv, bv]).max(1e-6);
        let lum_out = lookup(lum);
        let gain = lum_out / lum;
        let r_lum = (rv * gain).clamp(0.0, 1.0);
        let g_lum = (gv * gain).clamp(0.0, 1.0);
        let b_lum = (bv * gain).clamp(0.0, 1.0);

        r[i] = (r_ind * (1.0 - blend) + r_lum * blend).clamp(0.0, 1.0);
        g[i] = (g_ind * (1.0 - blend) + g_lum * blend).clamp(0.0, 1.0);
        b[i] = (b_ind * (1.0 - blend) + b_lum * blend).clamp(0.0, 1.0);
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
    fn ghs_zero_stretch_is_identity() {
        let cfg = GhsConfig {
            stretch_factor: 0.0,
            black_point: 0.0,
            ..Default::default()
        };
        for x in [0.0, 0.12, 0.45, 0.89, 1.0] {
            assert!((ghs_scalar(x, &cfg) - x).abs() < 1e-6);
        }
    }
}
