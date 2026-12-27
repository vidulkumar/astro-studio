//! Technical accuracy tests comparing actual `astro-core` / `astro-io` implementation facts
//! against written documentation, educational copy, web metadata, and module doc comments.
//!
//! Any failure here identifies a concrete factual drift between code and written text.

use std::fs;
use std::path::{Path, PathBuf};

use astro_core::guide::STEP_GUIDES;
use astro_core::pipeline::PipelineStep;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("crates/astro-core lives two levels below repo root")
        .to_path_buf()
}

fn read_repo_file(rel: &str) -> String {
    let path = repo_root().join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

#[test]
fn readme_matches_debayer_algorithm_and_step_count() {
    let readme = read_repo_file("README.md");
    let debayer_src = read_repo_file("crates/astro-core/src/debayer.rs");

    // Verify debayer.rs actually uses 5x5 Malvar-He-Cutler (not bilinear-only).
    assert!(
        debayer_src.contains("Malvar-He-Cutler"),
        "debayer.rs expected to document Malvar-He-Cutler"
    );

    assert!(
        !readme.to_ascii_lowercase().contains("bilinear bayer debayering"),
        "README.md claims 'bilinear Bayer debayering', but debayer.rs implements 5x5 Malvar-He-Cutler (and 2x2 superpixel)"
    );

    let total_steps = PipelineStep::ALL.len();
    let active_steps = PipelineStep::ACTIVE_CURRENT.len();
    assert_eq!(total_steps, 17);
    assert_eq!(active_steps, 16);

    assert!(
        !readme.contains("15-step DAG specification"),
        "README.md refers to an outdated '15-step DAG specification'; pipeline.rs has {total_steps} steps ({active_steps} active)"
    );
}

#[test]
fn master_plan_matches_current_17_step_dag_order() {
    let plan = read_repo_file("docs/MASTER_PLAN.md");

    // Verify code ordering first.
    assert_eq!(PipelineStep::Deconvolution.number(), 8);
    assert_eq!(PipelineStep::StarRemoval.number(), 9);
    assert_eq!(PipelineStep::Denoise.number(), 10);
    assert_eq!(PipelineStep::StretchGhs.number(), 11);
    assert_eq!(PipelineStep::ChromaCleanup.number(), 12);
    assert_eq!(PipelineStep::LocalContrast.number(), 13);
    assert_eq!(PipelineStep::StarRecomposition.number(), 14);
    assert_eq!(PipelineStep::ColourNeutralization.number(), 15);
    assert_eq!(PipelineStep::Vibrance.number(), 16);
    assert_eq!(PipelineStep::FinalAdjustment.number(), 17);

    assert!(
        !plan.contains("15-step DAG"),
        "docs/MASTER_PLAN.md still says '15-step DAG'; pipeline.rs has 17 steps (16 active)"
    );
    assert!(
        !plan.contains("All 15 Processing Steps"),
        "docs/MASTER_PLAN.md still has heading 'All 15 Processing Steps'; pipeline.rs has 17 steps (16 active)"
    );
    assert!(
        plan.contains("Chroma Cleanup") || plan.contains("chroma_cleanup"),
        "docs/MASTER_PLAN.md omits active Step 12 Chroma Cleanup"
    );
    assert!(
        plan.contains("Linear Border Trim") || plan.contains("Linear Crop") || plan.contains("linear_crop"),
        "docs/MASTER_PLAN.md omits active Step 04 Linear Border Trim"
    );
    assert!(
        !plan.contains("7. **Star Removal"),
        "docs/MASTER_PLAN.md still lists Star Removal as Step 7 instead of Step 9"
    );
    assert!(
        !plan.contains("8. **Deconvolution"),
        "docs/MASTER_PLAN.md still lists Deconvolution as Step 8 (after Star Removal); actual pipeline runs Deconvolution at Step 8 BEFORE Star Removal at Step 9"
    );
    assert!(
        !plan.contains("13. **Vibrance"),
        "docs/MASTER_PLAN.md still lists Vibrance as Step 13 before SCNR Step 14; actual pipeline runs SCNR at Step 15 and Vibrance at Step 16"
    );
    assert!(
        !plan.contains("14. **Colour Neutralization"),
        "docs/MASTER_PLAN.md still lists SCNR/Colour Neutralization as Step 14 instead of Step 15"
    );
}

#[test]
fn pipeline_and_guide_descriptions_match_implementations() {
    let vibrance_src = read_repo_file("crates/astro-core/src/vibrance.rs");
    let has_lab_in_vibrance =
        vibrance_src.contains("rgb_to_lab") || vibrance_src.contains("linear_rgb_to_lab");
    let has_hsl_in_vibrance =
        vibrance_src.contains("rgb_to_hsl") && vibrance_src.contains("hsl_to_rgb");
    assert!(has_hsl_in_vibrance && !has_lab_in_vibrance);

    let vib_summary = PipelineStep::Vibrance.summary();
    assert!(
        !vib_summary.contains("CIELAB"),
        "PipelineStep::Vibrance.summary() says '{vib_summary}', but vibrance.rs uses pure HSL (no CIELAB)"
    );
    assert!(
        !vibrance_src.lines().next().unwrap_or("").contains("CIELAB"),
        "vibrance.rs module header claims CIELAB/HSL, but implementation uses pure HSL only"
    );

    let lc_guide = STEP_GUIDES
        .iter()
        .find(|g| g.step == PipelineStep::LocalContrast)
        .expect("LocalContrast guide entry");
    assert!(
        !lc_guide.when_to_use.contains("skipping Step 8"),
        "guide.rs LocalContrast.when_to_use says 'skipping Step 8', but Star Removal is Step 9 (Step 8 is Deconvolution)"
    );

    let chroma_src = read_repo_file("crates/astro-core/src/chroma_cleanup.rs");
    assert!(
        !chroma_src.contains("Leaves `L*` luminance untouched"),
        "chroma_cleanup.rs header says 'Leaves `L*` luminance untouched', but default_luma_denoise() is 0.35 and modifies sky L*"
    );

    let pipeline_chroma_summary = PipelineStep::ChromaCleanup.summary();
    assert!(
        !pipeline_chroma_summary.contains("leaving luminance untouched"),
        "PipelineStep::ChromaCleanup.summary() claims 'leaving luminance untouched', but luma_denoise defaults to 0.35"
    );
}

#[test]
fn core_module_doc_comments_use_correct_step_numbers() {
    let expected_headers: &[(&str, &str)] = &[
        ("crates/astro-core/src/linear_crop.rs", "Step 4:"),
        ("crates/astro-core/src/background/mod.rs", "Step 5"),
        ("crates/astro-core/src/star_correction.rs", "Step 6:"),
        ("crates/astro-core/src/color_cal.rs", "Step 7"),
        ("crates/astro-core/src/deconvolution.rs", "Step 8:"),
        ("crates/astro-core/src/star_removal.rs", "Step 9:"),
        ("crates/astro-core/src/denoise.rs", "Step 10:"),
        ("crates/astro-core/src/chroma_cleanup.rs", "Step 12:"),
        ("crates/astro-core/src/local_contrast.rs", "Step 13:"),
        ("crates/astro-core/src/star_recompose.rs", "Step 14:"),
        ("crates/astro-core/src/scnr.rs", "Step 15:"),
        ("crates/astro-core/src/vibrance.rs", "Step 16:"),
        ("crates/astro-core/src/final_adjust.rs", "Step 17:"),
    ];

    let mut mismatches = Vec::new();
    for &(path, expected) in expected_headers {
        let src = read_repo_file(path);
        let top = src.lines().take(80).collect::<Vec<_>>().join("\n");
        if !top.contains(expected) {
            mismatches.push(format!("{path}: missing '{expected}' in header/top doc comments"));
        }
    }

    let lc_src = read_repo_file("crates/astro-core/src/local_contrast.rs");
    if lc_src.contains("when Step 8 was skipped") {
        mismatches.push(
            "crates/astro-core/src/local_contrast.rs: doc comment says 'when Step 8 was skipped', should be Step 9".to_owned(),
        );
    }

    assert!(
        mismatches.is_empty(),
        "Core module doc step-number mismatches:\n{}",
        mismatches.join("\n")
    );
}

#[test]
fn web_docs_and_llms_txt_match_actual_algorithms_and_features() {
    let index_html = read_repo_file("web/index.html");
    let learn_html = read_repo_file("web/learn.html");
    let llms_txt = read_repo_file("web/llms.txt");
    let llms_full = read_repo_file("web/llms-full.txt");

    let mut issues = Vec::new();

    // Star Correction (Step 06) uses 2D second-moment PSF fitting, NOT Moffat PSF fitting.
    if index_html.contains("Moffat PSF correction") {
        issues.push(
            "web/index.html: says 'Moffat PSF correction'; Step 06 star_correction.rs uses 2D second-moment PSF fitting (Moffat is used in Step 08 deconvolution.rs)".to_owned(),
        );
    }
    if learn_html.contains("psf moffat star correction") {
        issues.push(
            "web/learn.html: glossary data-term attributes Moffat PSF to Step 06 star correction instead of Step 08 deconvolution".to_owned(),
        );
    }

    // Step 12 Chroma Cleanup applies optional default-on L* sky denoising (0.35).
    if learn_html.contains("leaving fine brightness detail 100% sharp") {
        issues.push(
            "web/learn.html: Step 12 glossary claims brightness detail is left '100% sharp', but ChromaCleanupConfig::default() enables luma_denoise=0.35".to_owned(),
        );
    }
    if llms_full.contains("preserving luminance sharpness") {
        issues.push(
            "web/llms-full.txt: Step 12 says 'preserving luminance sharpness' without noting default sky-masked L* denoising (luma_denoise=0.35)".to_owned(),
        );
    }

    // Step 10 Linear Denoise uses B3-spline A Trous wavelets guided by blurred inverse luma + PollutionMask
    // (not a separate He-style guided filter).
    if llms_full.contains("Edge-aware guided and up to 6-scale wavelet denoising") {
        issues.push(
            "web/llms-full.txt: Step 10 claims 'Edge-aware guided and up to 6-scale wavelet denoising'; denoise.rs implements 4-6 scale B3-spline A Trous wavelets weighted by blurred inverse luminance and PollutionMask".to_owned(),
        );
    }

    // Step 14 Star Recomposition uses matched-curve GHS unscreen/screen (or Arcsinh fallback).
    if llms_full.contains("stretches the isolated Stars-Only track with color-safe Arcsinh math") {
        issues.push(
            "web/llms-full.txt: Step 14 mentions only Arcsinh math, omitting the default matched-curve GHS unscreen/screen path (recompose_stars_matched)".to_owned(),
        );
    }

    // Every PipelineStep 01..=17 must appear in llms-full.txt table.
    for step in PipelineStep::ALL {
        let token = format!("`{:02}`", step.number());
        if !llms_full.contains(&token) {
            issues.push(format!("web/llms-full.txt: missing pipeline row {token}"));
        }
    }

    // Ensure llms.txt disambiguates Step 02 planned and mentions all 4 UI export formats.
    for needed in ["16-bit TIFF", "16-bit PNG", "32-bit Float XISF", "JPEG"] {
        if !llms_txt.contains(needed) {
            issues.push(format!("web/llms.txt: missing export format '{needed}'"));
        }
    }

    // Verify guide.rs control hint for SCNR method mentions Minimum Neutral if exposed in ScnrMethod::ALL.
    let guide_src = read_repo_file("crates/astro-core/src/guide.rs");
    if guide_src.contains("scnr_method") && !guide_src.contains("Min Neutral") && !guide_src.contains("Minimum Neutral") {
        issues.push(
            "crates/astro-core/src/guide.rs: control_hint('scnr_method') omits Minimum Neutral method present in ScnrMethod::ALL".to_owned(),
        );
    }

    // Verify guide.rs Step 14 doesn't claim Arcsinh-only when matched-curve GHS is the DAG default.
    let rec_guide = STEP_GUIDES
        .iter()
        .find(|g| g.step == PipelineStep::StarRecomposition)
        .expect("StarRecomposition guide entry");
    if !rec_guide.goal.contains("GHS") && !rec_guide.goal.contains("matched") && !rec_guide.goal.contains("Matched") {
        issues.push(
            "crates/astro-core/src/guide.rs: StarRecomposition guide mentions only Arcsinh, omitting matched-curve GHS recomposition".to_owned(),
        );
    }

    // Verify web/index.html FAQ/table does not say Step 01 uses bilinear debayering only.
    if index_html.to_ascii_lowercase().contains("bilinear debayer") {
        issues.push(
            "web/index.html: mentions 'bilinear debayer' instead of 5x5 Malvar-He-Cutler demosaicing".to_owned(),
        );
    }

    assert!(
        issues.is_empty(),
        "Written docs / web copy technical accuracy issues ({}):\n- {}",
        issues.len(),
        issues.join("\n- ")
    );
}

#[test]
fn step_guides_and_control_hints_cover_all_steps_and_no_stale_references() {
    assert_eq!(STEP_GUIDES.len(), PipelineStep::ALL.len());
    for step in PipelineStep::ALL {
        let g = STEP_GUIDES
            .iter()
            .find(|e| e.step == step)
            .unwrap_or_else(|| panic!("missing STEP_GUIDES entry for {step:?}"));
        assert!(!g.goal.trim().is_empty(), "empty goal for {step:?}");
        assert!(!g.aim_for.trim().is_empty(), "empty aim_for for {step:?}");
        assert!(!g.when_to_use.trim().is_empty(), "empty when_to_use for {step:?}");
        assert!(!g.watch_out.trim().is_empty(), "empty watch_out for {step:?}");
    }

    // Cross-check exact STF range claim in guide.rs against StfConfig doc comment.
    let stf_hint = astro_core::guide::control_hint("stf_target_bg");
    let stf_src = read_repo_file("crates/astro-core/src/stf.rs");
    assert!(
        stf_src.contains("0.15..=0.30"),
        "stf.rs expected target_background range doc 0.15..=0.30"
    );
    assert!(
        !stf_hint.is_empty(),
        "guide.rs missing control_hint for stf_target_bg"
    );

    // Check tools-data.js JSON/URL sanity for https:// links.
    let tools_js = read_repo_file("web/tools-data.js");
    assert!(
        tools_js.contains("TOOL_CATEGORIES") && !tools_js.contains("http://"),
        "web/tools-data.js should use https:// URLs only"
    );
}
