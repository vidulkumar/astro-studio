use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid image dimensions {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },

    #[error("channel buffer length mismatch: expected {expected}, got {actual}")]
    ChannelLengthMismatch { expected: usize, actual: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorSpace {
    Linear,
    NonLinear,
}

impl ColorSpace {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::NonLinear => "Non-Linear",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BayerPattern {
    #[default]
    None,
    Rggb,
    Bggr,
    Grbg,
    Gbrg,
}

impl BayerPattern {
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::Rggb,
        Self::Bggr,
        Self::Grbg,
        Self::Gbrg,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None (RGB / Mono)",
            Self::Rggb => "RGGB",
            Self::Bggr => "BGGR",
            Self::Grbg => "GRBG",
            Self::Gbrg => "GBRG",
        }
    }

    pub fn from_fits_keyword(raw: &str) -> Self {
        match raw.trim().trim_matches('\'').trim().to_ascii_uppercase().as_str() {
            "RGGB" => Self::Rggb,
            "BGGR" => Self::Bggr,
            "GRBG" => Self::Grbg,
            "GBRG" => Self::Gbrg,
            _ => Self::None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImageMetadata {
    pub name: String,
    pub bit_depth_label: String,
    pub bayer: BayerPattern,
    pub fits_headers: Vec<(String, String)>,
    pub is_mono_source: bool,
}

/// Planar normalized `[0.0, 1.0]` RGB floating-point image buffer.
#[derive(Debug, Clone)]
pub struct AstroImage {
    pub width: u32,
    pub height: u32,
    pub r: Vec<f32>,
    pub g: Vec<f32>,
    pub b: Vec<f32>,
    pub color_space: ColorSpace,
    pub metadata: ImageMetadata,
}

impl AstroImage {
    pub fn new_zeros(width: u32, height: u32, color_space: ColorSpace) -> Result<Self, CoreError> {
        let len = checked_pixel_count(width, height)?;
        Ok(Self {
            width,
            height,
            r: vec![0.0; len],
            g: vec![0.0; len],
            b: vec![0.0; len],
            color_space,
            metadata: ImageMetadata::default(),
        })
    }

    pub fn from_planes(
        width: u32,
        height: u32,
        r: Vec<f32>,
        g: Vec<f32>,
        b: Vec<f32>,
        color_space: ColorSpace,
        metadata: ImageMetadata,
    ) -> Result<Self, CoreError> {
        let expected = checked_pixel_count(width, height)?;
        for actual in [r.len(), g.len(), b.len()] {
            if actual != expected {
                return Err(CoreError::ChannelLengthMismatch { expected, actual });
            }
        }
        Ok(Self {
            width,
            height,
            r,
            g,
            b,
            color_space,
            metadata,
        })
    }

    pub fn from_mono(
        width: u32,
        height: u32,
        mono: Vec<f32>,
        color_space: ColorSpace,
        mut metadata: ImageMetadata,
    ) -> Result<Self, CoreError> {
        let expected = checked_pixel_count(width, height)?;
        if mono.len() != expected {
            return Err(CoreError::ChannelLengthMismatch {
                expected,
                actual: mono.len(),
            });
        }
        metadata.is_mono_source = true;
        let g = mono.clone();
        let b = mono.clone();
        Ok(Self {
            width,
            height,
            r: mono,
            g,
            b,
            color_space,
            metadata,
        })
    }

    pub fn pixel_count(&self) -> usize {
        self.width as usize * self.height as usize
    }

    /// Total planar `f32` memory footprint across R, G, and B vectors in bytes.
    pub fn memory_bytes(&self) -> usize {
        (self.r.len() + self.g.len() + self.b.len()) * size_of::<f32>()
    }

    pub fn sample_pixel(&self, x: u32, y: u32) -> Option<[f32; 3]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let idx = y as usize * self.width as usize + x as usize;
        Some([self.r[idx], self.g[idx], self.b[idx]])
    }

    /// Packs planar RGB into interleaved RGBA `f32` (`alpha = 1.0`) for `Rgba32Float` GPU upload.
    pub fn to_rgba32f_interleaved(&self) -> Vec<f32> {
        let n = self.pixel_count();
        let mut out = vec![1.0_f32; n * 4];
        let (chunks, _) = out.as_chunks_mut::<4>();
        for (idx, chunk) in chunks.iter_mut().enumerate() {
            chunk[0] = self.r[idx];
            chunk[1] = self.g[idx];
            chunk[2] = self.b[idx];
        }
        out
    }

    /// Target proxy `(width, height)` with long edge capped at `max_long_edge` (never upscales).
    pub fn proxy_dimensions(width: u32, height: u32, max_long_edge: u32) -> (u32, u32) {
        let max_dim = width.max(height);
        if max_long_edge == 0 || max_dim <= max_long_edge || width == 0 || height == 0 {
            return (width, height);
        }
        let scale = max_long_edge as f64 / max_dim as f64;
        let dst_w = ((width as f64 * scale).round() as u32).max(1);
        let dst_h = ((height as f64 * scale).round() as u32).max(1);
        (dst_w, dst_h)
    }

    /// Box-averages rows `dy_start..dy_end` into pre-allocated planar proxy slices.
    #[allow(clippy::too_many_arguments)]
    pub fn downscale_proxy_rows(
        &self,
        dst_w: u32,
        dst_h: u32,
        dy_start: u32,
        dy_end: u32,
        dst_r: &mut [f32],
        dst_g: &mut [f32],
        dst_b: &mut [f32],
    ) {
        let y0_out = dy_start.min(dst_h) as usize;
        let y1_out = dy_end.min(dst_h).max(dy_start.min(dst_h)) as usize;
        let dw = dst_w as usize;
        let dh = dst_h as usize;
        let expected = (y1_out - y0_out) * dw;
        if dw == 0 || dh == 0 || expected == 0 {
            return;
        }
        debug_assert_eq!(dst_r.len(), expected);
        debug_assert_eq!(dst_g.len(), expected);
        debug_assert_eq!(dst_b.len(), expected);

        if dst_w == self.width && dst_h == self.height {
            let src_start = y0_out * dw;
            let src_end = y1_out * dw;
            dst_r.copy_from_slice(&self.r[src_start..src_end]);
            dst_g.copy_from_slice(&self.g[src_start..src_end]);
            dst_b.copy_from_slice(&self.b[src_start..src_end]);
            return;
        }

        let src_w = self.width as usize;
        let src_h = self.height as usize;

        for (rel_dy, dy) in (y0_out..y1_out).enumerate() {
            let y0 = (dy * src_h) / dh;
            let y1 = (((dy + 1) * src_h).div_ceil(dh)).min(src_h).max(y0 + 1);
            let row_out = rel_dy * dw;
            for dx in 0..dw {
                let x0 = (dx * src_w) / dw;
                let x1 = (((dx + 1) * src_w).div_ceil(dw)).min(src_w).max(x0 + 1);

                let mut sum_r = 0.0_f64;
                let mut sum_g = 0.0_f64;
                let mut sum_b = 0.0_f64;
                let count = ((y1 - y0) * (x1 - x0)) as f64;

                for sy in y0..y1 {
                    let row = sy * src_w;
                    for sx in x0..x1 {
                        let i = row + sx;
                        sum_r += self.r[i] as f64;
                        sum_g += self.g[i] as f64;
                        sum_b += self.b[i] as f64;
                    }
                }

                let out_idx = row_out + dx;
                dst_r[out_idx] = (sum_r / count) as f32;
                dst_g[out_idx] = (sum_g / count) as f32;
                dst_b[out_idx] = (sum_b / count) as f32;
            }
        }
    }

    /// Box-averages the image so its long edge is at most `max_long_edge` pixels.
    /// Preserves linear photometry and aspect ratio for interactive GPU preview.
    pub fn downscale_proxy(&self, max_long_edge: u32) -> Self {
        let (dst_w, dst_h) = Self::proxy_dimensions(self.width, self.height, max_long_edge);
        if (dst_w, dst_h) == (self.width, self.height) || self.width == 0 || self.height == 0 {
            return self.clone();
        }

        let dst_len = dst_w as usize * dst_h as usize;
        let mut dst_r = vec![0.0_f32; dst_len];
        let mut dst_g = vec![0.0_f32; dst_len];
        let mut dst_b = vec![0.0_f32; dst_len];

        self.downscale_proxy_rows(dst_w, dst_h, 0, dst_h, &mut dst_r, &mut dst_g, &mut dst_b);

        Self {
            width: dst_w,
            height: dst_h,
            r: dst_r,
            g: dst_g,
            b: dst_b,
            color_space: self.color_space,
            metadata: self.metadata.clone(),
        }
    }
}

pub(crate) fn checked_pixel_count(width: u32, height: u32) -> Result<usize, CoreError> {
    if width == 0 || height == 0 {
        return Err(CoreError::InvalidDimensions { width, height });
    }
    (width as usize)
        .checked_mul(height as usize)
        .ok_or(CoreError::InvalidDimensions { width, height })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planar_allocation_and_memory_size() {
        let img = AstroImage::new_zeros(100, 50, ColorSpace::Linear).unwrap();
        assert_eq!(img.pixel_count(), 5000);
        assert_eq!(img.memory_bytes(), 5000 * 3 * 4);
    }

    #[test]
    fn proxy_downscale_preserves_flux_and_aspect() {
        let mut img = AstroImage::new_zeros(400, 200, ColorSpace::Linear).unwrap();
        img.r.fill(0.25);
        img.g.fill(0.5);
        img.b.fill(0.75);

        let proxy = img.downscale_proxy(100);
        assert_eq!(proxy.width, 100);
        assert_eq!(proxy.height, 50);
        let p = proxy.sample_pixel(50, 25).unwrap();
        assert!((p[0] - 0.25).abs() < 1e-6);
        assert!((p[1] - 0.50).abs() < 1e-6);
        assert!((p[2] - 0.75).abs() < 1e-6);
    }

    #[test]
    fn proxy_no_upscale_when_smaller() {
        let img = AstroImage::new_zeros(320, 240, ColorSpace::Linear).unwrap();
        let proxy = img.downscale_proxy(2048);
        assert_eq!(proxy.width, 320);
        assert_eq!(proxy.height, 240);
    }

    #[test]
    fn proxy_rows_chunked_matches_full_downscale() {
        let mut img = AstroImage::new_zeros(123, 87, ColorSpace::Linear).unwrap();
        for y in 0..87_u32 {
            for x in 0..123_u32 {
                let idx = (y * 123 + x) as usize;
                img.r[idx] = (x as f32 / 123.0) * 0.8;
                img.g[idx] = (y as f32 / 87.0) * 0.6;
                img.b[idx] = ((x + y) as f32 / 210.0) * 0.9;
            }
        }
        let full = img.downscale_proxy(50);
        let (dw, dh) = AstroImage::proxy_dimensions(img.width, img.height, 50);
        assert_eq!((dw, dh), (full.width, full.height));
        let len = dw as usize * dh as usize;
        let (mut r, mut g, mut b) = (vec![0.0; len], vec![0.0; len], vec![0.0; len]);
        for (y0, y1) in [(0, 11), (11, 24), (24, dh)] {
            let s = y0 as usize * dw as usize;
            let e = y1 as usize * dw as usize;
            img.downscale_proxy_rows(dw, dh, y0, y1, &mut r[s..e], &mut g[s..e], &mut b[s..e]);
        }
        assert_eq!(r, full.r);
        assert_eq!(g, full.g);
        assert_eq!(b, full.b);
    }
}
