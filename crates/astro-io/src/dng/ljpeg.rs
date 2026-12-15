//! Pure-Rust, panic-free ITU-T T.81 Lossless JPEG (`SOF3`) decoder for DNG tiles/strips.
//!
//! Handles 2..=16 bit precisions, 1..=4 interleaved components (including Adobe split-Bayer 2-ch
//! and Apple ProRAW Linear 3-ch streams), all 8 lossless predictors, point transforms, and DRI/RST.

use crate::error::IoError;

#[derive(Debug, Clone, Copy)]
struct ComponentSpec {
    id: u8,
    dc_table: usize,
}

#[derive(Debug, Clone)]
struct HuffTable {
    bits: [u32; 17],
    huffval: [u8; 256],
    mincode: [i32; 17],
    maxcode: [i32; 17],
    valptr: [usize; 17],
    fast_bits: [u8; 256],
    fast_val: [u8; 256],
}

impl HuffTable {
    fn empty() -> Self {
        Self {
            bits: [0; 17],
            huffval: [0; 256],
            mincode: [0; 17],
            maxcode: [-1; 17],
            valptr: [0; 17],
            fast_bits: [0; 256],
            fast_val: [0; 256],
        }
    }

    fn build(bits: [u32; 17], huffval: [u8; 256]) -> Self {
        let mut tbl = Self::empty();
        tbl.bits = bits;
        tbl.huffval = huffval;
        let mut huffcode = [0_u32; 256];
        let mut huffsize = [0_u8; 256];
        let mut p = 0usize;
        for (l, &c) in bits.iter().enumerate().skip(1).take(16) {
            let count = (c as usize).min(256 - p);
            for _ in 0..count {
                huffsize[p] = l as u8;
                p += 1;
            }
        }
        let num_syms = p;
        let mut code = 0_u32;
        let mut si = if num_syms > 0 { huffsize[0] } else { 0 };
        p = 0;
        while p < num_syms {
            while p < num_syms && huffsize[p] == si {
                huffcode[p] = code;
                code = code.wrapping_add(1);
                p += 1;
            }
            if p >= num_syms {
                break;
            }
            while huffsize[p] > si {
                code <<= 1;
                si += 1;
            }
        }

        let mut j = 0usize;
        for l in 1..=16usize {
            if bits[l] == 0 {
                tbl.maxcode[l] = -1;
            } else {
                tbl.valptr[l] = j;
                tbl.mincode[l] = huffcode[j] as i32;
                j = (j + bits[l] as usize).min(num_syms);
                tbl.maxcode[l] = if j > 0 { huffcode[j - 1] as i32 } else { -1 };
            }
        }

        for idx in 0..num_syms {
            let len = huffsize[idx];
            if (1..=8).contains(&len) {
                let shift = 8 - len;
                let base = (huffcode[idx] << shift) as usize;
                let span = 1usize << shift;
                for off in 0..span {
                    if base + off < 256 {
                        tbl.fast_bits[base + off] = len;
                        tbl.fast_val[base + off] = huffval[idx];
                    }
                }
            }
        }
        tbl
    }
}

struct JpegBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u64,
    bit_cnt: u8,
}

impl<'a> JpegBitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    #[inline]
    fn fill(&mut self, needed: u8) {
        while self.bit_cnt < needed {
            let byte = if self.pos < self.data.len() {
                let b = self.data[self.pos];
                self.pos += 1;
                if b == 0xFF {
                    if self.pos < self.data.len() {
                        let next = self.data[self.pos];
                        if next == 0x00 {
                            self.pos += 1;
                            0xFF
                        } else if (0xD0..=0xD7).contains(&next) {
                            self.pos += 1;
                            0
                        } else {
                            // Encountered EOI or next marker: rewind slightly and pad zeros.
                            self.pos -= 1;
                            self.pos = self.data.len();
                            0
                        }
                    } else {
                        0
                    }
                } else {
                    b
                }
            } else {
                0
            };
            self.bit_buf = (self.bit_buf << 8) | u64::from(byte);
            self.bit_cnt += 8;
        }
    }

    #[inline]
    fn read_bits(&mut self, n: u8) -> u32 {
        if n == 0 {
            return 0;
        }
        self.fill(n);
        let shift = self.bit_cnt - n;
        let val = (self.bit_buf >> shift) & ((1_u64 << n) - 1);
        self.bit_cnt = shift;
        self.bit_buf &= (1_u64.checked_shl(u32::from(shift)).unwrap_or(0)).wrapping_sub(1);
        val as u32
    }

    #[inline]
    fn peek_byte(&mut self) -> u8 {
        self.fill(8);
        ((self.bit_buf >> (self.bit_cnt - 8)) & 0xFF) as u8
    }

    #[inline]
    fn consume_bits(&mut self, n: u8) {
        self.bit_cnt = self.bit_cnt.saturating_sub(n);
        self.bit_buf &= (1_u64.checked_shl(u32::from(self.bit_cnt)).unwrap_or(0)).wrapping_sub(1);
    }

    #[inline]
    fn decode_huff(&mut self, tbl: &HuffTable) -> u8 {
        let peek = self.peek_byte() as usize;
        let fast_len = tbl.fast_bits[peek];
        if fast_len > 0 {
            self.consume_bits(fast_len);
            return tbl.fast_val[peek];
        }
        let mut code: i32 = 0;
        for l in 1..=16usize {
            code = (code << 1) | (self.read_bits(1) as i32);
            if code <= tbl.maxcode[l] {
                let offset = (code - tbl.mincode[l]) as usize;
                let idx = (tbl.valptr[l] + offset).min(255);
                return tbl.huffval[idx];
            }
        }
        0
    }

    #[inline]
    fn decode_diff(&mut self, tbl: &HuffTable) -> i32 {
        let s = self.decode_huff(tbl);
        match s {
            0 => 0,
            16 => -32768,
            _ if s > 16 => 0,
            len => {
                let v = self.read_bits(len) as i32;
                let thresh = 1_i32 << (len - 1);
                if v < thresh {
                    v + ((-1_i32) << len) + 1
                } else {
                    v
                }
            }
        }
    }

    fn reset_for_restart(&mut self) {
        self.bit_buf = 0;
        self.bit_cnt = 0;
        if self.pos + 1 < self.data.len()
            && self.data[self.pos] == 0xFF
            && (0xD0..=0xD7).contains(&self.data[self.pos + 1])
        {
            self.pos += 2;
        }
    }
}

