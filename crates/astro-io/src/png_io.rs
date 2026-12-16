use std::io::Cursor;

use astro_core::{AstroImage, ColorSpace, ImageMetadata};

use crate::check_pixel_limit;
use crate::error::IoError;

/// Decodes an 8-bit or 16-bit PNG into normalized planar `f32`.
pub fn decode_png(bytes: &[u8], filename: &str) -> Result<AstroImage, IoError> {
    decode_png_with_limit(bytes, filename, None)
}

/// Variant of `decode_png` enforcing an optional pixel ceiling before allocating buffers.
pub fn decode_png_with_limit(
    bytes: &[u8],
    filename: &str,
    max_pixels: Option<usize>,
) -> Result<AstroImage, IoError> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info()?;
    let pixel_count = check_pixel_limit(reader.info().width, reader.info().height, max_pixels, "PNG")?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| IoError::UnsupportedPixelLayout("PNG buffer size overflow".to_owned()))?;
    let mut buf = vec![0_u8; buf_size];
    let info = reader.next_frame(&mut buf)?;
    let bytes_out = &buf[..info.buffer_size()];

    let width = info.width;
    let height = info.height;
    let mut r = vec![0.0_f32; pixel_count];
    let mut g = vec![0.0_f32; pixel_count];
    let mut b = vec![0.0_f32; pixel_count];
    let is_16 = info.bit_depth == png::BitDepth::Sixteen;
    let channels = info.color_type.samples();

    let read_sample = |idx: usize| -> f32 {
        if is_16 {
            let hi = bytes_out[idx * 2];
            let lo = bytes_out[idx * 2 + 1];
            u16::from_be_bytes([hi, lo]) as f32 / 65535.0
        } else {
            bytes_out[idx] as f32 / 255.0
        }
    };

    let mut is_mono = false;
    match info.color_type {
        png::ColorType::Grayscale => {
            is_mono = true;
            for i in 0..pixel_count {
                let v = read_sample(i);
                r[i] = v;
                g[i] = v;
                b[i] = v;
            }
        }
        png::ColorType::GrayscaleAlpha => {
            is_mono = true;
            for i in 0..pixel_count {
                let v = read_sample(i * channels);
                r[i] = v;
                g[i] = v;
                b[i] = v;
            }
        }
        png::ColorType::Rgb | png::ColorType::Rgba => {
            for i in 0..pixel_count {
                let base = i * channels;
                r[i] = read_sample(base);
                g[i] = read_sample(base + 1);
                b[i] = read_sample(base + 2);
            }
        }
        other => {
            return Err(IoError::UnsupportedPixelLayout(format!("{other:?}")));
        }
    }

    let metadata = ImageMetadata {
        name: filename.to_owned(),
        bit_depth_label: if is_16 {
            "16-bit PNG".to_owned()
        } else {
            "8-bit PNG".to_owned()
        },
        is_mono_source: is_mono,
        ..Default::default()
    };

    Ok(AstroImage::from_planes(
        width,
        height,
        r,
        g,
        b,
        ColorSpace::NonLinear,
        metadata,
    )?)
}

/// Encodes a planar RGB `AstroImage` as a 16-bit RGB PNG.
pub fn encode_png_u16(image: &AstroImage) -> Result<Vec<u8>, IoError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, image.width, image.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Sixteen);
        let mut writer = encoder.write_header()?;

        let mut bytes = Vec::with_capacity(image.pixel_count() * 6);
        for i in 0..image.pixel_count() {
            for val in [image.r[i], image.g[i], image.b[i]] {
                let u = (val.clamp(0.0, 1.0) * 65535.0).round() as u16;
                bytes.extend_from_slice(&u.to_be_bytes());
            }
        }
        writer.write_image_data(&bytes)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_16bit_roundtrip_bit_accurate() {
        let mut img = AstroImage::new_zeros(8, 6, ColorSpace::NonLinear).unwrap();
        for i in 0..img.pixel_count() {
            img.r[i] = i as f32 / 47.0;
            img.g[i] = 0.4;
            img.b[i] = 0.85;
        }
        let encoded = encode_png_u16(&img).unwrap();
        let decoded = decode_png(&encoded, "test.png").unwrap();
        assert_eq!(decoded.width, 8);
        assert_eq!(decoded.height, 6);
        for i in 0..img.pixel_count() {
            assert!((img.r[i] - decoded.r[i]).abs() < 1.5 / 65535.0);
            assert!((img.g[i] - decoded.g[i]).abs() < 1.5 / 65535.0);
            assert!((img.b[i] - decoded.b[i]).abs() < 1.5 / 65535.0);
        }
    }
}
