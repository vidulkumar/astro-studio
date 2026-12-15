//! Core planar image buffers, Bayer debayering, statistics, STF math, and 15-step pipeline types.

pub mod debayer;
pub mod image;
pub mod pipeline;
pub mod sample;
pub mod stats;
pub mod stf;

pub use debayer::debayer_bilinear;
pub use image::{AstroImage, BayerPattern, ColorSpace, CoreError, ImageMetadata};
pub use pipeline::{Branch, PipelinePhase, PipelineStep};
pub use sample::generate_synthetic_nebula;
pub use stats::{ChannelStats, ImageStats, compute_stats};
pub use stf::{StfChannelParams, StfConfig, StfParams, apply_stf_cpu, compute_auto_stf, mtf};
