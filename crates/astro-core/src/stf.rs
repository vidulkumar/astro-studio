use serde::{Deserialize, Serialize};

use crate::stats::ImageStats;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StfConfig {
    pub enabled: bool,
    pub linked: bool,
    /// Target median background intensity after MTF stretch (`0.15..=0.30`).
    pub target_background: f32,
    /// Shadows clipping offset in sigma units (standard default `-2.8`).
    pub shadows_clipping: f32,
}

impl Default for StfConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            linked: false,
            target_background: 0.25,
            shadows_clipping: -2.8,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct StfChannelParams {
    pub shadows: f32,
    pub midtones: f32,
    pub highlights: f32,
}

impl Default for StfChannelParams {
    fn default() -> Self {
        Self {
            shadows: 0.0,
            midtones: 0.5,
            highlights: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct StfParams {
    pub channels: [StfChannelParams; 3],
}

/// Standard PixInsight Midtones Transfer Function `MTF(m, x)`.
#[inline]
pub fn mtf(m: f32, x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    if m <= 0.0 {
        return 1.0;
    }
    if m >= 1.0 {
        return 0.0;
    }
    if (m - 0.5).abs() < 1e-7 {
        return x;
    }
    let denom = (2.0 * m - 1.0) * x - m;
    if denom.abs() < 1e-12 {
        0.5
    } else {
        ((m - 1.0) * x / denom).clamp(0.0, 1.0)
    }
}

fn channel_stf_from_med_mad(median: f32, mad: f32, target_bg: f32, clipping: f32) -> StfChannelParams {
    let target_bg = target_bg.clamp(0.01, 0.99);
    let med = median.clamp(0.0, 1.0);

    if med >= 0.999 {
        return StfChannelParams::default();
    }

    let shadows = if mad > 1e-7 {
        (med + clipping * mad).clamp(0.0, (med - 1e-5).max(0.0))
    } else if med > 0.005 {
        (med * 0.5).clamp(0.0, med - 1e-5)
    } else {
        0.0
    };

    let norm_med = ((med - shadows) / (1.0 - shadows).max(1e-6)).clamp(1e-6, 0.9999);
    let midtones = mtf(target_bg, norm_med).clamp(1e-5, 0.99999);

    StfChannelParams {
        shadows,
        midtones,
        highlights: 1.0,
    }
}

/// Computes automatic non-destructive Screen Transfer Function parameters from image statistics.
pub fn compute_auto_stf(stats: &ImageStats, cfg: &StfConfig) -> StfParams {
    if cfg.linked {
        let avg_med =
            (stats.channels[0].median + stats.channels[1].median + stats.channels[2].median) / 3.0;
        let avg_mad =
            (stats.channels[0].mad + stats.channels[1].mad + stats.channels[2].mad) / 3.0;
        let linked = channel_stf_from_med_mad(
            avg_med,
            avg_mad,
            cfg.target_background,
            cfg.shadows_clipping,
        );
        StfParams {
            channels: [linked, linked, linked],
        }
    } else {
        StfParams {
            channels: [
                channel_stf_from_med_mad(
                    stats.channels[0].median,
                    stats.channels[0].mad,
                    cfg.target_background,
                    cfg.shadows_clipping,
                ),
                channel_stf_from_med_mad(
                    stats.channels[1].median,
                    stats.channels[1].mad,
                    cfg.target_background,
                    cfg.shadows_clipping,
                ),
                channel_stf_from_med_mad(
                    stats.channels[2].median,
                    stats.channels[2].mad,
                    cfg.target_background,
                    cfg.shadows_clipping,
                ),
            ],
        }
    }
}

/// CPU reference implementation matching the `display_stf.wgsl` fragment shader.
#[inline]
pub fn apply_stf_cpu(pixel: [f32; 3], params: &StfParams) -> [f32; 3] {
    let mut out = [0.0_f32; 3];
    for c in 0..3 {
        let ch = params.channels[c];
        let span = (ch.highlights - ch.shadows).max(1e-6);
        let norm = ((pixel[c] - ch.shadows) / span).clamp(0.0, 1.0);
        out[c] = mtf(ch.midtones, norm);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{AstroImage, ColorSpace, ImageMetadata};
    use crate::stats::compute_stats;

    #[test]
    fn mtf_identities_hold() {
        for x in [0.0, 0.1, 0.25, 0.5, 0.85, 1.0] {
            assert!((mtf(0.5, x) - x).abs() < 1e-6);
        }
        for m in [0.01, 0.2, 0.5, 0.8] {
            assert!((mtf(m, m) - 0.5).abs() < 1e-5);
        }
    }

    #[test]
    fn auto_stf_lifts_dark_linear_background_to_target() {
        let n = 64 * 64;
        let mut r = vec![0.008_f32; n];
        let mut g = vec![0.012_f32; n];
        let mut b = vec![0.010_f32; n];
        for i in 0..n {
            let jitter = ((i % 17) as f32 - 8.0) * 0.0001;
            r[i] += jitter;
            g[i] += jitter;
            b[i] += jitter;
        }
        let img = AstroImage::from_planes(
            64,
            64,
            r,
            g,
            b,
            ColorSpace::Linear,
            ImageMetadata::default(),
        )
        .unwrap();
        let stats = compute_stats(&img);
        let cfg = StfConfig {
            enabled: true,
            linked: false,
            target_background: 0.25,
            shadows_clipping: -2.8,
        };
        let params = compute_auto_stf(&stats, &cfg);
        let stretched = apply_stf_cpu(
            [
                stats.channels[0].median,
                stats.channels[1].median,
                stats.channels[2].median,
            ],
            &params,
        );
        for c in stretched {
            assert!((c - 0.25).abs() < 0.01, "expected ~0.25, got {c}");
        }
    }
}
