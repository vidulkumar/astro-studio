//! Camera RAW decoding (DNG, CR2, NEF, ARW, ORF, RW2, PEF, RAF, SRW, ...) via `rawloader`.
//!
//! The sensor mosaic is black-level subtracted, white-level normalized and multiplied by the
//! as-shot white balance *before* demosaicing, so Step 1 can still re-debayer the preserved
//! single-plane mosaic with a different CFA pattern.

use std::io::Cursor;

use astro_core::{AstroImage, BayerPattern, ColorSpace, ImageMetadata, debayer_bilinear};
use rawloader::{CFA, RawImage, RawImageData};

use crate::LoadedImage;
use crate::error::IoError;

/// Lower-case file extensions routed to the camera RAW decoder.
pub const CAMERA_RAW_EXTENSIONS: &[&str] = &[
    "dng", "cr2", "crw", "nef", "nrw", "arw", "srf", "sr2", "orf", "rw2", "raf", "pef", "srw",
    "kdc", "dcr", "mos", "mef", "erf", "3fr", "iiq", "mrw", "x3f",
];

pub fn is_camera_raw_extension(filename: &str) -> bool {
    let lower = filename.to_ascii_lowercase();
    lower
        .rsplit_once('.')
        .is_some_and(|(_, ext)| CAMERA_RAW_EXTENSIONS.contains(&ext))
}

/// Decodes a camera RAW file into a debayered linear `AstroImage` plus its normalized mosaic.
/// Routes DNG files (by `.dng` extension or TIFF `DNGVersion` tag) to the panic-free pure-Rust
/// DNG decoder; delegates other vendor RAW formats (CR2, NEF, ARW, ...) to `rawloader`.
pub fn decode_camera_raw(bytes: &[u8], filename: &str) -> Result<LoadedImage, IoError> {
    let is_dng = filename
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("dng"))
        || crate::dng::has_dng_version_tag(bytes);
    if is_dng {
        return crate::dng::decode_dng(bytes, filename, None);
    }
    decode_camera_raw_via_rawloader(bytes, filename)
}

pub fn decode_camera_raw_via_rawloader(bytes: &[u8], filename: &str) -> Result<LoadedImage, IoError> {
    decode_camera_raw_via_rawloader_with_limit(bytes, filename, None)
}

pub fn decode_camera_raw_via_rawloader_with_limit(
    bytes: &[u8],
    filename: &str,
    max_pixels: Option<usize>,
) -> Result<LoadedImage, IoError> {
    let raw = rawloader::decode(&mut Cursor::new(bytes))
        .map_err(|err| IoError::CameraRaw(err.to_string()))?;

    let crop = CropWindow::from_raw(&raw)?;
    crate::check_pixel_limit(crop.width, crop.height, max_pixels, "Camera RAW")?;
    validate_raw_len(&raw)?;
    let mut metadata = raw_metadata(&raw, filename);

    if raw.cpp == 3 {
        return linear_rgb_image(&raw, &crop, metadata);
    }
    if raw.cpp != 1 {
        return Err(IoError::CameraRaw(format!(
            "{} components per pixel are not supported",
            raw.cpp
        )));
    }

    let levels = ChannelLevels::from_raw(&raw);
    if raw.is_monochrome() {
        let mono = crop.extract_plane(&raw, |_, _, v| levels.normalize(0, v).min(1.0));
        let image = AstroImage::from_mono(crop.width, crop.height, mono, ColorSpace::Linear, metadata)?;
        return Ok(LoadedImage {
            image,
            raw_mono: None,
        });
    }

    let cfa = raw.cropped_cfa();
    let pattern = bayer_pattern_from_cfa(&cfa).ok_or_else(|| {
        IoError::CameraRaw(format!(
            "CFA layout '{}' ({}x{}) is not a 2x2 Bayer mosaic (X-Trans is not supported yet)",
            cfa.name, cfa.width, cfa.height
        ))
    })?;

    let wb = white_balance_gains(raw.wb_coeffs);
    let mosaic = crop.extract_plane(&raw, |row, col, v| {
        let color = cfa.color_at(row, col).min(3);
        (levels.normalize(color, v) * wb[color]).clamp(0.0, 1.0)
    });

    metadata.bayer = pattern;
    let image = debayer_bilinear(&mosaic, crop.width, crop.height, pattern, metadata)?;
    Ok(LoadedImage {
        image,
        raw_mono: Some(mosaic),
    })
}

/// Active sensor area after removing masked border pixels (`crops` is top, right, bottom, left).
struct CropWindow {
    top: usize,
    left: usize,
    width: u32,
    height: u32,
}

impl CropWindow {
    fn from_raw(raw: &RawImage) -> Result<Self, IoError> {
        let [top, right, bottom, left] = raw.crops;
        let width = raw.width.saturating_sub(left + right);
        let height = raw.height.saturating_sub(top + bottom);
        if width == 0 || height == 0 {
            return Err(IoError::CameraRaw(format!(
                "invalid active area {width}x{height} after crop"
            )));
        }
        let to_u32 = |v: usize| u32::try_from(v).map_err(|_| IoError::CameraRaw("RAW too large".to_owned()));
        Ok(Self {
            top,
            left,
            width: to_u32(width)?,
            height: to_u32(height)?,
        })
    }

