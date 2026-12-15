//! Core planar image buffers, Bayer debayering, statistics, STF, Phase 2 DAG algorithms, and 15-step pipeline types.

pub mod background;
pub mod color_cal;
pub mod dag;
pub mod debayer;
pub mod ghs;
pub mod image;
pub mod pipeline;
pub mod sample;
pub mod stats;
pub mod stf;

pub use background::{
    BackgroundConfig, BackgroundMode, BackgroundResult, BgSample, SurfaceModel, extract_background,
};
pub use color_cal::{ColorCalConfig, ColorCalResult, calibrate_colors};
pub use dag::{DagPipelineCache, PipelineParams, StageMetric};
pub use debayer::debayer_bilinear;
pub use ghs::{GhsConfig, apply_ghs, ghs_scalar, sample_ghs_curve, suggest_auto_ghs};
pub use image::{AstroImage, BayerPattern, ColorSpace, CoreError, ImageMetadata};
pub use pipeline::{Branch, PipelinePhase, PipelineStep};
pub use sample::{SampleTarget, generate_sample_target, generate_synthetic_nebula};
pub use stats::{ChannelStats, ImageStats, compute_stats};
pub use stf::{StfChannelParams, StfConfig, StfParams, apply_stf_cpu, compute_auto_stf, mtf};
