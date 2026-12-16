//! Curated, table-driven pipeline presets for different sky conditions and sensor characteristics.

use serde::{Deserialize, Serialize};

use crate::background::{BackgroundMode, SurfaceModel};
use crate::ghs::{GhsConfig, suggest_auto_ghs};
use crate::params::PipelineParams;
use crate::pipeline::PipelineStep;
use crate::scnr::{ScnrChannel, ScnrMethod};
use crate::stats::ImageStats;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PresetId {
    CleanStart,
    BalancedDeepSky,
    HeavyLightPollution,
    NoisyShortExposure,
    BrightCoreHdr,
    WidefieldMilkyWay,
    PreStretchedPhoto,
}

#[derive(Debug, Clone, Copy)]
pub struct ProcessingPreset {
    pub id: PresetId,
    pub slug: &'static str,
    pub name: &'static str,
    pub short_label: &'static str,
    pub summary: &'static str,
    pub enabled_steps: &'static [PipelineStep],
}

// Balanced Deep-Sky leaves Linear Border Trim (Step 4) off unless borders are present/trimmed.
const BALANCED_STEPS: &[PipelineStep] = &[
    PipelineStep::BackgroundExtraction,
    PipelineStep::StarCorrection,
    PipelineStep::ColourCalibration,
    PipelineStep::StarRemoval,
    PipelineStep::Deconvolution,
    PipelineStep::Denoise,
    PipelineStep::StretchGhs,
    PipelineStep::ChromaCleanup,
    PipelineStep::LocalContrast,
    PipelineStep::StarRecomposition,
    PipelineStep::ColourNeutralization,
    PipelineStep::Vibrance,
    PipelineStep::FinalAdjustment,
];

const CITY_LP_STEPS: &[PipelineStep] = &[
    PipelineStep::BackgroundExtraction,
    PipelineStep::ColourCalibration,
    PipelineStep::StarRemoval,
    PipelineStep::Denoise,
    PipelineStep::StretchGhs,
    PipelineStep::ChromaCleanup,
    PipelineStep::StarRecomposition,
    PipelineStep::ColourNeutralization,
    PipelineStep::Vibrance,
];

const NOISY_STEPS: &[PipelineStep] = &[
    PipelineStep::BackgroundExtraction,
    PipelineStep::ColourCalibration,
    PipelineStep::StarRemoval,
    PipelineStep::Denoise,
    PipelineStep::StretchGhs,
    PipelineStep::ChromaCleanup,
    PipelineStep::StarRecomposition,
    PipelineStep::ColourNeutralization,
    PipelineStep::Vibrance,
    PipelineStep::FinalAdjustment,
];

const HDR_CORE_STEPS: &[PipelineStep] = &[
    PipelineStep::BackgroundExtraction,
    PipelineStep::ColourCalibration,
    PipelineStep::StarRemoval,
    PipelineStep::Denoise,
    PipelineStep::StretchGhs,
    PipelineStep::ChromaCleanup,
    PipelineStep::LocalContrast,
    PipelineStep::StarRecomposition,
    PipelineStep::ColourNeutralization,
    PipelineStep::Vibrance,
    PipelineStep::FinalAdjustment,
];

const WIDEFIELD_STEPS: &[PipelineStep] = &[
    PipelineStep::BackgroundExtraction,
    PipelineStep::ColourCalibration,
    PipelineStep::StarRemoval,
    PipelineStep::Denoise,
    PipelineStep::StretchGhs,
    PipelineStep::ChromaCleanup,
    PipelineStep::StarRecomposition,
    PipelineStep::ColourNeutralization,
    PipelineStep::Vibrance,
];

const STRETCHED_STEPS: &[PipelineStep] = &[
    PipelineStep::BackgroundExtraction,
    PipelineStep::ChromaCleanup,
    PipelineStep::ColourNeutralization,
    PipelineStep::Vibrance,
    PipelineStep::FinalAdjustment,
];

