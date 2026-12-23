//! Step 14: Matched-Curve GHS Unscreen/Screen Star Recomposition (Merge).

use serde::{Deserialize, Serialize};

use crate::color_space::{hsl_to_rgb, rec709_luma, rgb_to_hsl};
use crate::ghs::{GhsConfig, apply_ghs};
use crate::image::{AstroImage, ColorSpace};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RecomposeBlendMode {
    #[default]
    Screen,
    Add,
}

impl RecomposeBlendMode {
    pub const ALL: [Self; 2] = [Self::Screen, Self::Add];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Screen => "Screen Blend",
            Self::Add => "Additive",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RecomposePreview {
    #[default]
    Merged,
    StarlessOnly,
    StretchedStarsOnly,
}

impl RecomposePreview {
    pub const ALL: [Self; 3] = [
        Self::Merged,
        Self::StarlessOnly,
        Self::StretchedStarsOnly,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Merged => "Merged Result",
            Self::StarlessOnly => "Starless Branch",
            Self::StretchedStarsOnly => "Stretched Stars",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StarRecomposeConfig {
    pub enabled: bool,
    pub blend_mode: RecomposeBlendMode,
    pub preview: RecomposePreview,
    pub star_stretch: f32,
    pub star_saturation: f32,
    pub star_size_reduction: f32,
    pub opacity: f32,
}

impl Default for StarRecomposeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            blend_mode: RecomposeBlendMode::Screen,
            preview: RecomposePreview::Merged,
            star_stretch: 3.0,
            star_saturation: 0.25,
            star_size_reduction: 0.14,
            opacity: 0.92,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StarRecomposeResult {
    pub image: AstroImage,
    pub stretched_stars: AstroImage,
}

/// Computes non-linear inverse-Screen (unscreen) star residuals from `orig_nl` and `starless_nl`.
pub fn unscreen_images(orig_nl: &AstroImage, starless_nl: &AstroImage) -> AstroImage {
    let n = orig_nl.pixel_count().min(starless_nl.pixel_count());
    let mut sr = Vec::with_capacity(n);
    let mut sg = Vec::with_capacity(n);
    let mut sb = Vec::with_capacity(n);
    for i in 0..n {
        sr.push(unscreen_ch(orig_nl.r[i], starless_nl.r[i]));
        sg.push(unscreen_ch(orig_nl.g[i], starless_nl.g[i]));
        sb.push(unscreen_ch(orig_nl.b[i], starless_nl.b[i]));
    }
    AstroImage::from_planes(
        starless_nl.width,
        starless_nl.height,
        sr,
        sg,
        sb,
        ColorSpace::NonLinear,
        starless_nl.metadata.clone(),
    )
    .expect("unscreened dimensions valid")
}

#[inline]
fn unscreen_ch(orig: f32, starless: f32) -> f32 {
    if orig > starless {
        (1.0 - (1.0 - orig) / (1.0 - starless).max(1e-4)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Applies matched-curve GHS stretching to both `starless_lin` and `starless_lin + stars_lin`,
/// unscreens the star contribution so residuals match the starless tone curve without rings,
/// then applies wing tightening, saturation, and Screen/Add merge onto `starless_nl`.
pub fn recompose_stars_matched(
    starless_nl: &AstroImage,
    starless_lin: &AstroImage,
    stars_lin: &AstroImage,
    ghs_cfg: &GhsConfig,
    cfg: &StarRecomposeConfig,
) -> StarRecomposeResult {
    let n = starless_nl
        .pixel_count()
        .min(starless_lin.pixel_count())
        .min(stars_lin.pixel_count());
    if !cfg.enabled {
        return empty_recompose(starless_nl);
    }

    let star_ghs = GhsConfig {
        enabled: true,
        stretch_factor: (ghs_cfg.stretch_factor * (cfg.star_stretch / 3.0).clamp(0.15, 1.5))
            .clamp(0.0, 10.0),
        pollution_rolloff: 0.0,
        ..ghs_cfg.clone()
    };

    let mut orig_r = Vec::with_capacity(n);
    let mut orig_g = Vec::with_capacity(n);
    let mut orig_b = Vec::with_capacity(n);
    for i in 0..n {
        orig_r.push((starless_lin.r[i] + stars_lin.r[i]).clamp(0.0, 1.0));
        orig_g.push((starless_lin.g[i] + stars_lin.g[i]).clamp(0.0, 1.0));
        orig_b.push((starless_lin.b[i] + stars_lin.b[i]).clamp(0.0, 1.0));
    }
    let orig_lin = AstroImage::from_planes(
        starless_lin.width,
        starless_lin.height,
        orig_r,
        orig_g,
        orig_b,
        ColorSpace::Linear,
        starless_lin.metadata.clone(),
    )
    .expect("orig_lin dimensions valid");

    let y_less = apply_ghs(starless_lin, &star_ghs);
    let y_orig = apply_ghs(&orig_lin, &star_ghs);
    let wing_gamma = 1.0 + cfg.star_size_reduction.clamp(0.0, 0.8) * 1.4;
    let sat_boost = cfg.star_saturation.clamp(-0.5, 1.0);
    let opacity = cfg.opacity.clamp(0.0, 1.0);

    let mut sr = Vec::with_capacity(n);
    let mut sg = Vec::with_capacity(n);
    let mut sb = Vec::with_capacity(n);
    let mut mr = Vec::with_capacity(n);
    let mut mg = Vec::with_capacity(n);
    let mut mb = Vec::with_capacity(n);

    for i in 0..n {
        let raw_s = [
            unscreen_ch(y_orig.r[i], y_less.r[i]),
            unscreen_ch(y_orig.g[i], y_less.g[i]),
            unscreen_ch(y_orig.b[i], y_less.b[i]),
        ];
        let stretched = refine_star_pixel(raw_s, wing_gamma, sat_boost);
        sr.push(stretched[0]);
        sg.push(stretched[1]);
        sb.push(stretched[2]);

        let merged = blend_star_pixel(
            [starless_nl.r[i], starless_nl.g[i], starless_nl.b[i]],
            stretched,
            cfg.blend_mode,
            opacity,
        );
        mr.push(merged[0]);
        mg.push(merged[1]);
        mb.push(merged[2]);
    }

    build_recompose_result(starless_nl, sr, sg, sb, mr, mg, mb)
}

/// Applies independent Arcsinh star stretch (for linear `stars_only`), or skips Arcsinh when
/// `stars_only` is already `NonLinear`, then blends onto `starless` via Screen/Add.
pub fn recompose_stars(
    starless: &AstroImage,
    stars_only: &AstroImage,
    cfg: &StarRecomposeConfig,
) -> StarRecomposeResult {
    let n = starless.pixel_count().min(stars_only.pixel_count());
    if !cfg.enabled {
        return empty_recompose(starless);
    }

    let is_nonlinear = stars_only.color_space == ColorSpace::NonLinear;
    let beta = (cfg.star_stretch.clamp(0.0, 7.0) * 1.35).exp().max(1.2);
    let asinh_norm = 1.0 / beta.asinh().max(1e-6);
    let wing_gamma = 1.0 + cfg.star_size_reduction.clamp(0.0, 0.8) * 1.4;
    let sat_boost = cfg.star_saturation.clamp(-0.5, 1.0);
    let opacity = cfg.opacity.clamp(0.0, 1.0);

    let mut sr = Vec::with_capacity(n);
    let mut sg = Vec::with_capacity(n);
    let mut sb = Vec::with_capacity(n);

    let mut mr = Vec::with_capacity(n);
    let mut mg = Vec::with_capacity(n);
    let mut mb = Vec::with_capacity(n);

    for i in 0..n {
        let raw_s = [
            stars_only.r[i].clamp(0.0, 1.0),
            stars_only.g[i].clamp(0.0, 1.0),
            stars_only.b[i].clamp(0.0, 1.0),
        ];
        let stretched = if is_nonlinear {
            refine_star_pixel(raw_s, wing_gamma, sat_boost)
        } else {
            stretch_star_pixel(raw_s, beta, asinh_norm, wing_gamma, sat_boost)
        };
        sr.push(stretched[0]);
        sg.push(stretched[1]);
        sb.push(stretched[2]);

        let merged = blend_star_pixel(
            [starless.r[i], starless.g[i], starless.b[i]],
            stretched,
            cfg.blend_mode,
            opacity,
        );
        mr.push(merged[0]);
        mg.push(merged[1]);
        mb.push(merged[2]);
    }

    build_recompose_result(starless, sr, sg, sb, mr, mg, mb)
}

fn empty_recompose(starless: &AstroImage) -> StarRecomposeResult {
    let blank = AstroImage::from_planes(
        starless.width,
        starless.height,
        vec![0.0; starless.pixel_count()],
        vec![0.0; starless.pixel_count()],
        vec![0.0; starless.pixel_count()],
        ColorSpace::NonLinear,
        starless.metadata.clone(),
    )
    .expect("empty stretched_stars valid");
    StarRecomposeResult {
        image: starless.clone(),
        stretched_stars: blank,
    }
}

fn build_recompose_result(
    starless: &AstroImage,
    sr: Vec<f32>,
    sg: Vec<f32>,
    sb: Vec<f32>,
    mr: Vec<f32>,
    mg: Vec<f32>,
    mb: Vec<f32>,
) -> StarRecomposeResult {
    let stretched_stars = AstroImage::from_planes(
        starless.width,
        starless.height,
        sr,
        sg,
        sb,
        ColorSpace::NonLinear,
        starless.metadata.clone(),
    )
    .expect("stretched stars dimensions valid");
    let image = AstroImage::from_planes(
        starless.width,
        starless.height,
        mr,
        mg,
        mb,
        starless.color_space,
        starless.metadata.clone(),
    )
    .expect("recomposed dimensions valid");
    StarRecomposeResult {
        image,
        stretched_stars,
    }
}

#[inline]
fn blend_star_pixel(
    neb: [f32; 3],
    stretched: [f32; 3],
    mode: RecomposeBlendMode,
    opacity: f32,
) -> [f32; 3] {
    match mode {
        RecomposeBlendMode::Screen => [
            1.0 - (1.0 - neb[0].clamp(0.0, 1.0)) * (1.0 - opacity * stretched[0]),
            1.0 - (1.0 - neb[1].clamp(0.0, 1.0)) * (1.0 - opacity * stretched[1]),
            1.0 - (1.0 - neb[2].clamp(0.0, 1.0)) * (1.0 - opacity * stretched[2]),
        ],
        RecomposeBlendMode::Add => [
            (neb[0] + opacity * stretched[0]).clamp(0.0, 1.0),
            (neb[1] + opacity * stretched[1]).clamp(0.0, 1.0),
            (neb[2] + opacity * stretched[2]).clamp(0.0, 1.0),
        ],
    }
}

#[inline]
fn refine_star_pixel(rgb: [f32; 3], wing_gamma: f32, sat_boost: f32) -> [f32; 3] {
    let mut s = [
        rgb[0].clamp(0.0, 1.0).powf(wing_gamma),
        rgb[1].clamp(0.0, 1.0).powf(wing_gamma),
        rgb[2].clamp(0.0, 1.0).powf(wing_gamma),
    ];
    if sat_boost.abs() > 1e-4 {
        let mut hsl = rgb_to_hsl(s);
        if hsl[1] > 1e-4 {
            hsl[1] = (hsl[1] + sat_boost * hsl[1] * (1.0 - hsl[1])).clamp(0.0, 1.0);
            s = hsl_to_rgb(hsl);
        }
    }
    s
}

#[inline]
fn stretch_star_pixel(
    rgb: [f32; 3],
    beta: f32,
    asinh_norm: f32,
    wing_gamma: f32,
    sat_boost: f32,
) -> [f32; 3] {
    let lum = rec709_luma(rgb);
    if lum <= 1e-6 {
        return [0.0, 0.0, 0.0];
    }
    let scale = (beta * lum).asinh() * asinh_norm / lum;
    refine_star_pixel([rgb[0] * scale, rgb[1] * scale, rgb[2] * scale], wing_gamma, sat_boost)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::ImageMetadata;

    #[test]
    fn screen_recomposition_restores_stars_and_respects_zero_opacity() {
        let n = 64 * 64;
        let starless = AstroImage::from_planes(
            64,
            64,
            vec![0.25; n],
            vec![0.18; n],
            vec![0.32; n],
            ColorSpace::NonLinear,
            ImageMetadata::default(),
        )
        .unwrap();
        let mut stars_r = vec![0.0_f32; n];
        let mut stars_g = vec![0.0_f32; n];
        let mut stars_b = vec![0.0_f32; n];
        stars_r[32 * 64 + 32] = 0.60;
        stars_g[32 * 64 + 32] = 0.50;
        stars_b[32 * 64 + 32] = 0.35;
        let stars_only = AstroImage::from_planes(
            64,
            64,
            stars_r,
            stars_g,
            stars_b,
            ColorSpace::Linear,
            ImageMetadata::default(),
        )
        .unwrap();

        let id = recompose_stars(
            &starless,
            &stars_only,
            &StarRecomposeConfig {
                opacity: 0.0,
                ..Default::default()
            },
        );
        assert!((id.image.sample_pixel(32, 32).unwrap()[0] - 0.25).abs() < 1e-6);

        let merged = recompose_stars(&starless, &stars_only, &StarRecomposeConfig::default());
        assert!(merged.image.sample_pixel(32, 32).unwrap()[0] > 0.75);
        assert!((merged.image.sample_pixel(4, 4).unwrap()[0] - 0.25).abs() < 1e-6);
    }
}
