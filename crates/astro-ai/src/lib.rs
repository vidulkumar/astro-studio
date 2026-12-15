//! Client-side tiled AI inference foundation (`512x512` Hann-feathered tiling).
//! Full ONNX / Burn-wgpu inference backends plug into `TiledInferenceModel` in Phase 4.

pub mod tiling;

use astro_core::AstroImage;
use thiserror::Error;

pub use tiling::{TileSpec, compute_tiles, hann_window_2d, run_tiled_rgb_transform};

#[derive(Debug, Error)]
pub enum AiError {
    #[error("invalid tile configuration: tile_size={tile_size}, overlap={overlap}")]
    InvalidTileConfig { tile_size: u32, overlap: u32 },

    #[error("inference backend unavailable in current phase: {0}")]
    BackendUnavailable(String),
}

pub type RgbTileResult = Result<(Vec<f32>, Vec<f32>, Vec<f32>), AiError>;

pub trait TiledInferenceModel {
    fn model_name(&self) -> &str;
    fn tile_size(&self) -> u32 {
        512
    }
    fn overlap(&self) -> u32 {
        64
    }
    fn infer_tile_rgb(
        &self,
        tile_r: &[f32],
        tile_g: &[f32],
        tile_b: &[f32],
        width: u32,
        height: u32,
    ) -> RgbTileResult;

    fn process_image(&self, input: &AstroImage) -> Result<AstroImage, AiError> {
        run_tiled_rgb_transform(input, self.tile_size(), self.overlap(), |tr, tg, tb, w, h| {
            self.infer_tile_rgb(tr, tg, tb, w, h)
        })
    }
}
