use astro_core::{AstroImage, ColorSpace, ImageMetadata};
use jpeg_encoder::{ColorType, Encoder};
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace as ZuneColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::check_pixel_limit;
use crate::error::IoError;

/// Decodes an 8-bit sRGB JPEG directly as normalized `[0, 1]` `ColorSpace::NonLinear` so
/// pre-stretched photos retain their exact sRGB tone curve (matching PNG and WebP).
pub fn decode_jpeg(bytes: &[u8], filename: &str) -> Result<AstroImage, IoError> {
    decode_jpeg_with_limit(bytes, filename, None)
}

/// Variant of `decode_jpeg` enforcing an optional pixel ceiling before allocating buffers.
pub fn decode_jpeg_with_limit(
    bytes: &[u8],
    filename: &str,
    max_pixels: Option<usize>,
) -> Result<AstroImage, IoError> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ZuneColorSpace::RGB);
    let mut header_dec = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    header_dec
        .decode_headers()
        .map_err(|e| IoError::JpegDecode(format!("{e:?}")))?;
    let header_info = header_dec
        .info()
        .ok_or_else(|| IoError::JpegDecode("missing JPEG frame header".to_owned()))?;
    let _ = check_pixel_limit(
        u32::from(header_info.width),
        u32::from(header_info.height),
        max_pixels,
        "JPEG",
    )?;

    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let rgb = decoder
        .decode()
        .map_err(|e| IoError::JpegDecode(format!("{e:?}")))?;
    let info = decoder
        .info()
        .ok_or_else(|| IoError::JpegDecode("missing JPEG frame header".to_owned()))?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));

    let n = width as usize * height as usize;
    let channels = (rgb.len() / n.max(1)).max(1);
    let (mut r, mut g, mut b) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
    match channels {
        1 => {
            for &v in rgb.iter().take(n) {
                let norm = f32::from(v) / 255.0;
                r.push(norm);
                g.push(norm);
                b.push(norm);
            }
        }
        3 => {
            for px in rgb.as_chunks::<3>().0.iter().take(n) {
                r.push(f32::from(px[0]) / 255.0);
                g.push(f32::from(px[1]) / 255.0);
                b.push(f32::from(px[2]) / 255.0);
            }
        }
        4 => {
            for px in rgb.as_chunks::<4>().0.iter().take(n) {
                r.push(f32::from(px[0]) / 255.0);
                g.push(f32::from(px[1]) / 255.0);
                b.push(f32::from(px[2]) / 255.0);
            }
        }
        other => {
            return Err(IoError::UnsupportedPixelLayout(format!(
                "unsupported JPEG channel count: {other}"
            )));
        }
    }
    let metadata = ImageMetadata {
        name: filename.to_owned(),
        bit_depth_label: "8-bit JPEG (sRGB)".to_owned(),
        is_mono_source: channels == 1,
        ..Default::default()
    };
    Ok(AstroImage::from_planes(width, height, r, g, b, ColorSpace::NonLinear, metadata)?)
}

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

    #[test]
    fn jpeg_decode_roundtrips_as_nonlinear_srgb() {
        let img = AstroImage::from_planes(
            32,
            24,
            vec![0.5; 768],
            vec![0.5; 768],
            vec![0.5; 768],
            ColorSpace::NonLinear,
            ImageMetadata::default(),
        )
        .unwrap();
        let bytes = encode_jpeg_u8(&img, 95).unwrap();
        let decoded = decode_jpeg(&bytes, "phone.jpg").unwrap();
        assert_eq!((decoded.width, decoded.height), (32, 24));
        assert_eq!(decoded.color_space, ColorSpace::NonLinear);
        let g = decoded.g[100];
        assert!((g - 0.5).abs() < 0.02, "sRGB mid-grey was {g}");
    }

    #[test]
    fn grayscale_jpeg_decodes_cleanly() {
        let mut out = Vec::new();
        let gray = vec![128_u8; 24 * 16];
        let encoder = Encoder::new(&mut out, 90);
        encoder.encode(&gray, 24, 16, ColorType::Luma).unwrap();
        let decoded = decode_jpeg(&out, "mono.jpg").unwrap();
        assert_eq!((decoded.width, decoded.height), (24, 16));
        assert!((decoded.r[100] - decoded.b[100]).abs() < 1e-4);
    }
}
