//! Educational step metadata and software equivalents across PixInsight, Siril,
//! Photoshop / GIMP, and standalone astrophotography tools.

use crate::pipeline::PipelineStep;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepSoftwareMap {
    pub step: PipelineStep,
    pub goal: &'static str,
    pub pixinsight: &'static str,
    pub siril: &'static str,
    pub photoshop_gimp: &'static str,
    pub other_tools: &'static str,
    pub when_to_use: &'static str,
    pub watch_out: &'static str,
}

pub const STEP_GUIDES: [StepSoftwareMap; 15] = [
    StepSoftwareMap {
        step: PipelineStep::SingleExposure,
        goal: "Inspect unstretched linear sensor data and verify color filter array (Bayer) debayering.",
        pixinsight: "Debayer / Blink",
        siril: "Conversion / Debayer",
        photoshop_gimp: "Camera Raw / RawTherapee",
        other_tools: "FITS Liberator / ASIFitsView",
        when_to_use: "First check on every upload; switch Bayer CFA pattern (RGGB/BGGR/GRBG/GBRG) if you see a grey checkerboard.",
        watch_out: "Linear frames look nearly black except bright star cores — never stretch permanently before calibration.",
    },
    StepSoftwareMap {
        step: PipelineStep::Stacking,
        goal: "Align dozens of sub-exposures via star triangles and reject noise, satellite trails, and hot pixels.",
        pixinsight: "WBPP (Calibration + Alignment + Integration)",
        siril: "Registration + Winsorized Stacking",
        photoshop_gimp: "Median Stack (limited)",
        other_tools: "DeepSkyStacker (DSS) / ASTAP",
        when_to_use: "Combining multiple raw frames (Lights + Darks + Flats + Bias) into one high-SNR linear master.",
        watch_out: "Un-dithered stacks with fixed-pattern noise produce diagonal 'walking noise' streaks — dither in PHD2 during capture.",
    },
    StepSoftwareMap {
        step: PipelineStep::AutoStretch,
        goal: "Temporarily map dark linear values into a visible preview without altering underlying pixels.",
        pixinsight: "ScreenTransferFunction (STF)",
        siril: "AutoStretch View Mode",
        photoshop_gimp: "Temp Levels Adjustment Layer",
        other_tools: "ASIFitsView",
        when_to_use: "Whenever inspecting linear Steps 1-9. Toggle 'Linked RGB' off to ignore an uneven sky color cast before calibration.",
        watch_out: "Disable STF if you loaded an already-stretched JPEG/PNG or the display will look washed out.",
    },
    StepSoftwareMap {
        step: PipelineStep::BackgroundExtraction,
        goal: "Sample pure background sky and subtract light-pollution gradients or divide out optical vignetting.",
        pixinsight: "DBE / ABE / MultiscaleGradientCorrection",
        siril: "Background Extraction (RBF / Poly)",
        photoshop_gimp: "GradientXTerminator / Blurred Subtract",
        other_tools: "GraXpert",
        when_to_use: "Always run before Color Calibration and stretching whenever Moon glow, city domes, or dark corners appear.",
        watch_out: "Right-click to remove samples sitting on bright stars, faint outer dust, or galaxy halos or you will carve dark holes.",
    },
    StepSoftwareMap {
        step: PipelineStep::StarCorrection,
        goal: "Measure real 2D Moffat star profiles and tighten slightly soft or mildly elongated stars.",
        pixinsight: "BlurXTerminator (Correct Only) / MorphologicalTransformation",
        siril: "PSF Deconvolution / Star Recomposition",
        photoshop_gimp: "Masked Minimum Filter",
        other_tools: "Seti Astro Cosmic Clarity",
        when_to_use: "When optical seeing or slight guiding drift softens star cores before separating stars.",
        watch_out: "Do not push iterations too high on noisy frames or dark ringing moats will form around bright stars.",
    },
    StepSoftwareMap {
        step: PipelineStep::ColourCalibration,
        goal: "Equalize R/G/B sky medians to neutral charcoal and balance unsaturated stars toward white.",
        pixinsight: "BackgroundNeutralization + SPCC / ColorCalibration",
        siril: "Photometric Color Calibration (PCC)",
        photoshop_gimp: "Gray Eyedropper + Curves",
        other_tools: "ASTAP Color Calibration",
        when_to_use: "Right after Background Extraction so the raw green/orange cast disappears cleanly in linear space.",
        watch_out: "Narrowband dual-band data intentionally omits yellow/orange starlight — lower gain extremes or refine green in Step 14.",
    },
    StepSoftwareMap {
        step: PipelineStep::StarRemoval,
        goal: "Fork the linear image into Starless (nebulosity/galaxy) and Stars-Only (Orig - Starless) branches.",
        pixinsight: "StarXTerminator / StarNet2",
        siril: "Star Processing -> StarNet++",
        photoshop_gimp: "StarNet++ CLI -> Difference Layer",
        other_tools: "StarNet++ v2",
        when_to_use: "When stretching faint dust or galaxies strongly without bloating pinpoint stars into giant white disks.",
        watch_out: "Inspect the Starless preview first; load custom StarNet/ONNX weights for ultra-dense Milky Way star fields.",
    },
    StepSoftwareMap {
        step: PipelineStep::Deconvolution,
        goal: "Sharpen delicate nebula filaments and dust lanes using regularized Richardson-Lucy on Starless.",
        pixinsight: "Deconvolution (RL) / BlurXTerminator",
        siril: "Richardson-Lucy Deconvolution",
        photoshop_gimp: "Smart Sharpen / High Pass",
        other_tools: "GraXpert / Cosmic Clarity",
        when_to_use: "Subtly recover telescope diffraction detail in nebulae and dust lanes prior to stretching.",
        watch_out: "Over-sharpening background sky creates brittleworm noise — raise Dering SNR sigma or Regularization.",
    },
    StepSoftwareMap {
        step: PipelineStep::Denoise,
        goal: "Attenuate shot and color mottling noise on the linear Starless branch using 4-scale wavelets or ONNX.",
        pixinsight: "MultiscaleLinearTransform (MLT) / NoiseXTerminator",
        siril: "Noise Reduction (Wavelets / GraXpert)",
        photoshop_gimp: "Camera Raw Luminance & Color NR",
        other_tools: "GraXpert Denoise",
        when_to_use: "Right before non-linear stretching so GHS does not amplify chromatic speckles.",
        watch_out: "Push Chrominance UV higher than Luminance Y to preserve razor-sharp structure while wiping color blotches.",
    },
    StepSoftwareMap {
        step: PipelineStep::StretchGhs,
        goal: "Transition linear starless data into permanent display space with a draggable Symmetry Point (SP).",
        pixinsight: "GeneralizedHyperbolicStretch (GHS)",
        siril: "Generalized Hyperbolic Stretch (GHS)",
        photoshop_gimp: "Iterative Levels & Curves",
        other_tools: "Seti Astro Statistical Stretch",
        when_to_use: "Anchor SP on the nebula/dust peak just right of the sky hump, then balance Stretch (D) with Highlight Protection (HP).",
        watch_out: "Dragging Black Point (BP) too high clips the left tail of the sky histogram, turning faint dust pitch black.",
    },
    StepSoftwareMap {
        step: PipelineStep::LocalContrast,
        goal: "Enhance midtone dark dust lanes and bright cloud knots via multi-scale CIELAB L* CLAHE.",
        pixinsight: "LocalHistogramEqualization (LHE) / HDRMT",
        siril: "CLAHE (Local Contrast)",
        photoshop_gimp: "Clarity / High-Radius Unsharp Mask",
        other_tools: "Darktable Local Contrast",
        when_to_use: "Give flat stretched cores (like M42 Trapezium or M31 dust bands) three-dimensional structure.",
        watch_out: "Excess contrast limit amplifies faint sky mottling; keep blend moderate (0.30-0.65).",
    },
    StepSoftwareMap {
        step: PipelineStep::StarRecomposition,
        goal: "Stretch Stars-Only gently with Arcsinh to retain core color and Screen-blend back onto Starless.",
        pixinsight: "PixelMath Screen (~(~starless * ~stars))",
        siril: "Star Recomposition (GHS + Screen)",
        photoshop_gimp: "Screen Blend Mode Layer",
        other_tools: "StarNet++ Reblend",
        when_to_use: "After nebula contrast is finished, dial Star Stretch and Saturation to frame your target naturally.",
        watch_out: "Over-stretching stars turns golden K/G stars and blue B/O stars into pure blown-out white dots.",
    },
    StepSoftwareMap {
        step: PipelineStep::Vibrance,
        goal: "Boost muted reflection blues and warm dust while protecting dark background sky shadows.",
        pixinsight: "ColorSaturation / CurvesTransformation (S/C)",
        siril: "Color Saturation",
        photoshop_gimp: "Vibrance / Hue-Saturation",
        other_tools: "Lightroom Color Balance",
        when_to_use: "After stars return, selectively lift cool reflection nebulae and warm H-alpha/dust filaments.",
        watch_out: "Always keep 'Protect Dark Sky Shadows' enabled so empty space stays neutral without rainbow grain.",
    },
    StepSoftwareMap {
        step: PipelineStep::ColourNeutralization,
        goal: "Clamp excess residual green cast produced by RGGB double-green pixels via SCNR.",
        pixinsight: "SCNR (Green, Average Neutral)",
        siril: "Remove Green Noise",
        photoshop_gimp: "HLVG (Hasta La Vista Green)",
        other_tools: "Seti Astro Green Remove",
        when_to_use: "Sweep away faint green fringe in sky background, OIII/Ha transitions, or star halos.",
        watch_out: "Keep 'Preserve Lightness' checked so nebula brightness does not dip when green is attenuated.",
    },
    StepSoftwareMap {
        step: PipelineStep::FinalAdjustment,
        goal: "Fine-tune RGB/L cubic-spline contrast curves, black/white clip, crop/rotate, and export 16/32-bit masters.",
        pixinsight: "CurvesTransformation + DynamicCrop",
        siril: "Curves / Crop / Export",
        photoshop_gimp: "Curves + Levels + Crop",
        other_tools: "Lightroom / Darktable Finishing",
        when_to_use: "Apply a subtle S-curve for final depth, trim stacking edge artifacts, inspect Wipe (W), then export.",
        watch_out: "Watch Clip Overlay (C): avoid hard red highlight clip on cores or solid blue zero-black clipping on dark dust.",
    },
];

pub fn step_guide(step: PipelineStep) -> &'static StepSoftwareMap {
    STEP_GUIDES
        .iter()
        .find(|entry| entry.step == step)
        .expect("every PipelineStep has an entry in STEP_GUIDES")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pipeline_step_has_complete_software_guide() {
        assert_eq!(STEP_GUIDES.len(), PipelineStep::ALL.len());
        for (idx, step) in PipelineStep::ALL.iter().enumerate() {
            let guide = step_guide(*step);
            assert_eq!(guide.step, *step);
            assert_eq!(STEP_GUIDES[idx].step, *step);
            assert!(!guide.goal.is_empty());
            assert!(!guide.pixinsight.is_empty());
            assert!(!guide.siril.is_empty());
            assert!(!guide.photoshop_gimp.is_empty());
            assert!(!guide.other_tools.is_empty());
            assert!(!guide.when_to_use.is_empty());
            assert!(!guide.watch_out.is_empty());
        }
    }
}
