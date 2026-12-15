use astro_core::CoreError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IoError {
    #[error("unsupported or unrecognized image format: {0}")]
    UnsupportedFormat(String),

    #[error("invalid FITS header: {0}")]
    InvalidFitsHeader(String),

    #[error("truncated image payload: expected at least {expected} bytes, got {actual}")]
    TruncatedData { expected: usize, actual: usize },

    #[error("unsupported FITS configuration: {0}")]
    UnsupportedFits(String),

    #[error("TIFF error: {0}")]
    Tiff(#[from] tiff::TiffError),

    #[error("PNG decode error: {0}")]
    PngDecode(#[from] png::DecodingError),

    #[error("PNG encode error: {0}")]
    PngEncode(#[from] png::EncodingError),

    #[error("JPEG encode error: {0}")]
    JpegEncode(String),

    #[error("JPEG decode error: {0}")]
    JpegDecode(String),

    #[error("XISF error: {0}")]
    Xisf(String),

    #[error("camera RAW error: {0}")]
    CameraRaw(String),

    #[error("unsupported TIFF/PNG pixel layout: {0}")]
    UnsupportedPixelLayout(String),

    #[error("core image error: {0}")]
    Core(#[from] CoreError),
}
