//! Step 4 Background Extraction: 2-pass local-trend sky sampling, radial vignette recovery,
//! Thin-Plate RBF / Huber-IRLS polynomial modeling, and shadow-safe subtraction or division.

mod sampling;
mod surface;

use serde::{Deserialize, Serialize};

use crate::image::{AstroImage, ColorSpace};
use self::sampling::{build_and_filter_samples, measure_sky_gradient_span};
use self::surface::{build_surface_planes, fit_radial_vignette};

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
    pub edge_boost: bool,
    pub center_protect: f32,
    pub shadow_headroom: f32,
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
            edge_boost: true,
            center_protect: 0.0,
            shadow_headroom: 0.020,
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

/// Runs Step 4 Background Extraction (local-trend sky sampling + RBF/polynomial surface removal).
pub fn extract_background(img: &AstroImage, cfg: &BackgroundConfig) -> BackgroundResult {
    if !cfg.enabled && !cfg.show_model_only {
        return BackgroundResult {
            image: img.clone(),
            model_image: img.clone(),
            samples: Vec::new(),
            gradient_before: 0.0,
            gradient_after: 0.0,
        };
    }

    let gradient_before = measure_sky_gradient_span(img);
    let working = if cfg.mode == BackgroundMode::VignetteAndGlow && cfg.enabled {
        let initial_samples = build_and_filter_samples(img, cfg);
        let initial_active: Vec<&BgSample> = initial_samples.iter().filter(|s| !s.rejected).collect();
        apply_radial_vignette_pass(img, &initial_active)
    } else {
        None
    };
    let src_img = working.as_ref().unwrap_or(img);

    let samples = build_and_filter_samples(src_img, cfg);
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
            gradient_before,
            gradient_after: gradient_before,
        };
    }

    let n = src_img.pixel_count();
    let mut out_r = vec![0.0_f32; n];
    let mut out_g = vec![0.0_f32; n];
    let mut out_b = vec![0.0_f32; n];

    let headroom = cfg.shadow_headroom.clamp(0.005, 0.08);
    let apply_channel = |src: &[f32], model: &[f32], dst: &mut [f32]| {
        let sum_m: f64 = model.iter().map(|&m| m as f64).sum();
        let mean_m = (sum_m / model.len().max(1) as f64).max(1e-5) as f32;
        let anchor = mean_m.clamp(headroom, (headroom + 0.015).max(0.025));

        match cfg.mode {
            BackgroundMode::Subtraction | BackgroundMode::VignetteAndGlow => {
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

    apply_channel(&src_img.r, &model_image.r, &mut out_r);
    apply_channel(&src_img.g, &model_image.g, &mut out_g);
    apply_channel(&src_img.b, &model_image.b, &mut out_b);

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
        gradient_before,
        gradient_after,
    }
}

fn apply_radial_vignette_pass(img: &AstroImage, active: &[&BgSample]) -> Option<AstroImage> {
    let [c0, c1, c2] = fit_radial_vignette(active)?;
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
            let model = (c0 + c1 * r2 + c2 * r2 * r2).max(c0 * 0.45);
            let gain = (c0 / model).clamp(0.75, 1.85) as f32;
            let i = row + x;
            out_r.push((img.r[i] * gain).clamp(0.0, 1.0));
            out_g.push((img.g[i] * gain).clamp(0.0, 1.0));
            out_b.push((img.b[i] * gain).clamp(0.0, 1.0));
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

    #[test]
    fn background_extraction_flattens_heavy_side_light_pollution_without_rejecting_edges() {
        let (w, h) = (192_u32, 128_u32);
        let n = (w * h) as usize;
        let mut r = vec![0.0_f32; n];
        let mut g = vec![0.0_f32; n];
        let mut b = vec![0.0_f32; n];

        for y in 0..h as usize {
            let yn = y as f32 / (h - 1) as f32;
            for x in 0..w as usize {
                let xn = x as f32 / (w - 1) as f32;
                // Strong warm sodium/LED streetlight dome along left and bottom sides.
                let left_lp = (1.0 - xn).powf(1.8) * 0.30;
                let bot_lp = yn.powf(2.0) * 0.18;
                let dx = xn - 0.5;
                let dy = yn - 0.5;
                let nebula = 0.22 * (-(dx * dx + dy * dy) / (2.0 * 0.14 * 0.14)).exp();
                let i = y * w as usize + x;
                r[i] = (0.02 + left_lp + bot_lp + nebula * 0.95).clamp(0.0, 1.0);
                g[i] = (0.02 + left_lp * 0.68 + bot_lp * 0.65 + nebula * 0.55).clamp(0.0, 1.0);
                b[i] = (0.02 + left_lp * 0.35 + bot_lp * 0.38 + nebula * 0.85).clamp(0.0, 1.0);
            }
        }
        let side_lp = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let cfg = BackgroundConfig {
            enabled: true,
            mode: BackgroundMode::Subtraction,
            model_kind: SurfaceModel::RbfThinPlate,
            grid_cols: 10,
            grid_rows: 8,
            edge_boost: true,
            center_protect: 0.22,
            smoothing: 0.20,
            ..Default::default()
        };
        let res = extract_background(&side_lp, &cfg);
        assert!(
            res.gradient_after < res.gradient_before * 0.20,
            "expected >80% side-LP reduction: before={} after={}",
            res.gradient_before,
            res.gradient_after
        );
        // Ensure bright left edge samples actually stayed active (not falsely rejected by global median).
        let active_left_edge = res
            .samples
            .iter()
            .filter(|s| !s.rejected && s.x < 0.10)
            .count();
        assert!(
            active_left_edge >= 4,
            "expected >= 4 active left-edge samples on heavy side LP, got {active_left_edge}"
        );
        // Center nebula remains cleanly above extracted dark corners.
        let center = res.image.sample_pixel(w / 2, h / 2).unwrap()[0];
        let edge = res.image.sample_pixel(10, 10).unwrap()[0];
        assert!(center > edge + 0.12, "center={center} edge={edge}");
    }

    #[test]
    fn vignette_and_glow_handles_dark_vignetted_corners_plus_side_lamp_and_disabled_noop() {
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
                let vig = (1.0 - r2 * 0.55).max(0.55);
                let neb = 0.20 * (-(r2) / (2.0 * 0.015)).exp();
                let side_lamp = (1.0 - xn).powi(2) * 0.22;
                let i = y * w as usize + x;
                r[i] = ((0.06 + neb) * vig + side_lamp).clamp(0.0, 1.0);
                g[i] = ((0.06 + neb * 0.8) * vig + side_lamp * 0.7).clamp(0.0, 1.0);
                b[i] = ((0.06 + neb * 1.1) * vig + side_lamp * 0.4).clamp(0.0, 1.0);
            }
        }
        let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();

        let noop = extract_background(
            &img,
            &BackgroundConfig {
                enabled: false,
                ..Default::default()
            },
        );
        assert_eq!(noop.image.r, img.r);
        assert_eq!(noop.image.g, img.g);
        assert_eq!(noop.image.b, img.b);

        let vig_glow = extract_background(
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
        assert!(
            vig_glow.gradient_after < vig_glow.gradient_before * 0.25,
            "expected >75% VignetteAndGlow flattening: before={} after={}",
            vig_glow.gradient_before,
            vig_glow.gradient_after
        );
    }
}
