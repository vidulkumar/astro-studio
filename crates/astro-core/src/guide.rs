//! Educational step metadata, per-step "What to aim for" goals, control tooltips/hints,
//! and software equivalents across PixInsight, Siril, Photoshop / GIMP, and standalone tools.

use crate::pipeline::PipelineStep;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepSoftwareMap {
    pub step: PipelineStep,
    pub goal: &'static str,
    pub aim_for: &'static str,
    pub pixinsight: &'static str,
    pub siril: &'static str,
    pub photoshop_gimp: &'static str,
    pub other_tools: &'static str,
    pub when_to_use: &'static str,
    pub watch_out: &'static str,
}

pub const STEP_GUIDES: [StepSoftwareMap; 17] = [
    StepSoftwareMap {
        step: PipelineStep::SingleExposure,
        goal: "Inspect raw linear sensor data and verify Bayer color filter mosaic alignment.",
        aim_for: "Confirm the target is framed cleanly and colored stars show no checkerboard grid when zoomed in.",
        pixinsight: "Debayer / Blink",
        siril: "Conversion / Debayer",
        photoshop_gimp: "Camera Raw / RawTherapee",
        other_tools: "FITS Liberator / ASIFitsView",
        when_to_use: "First check on every upload; switch Bayer CFA pattern (RGGB/BGGR/GRBG/GBRG) if stars look checkered.",
        watch_out: "Linear frames look nearly black except bright star cores — use Auto-STF (Step 3) to inspect safely.",
    },
    StepSoftwareMap {
        step: PipelineStep::Stacking,
        goal: "Align dozens of sub-exposures via star triangles and reject noise, trails, and hot pixels.",
        aim_for: "Combine many calibrated sub-frames into one clean high-SNR linear master image.",
        pixinsight: "WBPP (Calibration + Alignment + Integration)",
        siril: "Registration + Winsorized Stacking",
        photoshop_gimp: "Median Stack (limited)",
        other_tools: "DeepSkyStacker (DSS) / ASTAP",
        when_to_use: "Combining multiple raw frames (Lights + Darks + Flats + Bias) into one linear stack.",
        watch_out: "Un-dithered stacks create diagonal walking noise — dither between shots during capture.",
    },
    StepSoftwareMap {
        step: PipelineStep::AutoStretch,
        goal: "Temporarily lift dark linear values on screen only without modifying pixel values.",
        aim_for: "Clear dark-gray sky and visible dust clouds while inspecting Steps 1–10; turn OFF for JPEGs or Night Mode photos.",
        pixinsight: "ScreenTransferFunction (STF)",
        siril: "AutoStretch View Mode",
        photoshop_gimp: "Temp Levels Inspection Layer",
        other_tools: "ASIFitsView Auto Stretch",
        when_to_use: "Keep ON while working in linear Steps 4–10. Toggle Linked RGB off to ignore strong color casts early.",
        watch_out: "If you upload an already-bright JPEG/PNG, turn Auto-STF OFF or it will look washed out.",
    },
    StepSoftwareMap {
        step: PipelineStep::LinearCrop,
        goal: "Trim dead black stacking margins or bright edge artifacts before measuring sky gradients.",
        aim_for: "Cut away pure black rims around all four edges while keeping your subject intact (stop as soon as edges are solid sky).",
        pixinsight: "DynamicCrop (Linear)",
        siril: "Crop",
        photoshop_gimp: "Crop Tool (Early Linear)",
        other_tools: "GraXpert Crop",
        when_to_use: "Whenever stacked images have dark non-overlapping margins that could bias sky sampling in Step 5.",
        watch_out: "Leave untouched (0% / 100%) if your frame already fills all four edges cleanly.",
    },
    StepSoftwareMap {
        step: PipelineStep::BackgroundExtraction,
        goal: "Detect polluted glow, correct lens vignetting & color shading, and subtract smooth gradients.",
        aim_for: "An even, dark charcoal-gray sky corner-to-corner with NO dark rings around nebulae. Check 'Pollution & Signal Map' to verify red zones hit glow while blue protects your subject.",
        pixinsight: "DBE / ABE / MultiscaleGradientCorrection",
        siril: "Background Extraction (RBF / Poly)",
        photoshop_gimp: "GradientXTerminator",
        other_tools: "GraXpert Background",
        when_to_use: "Run before Color Calibration whenever horizon light domes, dark corners, or magenta shading appear.",
        watch_out: "Right-click to remove any sample placed on bright outer dust; left-click to anchor clean empty sky corners.",
    },
    StepSoftwareMap {
        step: PipelineStep::StarCorrection,
        goal: "Measure 2D second-moment star profiles and gently tighten soft or slightly oval stars.",
        aim_for: "Smaller, rounder star cores with no dark rings or halos around them. Skip this step on very noisy short exposures.",
        pixinsight: "BlurXTerminator (Correct Only)",
        siril: "PSF Deconvolution / Star Resynthesis",
        photoshop_gimp: "Masked Minimum Filter",
        other_tools: "Cosmic Clarity",
        when_to_use: "When mild seeing blur or tracking drift slightly elongated stars before star separation.",
        watch_out: "Too many iterations on noisy sky create dark moats around bright stars.",
    },
    StepSoftwareMap {
        step: PipelineStep::ColourCalibration,
        goal: "Equalize R/G/B sky medians to neutral charcoal and balance unsaturated stars toward white.",
        aim_for: "Empty sky loses its green/orange wash while warm yellow stars and cool blue stars both look natural.",
        pixinsight: "BackgroundNeutralization + SPCC",
        siril: "Photometric Color Calibration (PCC)",
        photoshop_gimp: "Gray Eyedropper + Color Balance",
        other_tools: "ASTAP Color Calibration",
        when_to_use: "Right after Step 5 Background Extraction while pixels are still linear.",
        watch_out: "Preview uses Linked RGB STF so color shifts stay honest — lower Star Threshold σ if too few stars are sampled.",
    },
    StepSoftwareMap {
        step: PipelineStep::Deconvolution,
        goal: "Sharpen delicate nebula filaments and stars gently before star separation using measured PSF.",
        aim_for: "Subtle extra crispness inside bright gas veins and stars — background sky grain should NOT look wormy or speckled.",
        pixinsight: "Deconvolution (RL) / BlurXTerminator",
        siril: "Richardson-Lucy Deconvolution",
        photoshop_gimp: "Smart Sharpen / High Pass",
        other_tools: "GraXpert / Cosmic Clarity",
        when_to_use: "On well-exposed, clean linear stacks before star removal. Leave OFF on noisy phone/short shots.",
        watch_out: "If dark sky turns gritty, raise 'Dering SNR σ' or lower 'Iterations'.",
    },
    StepSoftwareMap {
        step: PipelineStep::StarRemoval,
        goal: "Fork linear data into Starless (clouds/galaxies) and Stars-Only tracks.",
        aim_for: "Clean nebulosity without glowing white disks or harsh holes, ready for stretching Steps 10–13 independently.",
        pixinsight: "StarXTerminator / StarNet2",
        siril: "Star Processing -> StarNet++",
        photoshop_gimp: "StarNet++ CLI -> Difference Layer",
        other_tools: "StarNet++ v2",
        when_to_use: "Whenever you want to stretch faint dust deeply without blooming pinpoint stars.",
        watch_out: "Always view 'Starless' before leaving; turn Step 14 Star Recomposition ON later to blend stars back naturally.",
    },
    StepSoftwareMap {
        step: PipelineStep::Denoise,
        goal: "Smooth linear luma grain and 4–6 scale chroma blotches before stretching amplifies them.",
        aim_for: "Smooth dark sky and calm edge glow while fine dust ridges keep sharp edges (Luminance Y gentler than Chroma UV).",
        pixinsight: "MultiscaleLinearTransform (MLT) / NoiseXTerminator",
        siril: "Wavelet / GraXpert Denoise",
        photoshop_gimp: "Camera Raw Luminance & Color NR",
        other_tools: "GraXpert Denoise",
        when_to_use: "Right before Step 11 GHS stretch so rainbow speckles never amplify during stretching.",
        watch_out: "Keep 'Nebula Preserve' around 0.45–0.70 so soft nebulosity doesn't look plastic.",
    },
    StepSoftwareMap {
        step: PipelineStep::StretchGhs,
        goal: "Transition linear starless data into permanent visible space with optional polluted-edge roll-off.",
        aim_for: "Faint dust stands out clearly from dark-charcoal sky (~0.10–0.18), cores are never clipped white, and polluted edges don't turn colorful.",
        pixinsight: "GeneralizedHyperbolicStretch (GHS)",
        siril: "Generalized Hyperbolic Stretch (GHS)",
        photoshop_gimp: "Iterative Levels & Curves",
        other_tools: "Seti Astro Statistical Stretch",
        when_to_use: "Set SP on the right shoulder of the dark sky peak, raise Stretch (D), then use HP and Edge Roll-off if edges look blotchy.",
        watch_out: "Raising Black Point (BP) too far crushes outer dust into pure black.",
    },
    StepSoftwareMap {
        step: PipelineStep::ChromaCleanup,
        goal: "Smooth lingering post-stretch CIELAB a*/b* color mottling in dark dust and polluted edges.",
        aim_for: "Large 10–30px magenta/cyan sky blotches vanish while optional sky-masked L* denoising (default 0.35) calms empty-sky grain and nebula edges stay crisp.",
        pixinsight: "MLT Chrominance (Mask-Guided)",
        siril: "Banding / Chroma Denoise",
        photoshop_gimp: "Color-Mode Blurred Noise Layer",
        other_tools: "GraXpert Chroma Pass",
        when_to_use: "After stretching whenever wide-angle or light-polluted shots show colorful shadow mottling.",
        watch_out: "Leave 'Protect Brights' >= 0.45 so rich small nebula colors don't desaturate.",
    },
    StepSoftwareMap {
        step: PipelineStep::LocalContrast,
        goal: "Lift midtone 3D dust lanes and bright cloud structure via multi-scale CIELAB L* CLAHE.",
        aim_for: "Subtle depth and separation in nebula ribs & galaxy lanes without noisy backgrounds turning crunchy.",
        pixinsight: "LocalHistogramEqualization (LHE) / HDRMT",
        siril: "CLAHE (Local Contrast)",
        photoshop_gimp: "Clarity / High-Radius Unsharp Mask",
        other_tools: "Darktable Local Contrast",
        when_to_use: "After stretching when bright cores (M42/M31) look flat. Keep 'Protect Stars' ON if skipping Step 9.",
        watch_out: "Keep Blend Amount between 0.25 and 0.50; higher values accentuate noise.",
    },
    StepSoftwareMap {
        step: PipelineStep::StarRecomposition,
        goal: "Recombine Stars-Only via matched-curve GHS unscreen/screen recomposition (or Arcsinh star stretch fallback), merged with Screen or Add blend.",
        aim_for: "Crisp golden, orange, and blue stars framing your nebula without stealing focus or clipping white.",
        pixinsight: "PixelMath Screen (~(~starless * ~stars))",
        siril: "Star Recomposition (Arcsinh + Screen)",
        photoshop_gimp: "Screen Blend Mode Layer",
        other_tools: "StarNet++ Reblend",
        when_to_use: "After starless contrast and cleanup are complete.",
        watch_out: "Lower 'Arcsinh Stretch' or 'Blend Opacity' in dense Milky Way fields so faint dust remains visible.",
    },
    StepSoftwareMap {
        step: PipelineStep::ColourNeutralization,
        goal: "Clean leftover green OR magenta casts via SCNR before boosting final color vibrance.",
        aim_for: "Neutral charcoal shadows with zero green haze or purple/magenta corners.",
        pixinsight: "SCNR (Green / Inverted Magenta)",
        siril: "Remove Green Noise (+ Inverted Magenta)",
        photoshop_gimp: "HLVG / Selective Cast Mask",
        other_tools: "Seti Astro Green/Magenta Remove",
        when_to_use: "Clean green Bayer residual (Green) or inverted purple/magenta corners (Magenta) right before Vibrance.",
        watch_out: "Raise 'Shadows / Sky Only' if cleaning Magenta on a hydrogen-pink emission nebula.",
    },
    StepSoftwareMap {
        step: PipelineStep::Vibrance,
        goal: "Boost muted reflection blues and warm dust while shielding dark shadows and polluted edges.",
        aim_for: "Natural rich cosmic color where empty sky and polluted borders stay calm neutral gray.",
        pixinsight: "ColorSaturation / CurvesTransformation (S/C)",
        siril: "Color Saturation",
        photoshop_gimp: "Vibrance / Hue-Saturation",
        other_tools: "Lightroom Color Balance",
        when_to_use: "Once casts are clean, lift overall Vibrance and selective Blue Reflection / Warm Dust.",
        watch_out: "Keep 'Protect Dark Sky' ON and raise 'Polluted Edge Guard' when city haze sits near borders.",
    },
    StepSoftwareMap {
        step: PipelineStep::FinalAdjustment,
        goal: "Fine-tune RGB/L spline contrast, framing crop/rotate, Wipe comparison, and 16-bit export.",
        aim_for: "Clean dark frame edge-to-edge with zero solid red (blown) or solid blue (crushed) patches in Clip view (C).",
        pixinsight: "CurvesTransformation + DynamicCrop",
        siril: "Curves / Crop / Export",
        photoshop_gimp: "Curves + Levels + Export",
        other_tools: "Lightroom / Darktable Finishing",
        when_to_use: "Apply a gentle S-curve for final contrast, check Before/After Wipe (W), then save TIFF/PNG/JPEG.",
        watch_out: "Watch Clip Overlay (C): back off Black Clip if dark dust flashes solid blue.",
    },
];

