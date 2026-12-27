use serde::{Deserialize, Serialize};

use crate::image::ColorSpace;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PipelinePhase {
    Phase1,
    Phase2,
    Phase3,
    Phase4,
    Phase5,
}

impl PipelinePhase {
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Phase1 => "P1",
            Self::Phase2 => "P2",
            Self::Phase3 => "P3",
            Self::Phase4 => "P4",
            Self::Phase5 => "P5",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Branch {
    Linear,
    Starless,
    StarsOnly,
    Merged,
}

impl Branch {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear Trunk",
            Self::Starless => "Starless Branch",
            Self::StarsOnly => "Stars Branch",
            Self::Merged => "Merged Non-Linear",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PipelineStep {
    SingleExposure,
    Stacking,
    AutoStretch,
    LinearCrop,
    BackgroundExtraction,
    StarCorrection,
    ColourCalibration,
    StarRemoval,
    Deconvolution,
    Denoise,
    StretchGhs,
    ChromaCleanup,
    LocalContrast,
    StarRecomposition,
    ColourNeutralization,
    Vibrance,
    FinalAdjustment,
}

impl PipelineStep {
    pub const ALL: [Self; 17] = [
        Self::SingleExposure,
        Self::Stacking,
        Self::AutoStretch,
        Self::LinearCrop,
        Self::BackgroundExtraction,
        Self::StarCorrection,
        Self::ColourCalibration,
        Self::Deconvolution,
        Self::StarRemoval,
        Self::Denoise,
        Self::StretchGhs,
        Self::ChromaCleanup,
        Self::LocalContrast,
        Self::StarRecomposition,
        Self::ColourNeutralization,
        Self::Vibrance,
        Self::FinalAdjustment,
    ];

    pub const ACTIVE_CURRENT: [Self; 16] = [
        Self::SingleExposure,
        Self::AutoStretch,
        Self::LinearCrop,
        Self::BackgroundExtraction,
        Self::StarCorrection,
        Self::ColourCalibration,
        Self::Deconvolution,
        Self::StarRemoval,
        Self::Denoise,
        Self::StretchGhs,
        Self::ChromaCleanup,
        Self::LocalContrast,
        Self::StarRecomposition,
        Self::ColourNeutralization,
        Self::Vibrance,
        Self::FinalAdjustment,
    ];

    pub const fn slug(self) -> &'static str {
        match self {
            Self::SingleExposure => "single_exposure",
            Self::Stacking => "stacking",
            Self::AutoStretch => "auto_stretch",
            Self::LinearCrop => "linear_crop",
            Self::BackgroundExtraction => "background",
            Self::StarCorrection => "star_correction",
            Self::ColourCalibration => "color_cal",
            Self::StarRemoval => "star_removal",
            Self::Deconvolution => "deconvolution",
            Self::Denoise => "linear_denoise",
            Self::StretchGhs => "stretch_ghs",
            Self::ChromaCleanup => "chroma_cleanup",
            Self::LocalContrast => "local_contrast",
            Self::StarRecomposition => "star_recompose",
            Self::ColourNeutralization => "scnr",
            Self::Vibrance => "vibrance",
            Self::FinalAdjustment => "final_adjust",
        }
    }

    pub const fn short_name(self) -> &'static str {
        match self {
            Self::SingleExposure => "Exposure",
            Self::Stacking => "Stacking",
            Self::AutoStretch => "Auto-STF",
            Self::LinearCrop => "Border Trim",
            Self::BackgroundExtraction => "Background",
            Self::StarCorrection => "Star PSF",
            Self::ColourCalibration => "Color Cal",
            Self::StarRemoval => "Starless",
            Self::Deconvolution => "Deconv",
            Self::Denoise => "Linear NR",
            Self::StretchGhs => "Stretch",
            Self::ChromaCleanup => "Chroma NR",
            Self::LocalContrast => "Contrast",
            Self::StarRecomposition => "Recombine",
            Self::ColourNeutralization => "Cast / SCNR",
            Self::Vibrance => "Vibrance",
            Self::FinalAdjustment => "Final",
        }
    }

    pub const fn number(self) -> u8 {
        match self {
            Self::SingleExposure => 1,
            Self::Stacking => 2,
            Self::AutoStretch => 3,
            Self::LinearCrop => 4,
            Self::BackgroundExtraction => 5,
            Self::StarCorrection => 6,
            Self::ColourCalibration => 7,
            Self::Deconvolution => 8,
            Self::StarRemoval => 9,
            Self::Denoise => 10,
            Self::StretchGhs => 11,
            Self::ChromaCleanup => 12,
            Self::LocalContrast => 13,
            Self::StarRecomposition => 14,
            Self::ColourNeutralization => 15,
            Self::Vibrance => 16,
            Self::FinalAdjustment => 17,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::SingleExposure => "Single Exposure",
            Self::Stacking => "Stacking",
            Self::AutoStretch => "Auto Stretch (STF)",
            Self::LinearCrop => "Linear Border Trim",
            Self::BackgroundExtraction => "Background Extraction",
            Self::StarCorrection => "Star Correction",
            Self::ColourCalibration => "Color Calibration",
            Self::Deconvolution => "Deconvolution",
            Self::StarRemoval => "Star Removal (Fork)",
            Self::Denoise => "Linear Denoise",
            Self::StretchGhs => "Stretch (GHS)",
            Self::ChromaCleanup => "Chroma Blotch Cleanup",
            Self::LocalContrast => "Local Contrast",
            Self::StarRecomposition => "Star Recomposition",
            Self::ColourNeutralization => "SCNR Cast Cleanup",
            Self::Vibrance => "Vibrance",
            Self::FinalAdjustment => "Final Adjustment",
        }
    }

