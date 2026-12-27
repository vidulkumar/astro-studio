//! PixInsight XISF 1.0 monolithic files: uncompressed or `zlib` / `zlib+sh` compressed images
//! with UInt8/16/32 or Float32/64 samples in planar or interleaved ("normal") storage.

use std::collections::HashMap;
use std::io::Read;

use astro_core::{AstroImage, BayerPattern, ColorSpace, ImageMetadata};
use flate2::read::ZlibDecoder;

use crate::LoadedImage;
use crate::error::IoError;

const SIGNATURE: &[u8; 8] = b"XISF0100";
const PREAMBLE_BYTES: usize = 16;
const ATTACHMENT_ALIGN: usize = 4096;

pub fn is_xisf(bytes: &[u8]) -> bool {
    bytes.starts_with(SIGNATURE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SampleFormat {
    U8,
    U16,
    U32,
    F32,
    F64,
}

impl SampleFormat {
    fn parse(raw: &str) -> Result<Self, IoError> {
        match raw {
            "UInt8" => Ok(Self::U8),
            "UInt16" => Ok(Self::U16),
            "UInt32" => Ok(Self::U32),
            "Float32" => Ok(Self::F32),
            "Float64" => Ok(Self::F64),
            other => Err(xisf_err(format!("unsupported sampleFormat '{other}'"))),
        }
    }

    const fn bytes(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::U16 => 2,
            Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::U8 => "8-bit XISF",
            Self::U16 => "16-bit XISF",
            Self::U32 => "32-bit Int XISF",
            Self::F32 => "32-bit Float XISF",
            Self::F64 => "64-bit Float XISF",
        }
    }
}

struct ImageHeader {
    width: usize,
    height: usize,
    channels: usize,
    format: SampleFormat,
    big_endian: bool,
    planar: bool,
    bounds: (f64, f64),
    attachment: (usize, usize),
    compression: Option<Compression>,
    bayer: BayerPattern,
    keywords: Vec<(String, String)>,
}

struct Compression {
    codec: String,
    uncompressed_size: usize,
    shuffle_item_size: Option<usize>,
}

/// Decodes the first `<Image>` of a monolithic XISF file into normalized planar `f32`.
pub fn decode_xisf(bytes: &[u8], filename: &str) -> Result<LoadedImage, IoError> {
    decode_xisf_with_limit(bytes, filename, None)
}

/// Variant of `decode_xisf` enforcing an optional pixel ceiling before allocating buffers.
pub fn decode_xisf_with_limit(
    bytes: &[u8],
    filename: &str,
    max_pixels: Option<usize>,
) -> Result<LoadedImage, IoError> {
    let xml = header_xml(bytes)?;
    let header = parse_image_header(xml)?;
    let (w, h) = (to_u32(header.width)?, to_u32(header.height)?);
    let _ = crate::check_pixel_limit(w, h, max_pixels, "XISF")?;
    let payload = read_payload(bytes, &header)?;
    let samples = decode_samples(&payload, &header)?;
    let planes = split_planes(&samples, &header);

    let metadata = ImageMetadata {
        name: filename.to_owned(),
        bit_depth_label: header.format.label().to_owned(),
        bayer: header.bayer,
        fits_headers: header.keywords.clone(),
        ..Default::default()
    };

    if header.channels == 1 {
        let mono = planes.into_iter().next().unwrap_or_default();
        if header.bayer != BayerPattern::None {
            let image = astro_core::debayer_bilinear(&mono, w, h, header.bayer, metadata)?;
            return Ok(LoadedImage {
                image,
                raw_mono: Some(mono),
            });
        }
        let image = AstroImage::from_mono(w, h, mono, ColorSpace::Linear, metadata)?;
        return Ok(LoadedImage {
            image,
            raw_mono: None,
        });
    }

    let mut it = planes.into_iter();
    let (r, g, b) = (
        it.next().unwrap_or_default(),
        it.next().unwrap_or_default(),
        it.next().unwrap_or_default(),
    );
    let image = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, metadata)?;
    Ok(LoadedImage {
        image,
        raw_mono: None,
    })
}

