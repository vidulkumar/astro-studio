//! Real-time `wgpu` viewport renderer, Step 3 STF, Split-Screen Wipe, Channel Isolation, and Clipping overlay.

pub mod viewport;

pub use viewport::{
    AstroGpuResources, AstroViewportCallback, ChannelViewMode, CompareOverlayConfig,
    DisplayUniforms, PendingGpuImage, ViewportState, init_gpu_resources,
};
