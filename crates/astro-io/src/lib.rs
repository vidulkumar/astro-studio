//! Pure-Rust astronomical and high-bit-depth image I/O: FITS, XISF, camera RAW, TIFF, PNG, JPEG.

#[cfg(feature = "camera-raw")]
pub mod camera_raw;
pub mod dng;
pub mod error;
pub mod fits;
pub mod format;
pub mod incremental;
pub mod jpeg_io;
pub mod png_io;
pub mod tiff_io;
pub mod xisf;

use std::io::Read;

use astro_core::AstroImage;
use flate2::read::GzDecoder;

pub use dng::decode_dng;
pub use error::IoError;
pub use fits::{decode_fits, decode_fits_with_limit, encode_fits_u16};
pub use format::{FORMAT_CATALOG, FormatInfo, ImageFormat, detect_format, supported_extensions};
pub use incremental::{DecodeProgress, DecodeStepOutcome, IncrementalDecodeJob};
pub use jpeg_io::{decode_jpeg, decode_jpeg_with_limit, encode_jpeg_u8};
pub use png_io::{decode_png, decode_png_with_limit, encode_png_u16};
pub use tiff_io::{decode_tiff, decode_tiff_with_limit, encode_tiff_u16};
pub use xisf::{decode_xisf, decode_xisf_with_limit, encode_xisf_f32};

#[derive(Debug, Clone)]
pub struct LoadedImage {
    pub image: AstroImage,
    /// Preserved single-plane raw mosaic for live Bayer re-debayering in Step 1.
    pub raw_mono: Option<Vec<f32>>,
}

impl From<AstroImage> for LoadedImage {
    fn from(image: AstroImage) -> Self {
        Self {
            image,
            raw_mono: None,
        }
    }
}

pub(crate) const MAX_DECOMPRESSED_BYTES: usize = 512 * 1024 * 1024;

/// Validates image pixel dimensions before decoding allocates large pixel buffers.
pub fn check_pixel_limit(
    width: u32,
    height: u32,
    max_pixels: Option<usize>,
    format_label: &str,
) -> Result<usize, IoError> {
    let count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| {
            IoError::UnsupportedPixelLayout(format!("{format_label} dimensions overflow"))
        })?;
    if let Some(cap) = max_pixels
        && count > cap
    {
        return Err(IoError::UnsupportedPixelLayout(format!(
            "{format_label} {width}x{height} ({:.1} MP) exceeds browser cap ({:.1} MP) — use desktop/CLI or crop first",
            count as f64 / 1_000_000.0,
            cap as f64 / 1_000_000.0,
        )));
    }
    Ok(count)
}

/// Decodes any supported format (including `.fits.gz` / gzipped images) into a normalized
/// `[0.0, 1.0]` planar `AstroImage`.
pub fn load_image_from_bytes(filename: &str, bytes: &[u8]) -> Result<LoadedImage, IoError> {
    load_image_from_bytes_with_limit(filename, bytes, None)
}

/// Variant of `load_image_from_bytes` that enforces an optional pixel count ceiling.
pub fn load_image_from_bytes_with_limit(
    filename: &str,
    bytes: &[u8],
    max_pixels: Option<usize>,
) -> Result<LoadedImage, IoError> {
    let mut loaded = load_image_from_bytes_inner(filename, bytes, 0, max_pixels)?;
    loaded.image.metadata.name = filename.to_owned();
    Ok(loaded)
}