/// Encodes a planar RGB image as an uncompressed Float32 planar XISF (PixInsight-native).
pub fn encode_xisf_f32(image: &AstroImage) -> Vec<u8> {
    let channels = if image.metadata.is_mono_source && image.r == image.g && image.g == image.b {
        1
    } else {
        3
    };
    let planes: Vec<&[f32]> = [&image.r[..], &image.g[..], &image.b[..]]
        .into_iter()
        .take(channels)
        .collect();
    let data_len = image.pixel_count() * 4 * channels;
    let color_space = if channels == 1 { "Gray" } else { "RGB" };
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <xisf version=\"1.0\" xmlns=\"http://www.pixinsight.com/xisf\">\n\
         <Image geometry=\"{}:{}:{channels}\" sampleFormat=\"Float32\" bounds=\"0:1\" \
         colorSpace=\"{color_space}\" location=\"attachment:{ATTACHMENT_ALIGN}:{data_len}\">\n\
         <FITSKeyword name=\"SWCREATE\" value=\"'Astrophoto Studio'\" comment=\"\"/>\n\
         </Image>\n</xisf>",
        image.width, image.height
    );
    debug_assert!(PREAMBLE_BYTES + xml.len() <= ATTACHMENT_ALIGN);

    let mut out = Vec::with_capacity(ATTACHMENT_ALIGN + data_len);
    out.extend_from_slice(SIGNATURE);
    out.extend_from_slice(&(xml.len() as u32).to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(xml.as_bytes());
    out.resize(ATTACHMENT_ALIGN, 0);
    for plane in planes {
        for v in plane {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

fn header_xml(bytes: &[u8]) -> Result<&str, IoError> {
    if !is_xisf(bytes) || bytes.len() < PREAMBLE_BYTES {
        return Err(xisf_err("missing XISF0100 signature".to_owned()));
    }
    let len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    let end = PREAMBLE_BYTES
        .checked_add(len)
        .ok_or_else(|| xisf_err("XISF header length overflow".to_owned()))?;
    let raw = bytes.get(PREAMBLE_BYTES..end).ok_or(IoError::TruncatedData {
        expected: end,
        actual: bytes.len(),
    })?;
    std::str::from_utf8(raw).map_err(|_| xisf_err("XML header is not valid UTF-8".to_owned()))
}

fn parse_image_header(xml: &str) -> Result<ImageHeader, IoError> {
    let start = xml
        .find("<Image")
        .filter(|&i| {
            xml.as_bytes()
                .get(i + 6)
                .is_some_and(u8::is_ascii_whitespace)
        })
        .ok_or_else(|| xisf_err("no <Image> element in header".to_owned()))?;
    let image_xml = &xml[start..];
    let tag_end = image_xml.find('>').unwrap_or(image_xml.len());
    let attrs = parse_attributes(&image_xml[..tag_end]);
    let body_end = image_xml.find("</Image>").unwrap_or(tag_end);
    let body = &image_xml[tag_end.min(body_end)..body_end];

    let get = |key: &str| attrs.get(key).map(String::as_str);
    let geometry: Vec<usize> = get("geometry")
        .ok_or_else(|| xisf_err("missing geometry attribute".to_owned()))?
        .split(':')
        .map(|p| p.parse().map_err(|_| xisf_err(format!("bad geometry component '{p}'"))))
        .collect::<Result<_, _>>()?;
    let [width, height, channels] = match geometry.as_slice() {
        [w, h, c] => [*w, *h, *c],
        [w, h] => [*w, *h, 1],
        _ => return Err(xisf_err("only 2-D images are supported".to_owned())),
    };
    if !(channels == 1 || channels >= 3) {
        return Err(xisf_err(format!("{channels}-channel images are not supported")));
    }

    let format = SampleFormat::parse(get("sampleFormat").unwrap_or("UInt16"))?;
    let attachment = parse_attachment(get("location").unwrap_or_default())?;
    let keywords = parse_fits_keywords(body);
    let bayer = cfa_pattern(body)
        .or_else(|| {
            keywords
                .iter()
                .find(|(k, _)| k == "BAYERPAT")
                .map(|(_, v)| BayerPattern::from_fits_keyword(v))
        })
        .unwrap_or_default();

    Ok(ImageHeader {
        width,
        height,
        channels,
        format,
        big_endian: get("byteOrder") == Some("big"),
        planar: get("pixelStorage") != Some("Normal"),
        bounds: parse_bounds(get("bounds"), format),
        attachment,
        compression: get("compression").map(parse_compression).transpose()?,
        bayer: if channels == 1 { bayer } else { BayerPattern::None },
        keywords,
    })
}

fn parse_attributes(tag: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut rest = tag;
    while let Some(eq) = rest.find("=\"") {
        let key = rest[..eq].rsplit(|c: char| c.is_whitespace()).next().unwrap_or("");
        let after = &rest[eq + 2..];
        let Some(close) = after.find('"') else { break };
        out.insert(key.to_owned(), unescape_xml(&after[..close]));
        rest = &after[close + 1..];
    }
    out
}

fn unescape_xml(raw: &str) -> String {
    raw.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn child_tags(body: &str, name: &str) -> Vec<HashMap<String, String>> {
    let open = format!("<{name} ");
    body.match_indices(&open)
        .map(|(idx, _)| {
            let tag = &body[idx..];
            parse_attributes(&tag[..tag.find('>').unwrap_or(tag.len())])
        })
        .collect()
}

fn parse_fits_keywords(body: &str) -> Vec<(String, String)> {
    child_tags(body, "FITSKeyword")
        .into_iter()
        .filter_map(|attrs| {
            let name = attrs.get("name")?.trim().to_owned();
            let value = attrs.get("value").map(|v| v.trim().trim_matches('\'').trim().to_owned())?;
            (!name.is_empty()).then_some((name, value))
        })
        .collect()
}

fn cfa_pattern(body: &str) -> Option<BayerPattern> {
    child_tags(body, "ColorFilterArray")
        .into_iter()
        .filter_map(|attrs| attrs.get("pattern").map(|p| BayerPattern::from_fits_keyword(p)))
        .find(|p| *p != BayerPattern::None)
}

fn parse_attachment(location: &str) -> Result<(usize, usize), IoError> {
    let mut parts = location.split(':');
    if parts.next() != Some("attachment") {
        return Err(xisf_err(format!(
            "only attached image blocks are supported (location='{location}')"
        )));
    }
    let mut num = || -> Result<usize, IoError> {
        parts
            .next()
            .and_then(|p| p.parse().ok())
            .ok_or_else(|| xisf_err(format!("bad attachment location '{location}'")))
    };
    Ok((num()?, num()?))
}

fn parse_compression(raw: &str) -> Result<Compression, IoError> {
    let parts: Vec<&str> = raw.split(':').collect();
    let size = |idx: usize| {
        parts
            .get(idx)
            .and_then(|p| p.parse::<usize>().ok())
            .ok_or_else(|| xisf_err(format!("bad compression attribute '{raw}'")))
    };
    let codec = parts.first().copied().unwrap_or_default();
    let (base, shuffled) = codec.strip_suffix("+sh").map_or((codec, false), |b| (b, true));
    Ok(Compression {
        codec: base.to_owned(),
        uncompressed_size: size(1)?,
        shuffle_item_size: if shuffled { Some(size(2)?) } else { None },
    })
}

fn parse_bounds(raw: Option<&str>, format: SampleFormat) -> (f64, f64) {
    let parsed = raw.and_then(|b| {
        let (lo, hi) = b.split_once(':')?;
        Some((lo.parse().ok()?, hi.parse().ok()?))
    });
    match (format, parsed) {
        (SampleFormat::F32 | SampleFormat::F64, Some((lo, hi))) if hi > lo => (lo, hi),
        (SampleFormat::F32 | SampleFormat::F64, _) => (0.0, 1.0),
        (SampleFormat::U8, _) => (0.0, f64::from(u8::MAX)),
        (SampleFormat::U16, _) => (0.0, f64::from(u16::MAX)),
        (SampleFormat::U32, _) => (0.0, f64::from(u32::MAX)),
    }
}

fn read_payload(bytes: &[u8], header: &ImageHeader) -> Result<Vec<u8>, IoError> {
    let (pos, len) = header.attachment;
    let end = pos
        .checked_add(len)
        .ok_or_else(|| xisf_err("XISF attachment offset overflow".to_owned()))?;
    let block = bytes.get(pos..end).ok_or(IoError::TruncatedData {
        expected: end,
        actual: bytes.len(),
    })?;
    let Some(compression) = &header.compression else {
        return Ok(block.to_vec());
    };
    let expected_bytes = header
        .width
        .checked_mul(header.height)
        .and_then(|n| n.checked_mul(header.channels))
        .and_then(|n| n.checked_mul(header.format.bytes()))
        .ok_or_else(|| xisf_err("XISF image payload size overflow".to_owned()))?;
    if compression.uncompressed_size > crate::MAX_DECOMPRESSED_BYTES
        || compression.uncompressed_size > expected_bytes.saturating_add(4096)
    {
        return Err(xisf_err(format!(
            "compressed image declares {} bytes uncompressed (expected {} bytes, exceeds {} byte or expected-payload limit)",
            compression.uncompressed_size,
            expected_bytes,
            crate::MAX_DECOMPRESSED_BYTES
        )));
    }
    let out = match compression.codec.as_str() {
        "zlib" => {
            let cap = compression.uncompressed_size.min(16 * 1024 * 1024);
            let mut buf = Vec::with_capacity(cap);
            ZlibDecoder::new(block)
                .take(crate::MAX_DECOMPRESSED_BYTES as u64 + 1)
                .read_to_end(&mut buf)
                .map_err(|err| xisf_err(format!("zlib inflate failed: {err}")))?;
            if buf.len() > crate::MAX_DECOMPRESSED_BYTES {
                return Err(xisf_err(format!(
                    "zlib stream exceeds {} byte uncompressed limit",
                    crate::MAX_DECOMPRESSED_BYTES
                )));
            }
            buf
        }
        "lz4" | "lz4hc" => lz4_flex::block::decompress(block, compression.uncompressed_size)
            .map_err(|err| xisf_err(format!("lz4 decompress failed: {err}")))?,
        other => {
            return Err(xisf_err(format!(
                "'{other}' compression is not supported (re-save as uncompressed, zlib, or lz4)"
            )));
        }
    };
    Ok(match compression.shuffle_item_size {
        Some(item) if item > 1 => unshuffle(&out, item),
        _ => out,
    })
}

/// Reverses XISF byte shuffling: bytes are stored grouped by significance across items.
fn unshuffle(data: &[u8], item_size: usize) -> Vec<u8> {
    let items = data.len() / item_size;
    let mut out = data.to_vec();
    for (byte_idx, chunk) in data.chunks(items.max(1)).take(item_size).enumerate() {
        for (item_idx, &b) in chunk.iter().take(items).enumerate() {
            out[item_idx * item_size + byte_idx] = b;
        }
    }
    out
}

fn decode_samples(payload: &[u8], header: &ImageHeader) -> Result<Vec<f32>, IoError> {
    let count = header
        .width
        .checked_mul(header.height)
        .and_then(|n| n.checked_mul(header.channels))
        .ok_or_else(|| xisf_err("XISF sample count overflow".to_owned()))?;
    let elem = header.format.bytes();
    let total_bytes = count
        .checked_mul(elem)
        .ok_or_else(|| xisf_err("XISF sample buffer size overflow".to_owned()))?;
    if payload.len() < total_bytes {
        return Err(IoError::TruncatedData {
            expected: total_bytes,
            actual: payload.len(),
        });
    }
    let (lo, hi) = header.bounds;
    let scale = 1.0 / (hi - lo);
    let be = header.big_endian;
    let read = |chunk: &[u8]| -> f64 {
        let mut buf = [0_u8; 8];
        buf[..elem].copy_from_slice(chunk);
        if be {
            buf[..elem].reverse();
        }
        match header.format {
            SampleFormat::U8 => f64::from(buf[0]),
            SampleFormat::U16 => f64::from(u16::from_le_bytes([buf[0], buf[1]])),
            SampleFormat::U32 => f64::from(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]])),
            SampleFormat::F32 => f64::from(f32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]])),
            SampleFormat::F64 => f64::from_le_bytes(buf),
        }
    };
    Ok(payload[..total_bytes]
        .chunks_exact(elem)
        .map(|c| {
            let v = (read(c) - lo) * scale;
            if v.is_finite() { v.clamp(0.0, 1.0) as f32 } else { 0.0 }
        })
        .collect())
}

