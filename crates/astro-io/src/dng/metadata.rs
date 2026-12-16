//! DNG metadata helpers: ActiveArea bounds, black/white levels, Bayer CFA mapping,
//! white balance coefficients, linearization LUTs, and EXIF orientation normalization.

use astro_core::{AstroImage, BayerPattern};

use crate::error::IoError;
use super::tiff_parser::{TiffDocument, TiffIfd, tag};
use super::unpack::SampleKind;

#[derive(Debug, Clone)]
pub(super) struct ActiveRect {
    pub(super) top: usize,
    pub(super) left: usize,
    pub(super) width: usize,
    pub(super) height: usize,
}

#[derive(Debug, Clone)]
pub(super) struct DngLevels {
    pub(super) black: [f32; 4],
    pub(super) range: [f32; 4],
    pub(super) repeat_rows: usize,
    pub(super) repeat_cols: usize,
}

impl DngLevels {
    pub(super) fn from_ifds(
        doc: &TiffDocument,
        raw: &TiffIfd,
        buf: &[u8],
        bps: u16,
        sample_kind: SampleKind,
    ) -> Self {
        let is_float = sample_kind == SampleKind::Float;
        let bl = doc.find_tag_f32_vec(buf, raw, tag::BLACK_LEVEL);
        let bl_dim = raw.u32_vec(buf, tag::BLACK_LEVEL_REPEAT_DIM);
        let repeat_rows = bl_dim.first().copied().unwrap_or(1).clamp(1, 2) as usize;
        let repeat_cols = bl_dim.get(1).copied().unwrap_or(1).clamp(1, 2) as usize;

        let mut black = [0.0_f32; 4];
        if !bl.is_empty() {
            for (i, b) in black.iter_mut().enumerate() {
                *b = bl.get(i).copied().unwrap_or(bl[0]);
            }
        }

        let wl = doc.find_tag_f32_vec(buf, raw, tag::WHITE_LEVEL);
        let default_white = if is_float {
            1.0
        } else {
            ((1_u64 << bps.clamp(1, 31)) - 1) as f32
        };
        let mut range = [1.0_f32; 4];
        for (i, r) in range.iter_mut().enumerate() {
            let w = wl.get(i).or_else(|| wl.first()).copied().unwrap_or(default_white);
            *r = (w - black[i]).max(if is_float { 1e-6 } else { 1.0 });
        }

        Self {
            black,
            range,
            repeat_rows,
            repeat_cols,
        }
    }

    #[inline]
    pub(super) fn normalize_at(&self, ay: usize, ax: usize, comp: usize, raw_val: f32) -> f32 {
        let idx = if self.repeat_rows > 1 || self.repeat_cols > 1 {
            (ay % self.repeat_rows) * self.repeat_cols + (ax % self.repeat_cols)
        } else {
            comp.min(3)
        };
        let b = self.black[idx.min(3)];
        let r = self.range[idx.min(3)];
        ((raw_val - b) / r).max(0.0)
    }
}

pub(super) struct CfaMeta {
    pub(super) bayer: Option<BayerPattern>,
    pub(super) dim: (usize, usize),
    pub(super) bytes: [u8; 4],
}

pub(super) fn compute_active_rect(
    raw: &TiffIfd,
    buf: &[u8],
    width: usize,
    height: usize,
) -> ActiveRect {
    let aa = raw.u32_vec(buf, tag::ACTIVE_AREA);
    if aa.len() >= 4 {
        let top = (aa[0] as usize).min(height);
        let left = (aa[1] as usize).min(width);
        let bottom = (aa[2] as usize).min(height);
        let right = (aa[3] as usize).min(width);
        if bottom > top && right > left {
            return ActiveRect {
                top,
                left,
                width: right - left,
                height: bottom - top,
            };
        }
    }
    ActiveRect {
        top: 0,
        left: 0,
        width,
        height,
    }
}

