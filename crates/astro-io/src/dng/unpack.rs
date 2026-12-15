//! Sample unpacking (8/10/12/14/16/24/32-bit int and IEEE float) and TIFF Deflate/Predictor
//! reversal for DNG strips and tiles.

use std::io::Read;

use flate2::read::ZlibDecoder;

use super::tiff_parser::Endian;
use crate::error::IoError;

const MAX_INFLATED_TILE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleKind {
    UnsignedInt,
    SignedInt,
    Float,
}

pub fn inflate_zlib(src: &[u8], expected_min: usize) -> Result<Vec<u8>, IoError> {
    let mut decoder = ZlibDecoder::new(src).take(MAX_INFLATED_TILE_BYTES as u64 + 1);
    let mut out = Vec::with_capacity(expected_min.min(MAX_INFLATED_TILE_BYTES));
    decoder
        .read_to_end(&mut out)
        .map_err(|e| IoError::CameraRaw(format!("DNG Deflate decompression failed: {e}")))?;
    if out.len() > MAX_INFLATED_TILE_BYTES {
        return Err(IoError::CameraRaw("DNG Deflate tile exceeds 64 MB limit".to_owned()));
    }
    Ok(out)
}

/// Reverses TIFF `Predictor` (`2` horizontal int delta, `3` floating-point byte-plane delta).
#[allow(clippy::too_many_arguments)]
pub fn apply_tiff_predictor_and_unpack(
    raw_bytes: &mut [u8],
    tile_w: usize,
    tile_h: usize,
    cpp: usize,
    bps: u16,
    sample_kind: SampleKind,
    predictor: u32,
    endian: Endian,
) -> Result<Vec<f32>, IoError> {
    if predictor == 3 && sample_kind == SampleKind::Float {
        return unpack_predictor3_float(raw_bytes, tile_w, tile_h, cpp, bps);
    }
    if predictor == 2 {
        reverse_predictor2_rows(raw_bytes, tile_w, tile_h, cpp, bps, endian);
    }
    unpack_uncompressed_samples(raw_bytes, tile_w, tile_h, cpp, bps, sample_kind, endian)
}

fn reverse_predictor2_rows(
    buf: &mut [u8],
    tile_w: usize,
    tile_h: usize,
    cpp: usize,
    bps: u16,
    endian: Endian,
) {
    let spp = tile_w * cpp;
    match bps {
        8 => {
            for y in 0..tile_h {
                let Some(row) = buf.get_mut(y * spp..(y + 1) * spp) else { break };
                for i in cpp..spp {
                    row[i] = row[i].wrapping_add(row[i - cpp]);
                }
            }
        }
        16 => {
            let row_bytes = spp * 2;
            for y in 0..tile_h {
                let Some(row) = buf.get_mut(y * row_bytes..(y + 1) * row_bytes) else { break };
                for s in cpp..spp {
                    let prev_off = (s - cpp) * 2;
                    let cur_off = s * 2;
                    let prev = match endian {
                        Endian::Little => u16::from_le_bytes([row[prev_off], row[prev_off + 1]]),
                        Endian::Big => u16::from_be_bytes([row[prev_off], row[prev_off + 1]]),
                    };
                    let delta = match endian {
                        Endian::Little => u16::from_le_bytes([row[cur_off], row[cur_off + 1]]),
                        Endian::Big => u16::from_be_bytes([row[cur_off], row[cur_off + 1]]),
                    };
                    let val = prev.wrapping_add(delta);
                    let out = match endian {
                        Endian::Little => val.to_le_bytes(),
                        Endian::Big => val.to_be_bytes(),
                    };
                    row[cur_off] = out[0];
                    row[cur_off + 1] = out[1];
                }
            }
        }
        32 => {
            let row_bytes = spp * 4;
            for y in 0..tile_h {
                let Some(row) = buf.get_mut(y * row_bytes..(y + 1) * row_bytes) else { break };
                for s in cpp..spp {
                    let po = (s - cpp) * 4;
                    let co = s * 4;
                    let prev = match endian {
                        Endian::Little => u32::from_le_bytes([row[po], row[po + 1], row[po + 2], row[po + 3]]),
                        Endian::Big => u32::from_be_bytes([row[po], row[po + 1], row[po + 2], row[po + 3]]),
                    };
                    let delta = match endian {
                        Endian::Little => u32::from_le_bytes([row[co], row[co + 1], row[co + 2], row[co + 3]]),
                        Endian::Big => u32::from_be_bytes([row[co], row[co + 1], row[co + 2], row[co + 3]]),
                    };
                    let val = prev.wrapping_add(delta);
                    let out = match endian {
                        Endian::Little => val.to_le_bytes(),
                        Endian::Big => val.to_be_bytes(),
                    };
                    row[co..co + 4].copy_from_slice(&out);
                }
            }
        }
        _ => {}
    }
}

