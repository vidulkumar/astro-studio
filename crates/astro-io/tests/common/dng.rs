//! Minimal uncompressed 16-bit CFA DNG writer used by tests and the fixture generator.

use astro_core::{AstroImage, BayerPattern};

pub struct DngSpec {
    pub black: u16,
    pub white: u16,
    /// DNG `AsShotNeutral`: camera-space response of a neutral surface (WB gains = 1 / neutral).
    pub as_shot_neutral: [f32; 3],
    pub pattern: BayerPattern,
    /// Optional `ActiveArea` (top, left, bottom, right) to exercise masked-border cropping.
    pub active_area: Option<[u32; 4]>,
}

fn cfa_codes(pattern: BayerPattern) -> [u8; 4] {
    match pattern {
        BayerPattern::Bggr => [2, 1, 1, 0],
        BayerPattern::Grbg => [1, 0, 2, 1],
        BayerPattern::Gbrg => [1, 2, 0, 1],
        _ => [0, 1, 1, 2],
    }
}

/// Mosaics a linear RGB image through `pattern`, applies the inverse of the as-shot WB and
/// maps `[0, 1]` onto `[black, white]` ADU, exactly as a camera would record it.
pub fn mosaic_from_image(img: &AstroImage, spec: &DngSpec) -> Vec<u16> {
    let codes = cfa_codes(spec.pattern);
    let range = f32::from(spec.white - spec.black);
    let mut out = Vec::with_capacity(img.pixel_count());
    for y in 0..img.height as usize {
        for x in 0..img.width as usize {
            let i = y * img.width as usize + x;
            let c = codes[(y % 2) * 2 + (x % 2)] as usize;
            let v = [img.r[i], img.g[i], img.b[i]][c] * spec.as_shot_neutral[c];
            out.push(spec.black + (v.clamp(0.0, 1.0) * range).round() as u16);
        }
    }
    out
}

enum Value {
    Short(Vec<u16>),
    Long(Vec<u32>),
    Byte(Vec<u8>),
    Ascii(String),
    Rational(Vec<(u32, u32)>),
}

impl Value {
    fn type_and_count(&self) -> (u16, u32) {
        match self {
            Self::Byte(v) => (1, v.len() as u32),
            Self::Ascii(s) => (2, s.len() as u32 + 1),
            Self::Short(v) => (3, v.len() as u32),
            Self::Long(v) => (4, v.len() as u32),
            Self::Rational(v) => (5, v.len() as u32),
        }
    }

    fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Byte(v) => v.clone(),
            Self::Ascii(s) => s.bytes().chain(std::iter::once(0)).collect(),
            Self::Short(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
            Self::Long(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
            Self::Rational(v) => v
                .iter()
                .flat_map(|(n, d)| n.to_le_bytes().into_iter().chain(d.to_le_bytes()))
                .collect(),
        }
    }
}

pub fn encode_dng(mosaic: &[u16], width: u32, height: u32, spec: &DngSpec) -> Vec<u8> {
    let neutral = spec
        .as_shot_neutral
        .iter()
        .map(|v| ((v * 1_000_000.0).round() as u32, 1_000_000))
        .collect();
    let mut entries: Vec<(u16, Value)> = vec![
        (254, Value::Long(vec![0])),
        (256, Value::Long(vec![width])),
        (257, Value::Long(vec![height])),
        (258, Value::Short(vec![16])),
        (259, Value::Short(vec![1])),
        (262, Value::Short(vec![32803])),
        (271, Value::Ascii("Astro Studio".to_owned())),
        (272, Value::Ascii("Synthetic OSC".to_owned())),
        (273, Value::Long(vec![0])), // patched below with the strip offset
        (274, Value::Short(vec![1])),
        (277, Value::Short(vec![1])),
        (278, Value::Long(vec![height])),
        (279, Value::Long(vec![width * height * 2])),
        (284, Value::Short(vec![1])),
        (33421, Value::Short(vec![2, 2])),
        (33422, Value::Byte(cfa_codes(spec.pattern).to_vec())),
        (50706, Value::Byte(vec![1, 4, 0, 0])),
        (50714, Value::Short(vec![spec.black])),
        (50717, Value::Long(vec![u32::from(spec.white)])),
        (50728, Value::Rational(neutral)),
    ];
    if let Some(area) = spec.active_area {
        entries.push((50829, Value::Long(area.to_vec())));
    }
    entries.sort_by_key(|(tag, _)| *tag);

    let ifd_offset = 8_u32;
    let ifd_len = 2 + entries.len() as u32 * 12 + 4;
    let mut extra_offset = ifd_offset + ifd_len;
    let extra_size: u32 = entries
        .iter()
        .map(|(_, v)| v.bytes().len() as u32)
        .filter(|len| *len > 4)
        .map(|len| len + (len & 1))
        .sum();
    let strip_offset = extra_offset + extra_size;
    for (tag, value) in &mut entries {
        if *tag == 273 {
            *value = Value::Long(vec![strip_offset]);
        }
    }

    let mut out = b"II*\0".to_vec();
    out.extend_from_slice(&ifd_offset.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    let mut extra = Vec::new();
    for (tag, value) in &entries {
        let (ty, count) = value.type_and_count();
        let data = value.bytes();
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&ty.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        if data.len() <= 4 {
            let mut inline = data.clone();
            inline.resize(4, 0);
            out.extend_from_slice(&inline);
        } else {
            out.extend_from_slice(&extra_offset.to_le_bytes());
            extra.extend_from_slice(&data);
            if data.len() % 2 == 1 {
                extra.push(0);
            }
            extra_offset += data.len() as u32 + (data.len() as u32 & 1);
        }
    }
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&extra);
    debug_assert_eq!(out.len() as u32, strip_offset);
    out.extend(mosaic.iter().flat_map(|v| v.to_le_bytes()));
    out
}