pub fn step_guide(step: PipelineStep) -> &'static StepSoftwareMap {
    STEP_GUIDES
        .iter()
        .find(|entry| entry.step == step)
        .expect("every PipelineStep has an entry in STEP_GUIDES")
}

/// Returns concise plain-English guidance for any slider/toggle (`key`) showing what it moves and how.
pub fn control_hint(key: &str) -> &'static str {
    match key {
        // Step 1/3 STF
        "stf_linked" => "OFF balances channels separately so heavy green/orange sky glow disappears while inspecting; ON shows true color balance.",
        "stf_target_bg" => "Higher makes the temporary screen preview brighter; aim around 0.22–0.28 for easy inspection.",
        "stf_shadows" => "More negative keeps faint dark sky from clipping; less negative deepens blacks slightly.",
        // Step 4 Linear Crop
        "crop_left" | "crop_right" | "crop_top" | "crop_bottom" => "Moves cut inward from this edge before fitting gradients — crop just past dark stacking rims.",
        // Step 5 Background Extraction
        "bg_model_only" => "Shows the extracted glow model alone — should look like smooth light slopes, never sharp stars or nebula cores.",
        "bg_pollution_map" => "Colors detected clean sky (green), smooth light pollution (red), and protected Milky Way/nebula (blue).",
        "bg_mode" => "Vignette + Glow fixes dark/tinted corners first then subtracts sky glow; Subtract removes linear/horizon domes only.",
        "bg_surface" => "Thin-Plate RBF hugs curved streetlight domes and corners; Polynomial fits gentle linear slopes across dark-sky frames.",
        "bg_edge_boost" => "Places extra sample points right along borders so steep horizon streetlights and lamps get anchored cleanly.",
        "bg_center_protect" => "Higher keeps auto-samples out of a bright centered nebula or galaxy; lower lets wide-field sky fill the center.",
        "bg_shadow_floor" => "Target dark-gray residual left after subtracting sky glow; higher prevents crushing faint dust to pure black.",
        "bg_grid_cols" | "bg_grid_rows" => "More rows/cols catch tighter horizon bends; fewer give a smoother, safer fit on large nebulae.",
        "bg_tolerance" => "Higher keeps more background tiles active; lower rejects tiles near faint dust halos more strictly.",
        "bg_smoothing" => "Higher blends samples into a broad, gentle surface; lower tracks sharper localized streetlamp gradients.",
        // Step 6 Star PSF
        "star_thresh" => "Lower picks up dimmer stars for fitting; raise if background noise speckles are being measured.",
        "star_psf" => "Match approximate half-width of stars — slightly larger tightens puffy seeing stars.",
        "star_strength" => "Higher applies stronger sharpening/tightening; back off if dark rings appear around stars.",
        "star_iters" => "More iterations tighten cores further; 3–6 stays natural while 9+ risks dark halos.",
        "star_elong" => "Pulls slightly oval guiding/tracking stars back toward round circles.",
        "star_reduce" => "Gently shrinks star diameters so dense star fields stop crowding background gas clouds.",
        // Step 7 Color Cal
        "cc_neutral_bg" => "Shifts channel floors so empty dark sky averages to neutral charcoal gray.",
        "cc_white_stars" => "Scales RGB gains so aggregate unsaturated stars average white, revealing true gas hues.",
        "cc_sigma" => "Lower samples dimmer stars when few bright unsaturated stars exist in the field.",
        "cc_sat_ceil" => "Excludes clipped pure-white star cores whose true color ratios are lost.",
        "cc_gain" => "Fine manual nudge after auto calibration (>1 boosts channel, <1 trims tint).",
        // Step 8 Deconvolution
        "dec_luma_only" => "Sharpens only brightness (L) so sharpening never turns color grain into rainbow speckles.",
        "dec_psf" => "Match tiny filament/seeing blur width (0.9–1.5 px works well for most stacks); Auto PSF uses stars measured in Step 6.",
        "dec_beta" => "Lower models wider optical halos (Moffat wings); higher concentrates sharpening tightly.",
        "dec_iters" => "More passes sharpen edges more strongly; keep <=10 on typical DSLR/mirrorless stacks.",
        "dec_reg" => "Higher damps aggressive amplification to keep wispy filaments smooth and artifact-free.",
        "dec_dering" => "Higher protects faint sky shadows from wormy sharpening grain — raise if sky looks crisp/brittle.",
        "dec_amount" => "Blends sharpened result with unsharpened base (0.45–0.70 stays organic).",
        // Step 9 Star Removal
        "rem_preview" => "Switch between Starless clouds, Stars-Only layer, or Original input before Step 9.",
        "rem_engine" => "Built-in wavelet works offline right away; Custom ONNX stores your local .onnx file in OPFS (built-in wavelet engine remains active when no external pass is supplied).",
        "rem_sigma" => "Lower catches fainter stars cleanly; raise if small bright nebula knots are getting erased.",
        "rem_radius" => "Match the brightest star halos you want lifted into the Stars-Only track.",
        "rem_halo" => "Higher widens feathering around bright stars to lift residual soft glow halos.",
        "rem_overlap" => "Wider Hann tile overlap removes tile edges on huge photos (slightly slower when high).",
        // Step 10 Linear Denoise
        "dn_strength" => "Master noise reduction weight; 0.50–0.80 cleans grain while keeping fine dust intact.",
        "dn_luma" => "Controls brightness grain smoothing — keep gentler than Chroma UV to retain sharpness.",
        "dn_chroma" => "Crushes red/green/blue color speckles — push higher (1.0–1.4) on noisy/short shots.",
        "dn_preserve" => "Higher shields brighter nebula ridges from smoothing while empty sky stays clean.",
        "dn_scales" => "5 or 6 wavelet scales reach wide 16–32px color blotches that single-radius filters miss.",
        "dn_shadow" => "Concentrates extra smoothing inside dark dust lanes where read noise stands out.",
        "dn_pollution" => "Hits zones flagged red by Step 5's Pollution Map extra hard so glowing borders stretch cleanly.",
        // Step 11 Stretch GHS
        "ghs_d" => "Stretch Factor D lifts overall midtone brightness out of darkness — raise slowly until faint dust appears.",
        "ghs_b" => "Local Intensity b focuses slope around SP: higher separates faint dust sharply from empty sky.",
        "ghs_sp" => "Symmetry Point SP sets where contrast peaks — drag the yellow line onto your dark sky shoulder.",
        "ghs_hp" => "Highlight Protection (HP) cutoff: lower values (0.65–0.85) compress bright galaxy and nebula cores sooner so they stay detailed; 1.00 disables highlight protection.",
        "ghs_bp" => "Black Point BP deepens shadows; stop BEFORE the left histogram wall clips to zero.",
        "ghs_color" => "Higher preserves native RGB color ratios during stretch instead of washing bright clouds toward pastel white.",
        "ghs_rolloff" => "Gently calms stretch lift and color inside heavily polluted low-SNR corners so rainbow bands don't appear.",
        // Step 12 Post-Stretch Chroma & Sky Luma Cleanup
        "chr_strength" => "Controls overall CIELAB a*/b* color-mottling removal without altering luminance L* sharpness.",
        "chr_luma" => "Gently smooths residual post-stretch brightness grain strictly in dark empty sky while keeping nebula cores untouched.",
        "chr_scales" => "5 or 6 wavelet scales smooth broad post-stretch color clouds across 16–32 pixel blotches.",
        "chr_shadow" => "Higher focuses stronger color smoothing in dark dust shadows where mottling shows most.",
        "chr_pollution" => "Applies extra chroma smoothing where Step 5 detected light pollution or vignetting recovery.",
        "chr_bright" => "Protects saturated bright nebula cores from accidentally dulling down.",
        // Step 13 Local Contrast
        "lc_multiscale" => "Combines broad cloud depth with finer filament contrast for balanced 3D structure.",
        "lc_radius" => "Tile scale in pixels — ~64px pops fine dust lanes; ~160px shapes broad glowing clouds.",
        "lc_limit" => "Caps maximum contrast boost per tile so background grain doesn't turn coarse.",
        "lc_amount" => "Final mix of CLAHE and wavelet filament contrast (0.25–0.45 is a great sweet spot for clean cores).",
        "lc_wavelet" => "Enhances continuous mid-scale nebula filaments via À Trous wavelets while skipping scale-0 pixel noise.",
        "lc_protect_stars" => "Shields small stars automatically using a fast DoG mask when Step 9 Star Removal wasn't run.",
        // Step 14 Star Recomposition
        "rec_mode" => "Screen avoids adding star peaks into bright blown-white blotches; Add keeps strict optical sum.",
        "rec_preview" => "Inspect merged result, Starless track, or Stretched Stars alone.",
        "rec_stretch" => "Arcsinh stretch on stars only — higher reveals fainter background stars cleanly.",
        "rec_sat" => "Lifts warm golden and crisp blue star core colors gently.",
        "rec_size" => "Higher values tighten star wings further so dense star fields stay crisp pinpoints.",
        "rec_opacity" => "Master star presence (0.80–1.00); dial slightly lower to showcase wispy starless nebulae.",
        // Step 15 SCNR Cast Cleanup
        "scnr_channel" => "Green fixes Bayer green haze; Magenta (inverted green SCNR) wipes purple/magenta corners & mottling.",
        "scnr_method" => "Average Neutral gives strong natural cast cleanup; Maximum Neutral is gentler on teal OIII clouds; Minimum Neutral is the most conservative clamp.",
        "scnr_amount" => "Controls how strongly excess green or magenta cast is clamped toward neutral.",
        "scnr_lightness" => "Keeps nebula brightness unchanged when removing an unwanted color channel.",
        "scnr_shadow" => "Restricts SCNR toward dark sky/shadows so genuine red/teal bright nebula cores stay untouched.",
        // Step 16 Vibrance
        "vib_shadows" => "Protects dark background sky so boosting vibrance doesn't light up empty-sky color noise.",
        "vib_vibrance" => "Lifts muted subtle hues first while leaving already saturated colors balanced.",
        "vib_sat" => "Global boost across all colors equally — keep small (+0.00 to +0.10) so reds never oversaturate.",
        "vib_cool" => "Selectively enhances sapphire/teal reflection nebulae and blue spiral arms.",
        "vib_warm" => "Selectively enriches warm golden dust and hydrogen emission tones.",
        "vib_pollution" => "Dials down saturation boost in heavy-LP zones flagged by Step 5 so residual border noise stays gray.",
        // Step 17 Final
        "fin_black" => "Trims faint residual fog up to pure black — keep small (<0.03) unless sky looks washed out.",
        "fin_white" => "Brings highlight ceiling slightly inward if nothing hits pure white.",
        "fin_gamma" => "Adjusts overall midtone brightness (>1 lifts shadows; <1 deepens contrast).",
        "fin_crop" => "Final compositional trim or framing rotation prior to TIFF/PNG/JPEG export.",
        _ => "",
    }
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
            assert!(!guide.aim_for.is_empty());
            assert!(!guide.pixinsight.is_empty());
            assert!(!guide.siril.is_empty());
            assert!(!guide.photoshop_gimp.is_empty());
            assert!(!guide.other_tools.is_empty());
            assert!(!guide.when_to_use.is_empty());
            assert!(!guide.watch_out.is_empty());
        }
    }
}