fn unpack_predictor3_float(
    buf: &mut [u8],
    tile_w: usize,
    tile_h: usize,
    cpp: usize,
    bps: u16,
) -> Result<Vec<f32>, IoError> {
    let byte_width = match bps {
        16 => 2usize,
        24 => 3usize,
        32 => 4usize,
        other => {
            return Err(IoError::CameraRaw(format!(
                "DNG float Predictor=3 unsupported bit depth {other}"
            )));
        }
    };
    let spp = tile_w * cpp;
    let row_bytes = spp * byte_width;
    let mut out = vec![0.0_f32; spp * tile_h];

    for y in 0..tile_h {
        let Some(row) = buf.get_mut(y * row_bytes..(y + 1) * row_bytes) else {
            return Err(IoError::CameraRaw("truncated Predictor=3 float DNG strip/tile".to_owned()));
        };
        for i in cpp..row_bytes {
            row[i] = row[i].wrapping_add(row[i - cpp]);
        }
        let dst = &mut out[y * spp..(y + 1) * spp];
        match byte_width {
            4 => {
                for s in 0..spp {
                    let b0 = row[s];
                    let b1 = row[spp + s];
                    let b2 = row[2 * spp + s];
                    let b3 = row[3 * spp + s];
                    dst[s] = f32::from_be_bytes([b0, b1, b2, b3]);
                }
            }
            3 => {
                for s in 0..spp {
                    dst[s] = f24_be_to_f32(row[s], row[spp + s], row[2 * spp + s]);
                }
            }
            2 => {
                for s in 0..spp {
                    dst[s] = f16_to_f32(u16::from_be_bytes([row[s], row[spp + s]]));
                }
            }
            _ => unreachable!(),
        }
    }
    Ok(out)
}

/// Unpacks an uncompressed tile or row band (`8`, `10`, `12`, `14`, `16`, `24`, `32` bps).
pub fn unpack_uncompressed_samples(
    src: &[u8],
    tile_w: usize,
    tile_h: usize,
    cpp: usize,
    bps: u16,
    sample_kind: SampleKind,
    endian: Endian,
) -> Result<Vec<f32>, IoError> {
    let spp = tile_w * cpp;
    let total = spp * tile_h;
    let mut out = vec![0.0_f32; total];

    match (bps, sample_kind) {
        (8, SampleKind::UnsignedInt) => {
            if src.len() < total {
                return Err(truncated(total, src.len()));
            }
            for (d, &b) in out.iter_mut().zip(src.iter()) {
                *d = f32::from(b);
            }
        }
        (10, _) => unpack_packed_msb(src, spp, tile_h, 10, &mut out)?,
        (12, _) => unpack_packed_msb(src, spp, tile_h, 12, &mut out)?,
        (14, _) => unpack_packed_msb(src, spp, tile_h, 14, &mut out)?,
        (16, SampleKind::Float) => {
            let need = total * 2;
            if src.len() < need {
                return Err(truncated(need, src.len()));
            }
            for (d, ch) in out.iter_mut().zip(src.as_chunks::<2>().0.iter()) {
                let bits = match endian {
                    Endian::Little => u16::from_le_bytes(*ch),
                    Endian::Big => u16::from_be_bytes(*ch),
                };
                *d = f16_to_f32(bits);
            }
        }
        (16, SampleKind::SignedInt) => {
            let need = total * 2;
            if src.len() < need {
                return Err(truncated(need, src.len()));
            }
            for (d, ch) in out.iter_mut().zip(src.as_chunks::<2>().0.iter()) {
                let v = match endian {
                    Endian::Little => i16::from_le_bytes(*ch),
                    Endian::Big => i16::from_be_bytes(*ch),
                };
                *d = f32::from(v.max(0));
            }
        }
        (16, SampleKind::UnsignedInt) => {
            let need = total * 2;
            if src.len() < need {
                return Err(truncated(need, src.len()));
            }
            for (d, ch) in out.iter_mut().zip(src.as_chunks::<2>().0.iter()) {
                let v = match endian {
                    Endian::Little => u16::from_le_bytes(*ch),
                    Endian::Big => u16::from_be_bytes(*ch),
                };
                *d = f32::from(v);
            }
        }
        (24, SampleKind::Float) => {
            let need = total * 3;
            if src.len() < need {
                return Err(truncated(need, src.len()));
            }
            for (d, ch) in out.iter_mut().zip(src.as_chunks::<3>().0.iter()) {
                *d = match endian {
                    Endian::Big => f24_be_to_f32(ch[0], ch[1], ch[2]),
                    Endian::Little => f24_be_to_f32(ch[2], ch[1], ch[0]),
                };
            }
        }
        (32, SampleKind::Float) => {
            let need = total * 4;
            if src.len() < need {
                return Err(truncated(need, src.len()));
            }
            for (d, ch) in out.iter_mut().zip(src.as_chunks::<4>().0.iter()) {
                *d = match endian {
                    Endian::Little => f32::from_le_bytes(*ch),
                    Endian::Big => f32::from_be_bytes(*ch),
                };
            }
        }
        (32, SampleKind::UnsignedInt) => {
            let need = total * 4;
            if src.len() < need {
                return Err(truncated(need, src.len()));
            }
            for (d, ch) in out.iter_mut().zip(src.as_chunks::<4>().0.iter()) {
                let v = match endian {
                    Endian::Little => u32::from_le_bytes(*ch),
                    Endian::Big => u32::from_be_bytes(*ch),
                };
                *d = v as f32;
            }
        }
        (other, kind) => {
            return Err(IoError::CameraRaw(format!(
                "unsupported DNG sample depth {other}-bit ({kind:?})"
            )));
        }
    }

    Ok(out)
}

