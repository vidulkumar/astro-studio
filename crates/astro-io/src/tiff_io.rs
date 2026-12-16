use std::io::Cursor;

use astro_core::{AstroImage, ColorSpace, ImageMetadata};
use tiff::ColorType as TiffColorType;
use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::encoder::{TiffEncoder, colortype};

use crate::check_pixel_limit;
use crate::error::IoError;

fn decoding_result_to_f32(res: DecodingResult) -> Result<(Vec<f32>, &'static str), IoError> {
    match res {
        DecodingResult::U8(v) => Ok((
            v.into_iter().map(|x| x as f32 / 255.0).collect(),
            "8-bit TIFF",
        )),
        DecodingResult::U16(v) => Ok((
            v.into_iter().map(|x| x as f32 / 65535.0).collect(),
            "16-bit TIFF",
        )),
        DecodingResult::U32(v) => Ok((
            v.into_iter()
                .map(|x| (x as f64 / u32::MAX as f64) as f32)
                .collect(),
            "32-bit Int TIFF",
        )),
        DecodingResult::I16(v) => Ok((
            v.into_iter()
                .map(|x| ((x as f32 + 32768.0) / 65535.0).clamp(0.0, 1.0))
                .collect(),
            "16-bit Signed TIFF",
        )),
        DecodingResult::F16(v) => Ok((
            v.into_iter()
                .map(|x| f32::from(x).clamp(0.0, 1.0))
                .collect(),
            "16-bit Float TIFF",
        )),
        DecodingResult::F32(v) => {
            let max_val = v
                .iter()
                .copied()
                .filter(|x| x.is_finite())
                .fold(0.0_f32, f32::max);
            let scale = if max_val > 1.05 && max_val <= 65535.0 {
                65535.0
            } else if max_val > 65535.0 {
                max_val
            } else {
                1.0
            };
            Ok((
                v.into_iter()
                    .map(|x| if x.is_finite() { (x / scale).clamp(0.0, 1.0) } else { 0.0 })
                    .collect(),
                "32-bit Float TIFF",
            ))
        }
        DecodingResult::F64(v) => Ok((
            v.into_iter()
                .map(|x| if x.is_finite() { x.clamp(0.0, 1.0) as f32 } else { 0.0 })
                .collect(),
            "64-bit Float TIFF",
        )),
        _ => Err(IoError::UnsupportedPixelLayout(
            "unsupported integer sample bit width in TIFF".to_owned(),
        )),
    }
}

/// Decodes 8/16/32-bit Gray, RGB, or RGBA TIFF bytes into normalized planar `f32`.
pub fn decode_tiff(bytes: &[u8], filename: &str) -> Result<AstroImage, IoError> {
    decode_tiff_with_limit(bytes, filename, None)
}

/// Variant of `decode_tiff` enforcing an optional pixel ceiling before image allocation.
pub fn decode_tiff_with_limit(
    bytes: &[u8],
    filename: &str,
    max_pixels: Option<usize>,
) -> Result<AstroImage, IoError> {
    let mut limits = Limits::default();
    limits.decoding_buffer_size = 512 * 1024 * 1024;
    limits.intermediate_buffer_size = 256 * 1024 * 1024;
    limits.ifd_value_size = 64 * 1024 * 1024;
    let mut decoder = Decoder::new(Cursor::new(bytes))?.with_limits(limits);
    let (width, height) = decoder.dimensions()?;
    let pixel_count = check_pixel_limit(width, height, max_pixels, "TIFF")?;
    let color_type = decoder.colortype()?;
    let decoded = decoder.read_image()?;
    let (samples, bit_label) = decoding_result_to_f32(decoded)?;

    let mut r = vec![0.0_f32; pixel_count];
    let mut g = vec![0.0_f32; pixel_count];
    let mut b = vec![0.0_f32; pixel_count];
    let mut is_mono = false;

    match color_type {
        TiffColorType::Gray(_) => {
            is_mono = true;
            r.copy_from_slice(&samples[..pixel_count]);
            g.copy_from_slice(&samples[..pixel_count]);
            b.copy_from_slice(&samples[..pixel_count]);
        }
        TiffColorType::GrayA(_) => {
            is_mono = true;
            let (chunks, _) = samples.as_chunks::<2>();
            for (i, chunk) in chunks.iter().take(pixel_count).enumerate() {
                r[i] = chunk[0];
                g[i] = chunk[0];
                b[i] = chunk[0];
            }
        }
        TiffColorType::RGB(_) => {
            let (chunks, _) = samples.as_chunks::<3>();
            for (i, chunk) in chunks.iter().take(pixel_count).enumerate() {
                r[i] = chunk[0];
                g[i] = chunk[1];
                b[i] = chunk[2];
            }
        }
        TiffColorType::RGBA(_) => {
            let (chunks, _) = samples.as_chunks::<4>();
            for (i, chunk) in chunks.iter().take(pixel_count).enumerate() {
                r[i] = chunk[0];
                g[i] = chunk[1];
                b[i] = chunk[2];
            }
        }
        other => {
            return Err(IoError::UnsupportedPixelLayout(format!("{other:?}")));
        }
    }

    let metadata = ImageMetadata {
        name: filename.to_owned(),
        bit_depth_label: bit_label.to_owned(),
        is_mono_source: is_mono,
        ..Default::default()
    };

    Ok(AstroImage::from_planes(
        width,
        height,
        r,
        g,
        b,
        ColorSpace::Linear,
        metadata,
    )?)
}

/// Encodes a planar RGB `AstroImage` as a bit-accurate 16-bit unsigned RGB TIFF.
pub fn encode_tiff_u16(image: &AstroImage) -> Result<Vec<u8>, IoError> {
    let mut interleaved = Vec::with_capacity(image.pixel_count() * 3);
    for i in 0..image.pixel_count() {
        interleaved.push((image.r[i].clamp(0.0, 1.0) * 65535.0).round() as u16);
        interleaved.push((image.g[i].clamp(0.0, 1.0) * 65535.0).round() as u16);
        interleaved.push((image.b[i].clamp(0.0, 1.0) * 65535.0).round() as u16);
    }
    let mut cursor = Cursor::new(Vec::new());
    let mut encoder = TiffEncoder::new(&mut cursor)?;
    encoder.write_image::<colortype::RGB16>(image.width, image.height, &interleaved)?;
    Ok(cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiff_16bit_roundtrip_bit_accurate() {
        let mut img = AstroImage::new_zeros(10, 8, ColorSpace::Linear).unwrap();
        for i in 0..img.pixel_count() {
            img.r[i] = i as f32 / 79.0;
            img.g[i] = 1.0 - (i as f32 / 79.0);
            img.b[i] = 0.25;
        }
        let encoded = encode_tiff_u16(&img).unwrap();
        let decoded = decode_tiff(&encoded, "test.tiff").unwrap();
        assert_eq!(decoded.width, 10);
        assert_eq!(decoded.height, 8);
        for i in 0..img.pixel_count() {
            assert!((img.r[i] - decoded.r[i]).abs() < 1.5 / 65535.0);
            assert!((img.g[i] - decoded.g[i]).abs() < 1.5 / 65535.0);
            assert!((img.b[i] - decoded.b[i]).abs() < 1.5 / 65535.0);
        }
    }
}
