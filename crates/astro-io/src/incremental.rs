//! Pure-Rust, UI-free incremental image decoding state machine for responsive progress and ETA.

use std::io::{Cursor, Read};
use std::sync::Arc;

use flate2::read::GzDecoder;

use crate::dng::{DngSession, DngStepOutcome, has_dng_version_tag};
use crate::error::IoError;
use crate::fits::decode_fits_with_limit;
use crate::format::{ImageFormat, detect_format};
use crate::jpeg_io::decode_jpeg_with_limit;
use crate::png_io::decode_png_with_limit;
use crate::tiff_io::decode_tiff_with_limit;
use crate::xisf::decode_xisf_with_limit;
use crate::{LoadedImage, MAX_DECOMPRESSED_BYTES, decode_camera_raw_non_dng};

const GZ_CHUNK_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone)]
pub struct DecodeProgress {
    pub fraction: f32,
    pub stage: String,
    pub done_units: usize,
    pub total_units: usize,
}

pub enum DecodeStepOutcome {
    InProgress(DecodeProgress),
    Finished(LoadedImage),
}

enum DecodePhase {
    InflateGzip {
        inner_name: String,
        compressed_len: usize,
        decoder: Box<GzDecoder<Cursor<Vec<u8>>>>,
        out: Vec<u8>,
        scratch: Vec<u8>,
    },
    Detect {
        filename: String,
        bytes: Vec<u8>,
    },
    SteppingDng {
        session: Box<DngSession>,
    },
    SingleShot {
        inner_name: String,
        format: ImageFormat,
        bytes: Vec<u8>,
    },
    Done,
}

/// Decodes any supported astro/RAW format incrementally in small work slices so interactive UIs
/// can render smooth `%` progress and cancel cleanly without freezing the main thread.
pub struct IncrementalDecodeJob {
    display_name: String,
    phase: DecodePhase,
    max_pixels: Option<usize>,
}

impl IncrementalDecodeJob {
    pub fn start(filename: String, bytes: Vec<u8>, max_pixels: Option<usize>) -> Self {
        let display_name = filename.clone();
        let phase = if bytes.starts_with(&[0x1F, 0x8B]) {
            let inner_name = filename
                .strip_suffix(".gz")
                .or_else(|| filename.strip_suffix(".GZ"))
                .unwrap_or(&filename)
                .to_owned();
            let compressed_len = bytes.len().max(1);
            DecodePhase::InflateGzip {
                inner_name,
                compressed_len,
                decoder: Box::new(GzDecoder::new(Cursor::new(bytes))),
                out: Vec::new(),
                scratch: vec![0_u8; GZ_CHUNK_BYTES],
            }
        } else {
            DecodePhase::Detect { filename, bytes }
        };
        Self {
            display_name,
            phase,
            max_pixels,
        }
    }

    pub fn pixel_count_estimate(&self) -> Option<usize> {
        match &self.phase {
            DecodePhase::SteppingDng { session, .. } => Some(session.pixel_count_estimate()),
            _ => None,
        }
    }