fn load_image_from_bytes_inner(
    filename: &str,
    bytes: &[u8],
    depth: u8,
    max_pixels: Option<usize>,
) -> Result<LoadedImage, IoError> {
    if depth == 0 && bytes.starts_with(&[0x1F, 0x8B]) {
        let mut decoder = GzDecoder::new(bytes).take(MAX_DECOMPRESSED_BYTES as u64 + 1);
        let mut inner = Vec::new();
        decoder.read_to_end(&mut inner).map_err(|err| {
            IoError::InvalidFitsHeader(format!("failed to inflate gzip container {filename}: {err}"))
        })?;
        if inner.len() > MAX_DECOMPRESSED_BYTES {
            return Err(IoError::InvalidFitsHeader(format!(
                "decompressed payload for {filename} exceeds 512 MB limit"
            )));
        }
        let inner_name = filename
            .strip_suffix(".gz")
            .or_else(|| filename.strip_suffix(".GZ"))
            .unwrap_or(filename);
        return load_image_from_bytes_inner(inner_name, &inner, depth + 1, max_pixels);
    }

    match detect_format(filename, bytes)? {
        ImageFormat::Fits => decode_fits_with_limit(bytes, filename, max_pixels),
        ImageFormat::Xisf => decode_xisf_with_limit(bytes, filename, max_pixels),
        ImageFormat::CameraRaw => decode_camera_raw_with_limit(bytes, filename, max_pixels),
        ImageFormat::Tiff => {
            if dng::has_dng_version_tag(bytes) {
                decode_dng(bytes, filename, max_pixels)
            } else {
                Ok(decode_tiff_with_limit(bytes, filename, max_pixels)?.into())
            }
        }
        ImageFormat::Png => Ok(decode_png_with_limit(bytes, filename, max_pixels)?.into()),
        ImageFormat::Jpeg => Ok(decode_jpeg_with_limit(bytes, filename, max_pixels)?.into()),
    }
}

#[cfg(feature = "camera-raw")]
pub(crate) fn decode_camera_raw_non_dng(
    bytes: &[u8],
    filename: &str,
    max_pixels: Option<usize>,
) -> Result<LoadedImage, IoError> {
    camera_raw::decode_camera_raw_via_rawloader_with_limit(bytes, filename, max_pixels)
}

#[cfg(not(feature = "camera-raw"))]
pub(crate) fn decode_camera_raw_non_dng(
    _bytes: &[u8],
    filename: &str,
    _max_pixels: Option<usize>,
) -> Result<LoadedImage, IoError> {
    Err(IoError::UnsupportedFormat(format!(
        "{filename} (camera RAW support is disabled in this build)"
    )))
}

fn decode_camera_raw_with_limit(
    bytes: &[u8],
    filename: &str,
    max_pixels: Option<usize>,
) -> Result<LoadedImage, IoError> {
    if filename
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("dng"))
        || dng::has_dng_version_tag(bytes)
    {
        return decode_dng(bytes, filename, max_pixels);
    }
    decode_camera_raw_non_dng(bytes, filename, max_pixels)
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

    #[test]
    fn xisf_and_jpeg_route_through_unified_loader() {
        let sample = generate_synthetic_nebula(40, 30);
        let xisf = load_image_from_bytes("m42.xisf", &encode_xisf_f32(&sample)).unwrap();
        assert_eq!(xisf.image.r, sample.r);
        let jpg = load_image_from_bytes("m42.jpg", &encode_jpeg_u8(&sample, 92).unwrap()).unwrap();
        assert_eq!((jpg.image.width, jpg.image.height), (40, 30));
        assert!(jpg.image.metadata.bit_depth_label.contains("JPEG"));
    }

    #[test]
    fn gzipped_fits_roundtrips_and_corrupt_gz_fails_cleanly() {
        use flate2::Compression;
        use flate2::write::GzEncoder;
        use std::io::Write;

        let sample = generate_synthetic_nebula(48, 32);
        let fits_bytes = encode_fits_u16(&sample);
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&fits_bytes).unwrap();
        let gz_bytes = enc.finish().unwrap();

        let loaded = load_image_from_bytes("hubble_cutout.fits.gz", &gz_bytes).unwrap();
        assert_eq!(loaded.image.metadata.name, "hubble_cutout.fits.gz");
        assert_eq!((loaded.image.width, loaded.image.height), (48, 32));
        assert_eq!(loaded.image.r, decode_fits(&fits_bytes, "ref.fits").unwrap().image.r);

        let bad_gz = [0x1F_u8, 0x8B, 0x08, 0x00, 0xFF, 0xFF, 0x00, 0x01];
        assert!(load_image_from_bytes("broken.fits.gz", &bad_gz).is_err());
    }
}