pub enum JpegStreamKind {
    Lossless,
    Lossy,
}

/// Sniffs whether a JPEG stream starts with Lossy (`SOF0/1/2`) vs Lossless (`SOF3`).
pub fn sniff_jpeg_stream_kind(src: &[u8]) -> Result<JpegStreamKind, IoError> {
    if src.len() < 4 || src[0] != 0xFF || src[1] != 0xD8 {
        return Err(IoError::CameraRaw("DNG JPEG tile missing SOI (0xFFD8) marker".to_owned()));
    }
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
            return Ok(JpegStreamKind::Lossless);
        }
        if matches!(m, 0xC0..=0xC2) {
            return Ok(JpegStreamKind::Lossy);
        }
        if matches!(m, 0xDA | 0xD9) {
            break;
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
    Err(IoError::CameraRaw("unsupported JPEG SOF marker in DNG stream".to_owned()))
}

pub struct LjpegFrame {
    pub width: usize,
    pub height: usize,
    pub components: usize,
    pub samples: Vec<u16>,
}

/// Decodes an ITU-T T.81 Lossless JPEG (`SOF3`) stream into interleaved `u16` samples.
pub fn decode_lossless_jpeg(src: &[u8], expected_height: usize) -> Result<LjpegFrame, IoError> {
    if src.len() < 4 || src[0] != 0xFF || src[1] != 0xD8 {
        return Err(IoError::CameraRaw("LJPEG stream does not start with SOI marker".to_owned()));
    }
    let mut pos = 2usize;
    let mut width = 0usize;
    let mut height = 0usize;
    let mut precision = 0u8;
    let mut specs: Vec<ComponentSpec> = Vec::new();
    let mut dhts = [
        HuffTable::empty(),
        HuffTable::empty(),
        HuffTable::empty(),
        HuffTable::empty(),
    ];
    let mut restart_interval = 0usize;
    let mut predictor = 1u8;
    let mut point_transform = 0u8;
    let mut scan_start = None;

    while pos + 1 < src.len() {
        while pos < src.len() && src[pos] != 0xFF {
            pos += 1;
        }
        while pos < src.len() && src[pos] == 0xFF {
            pos += 1;
        }
        if pos >= src.len() {
            break;
        }
        let marker = src[pos];
        pos += 1;
        if marker == 0 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if marker == 0xD9 {
            break;
        }
        let seg_len = read_u16_be(src, pos)? as usize;
        if seg_len < 2 || pos + seg_len > src.len() {
            return Err(IoError::CameraRaw("corrupt JPEG segment length in LJPEG stream".to_owned()));
        }
        let seg = &src[pos + 2..pos + seg_len];
        pos += seg_len;

        match marker {
            0xC3 => {
                if seg.len() < 6 {
                    return Err(IoError::CameraRaw("truncated SOF3 header".to_owned()));
                }
                precision = seg[0];
                height = u16::from_be_bytes([seg[1], seg[2]]) as usize;
                width = u16::from_be_bytes([seg[3], seg[4]]) as usize;
                let cps = seg[5] as usize;
                if !(2..=16).contains(&precision) || !(1..=4).contains(&cps) || seg.len() < 6 + cps * 3 {
                    return Err(IoError::CameraRaw(format!(
                        "unsupported LJPEG precision={precision} cps={cps}"
                    )));
                }
                specs.clear();
                for c in 0..cps {
                    specs.push(ComponentSpec {
                        id: seg[6 + c * 3],
                        dc_table: 0,
                    });
                }
            }
            0xC0..=0xC2 => {
                return Err(IoError::CameraRaw("expected lossless SOF3 JPEG but found lossy SOF".to_owned()));
            }
            0xC4 => {
                let mut dpos = 0usize;
                while dpos + 17 <= seg.len() {
                    let info = seg[dpos];
                    let tc_th = (info & 0x0F) as usize;
                    dpos += 1;
                    let mut bits = [0_u32; 17];
                    let mut total = 0usize;
                    for i in 1..=16 {
                        let c = seg[dpos + i - 1];
                        bits[i] = u32::from(c);
                        total += usize::from(c);
                    }
                    dpos += 16;
                    if dpos + total > seg.len() {
                        return Err(IoError::CameraRaw("truncated DHT table in LJPEG stream".to_owned()));
                    }
                    let mut huffval = [0_u8; 256];
                    for (k, &v) in seg[dpos..dpos + total].iter().take(256).enumerate() {
                        huffval[k] = v;
                    }
                    dpos += total;
                    if tc_th < 4 {
                        dhts[tc_th] = HuffTable::build(bits, huffval);
                    }
                }
            }
            0xDD => {
                if seg.len() >= 2 {
                    restart_interval = u16::from_be_bytes([seg[0], seg[1]]) as usize;
                }
            }
            0xDA => {
                if seg.is_empty() {
                    return Err(IoError::CameraRaw("truncated SOS marker in LJPEG".to_owned()));
                }
                let ns = seg[0] as usize;
                if ns != specs.len() || seg.len() < 4 + ns * 2 {
                    return Err(IoError::CameraRaw("invalid SOS component count in LJPEG".to_owned()));
                }
                for i in 0..ns {
                    let cid = seg[1 + i * 2];
                    let td = ((seg[2 + i * 2] >> 4) & 0x0F) as usize;
                    if let Some(spec) = specs.iter_mut().find(|s| s.id == cid) {
                        spec.dc_table = td.min(3);
                    } else if i < specs.len() {
                        specs[i].dc_table = td.min(3);
                    }
                }
                predictor = seg[1 + ns * 2];
                point_transform = seg[3 + ns * 2] & 0x0F;
                scan_start = Some(pos);
                break;
            }
            _ => {}
        }
    }

    let scan_off = scan_start.ok_or_else(|| IoError::CameraRaw("missing SOS marker in LJPEG".to_owned()))?;
    if height == 0 {
        height = expected_height;
    }
    let cps = specs.len();
    let total_samples = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(cps))
        .ok_or_else(|| IoError::CameraRaw("LJPEG dimensions overflow".to_owned()))?;
    if total_samples == 0 || total_samples > 256_000_000 {
        return Err(IoError::CameraRaw(format!("invalid LJPEG dimensions {width}x{height}x{cps}")));
    }

    let mut out = vec![0_u16; total_samples];
    let row_stride = width * cps;
    let init_pred = if precision > point_transform {
        1_i32 << (precision - point_transform - 1)
    } else {
        0
    };
    let mut reader = JpegBitReader::new(&src[scan_off..]);
    let mut restart_row_start = true;
    let mut mcu_count = 0usize;

    for y in 0..height {
        let row_base = y * row_stride;
        for x in 0..width {
            if restart_interval > 0 && mcu_count > 0 && mcu_count.is_multiple_of(restart_interval) {
                reader.reset_for_restart();
                restart_row_start = true;
            }
            let at_restart_origin = restart_row_start && x == 0;
            for (c, spec) in specs.iter().enumerate() {
                let pred = if at_restart_origin {
                    init_pred
                } else if y == 0 || restart_row_start {
                    i32::from(out[row_base + (x - 1) * cps + c])
                } else if x == 0 {
                    i32::from(out[row_base - row_stride + c])
                } else {
                    let ra = i32::from(out[row_base + (x - 1) * cps + c]);
                    let rb = i32::from(out[row_base - row_stride + x * cps + c]);
                    let rc = i32::from(out[row_base - row_stride + (x - 1) * cps + c]);
                    predict(predictor, ra, rb, rc)
                };
                let diff = reader.decode_diff(&dhts[spec.dc_table]);
                let raw_sample = pred.wrapping_add(diff) as u16;
                out[row_base + x * cps + c] = raw_sample;
            }
            mcu_count += 1;
        }
        restart_row_start = false;
    }

    if point_transform > 0 {
        for s in &mut out {
            *s = s.wrapping_shl(u32::from(point_transform));
        }
    }

    Ok(LjpegFrame {
        width,
        height,
        components: cps,
        samples: out,
    })
}

#[inline]
fn predict(predictor: u8, ra: i32, rb: i32, rc: i32) -> i32 {
    match predictor {
        0 => 0,
        1 => ra,
        2 => rb,
        3 => rc,
        4 => ra + rb - rc,
        5 => ra + ((rb - rc) >> 1),
        6 => rb + ((ra - rc) >> 1),
        7 => (ra + rb) >> 1,
        _ => ra,
    }
}

fn read_u16_be(src: &[u8], pos: usize) -> Result<u16, IoError> {
    let slice = src
        .get(pos..pos + 2)
        .ok_or_else(|| IoError::CameraRaw("unexpected EOF in JPEG marker header".to_owned()))?;
    Ok(u16::from_be_bytes([slice[0], slice[1]]))
}
