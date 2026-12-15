//! Input format detection and the user-facing catalog of supported file types.

use crate::error::IoError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Fits,
    Xisf,
    CameraRaw,
    Tiff,
    Png,
    Jpeg,
}

/// One row of the supported-format catalog shown in the UI and docs.
#[derive(Debug, Clone, Copy)]
pub struct FormatInfo {
    pub format: ImageFormat,
    pub label: &'static str,
    pub extensions: &'static [&'static str],
    pub notes: &'static str,
}

#[cfg(feature = "camera-raw")]
const RAW_EXTENSIONS: &[&str] = crate::camera_raw::CAMERA_RAW_EXTENSIONS;
#[cfg(not(feature = "camera-raw"))]
const RAW_EXTENSIONS: &[&str] = &[];

pub const FORMAT_CATALOG: &[FormatInfo] = &[
    FormatInfo {
        format: ImageFormat::Fits,
        label: "FITS / FITS.GZ",
        extensions: &["fits", "fit", "fts"],
        notes: "8/16/32-bit int & 32/64-bit float (.fits / .fits.gz), mono / RGB cubes, MEF, BAYERPAT mosaics",
    },
    FormatInfo {
        format: ImageFormat::Xisf,
        label: "XISF (PixInsight)",
        extensions: &["xisf"],
        notes: "UInt8/16/32 & Float32/64, planar or normal, uncompressed or zlib/lz4(+shuffle)",
    },
    FormatInfo {
        format: ImageFormat::CameraRaw,
        label: "Camera RAW",
        extensions: RAW_EXTENSIONS,
        notes: "DNG, Canon CR2, Nikon NEF, Sony ARW, Olympus ORF, Panasonic RW2, Pentax PEF, ... (2x2 Bayer)",
    },
    FormatInfo {
        format: ImageFormat::Tiff,
        label: "TIFF",
        extensions: &["tif", "tiff"],
        notes: "8/16/32-bit int & 16/32/64-bit float, gray / RGB / RGBA stacks",
    },
    FormatInfo {
        format: ImageFormat::Png,
        label: "PNG",
        extensions: &["png"],
        notes: "8/16-bit gray / RGB / RGBA",
    },
    FormatInfo {
        format: ImageFormat::Jpeg,
        label: "JPEG",
        extensions: &["jpg", "jpeg"],
        notes: "8-bit sRGB, linearized on load (lossy: for quick tests only)",
    },
];

/// Every file extension accepted by `load_image_from_bytes`, for file pickers.
pub fn supported_extensions() -> Vec<&'static str> {
    let mut exts: Vec<&'static str> = FORMAT_CATALOG
        .iter()
        .flat_map(|info| info.extensions.iter().copied())
        .collect();
    exts.push("gz");
    exts
}

fn extension(filename: &str) -> Option<String> {
    filename
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
}

fn format_for_extension(ext: &str) -> Option<ImageFormat> {
    FORMAT_CATALOG
        .iter()
        .find(|info| info.extensions.contains(&ext))
        .map(|info| info.format)
}

/// Sniffs magic bytes first; camera RAW is matched by extension because most RAW containers
/// (CR2, NEF, ARW, DNG, ...) share the plain TIFF signature.
pub fn detect_format(filename: &str, bytes: &[u8]) -> Result<ImageFormat, IoError> {
    let ext = extension(filename);
    let by_ext = ext.as_deref().and_then(format_for_extension);

    if bytes.starts_with(b"SIMPLE  =") {
        return Ok(ImageFormat::Fits);
    }
    if crate::xisf::is_xisf(bytes) {
        return Ok(ImageFormat::Xisf);
    }
    if by_ext == Some(ImageFormat::CameraRaw) {
        return Ok(ImageFormat::CameraRaw);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(ImageFormat::Png);
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Ok(ImageFormat::Jpeg);
    }
    let tiff_magic = [b"II*\0", b"MM\0*", b"II+\0", b"MM\0+"];
    if tiff_magic.iter().any(|m| bytes.starts_with(*m)) {
        return Ok(ImageFormat::Tiff);
    }
    by_ext.ok_or_else(|| unsupported(filename, ext.as_deref()))
}

fn unsupported(filename: &str, ext: Option<&str>) -> IoError {
    let hint = match ext {
        Some("cr3") => " (Canon CR3 is not supported yet: convert to DNG with Adobe DNG Converter or dnglab)",
        Some("ser" | "avi") => " (planetary video: extract frames to FITS/TIFF first)",
        Some(_) if cfg!(not(feature = "camera-raw")) => " (camera RAW support is disabled in this build)",
        _ => "",
    };
    IoError::UnsupportedFormat(format!("{filename}{hint}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_by_magic_before_extension() {
        assert_eq!(detect_format("x.png", b"SIMPLE  = T").unwrap(), ImageFormat::Fits);
        assert_eq!(detect_format("x.bin", b"XISF0100....").unwrap(), ImageFormat::Xisf);
        assert_eq!(detect_format("x", &[0xFF, 0xD8, 0xFF, 0xE0]).unwrap(), ImageFormat::Jpeg);
        assert_eq!(detect_format("x.tif", b"II*\0rest").unwrap(), ImageFormat::Tiff);
    }

    #[cfg(feature = "camera-raw")]
    #[test]
    fn tiff_based_raw_containers_route_to_camera_raw() {
        for name in ["IMG_0001.CR2", "DSC_1.nef", "a.ARW", "b.dng"] {
            assert_eq!(detect_format(name, b"II*\0").unwrap(), ImageFormat::CameraRaw, "{name}");
        }
    }

    #[test]
    fn cr3_reports_actionable_hint() {
        let err = detect_format("IMG_1.CR3", b"\0\0\0\x18ftypcrx ").unwrap_err().to_string();
        assert!(err.contains("DNG"), "{err}");
    }

    #[test]
    fn catalog_lists_core_extensions() {
        let exts = supported_extensions();
        for e in ["fits", "gz", "xisf", "tiff", "png", "jpg"] {
            assert!(exts.contains(&e), "missing {e}");
        }
    }
}
