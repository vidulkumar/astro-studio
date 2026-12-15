//! Panic-free, bounds-checked TIFF/BigTIFF/DNG IFD reader supporting recursive `SubIFDs`.

use std::collections::{HashMap, HashSet};

use crate::error::IoError;

pub mod tag {
    pub const NEW_SUBFILE_TYPE: u16 = 254;
    pub const IMAGE_WIDTH: u16 = 256;
    pub const IMAGE_LENGTH: u16 = 257;
    pub const BITS_PER_SAMPLE: u16 = 258;
    pub const COMPRESSION: u16 = 259;
    pub const PHOTOMETRIC: u16 = 262;
    pub const MAKE: u16 = 271;
    pub const MODEL: u16 = 272;
    pub const STRIP_OFFSETS: u16 = 273;
    pub const ORIENTATION: u16 = 274;
    pub const SAMPLES_PER_PIXEL: u16 = 277;
    pub const ROWS_PER_STRIP: u16 = 278;
    pub const STRIP_BYTE_COUNTS: u16 = 279;
    pub const PLANAR_CONFIG: u16 = 284;
    pub const PREDICTOR: u16 = 317;
    pub const TILE_WIDTH: u16 = 322;
    pub const TILE_LENGTH: u16 = 323;
    pub const TILE_OFFSETS: u16 = 324;
    pub const TILE_BYTE_COUNTS: u16 = 325;
    pub const SUB_IFDS: u16 = 330;
    pub const SAMPLE_FORMAT: u16 = 339;
    pub const JPEG_INTERCHANGE_FORMAT: u16 = 513;
    pub const JPEG_INTERCHANGE_LENGTH: u16 = 514;
    pub const CFA_REPEAT_DIM: u16 = 33421;
    pub const CFA_PATTERN: u16 = 33422;
    pub const DNG_VERSION: u16 = 50706;
    pub const LINEARIZATION_TABLE: u16 = 50712;
    pub const BLACK_LEVEL_REPEAT_DIM: u16 = 50713;
    pub const BLACK_LEVEL: u16 = 50714;
    pub const WHITE_LEVEL: u16 = 50717;
    pub const AS_SHOT_NEUTRAL: u16 = 50728;
    pub const ACTIVE_AREA: u16 = 50829;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endian {
    Little,
    Big,
}

impl Endian {
    pub fn u16(self, buf: &[u8], off: usize) -> Option<u16> {
        let s = buf.get(off..off.checked_add(2)?)?;
        let arr: [u8; 2] = s.try_into().ok()?;
        Some(match self {
            Self::Little => u16::from_le_bytes(arr),
            Self::Big => u16::from_be_bytes(arr),
        })
    }

    pub fn i16(self, buf: &[u8], off: usize) -> Option<i16> {
        self.u16(buf, off).map(|v| v as i16)
    }

    pub fn u32(self, buf: &[u8], off: usize) -> Option<u32> {
        let s = buf.get(off..off.checked_add(4)?)?;
        let arr: [u8; 4] = s.try_into().ok()?;
        Some(match self {
            Self::Little => u32::from_le_bytes(arr),
            Self::Big => u32::from_be_bytes(arr),
        })
    }

    pub fn i32(self, buf: &[u8], off: usize) -> Option<i32> {
        self.u32(buf, off).map(|v| v as i32)
    }

    pub fn u64(self, buf: &[u8], off: usize) -> Option<u64> {
        let s = buf.get(off..off.checked_add(8)?)?;
        let arr: [u8; 8] = s.try_into().ok()?;
        Some(match self {
            Self::Little => u64::from_le_bytes(arr),
            Self::Big => u64::from_be_bytes(arr),
        })
    }

    pub fn f32(self, buf: &[u8], off: usize) -> Option<f32> {
        self.u32(buf, off).map(f32::from_bits)
    }

