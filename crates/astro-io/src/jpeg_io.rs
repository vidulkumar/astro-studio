use astro_core::AstroImage;
use jpeg_encoder::{ColorType, Encoder};

use crate::error::IoError;

/// Encodes a normalized `[0, 1]` planar RGB `AstroImage` into a baseline 8-bit JPEG stream.
pub fn encode_jpeg_u8(image: &AstroImage, quality: u8) -> Result<Vec<u8>, IoError> {
    if image.width == 0 || image.height == 0 {
        return Err(IoError::UnsupportedPixelLayout(
            "cannot encode empty image as JPEG".to_owned(),
        ));
    }

    let w_u16 = u16::try_from(image.width).map_err(|_| {
        IoError::UnsupportedPixelLayout(format!("image width {} exceeds JPEG 65535 limit", image.width))
    })?;
    let h_u16 = u16::try_from(image.height).map_err(|_| {
        IoError::UnsupportedPixelLayout(format!("image height {} exceeds JPEG 65535 limit", image.height))
    })?;

    let mut rgb = Vec::with_capacity(image.pixel_count() * 3);
    for i in 0..image.pixel_count() {
        rgb.push((image.r[i].clamp(0.0, 1.0) * 255.0).round() as u8);
        rgb.push((image.g[i].clamp(0.0, 1.0) * 255.0).round() as u8);
        rgb.push((image.b[i].clamp(0.0, 1.0) * 255.0).round() as u8);
    }

    let mut out = Vec::new();
    let encoder = Encoder::new(&mut out, quality.clamp(1, 100));
    encoder
        .encode(&rgb, w_u16, h_u16, ColorType::Rgb)
        .map_err(|e| IoError::JpegEncode(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use astro_core::{ColorSpace, ImageMetadata};

    #[test]
    fn jpeg_encode_produces_valid_jfif_markers() {
        let img = AstroImage::from_planes(
            32,
            24,
            vec![0.4; 768],
            vec![0.25; 768],
            vec![0.7; 768],
            ColorSpace::NonLinear,
            ImageMetadata::default(),
        )
        .unwrap();
        let bytes = encode_jpeg_u8(&img, 95).unwrap();
        assert!(bytes.len() > 200);
        assert_eq!(&bytes[0..2], &[0xFF, 0xD8]);
        assert_eq!(&bytes[bytes.len() - 2..], &[0xFF, 0xD9]);
    }
}