    pub const fn phase(self) -> PipelinePhase {
        match self {
            Self::SingleExposure | Self::AutoStretch => PipelinePhase::Phase1,
            Self::LinearCrop
            | Self::BackgroundExtraction
            | Self::ColourCalibration
            | Self::StretchGhs => PipelinePhase::Phase2,
            Self::StarCorrection
            | Self::Deconvolution
            | Self::LocalContrast
            | Self::Vibrance
            | Self::ColourNeutralization
            | Self::FinalAdjustment => PipelinePhase::Phase3,
            Self::StarRemoval
            | Self::Denoise
            | Self::ChromaCleanup
            | Self::StarRecomposition => PipelinePhase::Phase4,
            Self::Stacking => PipelinePhase::Phase5,
        }
    }

    pub const fn color_space(self) -> ColorSpace {
        match self {
            Self::SingleExposure
            | Self::Stacking
            | Self::AutoStretch
            | Self::LinearCrop
            | Self::BackgroundExtraction
            | Self::StarCorrection
            | Self::ColourCalibration
            | Self::Deconvolution
            | Self::StarRemoval
            | Self::Denoise => ColorSpace::Linear,
            Self::StretchGhs
            | Self::ChromaCleanup
            | Self::LocalContrast
            | Self::StarRecomposition
            | Self::ColourNeutralization
            | Self::Vibrance
            | Self::FinalAdjustment => ColorSpace::NonLinear,
        }
    }

    pub const fn branch(self) -> Branch {
        match self {
            Self::SingleExposure
            | Self::Stacking
            | Self::AutoStretch
            | Self::LinearCrop
            | Self::BackgroundExtraction
            | Self::StarCorrection
            | Self::ColourCalibration
            | Self::Deconvolution
            | Self::StarRemoval => Branch::Linear,
            Self::Denoise
            | Self::StretchGhs
            | Self::ChromaCleanup
            | Self::LocalContrast => Branch::Starless,
            Self::StarRecomposition
            | Self::ColourNeutralization
            | Self::Vibrance
            | Self::FinalAdjustment => Branch::Merged,
        }
    }

    pub const fn is_active_phase1(self) -> bool {
        matches!(self, Self::SingleExposure | Self::AutoStretch)
    }

    pub const fn is_active_current(self) -> bool {
        !matches!(self, Self::Stacking)
    }

    pub const fn is_processing_stage(self) -> bool {
        self.number() >= 4
    }

    pub const fn is_non_linear(self) -> bool {
        matches!(self.color_space(), ColorSpace::NonLinear)
    }

    pub const fn is_live_finishing_stage(self) -> bool {
        matches!(
            self,
            Self::ColourNeutralization | Self::Vibrance | Self::FinalAdjustment
        )
    }

    pub const fn summary(self) -> &'static str {
        match self {
            Self::SingleExposure => {
                "Load FITS, FITS.GZ, XISF, Camera RAW (DNG/CR2/NEF/ARW/ORF/RW2/PEF...), TIFF, PNG, or JPEG into normalized [0, 1] planar f32 with Bayer debayering."
            }
            Self::Stacking => {
                "5-sigma star alignment, triangle asterisms, and OPFS Winsorized Sigma Clipping."
            }
            Self::AutoStretch => {
                "Non-destructive GPU Midtones Transfer Function computed from median & MAD."
            }
            Self::LinearCrop => {
                "Trim dead black stacking rims or frame edges in linear space before fitting background models."
            }
            Self::BackgroundExtraction => {
                "Sigma-clipped grid, pollution & SNR map, per-channel vignetting division, and TPS RBF glow subtraction."
            }
            Self::StarCorrection => {
                "Estimate 2D second-moment star PSF across unsaturated stars and gently tighten star profiles."
            }
            Self::ColourCalibration => {
                "Background sky neutralization and white-reference star channel balancing."
            }
            Self::Deconvolution => {
                "TV-regularized Richardson-Lucy deconvolution with 2D radial Moffat PSF and measured star FWHM."
            }
            Self::StarRemoval => {
                "512x512 Hann-tiled multi-scale DoG star removal fork splitting Starless and Stars-Only branches."
            }
            Self::Denoise => {
                "Pre-stretch linear A Trous wavelet denoising with pollution-weighted chroma control."
            }
            Self::StretchGhs => {
                "Generalized Hyperbolic Stretch with optional polluted-edge saturation and stretch roll-off."
            }
            Self::ChromaCleanup => {
                "Post-stretch mask-guided CIELAB a*/b* multi-scale wavelet chroma cleanup plus optional sky-masked L* denoising (default luma_denoise = 0.35)."
            }
            Self::LocalContrast => {
                "Multi-scale CLAHE / Local Histogram Equalization on CIELAB L* with star protection."
            }
            Self::StarRecomposition => {
                "Matched-curve GHS unscreen/screen star recomposition with Arcsinh stretch fallback and Screen/Add blend."
            }
            Self::ColourNeutralization => {
                "Subtractive Chromatic Noise Reduction clamping green or magenta cast before boosting vibrance."
            }
            Self::Vibrance => {
                "HSL adaptive saturation inversely weighted by existing chroma and pollution mask."
            }
            Self::FinalAdjustment => {
                "Cubic-spline RGB/L curves, crop/rotate, Before/After wipe, and 16-bit export."
            }
        }
    }
}