    pub fn f64(self, buf: &[u8], off: usize) -> Option<f64> {
        self.u64(buf, off).map(f64::from_bits)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TiffTagRef {
    pub field_type: u16,
    pub count: usize,
    pub value_offset: usize,
}

#[derive(Debug, Clone)]
pub struct TiffIfd {
    pub tags: HashMap<u16, TiffTagRef>,
    pub endian: Endian,
}

impl TiffIfd {
    pub fn tag(&self, id: u16) -> Option<TiffTagRef> {
        self.tags.get(&id).copied()
    }

    pub fn u32_first(&self, buf: &[u8], id: u16) -> Option<u32> {
        self.tag(id).and_then(|t| t.read_u64(buf, self.endian, 0)).and_then(|v| u32::try_from(v).ok())
    }

    pub fn u32_vec(&self, buf: &[u8], id: u16) -> Vec<u32> {
        let Some(t) = self.tag(id) else {
            return Vec::new();
        };
        let cap = t.count.min(1_048_576);
        let mut out = Vec::with_capacity(cap);
        for i in 0..cap {
            let Some(v) = t.read_u64(buf, self.endian, i) else {
                break;
            };
            if let Ok(u) = u32::try_from(v) {
                out.push(u);
            }
        }
        out
    }

    pub fn usize_vec(&self, buf: &[u8], id: u16) -> Vec<usize> {
        let Some(t) = self.tag(id) else {
            return Vec::new();
        };
        let cap = t.count.min(1_048_576);
        let mut out = Vec::with_capacity(cap);
        for i in 0..cap {
            let Some(v) = t.read_u64(buf, self.endian, i) else {
                break;
            };
            if let Ok(u) = usize::try_from(v) {
                out.push(u);
            }
        }
        out
    }

    pub fn f32_vec(&self, buf: &[u8], id: u16) -> Vec<f32> {
        let Some(t) = self.tag(id) else {
            return Vec::new();
        };
        let cap = t.count.min(4096);
        let mut out = Vec::with_capacity(cap);
        for i in 0..cap {
            if let Some(v) = t.read_f32(buf, self.endian, i) {
                out.push(v);
            }
        }
        out
    }

    pub fn ascii_string(&self, buf: &[u8], id: u16) -> Option<String> {
        let t = self.tag(id)?;
        let len = t.count.min(1024);
        let slice = buf.get(t.value_offset..t.value_offset.checked_add(len)?)?;
        let trimmed = slice.split(|&b| b == 0).next().unwrap_or(slice);
        Some(String::from_utf8_lossy(trimmed).trim().to_owned())
    }

    pub fn bytes_raw<'a>(&self, buf: &'a [u8], id: u16) -> Option<&'a [u8]> {
        let t = self.tag(id)?;
        let len = t.count.min(256);
        buf.get(t.value_offset..t.value_offset.checked_add(len)?)
    }
}

fn type_elem_size(field_type: u16) -> Option<usize> {
    match field_type {
        1 | 2 | 6 | 7 => Some(1),      // BYTE, ASCII, SBYTE, UNDEFINED
        3 | 8 => Some(2),              // SHORT, SSHORT
        4 | 9 | 11 | 13 => Some(4),    // LONG, SLONG, FLOAT, IFD
        5 | 10 | 12 | 16 | 17 | 18 => Some(8), // RATIONAL, SRATIONAL, DOUBLE, LONG8, SLONG8, IFD8
        _ => None,
    }
}

impl TiffTagRef {
    fn elem_offset(&self, index: usize) -> Option<usize> {
        if index >= self.count {
            return None;
        }
        let sz = type_elem_size(self.field_type)?;
        self.value_offset.checked_add(index.checked_mul(sz)?)
    }