    pub fn step(&mut self, max_units: usize) -> Result<DecodeStepOutcome, IoError> {
        let prev = std::mem::replace(&mut self.phase, DecodePhase::Done);
        match prev {
            DecodePhase::InflateGzip {
                inner_name,
                compressed_len,
                mut decoder,
                mut out,
                mut scratch,
            } => {
                let n = decoder.read(&mut scratch).map_err(|err| {
                    IoError::InvalidFitsHeader(format!(
                        "failed to inflate gzip container {inner_name}: {err}"
                    ))
                })?;
                if out.len() + n > MAX_DECOMPRESSED_BYTES {
                    return Err(IoError::InvalidFitsHeader(format!(
                        "decompressed payload for {inner_name} exceeds 512 MB limit"
                    )));
                }
                if n > 0 {
                    out.extend_from_slice(&scratch[..n]);
                    let consumed = decoder.get_ref().position() as f32;
                    let ratio = (consumed / compressed_len as f32).clamp(0.0, 1.0);
                    self.phase = DecodePhase::InflateGzip {
                        inner_name,
                        compressed_len,
                        decoder,
                        out,
                        scratch,
                    };
                    return Ok(DecodeStepOutcome::InProgress(DecodeProgress {
                        fraction: 0.02 + ratio * 0.18,
                        stage: format!("Decompressing .gz archive ({:.0}%)...", ratio * 100.0),
                        done_units: consumed as usize,
                        total_units: compressed_len,
                    }));
                }
                self.phase = DecodePhase::Detect {
                    filename: inner_name,
                    bytes: out,
                };
                Ok(DecodeStepOutcome::InProgress(DecodeProgress {
                    fraction: 0.20,
                    stage: "Inspecting file header...".to_owned(),
                    done_units: 1,
                    total_units: 5,
                }))
            }
            DecodePhase::Detect { filename, bytes } => {
                let fmt = detect_format(&filename, &bytes)?;
                let is_dng_ext = filename
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("dng"));
                let is_dng = (fmt == ImageFormat::CameraRaw && is_dng_ext)
                    || (fmt == ImageFormat::Tiff && has_dng_version_tag(&bytes));
                if is_dng {
                    let session = DngSession::start(
                        Arc::new(bytes),
                        &filename,
                        self.max_pixels,
                    )?;
                    self.phase = DecodePhase::SteppingDng {
                        session: Box::new(session),
                    };
                    return Ok(DecodeStepOutcome::InProgress(DecodeProgress {
                        fraction: 0.22,
                        stage: "Decoding DNG image structure...".to_owned(),
                        done_units: 1,
                        total_units: 10,
                    }));
                }

                let mb = bytes.len() as f64 / (1024.0 * 1024.0);
                let label = match fmt {
                    ImageFormat::Fits => "FITS",
                    ImageFormat::Xisf => "XISF",
                    ImageFormat::CameraRaw => "Camera RAW",
                    ImageFormat::Tiff => "TIFF",
                    ImageFormat::Png => "PNG",
                    ImageFormat::Jpeg => "JPEG",
                };
                self.phase = DecodePhase::SingleShot {
                    inner_name: filename,
                    format: fmt,
                    bytes,
                };
                Ok(DecodeStepOutcome::InProgress(DecodeProgress {
                    fraction: 0.35,
                    stage: format!("Decoding {label} data ({mb:.1} MB)..."),
                    done_units: 1,
                    total_units: 3,
                }))
            }
            DecodePhase::SteppingDng { mut session } => match session.step(max_units)? {
                DngStepOutcome::InProgress { done, total, stage } => {
                    let frac = (done as f32 / total.max(1) as f32).clamp(0.0, 1.0);
                    self.phase = DecodePhase::SteppingDng { session };
                    Ok(DecodeStepOutcome::InProgress(DecodeProgress {
                        fraction: 0.22 + frac * 0.76,
                        stage,
                        done_units: done,
                        total_units: total,
                    }))
                }
                DngStepOutcome::Finished(mut loaded) => {
                    loaded.image.metadata.name = self.display_name.clone();
                    Ok(DecodeStepOutcome::Finished(loaded))
                }
            },
            DecodePhase::SingleShot {
                inner_name,
                format,
                bytes,
            } => {
                let mut loaded = match format {
                    ImageFormat::Fits => {
                        decode_fits_with_limit(&bytes, &inner_name, self.max_pixels)?
                    }
                    ImageFormat::Xisf => {
                        decode_xisf_with_limit(&bytes, &inner_name, self.max_pixels)?
                    }
                    ImageFormat::CameraRaw => {
                        decode_camera_raw_non_dng(&bytes, &inner_name, self.max_pixels)?
                    }
                    ImageFormat::Tiff => {
                        decode_tiff_with_limit(&bytes, &inner_name, self.max_pixels)?.into()
                    }
                    ImageFormat::Png => {
                        decode_png_with_limit(&bytes, &inner_name, self.max_pixels)?.into()
                    }
                    ImageFormat::Jpeg => {
                        decode_jpeg_with_limit(&bytes, &inner_name, self.max_pixels)?.into()
                    }
                };
                loaded.image.metadata.name = self.display_name.clone();
                Ok(DecodeStepOutcome::Finished(loaded))
            }
            DecodePhase::Done => Err(IoError::CameraRaw("decode job already completed".to_owned())),
        }
    }
}