pub(super) fn parse_cfa_info(
    raw: &TiffIfd,
    buf: &[u8],
    active_top: usize,
    active_left: usize,
) -> Result<CfaMeta, IoError> {
    let dim = raw.u32_vec(buf, tag::CFA_REPEAT_DIM);
    let rows = dim.first().copied().unwrap_or(2) as usize;
    let cols = dim.get(1).copied().unwrap_or(2) as usize;
    let pat = raw.bytes_raw(buf, tag::CFA_PATTERN).unwrap_or(&[0, 1, 1, 2]);
    if rows != 2 || cols != 2 || pat.len() < 4 {
        return Err(IoError::CameraRaw(format!(
            "CFA layout {rows}x{cols} is not a 2x2 Bayer mosaic"
        )));
    }
    let raw_bytes = [pat[0], pat[1], pat[2], pat[3]];
    let site = |r: usize, c: usize| -> char {
        let idx = ((r + active_top) & 1) * 2 + ((c + active_left) & 1);
        match raw_bytes[idx] {
            0 => 'R',
            2 => 'B',
            _ => 'G',
        }
    };
    let code: String = [site(0, 0), site(0, 1), site(1, 0), site(1, 1)].iter().collect();
    let bayer = match code.as_str() {
        "RGGB" => BayerPattern::Rggb,
        "BGGR" => BayerPattern::Bggr,
        "GRBG" => BayerPattern::Grbg,
        "GBRG" => BayerPattern::Gbrg,
        other => {
            return Err(IoError::CameraRaw(format!(
                "unsupported 2x2 CFA color pattern '{other}'"
            )));
        }
    };
    Ok(CfaMeta {
        bayer: Some(bayer),
        dim: (rows, cols),
        bytes: raw_bytes,
    })
}

#[inline]
pub(super) fn cfa_color_at_raw(
    dim: (usize, usize),
    pat: &[u8; 4],
    row: usize,
    col: usize,
) -> usize {
    let idx = (row % dim.0) * dim.1 + (col % dim.1);
    usize::from(pat[idx.min(3)]).min(3)
}

pub(super) fn compute_wb_gains(neutral: Vec<f32>) -> [f32; 4] {
    if neutral.len() < 3 {
        return [1.0; 4];
    }
    let coeffs = [
        if neutral[0] > 0.0 { 1.0 / neutral[0] } else { 0.0 },
        if neutral[1] > 0.0 { 1.0 / neutral[1] } else { 0.0 },
        if neutral[2] > 0.0 { 1.0 / neutral[2] } else { 0.0 },
    ];
    let g = coeffs[1];
    if !g.is_finite() || g <= 0.0 || coeffs.iter().any(|c| !c.is_finite() || *c <= 0.0) {
        return [1.0; 4];
    }
    [coeffs[0] / g, 1.0, coeffs[2] / g, 1.0]
}

#[inline]
pub(super) fn lookup_linearize(lut: &[f32], val: f32) -> f32 {
    if lut.is_empty() {
        return val;
    }
    let idx = (val.max(0.0) as usize).min(lut.len() - 1);
    lut[idx]
}

pub(super) fn apply_orientation_if_needed(
    img: AstroImage,
    orientation: u32,
    raw_mono: &mut Option<Vec<f32>>,
) -> Result<AstroImage, IoError> {
    if !matches!(orientation, 3 | 6 | 8) {
        return Ok(img);
    }
    // Portrait / upside-down rotation invalidates un-rotated mosaic coordinates unless dropped.
    *raw_mono = None;
    let w = img.width as usize;
    let h = img.height as usize;
    let (new_w, new_h) = match orientation {
        6 | 8 => (img.height, img.width),
        _ => (img.width, img.height),
    };
    let n = img.pixel_count();
    let (mut nr, mut ng, mut nb) = (vec![0.0_f32; n], vec![0.0_f32; n], vec![0.0_f32; n]);
    let nw = new_w as usize;
    for sy in 0..h {
        for sx in 0..w {
            let (dx, dy) = match orientation {
                3 => (w - 1 - sx, h - 1 - sy),
                6 => (h - 1 - sy, sx),
                8 => (sy, w - 1 - sx),
                _ => (sx, sy),
            };
            let s = sy * w + sx;
            let d = dy * nw + dx;
            nr[d] = img.r[s];
            ng[d] = img.g[s];
            nb[d] = img.b[s];
        }
    }
    let mut meta = img.metadata;
    meta.bayer = BayerPattern::None;
    Ok(AstroImage::from_planes(new_w, new_h, nr, ng, nb, img.color_space, meta)?)
}