    pub fn read_u64(&self, buf: &[u8], e: Endian, index: usize) -> Option<u64> {
        let off = self.elem_offset(index)?;
        match self.field_type {
            1 | 7 => buf.get(off).copied().map(u64::from),
            3 => e.u16(buf, off).map(u64::from),
            4 | 13 => e.u32(buf, off).map(u64::from),
            16 | 18 => e.u64(buf, off),
            6 => buf.get(off).map(|&b| ((b as i8).max(0)) as u64),
            8 => e.i16(buf, off).map(|v| v.max(0) as u64),
            9 => e.i32(buf, off).map(|v| v.max(0) as u64),
            5 => {
                let num = e.u32(buf, off)? as f64;
                let den = e.u32(buf, off + 4)? as f64;
                if den == 0.0 { Some(0) } else { Some((num / den).max(0.0).round() as u64) }
            }
            _ => None,
        }
    }

    pub fn read_f32(&self, buf: &[u8], e: Endian, index: usize) -> Option<f32> {
        let off = self.elem_offset(index)?;
        match self.field_type {
            1 | 7 => buf.get(off).copied().map(f32::from),
            3 => e.u16(buf, off).map(f32::from),
            4 | 13 => e.u32(buf, off).map(|v| v as f32),
            6 => buf.get(off).map(|&b| f32::from(b as i8)),
            8 => e.i16(buf, off).map(f32::from),
            9 => e.i32(buf, off).map(|v| v as f32),
            11 => e.f32(buf, off),
            12 => e.f64(buf, off).map(|v| v as f32),
            5 => {
                let num = e.u32(buf, off)? as f64;
                let den = e.u32(buf, off + 4)? as f64;
                Some(if den == 0.0 { 0.0 } else { (num / den) as f32 })
            }
            10 => {
                let num = e.i32(buf, off)? as f64;
                let den = e.i32(buf, off + 4)? as f64;
                Some(if den == 0.0 { 0.0 } else { (num / den) as f32 })
            }
            _ => None,
        }
    }
}

pub struct TiffDocument {
    pub endian: Endian,
    pub ifds: Vec<TiffIfd>,
}

impl TiffDocument {
    pub fn parse(buf: &[u8]) -> Result<Self, IoError> {
        if buf.len() < 8 {
            return Err(IoError::CameraRaw("DNG/TIFF file is shorter than 8 bytes".to_owned()));
        }
        let endian = match &buf[0..2] {
            b"II" => Endian::Little,
            b"MM" => Endian::Big,
            _ => return Err(IoError::CameraRaw("missing II/MM TIFF byte-order header".to_owned())),
        };
        let magic = endian.u16(buf, 2).unwrap_or(0);
        let (bigtiff, first_ifd) = match magic {
            42 => {
                let off = endian.u32(buf, 4).unwrap_or(0) as usize;
                (false, off)
            }
            43 => {
                if buf.len() < 16 {
                    return Err(IoError::CameraRaw("truncated BigTIFF header".to_owned()));
                }
                let off = usize::try_from(endian.u64(buf, 8).unwrap_or(0))
                    .map_err(|_| IoError::CameraRaw("BigTIFF offset overflow".to_owned()))?;
                (true, off)
            }
            other => {
                return Err(IoError::CameraRaw(format!(
                    "invalid TIFF version magic {other} (expected 42 or 43)"
                )));
            }
        };

        let mut ifds = Vec::new();
        let mut visited = HashSet::new();
        collect_ifd_chain(buf, endian, bigtiff, first_ifd, 0, &mut visited, &mut ifds);
        if ifds.is_empty() {
            return Err(IoError::CameraRaw("no valid TIFF IFDs found in DNG".to_owned()));
        }
        Ok(Self { endian, ifds })
    }

    pub fn root(&self) -> &TiffIfd {
        &self.ifds[0]
    }

    pub fn find_tag_u32(&self, buf: &[u8], raw_ifd: &TiffIfd, tag_id: u16) -> Option<u32> {
        raw_ifd
            .u32_first(buf, tag_id)
            .or_else(|| self.root().u32_first(buf, tag_id))
    }

    pub fn find_tag_ascii(&self, buf: &[u8], raw_ifd: &TiffIfd, tag_id: u16) -> Option<String> {
        raw_ifd
            .ascii_string(buf, tag_id)
            .or_else(|| self.root().ascii_string(buf, tag_id))
    }

