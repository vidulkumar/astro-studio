//! Pure-Rust astronomical and high-bit-depth image I/O (FITS, TIFF, PNG).

pub mod error;
pub mod fits;
pub mod jpeg_io;
pub mod png_io;
pub mod tiff_io;

use astro_core::AstroImage;

pub use error::IoError;
pub use fits::{decode_fits, encode_fits_u16};
pub use jpeg_io::encode_jpeg_u8;
pub use png_io::{decode_png, encode_png_u16};
pub use tiff_io::{decode_tiff, encode_tiff_u16};

#[derive(Debug, Clone)]
pub struct LoadedImage {
    pub image: AstroImage,
    /// Preserved single-plane raw mosaic for live Bayer re-debayering in Step 1.
    pub raw_mono: Option<Vec<f32>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImageFormat {
    Fits,
    Tiff,
    Png,
}

fn detect_format(filename: &str, bytes: &[u8]) -> Result<ImageFormat, IoError> {
    if bytes.starts_with(b"SIMPLE  =") {
        return Ok(ImageFormat::Fits);
    }
    if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") || bytes.starts_with(b"II+\0") || bytes.starts_with(b"MM\0+") {
        return Ok(ImageFormat::Tiff);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(ImageFormat::Png);
    }

    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".fits") || lower.ends_with(".fit") || lower.ends_with(".fts") {
        Ok(ImageFormat::Fits)
    } else if lower.ends_with(".tif") || lower.ends_with(".tiff") {
        Ok(ImageFormat::Tiff)
    } else if lower.ends_with(".png") {
        Ok(ImageFormat::Png)
    } else {
        Err(IoError::UnsupportedFormat(filename.to_owned()))
    }
}

/// Decodes FITS, TIFF, or PNG bytes into a normalized `[0.0, 1.0]` planar `AstroImage`.
pub fn load_image_from_bytes(filename: &str, bytes: &[u8]) -> Result<LoadedImage, IoError> {
    match detect_format(filename, bytes)? {
        ImageFormat::Fits => {
            let mut loaded = decode_fits(bytes, filename)?;
            loaded.image.metadata.name = filename.to_owned();
            Ok(loaded)
        }
        ImageFormat::Tiff => {
            let mut image = decode_tiff(bytes, filename)?;
            image.metadata.name = filename.to_owned();
            Ok(LoadedImage {
                image,
                raw_mono: None,
            })
        }
        ImageFormat::Png => {
            let mut image = decode_png(bytes, filename)?;
            image.metadata.name = filename.to_owned();
            Ok(LoadedImage {
                image,
                raw_mono: None,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astro_core::generate_synthetic_nebula;

    #[test]
    fn synthetic_nebula_roundtrips_through_16bit_fits_loader() {
        let sample = generate_synthetic_nebula(96, 64);
        let fits_bytes = encode_fits_u16(&sample);
        let loaded = load_image_from_bytes("rho_ophiuchi.fits", &fits_bytes).unwrap();
        assert_eq!(loaded.image.width, 96);
        assert_eq!(loaded.image.height, 64);
        let a = sample.sample_pixel(40, 30).unwrap();
        let b = loaded.image.sample_pixel(40, 30).unwrap();
        for c in 0..3 {
            assert!((a[c] - b[c]).abs() < 2.0 / 65535.0);
        }
    }
}
