//! Step 5 Background Extraction: 2-pass sigma-clipped sky sampling, pollution & SNR mask,
//! per-channel radial vignetting recovery, and Thin-Plate RBF / Huber-IRLS glow subtraction.

pub mod pollution;
mod sampling;
mod surface;

use serde::{Deserialize, Serialize};

use crate::color_space::rec709_luma;
use crate::denoise::detail_scale0;
use crate::image::{AstroImage, ColorSpace};
use crate::stats::strided_mad;
pub use self::pollution::PollutionMask;
use self::pollution::build_pollution_mask;
use self::sampling::{build_and_filter_samples, measure_sky_gradient_span};
use self::surface::{build_surface_planes, fit_radial_vignette_rgb};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BackgroundMode {
    #[default]
    Subtraction,
    Division,
    VignetteAndGlow,
}

impl BackgroundMode {
    pub const ALL: [Self; 3] = [Self::Subtraction, Self::Division, Self::VignetteAndGlow];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Subtraction => "Subtract",
            Self::Division => "Divide",
            Self::VignetteAndGlow => "Vignette + Glow",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SurfaceModel {
    #[default]
    PolyDegree2,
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
#[serde(default)]
pub struct BackgroundConfig {
    pub enabled: bool,
    pub mode: BackgroundMode,
    pub model_kind: SurfaceModel,
    pub grid_cols: u8,
    pub grid_rows: u8,
    pub box_radius: u32,
    pub tolerance_sigma: f32,
    pub smoothing: f32,
    pub edge_boost: bool,
    pub center_protect: f32,
    pub shadow_headroom: f32,
    pub show_model_only: bool,
    #[serde(default)]
    pub show_pollution_map: bool,
    pub manual_samples: Vec<[f32; 2]>,
    pub removed_auto_points: Vec<[f32; 2]>,
}

impl Default for BackgroundConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: BackgroundMode::Subtraction,
            model_kind: SurfaceModel::PolyDegree2,
            grid_cols: 8,
            grid_rows: 6,
            box_radius: 8,
            tolerance_sigma: 1.5,
            smoothing: 0.25,
            edge_boost: true,
            center_protect: 0.0,
            shadow_headroom: 0.020,
            show_model_only: false,
            show_pollution_map: false,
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
    pub pollution_mask: PollutionMask,
    pub gradient_before: f32,
    pub gradient_after: f32,
}

/// Runs Step 5 Background Extraction (sigma-clipped sampling + radial shading + RBF/Poly surface).
pub fn extract_background(img: &AstroImage, cfg: &BackgroundConfig) -> BackgroundResult {
    if !cfg.enabled && !cfg.show_model_only && !cfg.show_pollution_map {
        return BackgroundResult {
            image: img.clone(),
            model_image: img.clone(),
            samples: Vec::new(),
            pollution_mask: PollutionMask::default(),
            gradient_before: 0.0,
            gradient_after: 0.0,
        };
    }

    let gradient_before = measure_sky_gradient_span(img);
    let pre_mask = build_pollution_mask(img, cfg.center_protect);
    let working = if cfg.mode == BackgroundMode::VignetteAndGlow && cfg.enabled {
        let initial_samples = build_and_filter_samples(img, cfg, &pre_mask);
        let initial_active: Vec<&BgSample> = initial_samples.iter().filter(|s| !s.rejected).collect();
        apply_radial_vignette_pass(img, &initial_active)
    } else {
        None
    };
    let src_img = working.as_ref().unwrap_or(img);
    let post_mask = if working.is_some() {
        build_pollution_mask(src_img, cfg.center_protect)
    } else {
        pre_mask.clone()
    };

    let samples = build_and_filter_samples(src_img, cfg, &post_mask);
    let active: Vec<&BgSample> = samples.iter().filter(|s| !s.rejected).collect();
    let [mr, mg, mb] = build_surface_planes(src_img.width, src_img.height, &active, cfg);

    let model_image = AstroImage::from_planes(
        src_img.width,
        src_img.height,
        mr,
        mg,
        mb,
        ColorSpace::Linear,
        src_img.metadata.clone(),
    )
    .expect("model planes valid");

    if !cfg.enabled {
        return BackgroundResult {
            image: img.clone(),
            model_image,
            samples,
            pollution_mask: pre_mask,
            gradient_before,
            gradient_after: gradient_before,
        };
    }

    let n = src_img.pixel_count();
    let mut out_r = vec![0.0_f32; n];
    let mut out_g = vec![0.0_f32; n];
    let mut out_b = vec![0.0_f32; n];

    let w = src_img.width as usize;
    let h = src_img.height as usize;
    let lum: Vec<f32> = (0..n)
        .map(|i| rec709_luma([src_img.r[i], src_img.g[i], src_img.b[i]]))
        .collect();
    let sky_sigma = if w >= 8 && h >= 8 {
        strided_mad(&detail_scale0(&lum, w, h), 16_384) / 0.890_796
    } else {
        0.0
    };
    let mean_of = |plane: &[f32]| -> f32 {
        (plane.iter().map(|&m| m as f64).sum::<f64>() / plane.len().max(1) as f64) as f32
    };
    let mean_r = mean_of(&model_image.r).max(1e-5);
    let mean_g = mean_of(&model_image.g).max(1e-5);
    let mean_b = mean_of(&model_image.b).max(1e-5);
    let mean_luma = rec709_luma([mean_r, mean_g, mean_b]).max(1e-5);

    match cfg.mode {
        BackgroundMode::Subtraction | BackgroundMode::VignetteAndGlow => {
            let stride = (n / 32_768).max(1);
            let mut residuals = Vec::with_capacity((n / stride + 1) * 3);
            for i in (0..n).step_by(stride) {
                if src_img.r[i] > 1e-5 {
                    residuals.push(src_img.r[i] - model_image.r[i]);
                }
                if src_img.g[i] > 1e-5 {
                    residuals.push(src_img.g[i] - model_image.g[i]);
                }
                if src_img.b[i] > 1e-5 {
                    residuals.push(src_img.b[i] - model_image.b[i]);
                }
            }
            let min_res = if !residuals.is_empty() {
                let idx = (residuals.len() / 1000).min(residuals.len() - 1);
                let (_, val, _) = residuals.select_nth_unstable_by(idx, f32::total_cmp);
                *val
            } else {
                0.0
            };
            let headroom = cfg.shadow_headroom.clamp(0.005, 0.08);
            let pedestal_floor = headroom
                .max(5.0 * sky_sigma)
                .max((-min_res + 1.5 * sky_sigma).clamp(0.0, 0.08));
            let anchor = mean_luma.clamp(pedestal_floor, (pedestal_floor + 0.015).max(0.035));
            for i in 0..n {
                out_r[i] = (src_img.r[i] - (model_image.r[i] - anchor)).clamp(0.0, 1.0);
                out_g[i] = (src_img.g[i] - (model_image.g[i] - anchor)).clamp(0.0, 1.0);
                out_b[i] = (src_img.b[i] - (model_image.b[i] - anchor)).clamp(0.0, 1.0);
            }
        }
        BackgroundMode::Division => {
            for i in 0..n {
                out_r[i] = (src_img.r[i] * (mean_r / model_image.r[i].max(1e-5))).clamp(0.0, 1.0);
                out_g[i] = (src_img.g[i] * (mean_g / model_image.g[i].max(1e-5))).clamp(0.0, 1.0);
                out_b[i] = (src_img.b[i] * (mean_b / model_image.b[i].max(1e-5))).clamp(0.0, 1.0);
            }
        }
    }

    let image = AstroImage::from_planes(
        src_img.width,
        src_img.height,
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
        pollution_mask: pre_mask,
        gradient_before,
        gradient_after,
    }
}

fn apply_radial_vignette_pass(img: &AstroImage, active: &[&BgSample]) -> Option<AstroImage> {
    let coeffs = fit_radial_vignette_rgb(active)?;
    let w = img.width as usize;
    let h = img.height as usize;
    let n = img.pixel_count();
    let inv_w = 1.0 / img.width.max(1) as f64;
    let inv_h = 1.0 / img.height.max(1) as f64;

    let mut out_r = Vec::with_capacity(n);
    let mut out_g = Vec::with_capacity(n);
    let mut out_b = Vec::with_capacity(n);

    for y in 0..h {
        let dy = (y as f64 + 0.5) * inv_h - 0.5;
        let row = y * w;
        for x in 0..w {
            let dx = (x as f64 + 0.5) * inv_w - 0.5;
            let r2 = dx * dx + dy * dy;
            let gain = |ch: usize| -> f32 {
                let c = coeffs[ch];
                let model = (c[0] + c[1] * r2 + c[2] * r2 * r2).max(c[0] * 0.45);
                (c[0] / model).clamp(0.75, 1.85) as f32
            };
            let i = row + x;
            out_r.push((img.r[i] * gain(0)).clamp(0.0, 1.0));
            out_g.push((img.g[i] * gain(1)).clamp(0.0, 1.0));
            out_b.push((img.b[i] * gain(2)).clamp(0.0, 1.0));
        }
    }

    AstroImage::from_planes(
        img.width,
        img.height,
        out_r,
        out_g,
        out_b,
        img.color_space,
        img.metadata.clone(),
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{ColorSpace, ImageMetadata};
    use crate::sample::{SampleTarget, generate_sample_target};

    #[test]
    fn background_extraction_flattens_linear_gradient_on_m31() {
        let m31 = generate_sample_target(SampleTarget::AndromedaM31, 320, 214);
        let poly_res = extract_background(&m31, &BackgroundConfig::default());
        assert!(poly_res.gradient_after < poly_res.gradient_before * 0.25);

        let rbf_cfg = BackgroundConfig {
            model_kind: SurfaceModel::RbfThinPlate,
            ..Default::default()
        };
        let rbf_res = extract_background(&m31, &rbf_cfg);
        assert!(rbf_res.gradient_after < rbf_res.gradient_before * 0.25);
    }

    #[test]
    fn pollution_mask_flags_smooth_side_lp_without_flagging_textured_red_nebula() {
        let (w, h) = (192_u32, 128_u32);
        let n = (w * h) as usize;
        let mut r = vec![0.0_f32; n];
        let mut g = vec![0.0_f32; n];
        let mut b = vec![0.0_f32; n];

        for y in 0..h as usize {
            let yn = y as f32 / (h - 1) as f32;
            for x in 0..w as usize {
                let xn = x as f32 / (w - 1) as f32;
                let bot_lp = yn.powf(2.2) * 0.28;
                let dx = xn - 0.5;
                let dy = yn - 0.35;
                // Textured high-frequency bright red filament in upper center.
                let ripple = 0.06 * (xn * 48.0).sin() * (yn * 48.0).cos();
                let neb = 0.24 * (-(dx * dx + dy * dy) / 0.015).exp();
                let i = y * w as usize + x;
                r[i] = (0.02 + bot_lp + (neb + ripple).max(0.0)).clamp(0.0, 1.0);
                g[i] = (0.02 + bot_lp * 0.62 + neb * 0.20).clamp(0.0, 1.0);
                b[i] = (0.02 + bot_lp * 0.32 + neb * 0.25).clamp(0.0, 1.0);
            }
        }
        let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let mask = build_pollution_mask(&img, 0.20);
        let clean_top = mask.sample_score(0.10, 0.10);
        let bot_poll = mask.sample_score(0.50, 0.94);
        let neb_prot = mask.sample_protected(0.50, 0.35);
        assert!(
            bot_poll > clean_top + 0.30,
            "expected polluted bottom edge ({bot_poll}) >> clean top ({clean_top})"
        );
        assert!(neb_prot > 0.65, "expected textured nebula protected ({neb_prot})");
    }

    #[test]
    fn vignette_and_glow_fixes_magenta_corner_shading_and_side_lamp() {
        let (w, h) = (160_u32, 120_u32);
        let n = (w * h) as usize;
        let mut r = vec![0.0_f32; n];
        let mut g = vec![0.0_f32; n];
        let mut b = vec![0.0_f32; n];

        for y in 0..h as usize {
            let yn = y as f32 / (h - 1) as f32;
            for x in 0..w as usize {
                let xn = x as f32 / (w - 1) as f32;
                let r2 = (xn - 0.5).powi(2) + (yn - 0.5).powi(2);
                // Asymmetric G dropoff vs R/B produces classic lens magenta corner color cast.
                let vig_rb = (1.0 - r2 * 0.32).max(0.68);
                let vig_g = (1.0 - r2 * 0.68).max(0.45);
                let neb = 0.20 * (-r2 / 0.015).exp();
                let i = y * w as usize + x;
                r[i] = ((0.06 + neb) * vig_rb).clamp(0.0, 1.0);
                g[i] = ((0.06 + neb * 0.8) * vig_g).clamp(0.0, 1.0);
                b[i] = ((0.06 + neb * 1.1) * vig_rb).clamp(0.0, 1.0);
            }
        }
        let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let res = extract_background(
            &img,
            &BackgroundConfig {
                enabled: true,
                mode: BackgroundMode::VignetteAndGlow,
                model_kind: SurfaceModel::RbfThinPlate,
                edge_boost: true,
                center_protect: 0.22,
                ..Default::default()
            },
        );
        let corner = res.image.sample_pixel(6, 6).unwrap();
        let magenta_excess = 0.5 * (corner[0] + corner[2]) - corner[1];
        assert!(
            magenta_excess.abs() < 0.012,
            "expected per-channel radial flat to cancel magenta corner cast: {corner:?}"
        );
    }
}