fn split_planes(samples: &[f32], header: &ImageHeader) -> Vec<Vec<f32>> {
    let n = header.width * header.height;
    let used = header.channels.min(3);
    if header.planar {
        return (0..used).map(|c| samples[c * n..(c + 1) * n].to_vec()).collect();
    }
    (0..used)
        .map(|c| samples.iter().skip(c).step_by(header.channels).copied().collect())
        .collect()
}

fn to_u32(v: usize) -> Result<u32, IoError> {
    u32::try_from(v).map_err(|_| xisf_err(format!("dimension {v} too large")))
}

fn xisf_err(msg: String) -> IoError {
    IoError::Xisf(msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use astro_core::generate_synthetic_nebula;
    use flate2::Compression as ZLevel;
    use flate2::write::ZlibEncoder;
    use std::io::Write;

    #[test]
    fn float32_planar_roundtrip_is_lossless() {
        let src = generate_synthetic_nebula(48, 32);
        let bytes = encode_xisf_f32(&src);
        let loaded = decode_xisf(&bytes, "m42.xisf").unwrap();
        assert_eq!((loaded.image.width, loaded.image.height), (48, 32));
        assert_eq!(loaded.image.r, src.r);
        assert_eq!(loaded.image.b, src.b);
        assert_eq!(loaded.image.metadata.bit_depth_label, "32-bit Float XISF");
    }

    fn shuffle(data: &[u8], item: usize) -> Vec<u8> {
        let items = data.len() / item;
        let mut out = vec![0; data.len()];
        for i in 0..items {
            for b in 0..item {
                out[b * items + i] = data[i * item + b];
            }
        }
        out
    }

    #[test]
    fn zlib_shuffled_uint16_mono_bayer_decodes() {
        let (w, h) = (8_usize, 6_usize);
        let raw: Vec<u8> = (0..w * h).flat_map(|i| ((i * 1000) as u16).to_le_bytes()).collect();
        let mut enc = ZlibEncoder::new(Vec::new(), ZLevel::default());
        enc.write_all(&shuffle(&raw, 2)).unwrap();
        let compressed = enc.finish().unwrap();

        let xml = format!(
            "<xisf version=\"1.0\"><Image geometry=\"{w}:{h}:1\" sampleFormat=\"UInt16\" \
             colorSpace=\"Gray\" location=\"attachment:256:{}\" compression=\"zlib+sh:{}:2\">\
             <ColorFilterArray pattern=\"GBRG\" width=\"2\" height=\"2\"/></Image></xisf>",
            compressed.len(),
            raw.len()
        );
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&(xml.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(xml.as_bytes());
        bytes.resize(256, 0);
        bytes.extend_from_slice(&compressed);

        let loaded = decode_xisf(&bytes, "osc.xisf").unwrap();
        assert_eq!(loaded.image.metadata.bayer, BayerPattern::Gbrg);
        let mono = loaded.raw_mono.expect("mosaic preserved for re-debayer");
        assert!((mono[5] - 5000.0 / 65535.0).abs() < 1e-6);
    }

    #[test]
    fn normal_interleaved_uint16_rgb_decodes() {
        let (w, h) = (4_usize, 3_usize);
        let mut raw = Vec::with_capacity(w * h * 3 * 2);
        for i in 0..(w * h) {
            let r = (10000 + i * 1000) as u16;
            let g = (20000 + i * 500) as u16;
            let b = (40000 + i * 250) as u16;
            raw.extend_from_slice(&r.to_le_bytes());
            raw.extend_from_slice(&g.to_le_bytes());
            raw.extend_from_slice(&b.to_le_bytes());
        }
        let xml = format!(
            "<xisf version=\"1.0\"><Image geometry=\"{w}:{h}:3\" sampleFormat=\"UInt16\" \
             pixelStorage=\"Normal\" colorSpace=\"RGB\" location=\"attachment:256:{}\">\
             </Image></xisf>",
            raw.len()
        );
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&(xml.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(xml.as_bytes());
        bytes.resize(256, 0);
        bytes.extend_from_slice(&raw);

        let loaded = decode_xisf(&bytes, "interleaved.xisf").unwrap();
        assert_eq!((loaded.image.width, loaded.image.height), (4, 3));
        assert!(loaded.raw_mono.is_none());
        let p = loaded.image.sample_pixel(2, 1).unwrap();
        // Pixel index = 1*4 + 2 = 6
        assert!((p[0] - 16000.0 / 65535.0).abs() < 1e-5);
        assert!((p[1] - 23000.0 / 65535.0).abs() < 1e-5);
        assert!((p[2] - 41500.0 / 65535.0).abs() < 1e-5);
    }

    #[test]
    fn lz4_shuffled_float32_xisf_decodes() {
        let src = generate_synthetic_nebula(24, 16);
        let mut raw = Vec::with_capacity(src.pixel_count() * 12);
        for plane in [&src.r, &src.g, &src.b] {
            for &v in plane {
                raw.extend_from_slice(&v.to_le_bytes());
            }
        }
        let shuffled = shuffle(&raw, 4);
        let compressed = lz4_flex::block::compress(&shuffled);
        let xml = format!(
            "<xisf version=\"1.0\"><Image\ngeometry=\"24:16:3\" sampleFormat=\"Float32\" \
             colorSpace=\"RGB\" location=\"attachment:256:{}\" compression=\"lz4+sh:{}:4\">\
             </Image></xisf>",
            compressed.len(),
            raw.len()
        );
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&(xml.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(xml.as_bytes());
        bytes.resize(256, 0);
        bytes.extend_from_slice(&compressed);

        let loaded = decode_xisf(&bytes, "lz4_test.xisf").unwrap();
        assert_eq!((loaded.image.width, loaded.image.height), (24, 16));
        assert_eq!(loaded.image.r, src.r);
        assert_eq!(loaded.image.b, src.b);
    }

    #[test]
    fn rejects_unsupported_codec_with_clear_message() {
        let xml = "<xisf><Image geometry=\"2:2:1\" sampleFormat=\"UInt8\" \
                   location=\"attachment:256:4\" compression=\"zstd:4\"></Image></xisf>";
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&(xml.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(xml.as_bytes());
        bytes.resize(260, 0);
        let err = decode_xisf(&bytes, "x.xisf").unwrap_err().to_string();
        assert!(err.contains("zstd"), "{err}");
    }
}