pub fn row_byte_stride(tile_w: usize, cpp: usize, bps: u16) -> Option<usize> {
    let bits_per_row = tile_w.checked_mul(cpp)?.checked_mul(usize::from(bps))?;
    Some(bits_per_row.div_ceil(8))
}

fn unpack_packed_msb(
    src: &[u8],
    spp: usize,
    rows: usize,
    bps: u8,
    out: &mut [f32],
) -> Result<(), IoError> {
    let row_bytes = (spp * usize::from(bps)).div_ceil(8);
    let need = row_bytes.saturating_mul(rows);
    if src.len() < need {
        return Err(truncated(need, src.len()));
    }
    let mask = (1_u64 << bps) - 1;
    for y in 0..rows {
        let row_src = &src[y * row_bytes..(y + 1) * row_bytes];
        let row_dst = &mut out[y * spp..(y + 1) * spp];
        let mut bit_buf = 0_u64;
        let mut bit_cnt = 0_u8;
        let mut bpos = 0usize;
        for d in row_dst.iter_mut() {
            while bit_cnt < bps {
                let next = if bpos < row_src.len() {
                    let b = row_src[bpos];
                    bpos += 1;
                    b
                } else {
                    0
                };
                bit_buf = (bit_buf << 8) | u64::from(next);
                bit_cnt += 8;
            }
            bit_cnt -= bps;
            let v = (bit_buf >> bit_cnt) & mask;
            bit_buf &= (1_u64.checked_shl(u32::from(bit_cnt)).unwrap_or(0)).wrapping_sub(1);
            *d = v as f32;
        }
    }
    Ok(())
}

fn truncated(expected: usize, actual: usize) -> IoError {
    IoError::TruncatedData { expected, actual }
}

fn f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exp = u32::from((bits >> 10) & 0x1F);
    let frac = u32::from(bits & 0x03FF);
    if exp == 0 {
        if frac == 0 {
            return f32::from_bits(sign);
        }
        let mut m = frac;
        let mut e = -14_i32;
        while (m & 0x0400) == 0 {
            m <<= 1;
            e -= 1;
        }
        let exp32 = ((e + 127) as u32) << 23;
        let frac32 = (m & 0x03FF) << 13;
        return f32::from_bits(sign | exp32 | frac32);
    }
    if exp == 31 {
        return 0.0;
    }
    let exp32 = (exp + 127 - 15) << 23;
    f32::from_bits(sign | exp32 | (frac << 13))
}

fn f24_be_to_f32(b0: u8, b1: u8, b2: u8) -> f32 {
    let u = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
    let sign = (u >> 23) << 31;
    let exp = (u >> 16) & 0x7F;
    let frac = u & 0xFFFF;
    if exp == 0 {
        return 0.0;
    }
    if exp == 0x7F {
        return 0.0;
    }
    let exp32 = (exp + 127 - 63) << 23;
    f32::from_bits(sign | exp32 | (frac << 7))
}
