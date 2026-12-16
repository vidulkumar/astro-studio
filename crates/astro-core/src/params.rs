//! Pipeline parameter bundle and shared per-step enable/disable helpers.

use serde::{Deserialize, Serialize};

use crate::background::BackgroundConfig;
use crate::chroma_cleanup::ChromaCleanupConfig;
use crate::color_cal::ColorCalConfig;
use crate::deconvolution::DeconvolutionConfig;
use crate::denoise::DenoiseConfig;
use crate::final_adjust::FinalAdjustConfig;
use crate::ghs::GhsConfig;
use crate::linear_crop::LinearCropConfig;
use crate::local_contrast::LocalContrastConfig;
use crate::pipeline::PipelineStep;
use crate::scnr::ScnrConfig;
use crate::star_correction::StarCorrectionConfig;
use crate::star_recompose::StarRecomposeConfig;
use crate::star_removal::StarRemovalConfig;
use crate::stf::StfConfig;
use crate::vibrance::VibranceConfig;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PipelineParams {
    pub stf: StfConfig,
    #[serde(default)]
    pub linear_crop: LinearCropConfig,
    pub background: BackgroundConfig,
    pub star_correction: StarCorrectionConfig,
    pub color_cal: ColorCalConfig,
    pub star_removal: StarRemovalConfig,
    pub deconvolution: DeconvolutionConfig,
    pub denoise: DenoiseConfig,
    pub ghs: GhsConfig,
    #[serde(default)]
    pub chroma_cleanup: ChromaCleanupConfig,
    pub local_contrast: LocalContrastConfig,
    pub star_recompose: StarRecomposeConfig,
    pub scnr: ScnrConfig,
    pub vibrance: VibranceConfig,
    pub final_adjust: FinalAdjustConfig,
}

impl PipelineParams {
    /// Returns default parameters with all processing stages (Steps 4–17) disabled
    /// and Step 3 Auto-STF configured according to whether the source is linear dark data.
    pub fn clean_start(is_linear_dark: bool) -> Self {
        let mut p = Self::all_disabled();
        p.stf.enabled = is_linear_dark;
        p
    }

    /// Returns default parameters with all toggleable processing stages (Steps 4–17) disabled
    /// and Step 3 Auto-STF enabled so individual stages can be evaluated cleanly in isolation.
    pub fn all_disabled() -> Self {
        let mut p = Self::default();
        for step in PipelineStep::ACTIVE_CURRENT {
            if step.is_processing_stage() {
                p.set_step_enabled(step, false);
            }
        }
        p.stf.enabled = true;
        p
    }

    pub fn is_step_enabled(&self, step: PipelineStep) -> bool {
        match step {
            PipelineStep::SingleExposure => true,
            PipelineStep::Stacking => false,
            PipelineStep::AutoStretch => self.stf.enabled,
            PipelineStep::LinearCrop => self.linear_crop.enabled,
            PipelineStep::BackgroundExtraction => self.background.enabled,
            PipelineStep::StarCorrection => self.star_correction.enabled,
            PipelineStep::ColourCalibration => self.color_cal.enabled,
            PipelineStep::StarRemoval => self.star_removal.enabled,
            PipelineStep::Deconvolution => self.deconvolution.enabled,
            PipelineStep::Denoise => self.denoise.enabled,
            PipelineStep::StretchGhs => self.ghs.enabled,
            PipelineStep::ChromaCleanup => self.chroma_cleanup.enabled,
            PipelineStep::LocalContrast => self.local_contrast.enabled,
            PipelineStep::StarRecomposition => self.star_recompose.enabled,
            PipelineStep::ColourNeutralization => self.scnr.enabled,
            PipelineStep::Vibrance => self.vibrance.enabled,
            PipelineStep::FinalAdjustment => self.final_adjust.enabled,
        }
    }

    pub fn step_enabled_mut(&mut self, step: PipelineStep) -> Option<&mut bool> {
        match step {
            PipelineStep::AutoStretch => Some(&mut self.stf.enabled),
            PipelineStep::LinearCrop => Some(&mut self.linear_crop.enabled),
            PipelineStep::BackgroundExtraction => Some(&mut self.background.enabled),
            PipelineStep::StarCorrection => Some(&mut self.star_correction.enabled),
            PipelineStep::ColourCalibration => Some(&mut self.color_cal.enabled),
            PipelineStep::StarRemoval => Some(&mut self.star_removal.enabled),
            PipelineStep::Deconvolution => Some(&mut self.deconvolution.enabled),
            PipelineStep::Denoise => Some(&mut self.denoise.enabled),
            PipelineStep::StretchGhs => Some(&mut self.ghs.enabled),
            PipelineStep::ChromaCleanup => Some(&mut self.chroma_cleanup.enabled),
            PipelineStep::LocalContrast => Some(&mut self.local_contrast.enabled),
            PipelineStep::StarRecomposition => Some(&mut self.star_recompose.enabled),
            PipelineStep::ColourNeutralization => Some(&mut self.scnr.enabled),
            PipelineStep::Vibrance => Some(&mut self.vibrance.enabled),
            PipelineStep::FinalAdjustment => Some(&mut self.final_adjust.enabled),
            PipelineStep::SingleExposure | PipelineStep::Stacking => None,
        }
    }