    /// Copies the cropped single-component plane, mapping each sample with `(row, col, value)`
    /// where `row`/`col` are relative to the cropped origin (matching `cropped_cfa`).
    fn extract_plane(&self, raw: &RawImage, map: impl Fn(usize, usize, f32) -> f32) -> Vec<f32> {
        let (w, h) = (self.width as usize, self.height as usize);
        let mut out = Vec::with_capacity(w * h);
        match &raw.data {
            RawImageData::Integer(data) => {
                for row in 0..h {
                    let base = (row + self.top) * raw.width + self.left;
                    out.extend(
                        data[base..base + w]
                            .iter()
                            .enumerate()
                            .map(|(col, &v)| map(row, col, f32::from(v))),
                    );
                }
            }
            RawImageData::Float(data) => {
                let white = f32::from(raw.whitelevels[0].max(1));
                for row in 0..h {
                    let base = (row + self.top) * raw.width + self.left;
                    out.extend(data[base..base + w].iter().enumerate().map(|(col, &v)| {
                        let s = if v.is_finite() { v * white } else { 0.0 };
                        map(row, col, s)
                    }));
                }
            }
        }
        out
    }
}

/// Per-CFA-colour black/white levels used to normalize raw ADU into `[0, 1]`.
struct ChannelLevels {
    black: [f32; 4],
    range: [f32; 4],
}

impl ChannelLevels {
    fn from_raw(raw: &RawImage) -> Self {
        let mut black = [0.0; 4];
        let mut range = [1.0; 4];
        for c in 0..4 {
            black[c] = f32::from(raw.blacklevels[c]);
            range[c] = (f32::from(raw.whitelevels[c]) - black[c]).max(1.0);
        }
        Self { black, range }
    }

    fn normalize(&self, color: usize, value: f32) -> f32 {
        ((value - self.black[color]) / self.range[color]).max(0.0)
    }
}

fn validate_raw_len(raw: &RawImage) -> Result<(), IoError> {
    let expected = raw.width * raw.height * raw.cpp;
    let actual = match &raw.data {
        RawImageData::Integer(data) => data.len(),
        RawImageData::Float(data) => data.len(),
    };
    if actual < expected {
        return Err(IoError::TruncatedData { expected, actual });
    }
    Ok(())
}

fn linear_rgb_image(
    raw: &RawImage,
    crop: &CropWindow,
    metadata: ImageMetadata,
) -> Result<LoadedImage, IoError> {
    let levels = ChannelLevels::from_raw(raw);
    let (w, h) = (crop.width as usize, crop.height as usize);
    let mut planes = [vec![0.0; w * h], vec![0.0; w * h], vec![0.0; w * h]];
    let sample_at = |idx: usize| -> f32 {
        match &raw.data {
            RawImageData::Integer(data) => f32::from(data[idx]),
            RawImageData::Float(data) => {
                let v = data[idx];
                if v.is_finite() {
                    v * f32::from(raw.whitelevels[0].max(1))
                } else {
                    0.0
                }
            }
        }
    };
    for row in 0..h {
        for col in 0..w {
            let src = ((row + crop.top) * raw.width + col + crop.left) * 3;
            for (c, plane) in planes.iter_mut().enumerate() {
                plane[row * w + col] = levels.normalize(c, sample_at(src + c)).min(1.0);
            }
        }
    }
    let [r, g, b] = planes;
    let image = AstroImage::from_planes(crop.width, crop.height, r, g, b, ColorSpace::Linear, metadata)?;
    Ok(LoadedImage {
        image,
        raw_mono: None,
    })
}

/// As-shot white balance normalized to green = 1; falls back to unity when unavailable.
fn white_balance_gains(coeffs: [f32; 4]) -> [f32; 4] {
    let green = coeffs[1];
    if !green.is_finite() || green <= 0.0 || coeffs[..3].iter().any(|c| !c.is_finite() || *c <= 0.0) {
        return [1.0; 4];
    }
    let g2 = if coeffs[3].is_finite() && coeffs[3] > 0.0 {
        coeffs[3] / green
    } else {
        1.0
    };
    [coeffs[0] / green, 1.0, coeffs[2] / green, g2]
}

fn bayer_pattern_from_cfa(cfa: &CFA) -> Option<BayerPattern> {
    if !cfa.is_valid() || cfa.width > 2 || cfa.height > 2 {
        return None;
    }
    // rawloader colours: 0 = R, 1 = G, 2 = B, 3 = second green / emerald.
    let site = |row, col| match cfa.color_at(row, col) {
        0 => 'R',
        2 => 'B',
        _ => 'G',
    };
    let code: String = [site(0, 0), site(0, 1), site(1, 0), site(1, 1)].iter().collect();
    match code.as_str() {
        "RGGB" => Some(BayerPattern::Rggb),
        "BGGR" => Some(BayerPattern::Bggr),
        "GRBG" => Some(BayerPattern::Grbg),
        "GBRG" => Some(BayerPattern::Gbrg),
        _ => None,
    }
}

fn raw_metadata(raw: &RawImage, filename: &str) -> ImageMetadata {
    let camera = format!("{} {}", raw.clean_make, raw.clean_model).trim().to_owned();
    let bits = 16 - raw.whitelevels[0].max(1).leading_zeros();
    let mut headers = vec![
        ("INSTRUME".to_owned(), camera.clone()),
        ("RAWBITS".to_owned(), bits.to_string()),
        ("BLACKLVL".to_owned(), raw.blacklevels[0].to_string()),
        ("WHITELVL".to_owned(), raw.whitelevels[0].to_string()),
    ];
    if raw.cfa.is_valid() {
        headers.push(("CFA".to_owned(), raw.cropped_cfa().to_string()));
    }
    ImageMetadata {
        name: filename.to_owned(),
        bit_depth_label: format!("{bits}-bit Camera RAW ({camera})"),
        fits_headers: headers,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupt_raw_returns_error_without_panicking() {
        let err = decode_camera_raw(b"not-a-valid-dng-stream", "broken.dng").unwrap_err();
        assert!(matches!(err, IoError::CameraRaw(_)), "unexpected error: {err:?}");
    }
}
