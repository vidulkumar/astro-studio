//! Core planar image buffers, Bayer debayering, statistics, STF, and 17-step branching DAG algorithms.

pub mod auto_tune;
pub mod background;
pub mod chroma_cleanup;
pub mod color_cal;
pub mod color_space;
pub mod dag;
pub mod debayer;
pub mod deconvolution;
pub mod denoise;
pub mod diagnostics;
pub mod final_adjust;
pub mod ghs;
pub mod guide;
pub mod history;
pub mod image;
pub mod linear_crop;
pub mod local_contrast;
pub mod parallel;
pub mod params;
pub mod pipeline;
pub mod presets;
pub mod sample;
pub mod scnr;
pub mod star_correction;
pub mod star_recompose;
pub mod star_removal;
pub mod stats;
pub mod stf;
pub mod vibrance;

pub use auto_tune::{
    PresetApplyReport, apply_preset_adaptive, auto_tune_all_enabled, auto_tune_step,
    auto_tune_step_with_preset, measure_effective_patch_noise, resync_auto_steps,
    tune_step_from_cached_dag, upstream_ensure_target,
};
pub use background::{
    BackgroundConfig, BackgroundMode, BackgroundResult, BgSample, PollutionMask, SurfaceModel,
    extract_background,
};
pub use chroma_cleanup::{ChromaCleanupConfig, ChromaCleanupResult, apply_chroma_cleanup};
pub use color_cal::{ColorCalConfig, ColorCalResult, calibrate_colors};
pub use dag::{
    DagPipelineCache, DagStepProgress, PipelineParams, StageMetric, StreamingPipelineExport,
    process_pipeline,
};
pub use debayer::{debayer_bilinear, debayer_bilinear_rows, debayer_superpixel_2x2_rows};
pub use deconvolution::{
    DeconvolutionConfig, DeconvolutionResult, IncrementalDeconvolution, deconvolve_rl,
    deconvolve_rl_with_psf,
};
pub use denoise::{
    DenoiseConfig, DenoiseEngine, DenoiseResult, denoise_wavelets, denoise_wavelets_with_mask,
};
pub use diagnostics::{DiagnosticSeverity, ImageDiagnostic, diagnose_image};
pub use final_adjust::{
    CropRotateConfig, CurveChannel, FinalAdjustConfig, SplineCurve, apply_final_adjustment,
    build_combined_curve_lut_rgba,
};
pub use ghs::{
    GhsConfig, apply_ghs, apply_ghs_with_mask, bisect_ghs_stretch_to_target,
    bisect_ghs_stretch_with_noise_cap, ghs_scalar, sample_ghs_curve, suggest_auto_ghs,
    suggest_auto_ghs_with_target,
};
pub use guide::{STEP_GUIDES, StepSoftwareMap, control_hint, step_guide};
pub use history::{EditHistory, HistoryEntry};
pub use image::{AstroImage, BayerPattern, ColorSpace, CoreError, ImageMetadata};
pub use linear_crop::{
    LinearCropConfig, LinearCropResult, apply_linear_crop, detect_black_borders,
};
pub use local_contrast::{
    LocalContrastConfig, LocalContrastResult, apply_local_contrast, apply_local_contrast_masked,
};
pub use pipeline::{Branch, PipelinePhase, PipelineStep};
pub use presets::{
    AutoCurveStyle, PRESETS, PresetId, PresetProfile, PresetRecommendation, ProcessingPreset,
    apply_preset_ghs_profile, build_preset_params, is_likely_pre_stretched, preset_from_slug,
    preset_info, preset_profile, recommend_preset, recommend_preset_with_noise,
};
pub use sample::{SampleTarget, generate_sample_target, generate_synthetic_nebula};
pub use scnr::{ScnrChannel, ScnrConfig, ScnrMethod, ScnrResult, apply_scnr, apply_scnr_pixel};
pub use star_correction::{
    DetectedStar, StarCorrectionConfig, StarCorrectionResult, correct_stars, measure_star_psf,
};
pub use star_recompose::{
    RecomposeBlendMode, RecomposePreview, StarRecomposeConfig, StarRecomposeResult, recompose_stars,
    recompose_stars_matched, unscreen_images,
};
pub use star_removal::{
    IncrementalStarRemoval, StarRemovalConfig, StarRemovalEngine, StarRemovalPreview,
    StarRemovalResult, remove_stars, remove_stars_with_psf,
};
pub use stats::{
    ChannelStats, ImageStats, compute_stats, median_in_place, strided_mad, strided_median,
};
pub use stf::{StfChannelParams, StfConfig, StfParams, apply_stf_cpu, compute_auto_stf, mtf};
pub use vibrance::{
    VibranceConfig, apply_vibrance, apply_vibrance_pixel, apply_vibrance_with_mask,
};