    pub fn set_step_enabled(&mut self, step: PipelineStep, enabled: bool) {
        if let Some(slot) = self.step_enabled_mut(step) {
            *slot = enabled;
        }
    }

    /// Configures the pipeline so only `step` executes while Steps 4–17 other than `step` stay disabled.
    pub fn only_step(step: PipelineStep) -> Self {
        let mut p = Self::all_disabled();
        p.set_step_enabled(step, true);
        p.stf.enabled = step != PipelineStep::SingleExposure;
        p
    }

    /// Ordered list of active processing stages (`4..=17`) currently enabled.
    pub fn enabled_processing_steps(&self) -> Vec<PipelineStep> {
        PipelineStep::ACTIVE_CURRENT
            .iter()
            .copied()
            .filter(|&s| s.is_processing_stage() && self.is_step_enabled(s))
            .collect()
    }

    /// Walks backward from `before` to find the nearest earlier enabled stage for step-by-step comparison.
    pub fn previous_enabled_step(&self, before: PipelineStep) -> PipelineStep {
        let target = before.number();
        PipelineStep::ACTIVE_CURRENT
            .iter()
            .rev()
            .copied()
            .find(|&s| s.number() < target && self.is_step_enabled(s))
            .unwrap_or(PipelineStep::SingleExposure)
    }

    /// Resets only the parameter block for `step` back to defaults while preserving its enabled flag.
    pub fn reset_step_defaults(&mut self, step: PipelineStep) {
        let enabled = self.is_step_enabled(step);
        match step {
            PipelineStep::AutoStretch => {
                self.stf = StfConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::LinearCrop => {
                self.linear_crop = LinearCropConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::BackgroundExtraction => {
                self.background = BackgroundConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::StarCorrection => {
                self.star_correction = StarCorrectionConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::ColourCalibration => {
                self.color_cal = ColorCalConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::StarRemoval => {
                self.star_removal = StarRemovalConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::Deconvolution => {
                self.deconvolution = DeconvolutionConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::Denoise => {
                self.denoise = DenoiseConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::StretchGhs => {
                self.ghs = GhsConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::ChromaCleanup => {
                self.chroma_cleanup = ChromaCleanupConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::LocalContrast => {
                self.local_contrast = LocalContrastConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::StarRecomposition => {
                self.star_recompose = StarRecomposeConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::ColourNeutralization => {
                self.scnr = ScnrConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::Vibrance => {
                self.vibrance = VibranceConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::FinalAdjustment => {
                self.final_adjust = FinalAdjustConfig {
                    enabled,
                    ..Default::default()
                };
            }
            PipelineStep::SingleExposure | PipelineStep::Stacking => {}
        }
    }

    /// Returns a copy of `self` with pixel-space spatial radii scaled proportionally when exporting
    /// a different resolution than the interactive proxy (`src_long_edge` -> `dst_long_edge`).
    pub fn scaled_for_dimensions(&self, src_long_edge: u32, dst_long_edge: u32) -> Self {
        let mut out = self.clone();
        if src_long_edge == 0 || dst_long_edge == 0 {
            return out;
        }
        let scale = dst_long_edge as f32 / src_long_edge as f32;
        if (scale - 1.0).abs() < 0.05 {
            return out;
        }
        out.background.box_radius =
            ((self.background.box_radius as f32 * scale).round() as u32).clamp(2, 64);
        out.star_correction.psf_radius =
            (self.star_correction.psf_radius * scale).clamp(1.0, 24.0);
        out.star_removal.star_radius =
            ((self.star_removal.star_radius as f32 * scale).round() as u32).clamp(3, 24);
        out.deconvolution.psf_sigma =
            (self.deconvolution.psf_sigma * scale).clamp(0.4, 6.0);
        out.local_contrast.kernel_radius =
            ((self.local_contrast.kernel_radius as f32 * scale).round() as u32).clamp(32, 1024);
        out
    }
}
