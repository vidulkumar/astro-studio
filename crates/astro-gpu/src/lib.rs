//! Real-time `wgpu` viewport renderer and Step 3 Auto-Stretch (STF) display shader.

pub mod viewport;

pub use viewport::{
    AstroGpuResources, AstroViewportCallback, DisplayUniforms, PendingGpuImage, ViewportState,
    init_gpu_resources,
};
