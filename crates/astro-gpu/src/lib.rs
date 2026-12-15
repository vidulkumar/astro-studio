//! Real-time `wgpu` viewport renderer, Step 3 STF, Split-Screen Wipe, Channel Isolation, and Live Finishing.

pub mod types;
pub mod viewport;

pub use types::{
    ChannelViewMode, CompareOverlayConfig, DisplayUniforms, LiveFinishingConfig, PendingCurveLut,
    PendingGpuImage, ViewportState,
};
pub use viewport::{AstroGpuResources, AstroViewportCallback, init_gpu_resources};