    pub fn find_tag_f32_vec(&self, buf: &[u8], raw_ifd: &TiffIfd, tag_id: u16) -> Vec<f32> {
        let v = raw_ifd.f32_vec(buf, tag_id);
        if v.is_empty() {
            self.root().f32_vec(buf, tag_id)
        } else {
            v
        }
    }

    /// Selects the highest-resolution full-frame RAW IFD (preferring `NewSubFileType & 1 == 0`).
    pub fn select_raw_ifd(&self, buf: &[u8]) -> Option<usize> {
        let mut best: Option<(u8, u64, usize)> = None;
        for (idx, ifd) in self.ifds.iter().enumerate() {
            let w = ifd.u32_first(buf, tag::IMAGE_WIDTH).unwrap_or(0) as u64;
            let h = ifd.u32_first(buf, tag::IMAGE_LENGTH).unwrap_or(0) as u64;
            if w == 0 || h == 0 || ifd.tag(tag::COMPRESSION).is_none() {
                continue;
            }
            let has_data = !ifd.usize_vec(buf, tag::STRIP_OFFSETS).is_empty()
                || !ifd.usize_vec(buf, tag::TILE_OFFSETS).is_empty();
            if !has_data {
                continue;
            }
            let subfile = ifd.u32_first(buf, tag::NEW_SUBFILE_TYPE).unwrap_or(0);
            let photo = ifd.u32_first(buf, tag::PHOTOMETRIC).unwrap_or(0);
            let full_res_bonus: u8 = if (subfile & 1) == 0 { 2 } else { 0 };
            let raw_photo_bonus: u8 = if matches!(photo, 32803 | 34892 | 1) { 1 } else { 0 };
            let tier = full_res_bonus + raw_photo_bonus;
            let area = w.saturating_mul(h);
            let replace = match best {
                None => true,
                Some((bt, ba, _)) => tier > bt || (tier == bt && area > ba),
            };
            if replace {
                best = Some((tier, area, idx));
            }
        }
        best.map(|(_, _, idx)| idx)
    }

