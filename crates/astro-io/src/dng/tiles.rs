//! DNG strip/tile partitioning and lossy JPEG tile decoding helpers.

use astro_core::BayerPattern;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace as ZuneColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::error::IoError;
use super::metadata::DngLevels;
use super::tiff_parser::{TiffIfd, tag};
use super::unpack::row_byte_stride;

#[derive(Debug, Clone)]
pub(super) struct WorkUnit {
    pub(super) offset: usize,
    pub(super) byte_count: usize,
    pub(super) src_x: usize,
    pub(super) src_y: usize,
    pub(super) unit_w: usize,
    pub(super) unit_h: usize,
    pub(super) plane_idx: usize,
}

pub(super) enum DngStorage {
    CfaMosaic {
        mosaic: Vec<f32>,
        rgb_out: Option<[Vec<f32>; 3]>,
        debayer_y: u32,
        debayer_h: u32,
        use_superpixel: bool,
        bayer: BayerPattern,
        levels: DngLevels,
        wb: [f32; 4],
        lin_lut: Vec<f32>,
    },
    PlanarRgb {
        planes: [Vec<f32>; 3],
        levels: DngLevels,
        wb: [f32; 4],
        lin_lut: Vec<f32>,
    },
    Mono {
        mono: Vec<f32>,
        levels: DngLevels,
        lin_lut: Vec<f32>,
    },
}

pub(super) fn debayer_band_count(storage: &DngStorage) -> usize {
    match storage {
        DngStorage::CfaMosaic { debayer_h, .. } => (*debayer_h as usize).div_ceil(256),
        _ => 0,
    }
}

pub(super) fn decode_lossy_jpeg_tile(src: &[u8]) -> Result<(usize, usize, Vec<f32>), IoError> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ZuneColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(src), options);
    let rgb = decoder
        .decode()
        .map_err(|e| IoError::CameraRaw(format!("DNG lossy JPEG tile error: {e:?}")))?;
    let info = decoder
        .info()
        .ok_or_else(|| IoError::CameraRaw("missing DNG JPEG tile header".to_owned()))?;
    let (w, h) = (usize::from(info.width), usize::from(info.height));
    let n = w * h;
    let ch = (rgb.len() / n.max(1)).max(1);
    let mut out = vec![0.0_f32; n * 3];
    if ch == 1 {
        for (i, &v) in rgb.iter().take(n).enumerate() {
            let f = f32::from(v) / 255.0;
            out[i * 3] = f;
            out[i * 3 + 1] = f;
            out[i * 3 + 2] = f;
        }
    } else {
        for (i, chunk) in rgb.chunks_exact(ch).take(n).enumerate() {
            out[i * 3] = f32::from(chunk[0]) / 255.0;
            out[i * 3 + 1] = f32::from(chunk[1.min(ch - 1)]) / 255.0;
            out[i * 3 + 2] = f32::from(chunk[2.min(ch - 1)]) / 255.0;
        }
    }
    Ok((w, h, out))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_work_units(
    raw: &TiffIfd,
    buf: &[u8],
    raw_width: usize,
    raw_height: usize,
    cpp: usize,
    bps: u16,
    compression: u32,
    planar_config: u32,
) -> Result<Vec<WorkUnit>, IoError> {
    if let Some(tile_offs) = non_empty(raw.usize_vec(buf, tag::TILE_OFFSETS)) {
        let tw = raw.u32_first(buf, tag::TILE_WIDTH).unwrap_or(raw_width as u32) as usize;
        let th = raw.u32_first(buf, tag::TILE_LENGTH).unwrap_or(raw_height as u32) as usize;
        if tw == 0 || th == 0 {
            return Err(IoError::CameraRaw("invalid DNG tile dimensions".to_owned()));
        }
        let tile_counts = raw.usize_vec(buf, tag::TILE_BYTE_COUNTS);
        let tiles_across = raw_width.div_ceil(tw);
        let tiles_down = raw_height.div_ceil(th);
        let tiles_per_plane = tiles_across * tiles_down;
        let mut units = Vec::with_capacity(tile_offs.len());
        for (i, &off) in tile_offs.iter().enumerate() {
            let count = tile_counts.get(i).copied().unwrap_or_else(|| buf.len().saturating_sub(off));
            let plane_idx = if planar_config == 2 { i / tiles_per_plane.max(1) } else { 0 };
            let local_i = i % tiles_per_plane.max(1);
            let tx = local_i % tiles_across;
            let ty = local_i / tiles_across;
            units.push(WorkUnit {
                offset: off,
                byte_count: count,
                src_x: tx * tw,
                src_y: ty * th,
                unit_w: tw,
                unit_h: th,
                plane_idx,
            });
        }
        return Ok(units);
    }

    let strip_offs = raw.usize_vec(buf, tag::STRIP_OFFSETS);
    let strip_counts = raw.usize_vec(buf, tag::STRIP_BYTE_COUNTS);
    let rps = raw.u32_first(buf, tag::ROWS_PER_STRIP).unwrap_or(raw_height as u32) as usize;
    let rps = rps.max(1).min(raw_height);
    let strips_per_plane = raw_height.div_ceil(rps);

    // Split huge single-strip uncompressed DNGs into 128-row work units so progress % & ETA stay responsive.
    let sample_cpp = if planar_config == 2 { 1 } else { cpp };
    if compression == 1
        && planar_config == 1
        && strip_offs.len() == 1
        && raw_height > 256
        && let Some(row_bytes) = row_byte_stride(raw_width, sample_cpp, bps)
    {
        let band_rows = 128usize;
        let base_off = strip_offs[0];
        let mut units = Vec::with_capacity(raw_height.div_ceil(band_rows));
        let mut y = 0usize;
        while y < raw_height {
            let h = band_rows.min(raw_height - y);
            units.push(WorkUnit {
                offset: base_off + y * row_bytes,
                byte_count: h * row_bytes,
                src_x: 0,
                src_y: y,
                unit_w: raw_width,
                unit_h: h,
                plane_idx: 0,
            });
            y += h;
        }
        return Ok(units);
    }

    let mut units = Vec::with_capacity(strip_offs.len());
    for (i, &off) in strip_offs.iter().enumerate() {
        let plane_idx = if planar_config == 2 { i / strips_per_plane.max(1) } else { 0 };
        let local_i = i % strips_per_plane.max(1);
        let y = local_i * rps;
        let h = rps.min(raw_height.saturating_sub(y)).max(1);
        let count = strip_counts.get(i).copied().unwrap_or_else(|| buf.len().saturating_sub(off));
        units.push(WorkUnit {
            offset: off,
            byte_count: count,
            src_x: 0,
            src_y: y,
            unit_w: raw_width,
            unit_h: h,
            plane_idx,
        });
    }
    Ok(units)
}

fn non_empty(v: Vec<usize>) -> Option<Vec<usize>> {
    if v.is_empty() { None } else { Some(v) }
}