pub const PRESETS: [ProcessingPreset; 7] = [
    ProcessingPreset {
        id: PresetId::CleanStart,
        slug: "clean",
        name: "Clean Start (Manual)",
        short_label: "Clean",
        summary: "All edits off so you can turn on steps one by one.",
        enabled_steps: &[],
    },
    ProcessingPreset {
        id: PresetId::BalancedDeepSky,
        slug: "balanced",
        name: "Balanced Deep-Sky",
        short_label: "Dark Sky",
        summary: "Full workflow for dark-sky stacks: background, color, stars, stretch, chroma cleanup, and polish.",
        enabled_steps: BALANCED_STEPS,
    },
    ProcessingPreset {
        id: PresetId::HeavyLightPollution,
        slug: "city_lp",
        name: "Heavy Side Light Pollution",
        short_label: "City / Side LP",
        summary: "Per-channel vignette/glow pass + RBF, 6-scale chroma NR, polluted-edge GHS roll-off, and SCNR.",
        enabled_steps: CITY_LP_STEPS,
    },
    ProcessingPreset {
        id: PresetId::NoisyShortExposure,
        slug: "noisy",
        name: "Noisy / Short Exposure",
        short_label: "Noisy / Phone",
        summary: "6-scale linear & post-stretch chroma denoising with shadow boost; skips sharpening.",
        enabled_steps: NOISY_STEPS,
    },
    ProcessingPreset {
        id: PresetId::BrightCoreHdr,
        slug: "hdr_core",
        name: "Bright Core HDR",
        short_label: "Bright Core",
        summary: "High highlight protection and local contrast for bright Orion and galaxy cores.",
        enabled_steps: HDR_CORE_STEPS,
    },
    ProcessingPreset {
        id: PresetId::WidefieldMilkyWay,
        slug: "milky_way",
        name: "Widefield Milky Way",
        short_label: "Widefield",
        summary: "Flattens horizon glow without hollowing Milky Way dust; crushes wide-angle chroma mottling.",
        enabled_steps: WIDEFIELD_STEPS,
    },
    ProcessingPreset {
        id: PresetId::PreStretchedPhoto,
        slug: "stretched",
        name: "Already-Stretched Photo",
        short_label: "Stretched Photo",
        summary: "For JPEGs, PNGs, or phone Night Mode shots that are already bright.",
        enabled_steps: STRETCHED_STEPS,
    },
];

pub fn preset_info(id: PresetId) -> &'static ProcessingPreset {
    PRESETS
        .iter()
        .find(|p| p.id == id)
        .expect("every PresetId exists in PRESETS")
}

pub fn preset_from_slug(slug: &str) -> Option<PresetId> {
    let norm = slug.trim().to_ascii_lowercase();
    PRESETS
        .iter()
        .find(|p| p.slug == norm)
        .map(|p| p.id)
}

/// Applies preset-specific tuning on top of `suggest_auto_ghs` so recomputing auto-GHS
/// preserves the intended highlight/shadow/pollution balance of the active preset.
pub fn apply_preset_ghs_profile(id: PresetId, ghs: &mut GhsConfig) {
    match id {
        PresetId::HeavyLightPollution => {
            ghs.stretch_factor = (ghs.stretch_factor * 0.92).clamp(1.8, 5.5);
            ghs.highlight_protection = ghs.highlight_protection.max(0.88);
            ghs.black_point = (ghs.black_point * 0.5).min(0.008);
            ghs.pollution_rolloff = 0.50;
        }
        PresetId::NoisyShortExposure => {
            ghs.stretch_factor = (ghs.stretch_factor * 0.85).clamp(1.6, 5.0);
            ghs.black_point = (ghs.black_point * 0.4).min(0.006);
            ghs.pollution_rolloff = 0.30;
        }
        PresetId::WidefieldMilkyWay => {
            ghs.pollution_rolloff = 0.42;
        }
        PresetId::BrightCoreHdr => {
            ghs.stretch_factor = (ghs.stretch_factor * 0.90).clamp(1.8, 5.2);
            ghs.highlight_protection = 0.94;
            ghs.local_intensity = (ghs.local_intensity + 0.6).min(6.0);
        }
        _ => {}
    }
}

