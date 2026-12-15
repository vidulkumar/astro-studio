//! Client-side tiled AI inference and Phase 4 Hann-windowed model trait.

pub mod tiling;

use astro_core::{AstroImage, ColorSpace, ImageMetadata, StarRemovalConfig, remove_stars};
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

/// Pure-Rust tiled starless model conforming to `TiledInferenceModel` for desktop, Linux, and WASM.
#[derive(Default)]
pub struct WaveletStarlessModel {
    pub config: StarRemovalConfig,
}

impl TiledInferenceModel for WaveletStarlessModel {
    fn model_name(&self) -> &str {
        "WaveletStarless-512"
    }

    fn overlap(&self) -> u32 {
        self.config.tile_overlap.clamp(16, 128)
    }

    fn infer_tile_rgb(
        &self,
        tile_r: &[f32],
        tile_g: &[f32],
        tile_b: &[f32],
        width: u32,
        height: u32,
    ) -> RgbTileResult {
        let tile = AstroImage::from_planes(
            width,
            height,
            tile_r.to_vec(),
            tile_g.to_vec(),
            tile_b.to_vec(),
            ColorSpace::Linear,
            ImageMetadata::default(),
        )
        .map_err(|_| AiError::InvalidTileConfig {
            tile_size: width,
            overlap: 0,
        })?;
        let res = remove_stars(&tile, &self.config);
        Ok((res.starless.r, res.starless.g, res.starless.b))
    }
}
