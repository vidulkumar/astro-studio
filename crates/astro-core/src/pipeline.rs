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
    BackgroundExtraction,
    StarCorrection,
    ColourCalibration,
    StarRemoval,
    Deconvolution,
    Denoise,
    StretchGhs,
    LocalContrast,
    StarRecomposition,
    Vibrance,
    ColourNeutralization,
    FinalAdjustment,
}

impl PipelineStep {
    pub const ALL: [Self; 15] = [
        Self::SingleExposure,
        Self::Stacking,
        Self::AutoStretch,
        Self::BackgroundExtraction,
        Self::StarCorrection,
        Self::ColourCalibration,
        Self::StarRemoval,
        Self::Deconvolution,
        Self::Denoise,
        Self::StretchGhs,
        Self::LocalContrast,
        Self::StarRecomposition,
        Self::Vibrance,
        Self::ColourNeutralization,
        Self::FinalAdjustment,
    ];

    pub const ACTIVE_CURRENT: [Self; 14] = [
        Self::SingleExposure,
        Self::AutoStretch,
        Self::BackgroundExtraction,
        Self::StarCorrection,
        Self::ColourCalibration,
        Self::StarRemoval,
        Self::Deconvolution,
        Self::Denoise,
        Self::StretchGhs,
        Self::LocalContrast,
        Self::StarRecomposition,
        Self::Vibrance,
        Self::ColourNeutralization,
        Self::FinalAdjustment,
    ];

    pub const fn short_name(self) -> &'static str {
        match self {
            Self::SingleExposure => "Exposure",
            Self::Stacking => "Stacking",
            Self::AutoStretch => "Auto-STF",
            Self::BackgroundExtraction => "Background",
            Self::StarCorrection => "Star PSF",
            Self::ColourCalibration => "Color Cal",
            Self::StarRemoval => "Starless",
            Self::Deconvolution => "Deconv",
            Self::Denoise => "Denoise",
            Self::StretchGhs => "Stretch",
            Self::LocalContrast => "Contrast",
            Self::StarRecomposition => "Recombine",
            Self::Vibrance => "Vibrance",
            Self::ColourNeutralization => "SCNR",
            Self::FinalAdjustment => "Final",
        }
    }

    pub const fn number(self) -> u8 {
        match self {
            Self::SingleExposure => 1,
            Self::Stacking => 2,
            Self::AutoStretch => 3,
            Self::BackgroundExtraction => 4,
            Self::StarCorrection => 5,
            Self::ColourCalibration => 6,
            Self::StarRemoval => 7,
            Self::Deconvolution => 8,
            Self::Denoise => 9,
            Self::StretchGhs => 10,
            Self::LocalContrast => 11,
            Self::StarRecomposition => 12,
            Self::Vibrance => 13,
            Self::ColourNeutralization => 14,
            Self::FinalAdjustment => 15,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::SingleExposure => "Single Exposure",
            Self::Stacking => "Stacking",
            Self::AutoStretch => "Auto Stretch (STF)",
            Self::BackgroundExtraction => "Background Extraction",
            Self::StarCorrection => "Star Correction",
            Self::ColourCalibration => "Colour Calibration",
            Self::StarRemoval => "Star Removal (Fork)",
            Self::Deconvolution => "Deconvolution",
            Self::Denoise => "Denoise",
            Self::StretchGhs => "Stretch (GHS)",
            Self::LocalContrast => "Local Contrast",
            Self::StarRecomposition => "Star Recomposition",
            Self::Vibrance => "Vibrance",
            Self::ColourNeutralization => "SCNR Neutralization",
            Self::FinalAdjustment => "Final Adjustment",
        }
    }

    pub const fn phase(self) -> PipelinePhase {
        match self {
            Self::SingleExposure | Self::AutoStretch => PipelinePhase::Phase1,
            Self::BackgroundExtraction | Self::ColourCalibration | Self::StretchGhs => {
                PipelinePhase::Phase2
            }
            Self::StarCorrection
            | Self::Deconvolution
            | Self::LocalContrast
            | Self::Vibrance
            | Self::ColourNeutralization
            | Self::FinalAdjustment => PipelinePhase::Phase3,
            Self::StarRemoval | Self::Denoise | Self::StarRecomposition => PipelinePhase::Phase4,
            Self::Stacking => PipelinePhase::Phase5,
        }
    }

    pub const fn color_space(self) -> ColorSpace {
        match self {
            Self::SingleExposure
            | Self::Stacking
            | Self::AutoStretch
            | Self::BackgroundExtraction
            | Self::StarCorrection
            | Self::ColourCalibration
            | Self::StarRemoval
            | Self::Deconvolution
            | Self::Denoise => ColorSpace::Linear,
            Self::StretchGhs
            | Self::LocalContrast
            | Self::StarRecomposition
            | Self::Vibrance
            | Self::ColourNeutralization
            | Self::FinalAdjustment => ColorSpace::NonLinear,
        }
    }

    pub const fn branch(self) -> Branch {
        match self {
            Self::SingleExposure
            | Self::Stacking
            | Self::AutoStretch
            | Self::BackgroundExtraction
            | Self::StarCorrection
            | Self::ColourCalibration
            | Self::StarRemoval => Branch::Linear,
            Self::Deconvolution | Self::Denoise | Self::StretchGhs | Self::LocalContrast => {
                Branch::Starless
            }
            Self::StarRecomposition
            | Self::Vibrance
            | Self::ColourNeutralization
            | Self::FinalAdjustment => Branch::Merged,
        }
    }

    pub const fn is_active_phase1(self) -> bool {
        matches!(self, Self::SingleExposure | Self::AutoStretch)
    }

    pub const fn is_active_current(self) -> bool {
        !matches!(self, Self::Stacking)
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
            Self::BackgroundExtraction => {
                "Variance-filtered grid + interactive samples with RBF or polynomial surface removal."
            }
            Self::StarCorrection => {
                "Fit 2D Moffat PSF to unsaturated stars and tighten star profiles."
            }
            Self::ColourCalibration => {
                "Background sky neutralization and white-reference star channel balancing."
            }
            Self::StarRemoval => {
                "512x512 Hann-tiled U-Net inference splitting Starless and Stars-Only branches."
            }
            Self::Deconvolution => {
                "Regularized Richardson-Lucy deconvolution with wavelet deringing on Starless."
            }
            Self::Denoise => {
                "Tiled GraXpert ONNX denoise with 4-scale A Trous wavelet fallback."
            }
            Self::StretchGhs => {
                "Generalized Hyperbolic Stretch transitioning linear data into non-linear space."
            }
            Self::LocalContrast => {
                "Multi-scale CLAHE / Local Histogram Equalization on CIELAB L*."
            }
            Self::StarRecomposition => {
                "Independent Arcsinh/GHS star stretch merged back via Screen Blend."
            }
            Self::Vibrance => {
                "CIELAB/HSL adaptive saturation inversely weighted by existing chroma."
            }
            Self::ColourNeutralization => {
                "Subtractive Chromatic Noise Reduction clamping excess green cast."
            }
            Self::FinalAdjustment => {
                "Cubic-spline RGB/L curves, crop/rotate, Before/After wipe, and 16-bit export."
            }
        }
    }
}