/// Constructs a `PipelineParams` tailored for `id`, enabling only that preset's curated steps.
pub fn build_preset_params(
    id: PresetId,
    source_stats: Option<&ImageStats>,
    is_linear_dark: bool,
) -> PipelineParams {
    let info = preset_info(id);
    let mut p = PipelineParams::clean_start(is_linear_dark);
    for &step in info.enabled_steps {
        p.set_step_enabled(step, true);
    }

    if p.ghs.enabled
        && let Some(st) = source_stats
    {
        p.ghs = suggest_auto_ghs(st);
        p.ghs.enabled = true;
    }

    match id {
        PresetId::CleanStart => {}
        PresetId::BalancedDeepSky => {
            p.background.model_kind = SurfaceModel::RbfThinPlate;
            p.background.edge_boost = true;
        }
        PresetId::HeavyLightPollution => {
            p.background.mode = BackgroundMode::VignetteAndGlow;
            p.background.model_kind = SurfaceModel::RbfThinPlate;
            p.background.grid_cols = 10;
            p.background.grid_rows = 8;
            p.background.edge_boost = true;
            p.background.center_protect = 0.24;
            p.background.tolerance_sigma = 1.6;
            p.background.smoothing = 0.22;
            p.background.shadow_headroom = 0.022;

            p.denoise.strength = 0.68;
            p.denoise.luma_strength = 0.62;
            p.denoise.chroma_strength = 1.25;
            p.denoise.chroma_scales = 6;
            p.denoise.shadow_boost = 0.60;
            p.denoise.pollution_boost = 0.72;

            p.chroma_cleanup.strength = 0.78;
            p.chroma_cleanup.scales = 6;
            p.chroma_cleanup.pollution_boost = 0.80;

            p.scnr.channel = ScnrChannel::Green;
            p.scnr.method = ScnrMethod::AverageNeutral;
            p.scnr.amount = 0.82;
            p.scnr.shadow_only = 0.45;

            p.vibrance.protect_shadows = true;
            p.vibrance.pollution_guard = 0.78;
        }
        PresetId::NoisyShortExposure => {
            p.background.model_kind = SurfaceModel::RbfThinPlate;
            p.background.edge_boost = true;
            p.background.smoothing = 0.35;
            p.background.shadow_headroom = 0.025;

            p.denoise.strength = 0.82;
            p.denoise.luma_strength = 0.88;
            p.denoise.chroma_strength = 1.38;
            p.denoise.chroma_scales = 6;
            p.denoise.shadow_boost = 0.75;
            p.denoise.pollution_boost = 0.65;
            p.denoise.detail_preserve = 0.50;

            p.chroma_cleanup.strength = 0.85;
            p.chroma_cleanup.scales = 6;
            p.chroma_cleanup.shadow_focus = 0.80;
            p.chroma_cleanup.pollution_boost = 0.70;

            p.scnr.amount = 0.80;
            p.scnr.shadow_only = 0.35;
            p.vibrance.protect_shadows = true;
            p.vibrance.vibrance = 0.22;
            p.vibrance.pollution_guard = 0.65;
        }
        PresetId::BrightCoreHdr => {
            p.background.model_kind = SurfaceModel::RbfThinPlate;
            p.background.edge_boost = true;
            p.background.center_protect = 0.26;

            p.local_contrast.multi_scale = true;
            p.local_contrast.amount = 0.50;
            p.local_contrast.contrast_limit = 2.6;
        }
        PresetId::WidefieldMilkyWay => {
            p.background.mode = BackgroundMode::VignetteAndGlow;
            p.background.model_kind = SurfaceModel::RbfThinPlate;
            p.background.edge_boost = true;
            p.background.center_protect = 0.0;
            p.background.tolerance_sigma = 1.8;

            p.denoise.chroma_scales = 6;
            p.denoise.pollution_boost = 0.65;
            p.chroma_cleanup.strength = 0.75;
            p.chroma_cleanup.scales = 6;
            p.chroma_cleanup.pollution_boost = 0.75;

            p.star_recompose.star_size_reduction = 0.32;
            p.star_recompose.star_stretch = 2.2;
            p.star_recompose.opacity = 0.85;
            p.scnr.shadow_only = 0.55;
            p.vibrance.warm_boost = 0.25;
            p.vibrance.cool_boost = 0.20;
            p.vibrance.pollution_guard = 0.72;
        }
        PresetId::PreStretchedPhoto => {
            p.stf.enabled = false;
            p.background.mode = BackgroundMode::Subtraction;
            p.background.model_kind = SurfaceModel::RbfThinPlate;
            p.background.edge_boost = true;
            p.background.smoothing = 0.45;
            p.background.shadow_headroom = 0.04;

            p.chroma_cleanup.strength = 0.70;
            p.chroma_cleanup.scales = 5;
            p.chroma_cleanup.shadow_focus = 0.70;

            p.scnr.amount = 0.70;
            p.scnr.shadow_only = 0.50;
            p.vibrance.vibrance = 0.26;
            p.vibrance.pollution_guard = 0.60;
        }
    }

    if p.ghs.enabled {
        apply_preset_ghs_profile(id, &mut p.ghs);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::background::extract_background;
    use crate::dag::{DagPipelineCache, process_pipeline};
    use crate::denoise::denoise_wavelets;
    use crate::image::{AstroImage, ColorSpace, ImageMetadata};
    use crate::sample::{SampleTarget, generate_sample_target};
    use crate::stats::compute_stats;

    #[test]
    fn clean_start_produces_bit_identical_output_across_all_stages() {
        let rho = generate_sample_target(SampleTarget::RhoOphiuchi, 96, 64);
        let clean = build_preset_params(PresetId::CleanStart, None, true);
        assert!(clean.enabled_processing_steps().is_empty());

        for step in PipelineStep::ACTIVE_CURRENT {
            if step.is_processing_stage() {
                let out = process_pipeline(&rho, &clean, step);
                assert_eq!(out.r, rho.r, "step {} altered red when OFF", step.number());
                assert_eq!(out.g, rho.g, "step {} altered green when OFF", step.number());
                assert_eq!(out.b, rho.b, "step {} altered blue when OFF", step.number());
            }
        }
    }

    #[test]
    fn all_presets_produce_finite_unit_outputs_and_solve_intended_conditions() {
        let m31 = generate_sample_target(SampleTarget::AndromedaM31, 144, 96);
        let stats = compute_stats(&m31);
        for preset in PRESETS {
            let params = build_preset_params(preset.id, Some(&stats), preset.id != PresetId::PreStretchedPhoto);
            let mut dag = DagPipelineCache::new(m31.clone(), 1);
            dag.ensure_up_to(&params, PipelineStep::FinalAdjustment);
            let out = dag.image_for_step_with_params(PipelineStep::FinalAdjustment, &params);
            for (&rv, (&gv, &bv)) in out.r.iter().zip(out.g.iter().zip(out.b.iter())) {
                assert!(rv.is_finite() && (0.0..=1.0).contains(&rv));
                assert!(gv.is_finite() && (0.0..=1.0).contains(&gv));
                assert!(bv.is_finite() && (0.0..=1.0).contains(&bv));
            }
        }

        let (w, h) = (160_u32, 112_u32);
        let n = (w * h) as usize;
        let mut r = vec![0.02_f32; n];
        let mut g = vec![0.02_f32; n];
        let mut b = vec![0.02_f32; n];
        for y in 0..h as usize {
            let yn = y as f32 / (h - 1) as f32;
            for x in 0..w as usize {
                let xn = x as f32 / (w - 1) as f32;
                let glow = (1.0 - xn).powi(2) * 0.28 + yn.powi(2) * 0.14;
                let dx = xn - 0.5;
                let dy = yn - 0.5;
                let neb = 0.18 * (-(dx * dx + dy * dy) / 0.03).exp();
                let i = y * w as usize + x;
                r[i] = (0.02 + glow + neb).clamp(0.0, 1.0);
                g[i] = (0.02 + glow * 0.70 + neb * 0.7).clamp(0.0, 1.0);
                b[i] = (0.02 + glow * 0.35 + neb * 0.9).clamp(0.0, 1.0);
            }
        }
        let lp_img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, ImageMetadata::default())
            .unwrap();
        let lp_params = build_preset_params(PresetId::HeavyLightPollution, Some(&compute_stats(&lp_img)), true);
        let bg_res = extract_background(&lp_img, &lp_params.background);
        assert!(bg_res.gradient_after < bg_res.gradient_before * 0.25);

        let dn_params = build_preset_params(PresetId::NoisyShortExposure, None, true);
        let mut noisy_img = lp_img.clone();
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        for i in 0..noisy_img.pixel_count() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let n_l = ((seed >> 40) as f32 / (1_u32 << 24) as f32 - 0.5) * 0.05;
            noisy_img.r[i] = (noisy_img.r[i] + n_l).clamp(0.0, 1.0);
            noisy_img.g[i] = (noisy_img.g[i] - n_l * 0.7).clamp(0.0, 1.0);
            noisy_img.b[i] = (noisy_img.b[i] + n_l * 0.9).clamp(0.0, 1.0);
        }
        let noisy_res = denoise_wavelets(&noisy_img, &dn_params.denoise);
        assert!(noisy_res.noise_after < noisy_res.noise_before * 0.65);
    }
}