    /// Locates a fallback embedded JPEG thumbnail/preview IFD (used when raw payload uses JPEG-XL).
    pub fn select_jpeg_preview_ifd(&self, buf: &[u8], exclude_idx: usize) -> Option<(usize, usize)> {
        let mut best: Option<(u64, usize, usize)> = None;
        for (idx, ifd) in self.ifds.iter().enumerate() {
            if idx == exclude_idx {
                continue;
            }
            if let (Some(off), Some(len)) = (
                ifd.u32_first(buf, tag::JPEG_INTERCHANGE_FORMAT).map(|v| v as usize),
                ifd.u32_first(buf, tag::JPEG_INTERCHANGE_LENGTH).map(|v| v as usize),
            ) && off.checked_add(len).is_some_and(|e| e <= buf.len())
                && buf.get(off..off + 2) == Some(&[0xFF, 0xD8])
            {
                let area = len as u64;
                if best.is_none_or(|(ba, _, _)| area > ba) {
                    best = Some((area, off, len));
                }
            }

            let comp = ifd.u32_first(buf, tag::COMPRESSION).unwrap_or(0);
            if matches!(comp, 6 | 7)
                && let Some(off) = ifd.usize_vec(buf, tag::STRIP_OFFSETS).first().copied()
                && let Some(len) = ifd.usize_vec(buf, tag::STRIP_BYTE_COUNTS).first().copied()
                && off.checked_add(len).is_some_and(|e| e <= buf.len())
                && buf.get(off..off + 2) == Some(&[0xFF, 0xD8])
                && !is_lossless_jpeg_stream(&buf[off..off + len])
            {
                let w = ifd.u32_first(buf, tag::IMAGE_WIDTH).unwrap_or(1) as u64;
                let h = ifd.u32_first(buf, tag::IMAGE_LENGTH).unwrap_or(1) as u64;
                let area = w.saturating_mul(h).max(len as u64);
                if best.is_none_or(|(ba, _, _)| area > ba) {
                    best = Some((area, off, len));
                }
            }
        }
        best.map(|(_, off, len)| (off, len))
    }
}

fn is_lossless_jpeg_stream(src: &[u8]) -> bool {
    let mut i = 2usize;
    while i + 1 < src.len() {
        if src[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < src.len() && src[i] == 0xFF {
            i += 1;
        }
        if i >= src.len() {
            break;
        }
        let m = src[i];
        i += 1;
        if m == 0xC3 {
            return true;
        }
        if matches!(m, 0xC0 | 0xC1 | 0xC2 | 0xDA | 0xD9) {
            return false;
        }
        if m == 0 || (0xD0..=0xD8).contains(&m) {
            continue;
        }
        let Some(seg_len) = src.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize) else {
            break;
        };
        if seg_len < 2 || i + seg_len > src.len() {
            break;
        }
        i += seg_len;
    }
    false
}

fn collect_ifd_chain(
    buf: &[u8],
    endian: Endian,
    bigtiff: bool,
    mut offset: usize,
    depth: u8,
    visited: &mut HashSet<usize>,
    out: &mut Vec<TiffIfd>,
) {
    if depth > 8 {
        return;
    }
    for _ in 0..64 {
        if offset == 0 || offset >= buf.len() || out.len() >= 128 || !visited.insert(offset) {
            break;
        }
        let Some((ifd, next_off, sub_offsets)) = parse_single_ifd(buf, endian, bigtiff, offset, depth)
        else {
            break;
        };
        out.push(ifd);
        for sub in sub_offsets {
            collect_ifd_chain(buf, endian, bigtiff, sub, depth + 1, visited, out);
        }
        offset = next_off;
    }
}

fn parse_single_ifd(
    buf: &[u8],
    endian: Endian,
    bigtiff: bool,
    offset: usize,
    _depth: u8,
) -> Option<(TiffIfd, usize, Vec<usize>)> {
    let inline_cap = if bigtiff { 8 } else { 4 };
    let entry_size = if bigtiff { 20 } else { 12 };
    let (count_entries, entries_start) = if bigtiff {
        let c = usize::try_from(endian.u64(buf, offset)?).ok()?;
        (c, offset.checked_add(8)?)
    } else {
        let c = endian.u16(buf, offset)? as usize;
        (c, offset.checked_add(2)?)
    };
    if count_entries > 4096 {
        return None;
    }
    let next_pos = entries_start.checked_add(count_entries.checked_mul(entry_size)?)?;
    let next_off = if bigtiff {
        usize::try_from(endian.u64(buf, next_pos)?).ok()?
    } else {
        endian.u32(buf, next_pos)? as usize
    };

    let mut tags = HashMap::with_capacity(count_entries);
    for i in 0..count_entries {
        let eoff = entries_start + i * entry_size;
        let tag_id = endian.u16(buf, eoff)?;
        let field_type = endian.u16(buf, eoff + 2)?;
        let count = if bigtiff {
            usize::try_from(endian.u64(buf, eoff + 4)?).unwrap_or(0)
        } else {
            endian.u32(buf, eoff + 4)? as usize
        };
        let inline_off = eoff + if bigtiff { 12 } else { 8 };
        let elem_sz = type_elem_size(field_type).unwrap_or(1);
        let total_bytes = count.saturating_mul(elem_sz);
        let value_offset = if total_bytes <= inline_cap {
            inline_off
        } else if bigtiff {
            usize::try_from(endian.u64(buf, inline_off)?).unwrap_or(0)
        } else {
            endian.u32(buf, inline_off)? as usize
        };
        if value_offset < buf.len() {
            tags.insert(
                tag_id,
                TiffTagRef {
                    field_type,
                    count,
                    value_offset,
                },
            );
        }
    }

    let ifd = TiffIfd { tags, endian };
    let sub_offsets = ifd.usize_vec(buf, tag::SUB_IFDS);
    Some((ifd, next_off, sub_offsets))
}
