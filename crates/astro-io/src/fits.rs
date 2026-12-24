use astro_core::{AstroImage, BayerPattern, ColorSpace, ImageMetadata, debayer_bilinear};

use crate::LoadedImage;
use crate::error::IoError;

const FITS_BLOCK_BYTES: usize = 2880;
const FITS_CARD_BYTES: usize = 80;

#[derive(Debug, Clone)]
struct HduHeader {
    xtension: Option<String>,
    zimage: bool,
    bitpix: i32,
    naxis: usize,
    axes: Vec<usize>,
    bzero: f64,
    bscale: f64,
    bayer: BayerPattern,
    top_down: bool,
    cards: Vec<(String, String)>,
    data_offset: usize,
}

fn parse_card_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('\'')
        && let Some(end_quote) = rest.find('\'')
    {
        return rest[..end_quote].trim().to_owned();
    }
    trimmed
        .split('/')
        .next()
        .unwrap_or(trimmed)
        .trim()
        .to_owned()
}

fn parse_hdu_header(bytes: &[u8], start_offset: usize) -> Result<HduHeader, IoError> {
    if start_offset + FITS_BLOCK_BYTES > bytes.len() {
        return Err(IoError::InvalidFitsHeader(
            "unexpected EOF before 2880-byte FITS header block".to_owned(),
        ));
    }

    let mut xtension: Option<String> = None;
    let mut zimage = false;
    let mut bitpix: Option<i32> = None;
    let mut naxis: Option<usize> = None;
    let mut axes: Vec<usize> = Vec::new();
    let mut bzero = 0.0_f64;
    let mut bscale = 1.0_f64;
    let mut bayer = BayerPattern::None;
    let mut top_down = false;
    let mut cards: Vec<(String, String)> = Vec::new();

    let mut offset = start_offset;
    let mut found_end = false;

    while offset + FITS_BLOCK_BYTES <= bytes.len() {
        let block = &bytes[offset..offset + FITS_BLOCK_BYTES];
        let (cards_chunk, _) = block.as_chunks::<FITS_CARD_BYTES>();
        for card_bytes in cards_chunk {
            let key = String::from_utf8_lossy(&card_bytes[..8]).trim().to_owned();
            if key == "END" {
                found_end = true;
                break;
            }
            if card_bytes.get(8..10) != Some(b"= ") {
                continue;
            }
            let val_str = parse_card_value(&String::from_utf8_lossy(&card_bytes[10..]));
            match key.as_str() {
                "XTENSION" => xtension = Some(val_str.to_ascii_uppercase()),
                "ZIMAGE" => zimage = val_str.eq_ignore_ascii_case("T"),
                "BITPIX" => bitpix = val_str.parse::<i32>().ok(),
                "NAXIS" => {
                    let count = val_str.parse::<usize>().map_err(|_| {
                        IoError::InvalidFitsHeader(format!("invalid NAXIS value: {val_str}"))
                    })?;
                    naxis = Some(count);
                    axes = vec![0; count];
                }
                "BZERO" => {
                    if let Ok(v) = val_str.parse::<f64>() {
                        bzero = v;
                    }
                }
                "BSCALE" => {
                    if let Ok(v) = val_str.parse::<f64>() {
                        bscale = v;
                    }
                }
                "BAYERPAT" | "COLORTYP" => {
                    let parsed = BayerPattern::from_fits_keyword(&val_str);
                    if parsed != BayerPattern::None {
                        bayer = parsed;
                    }
                }
                "ROWORDER" => {
                    top_down = val_str.eq_ignore_ascii_case("TOP-DOWN");
                }
                _ => {
                    if let Some(axis_idx_str) = key.strip_prefix("NAXIS")
                        && let Ok(axis_idx) = axis_idx_str.parse::<usize>()
                        && axis_idx >= 1
                        && axis_idx <= axes.len()
                    {
                        axes[axis_idx - 1] = val_str.parse::<usize>().unwrap_or(0);
                    }
                }
            }
            if !key.is_empty() && !val_str.is_empty() {
                cards.push((key, val_str));
            }
        }
        offset += FITS_BLOCK_BYTES;
        if found_end {
            break;
        }
    }

    if !found_end {
        return Err(IoError::InvalidFitsHeader("missing END keyword".to_owned()));
    }

    let bitpix = bitpix.ok_or_else(|| IoError::InvalidFitsHeader("missing BITPIX".to_owned()))?;
    let naxis = naxis.ok_or_else(|| IoError::InvalidFitsHeader("missing NAXIS".to_owned()))?;

    Ok(HduHeader {
        xtension,
        zimage,
        bitpix,
        naxis,
        axes,
        bzero,
        bscale,
        bayer,
        top_down,
        cards,
        data_offset: offset,
    })
}

fn hdu_data_bytes(header: &HduHeader) -> usize {
    if header.naxis == 0 || header.axes.is_empty() {
        return 0;
    }
    let elem_bytes = (header.bitpix.unsigned_abs() as usize) / 8;
    let count: usize = header.axes.iter().copied().fold(1_usize, usize::saturating_mul);
    let pcount = header
        .cards
        .iter()
        .find(|(k, _)| k == "PCOUNT")
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    count.saturating_mul(elem_bytes).saturating_add(pcount)
}

fn padded_fits_size(raw_bytes: usize) -> usize {
    if raw_bytes == 0 {
        0
    } else {
        raw_bytes.div_ceil(FITS_BLOCK_BYTES) * FITS_BLOCK_BYTES
    }
}

fn decode_raw_samples(data: &[u8], count: usize, header: &HduHeader) -> Result<Vec<f32>, IoError> {
    let elem_bytes = (header.bitpix.unsigned_abs() as usize) / 8;
    let needed = count * elem_bytes;
    if data.len() < needed {
        return Err(IoError::TruncatedData {
            expected: needed,
            actual: data.len(),
        });
    }

    let slice = &data[..needed];
    let bscale = header.bscale;
    let bzero = header.bzero;

    let mut raw_f64 = Vec::with_capacity(count);
    match header.bitpix {
        8 => {
            for &b in slice {
                raw_f64.push(b as f64 * bscale + bzero);
            }
            let max_val = raw_f64.iter().copied().fold(0.0_f64, f64::max);
            let scale = if max_val > 1.0 { 255.0 } else { 1.0 };
            return Ok(raw_f64
                .into_iter()
                .map(|v| (v / scale).clamp(0.0, 1.0) as f32)
                .collect());
        }
        16 => {
            let (pairs, _) = slice.as_chunks::<2>();
            for c in pairs {
                let v = i16::from_be_bytes(*c) as f64;
                raw_f64.push(v * bscale + bzero);
            }
            let min_val = raw_f64.iter().copied().fold(f64::INFINITY, f64::min);
            let max_val = raw_f64.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            return Ok(if (bzero - 32768.0).abs() < 1.0 || (min_val >= 0.0 && max_val > 1.0 && max_val <= 65535.0) {
                raw_f64
                    .into_iter()
                    .map(|v| (v / 65535.0).clamp(0.0, 1.0) as f32)
                    .collect()
            } else if min_val < 0.0 {
                raw_f64
                    .into_iter()
                    .map(|v| ((v + 32768.0) / 65535.0).clamp(0.0, 1.0) as f32)
                    .collect()
            } else if max_val <= 1.0 {
                raw_f64
                    .into_iter()
                    .map(|v| v.clamp(0.0, 1.0) as f32)
                    .collect()
            } else {
                let span = (max_val - min_val).max(1.0);
                raw_f64
                    .into_iter()
                    .map(|v| ((v - min_val) / span).clamp(0.0, 1.0) as f32)
                    .collect()
            });
        }
        32 => {
            let (quads, _) = slice.as_chunks::<4>();
            for c in quads {
                let v = i32::from_be_bytes(*c) as f64;
                raw_f64.push(v * bscale + bzero);
            }
            let min_val = raw_f64.iter().copied().fold(f64::INFINITY, f64::min);
            let max_val = raw_f64.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            return Ok(if (bzero - 2_147_483_648.0).abs() < 16.0 {
                raw_f64
                    .into_iter()
                    .map(|v| (v / 4_294_967_295.0).clamp(0.0, 1.0) as f32)
                    .collect()
            } else {
                let span = (max_val - min_val).max(1.0);
                raw_f64
                    .into_iter()
                    .map(|v| ((v - min_val) / span).clamp(0.0, 1.0) as f32)
                    .collect()
            });
        }
        -32 => {
            let (quads, _) = slice.as_chunks::<4>();
            for c in quads {
                let v = f32::from_be_bytes(*c) as f64;
                raw_f64.push(if v.is_finite() { v * bscale + bzero } else { 0.0 });
            }
        }
        -64 => {
            let (octs, _) = slice.as_chunks::<8>();
            for c in octs {
                let v = f64::from_be_bytes(*c);
                raw_f64.push(if v.is_finite() { v * bscale + bzero } else { 0.0 });
            }
        }
        other => {
            return Err(IoError::UnsupportedFits(format!("BITPIX = {other}")));
        }
    }

    // Float FITS normalization: preserve standard [0, 1] linear data, scale 16-bit ADU, else min-max.
    let min_val = raw_f64.iter().copied().fold(f64::INFINITY, f64::min);
    let max_val = raw_f64.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    Ok(if min_val >= -0.05 && max_val <= 1.05 {
        raw_f64
            .into_iter()
            .map(|v| v.clamp(0.0, 1.0) as f32)
            .collect()
    } else if min_val >= 0.0 && max_val <= 65535.0 {
        raw_f64
            .into_iter()
            .map(|v| (v / 65535.0).clamp(0.0, 1.0) as f32)
            .collect()
    } else {
        let span = (max_val - min_val).max(1e-9);
        raw_f64
            .into_iter()
            .map(|v| ((v - min_val) / span).clamp(0.0, 1.0) as f32)
            .collect()
    })
}

fn flip_rows_vertical(plane: &mut [f32], width: usize, height: usize) {
    for y in 0..(height / 2) {
        let top = y * width;
        let bot = (height - 1 - y) * width;
        for x in 0..width {
            plane.swap(top + x, bot + x);
        }
    }
}

/// Decodes a FITS file (primary HDU or first uncompressed IMAGE extension) into normalized planar `f32`.
pub fn decode_fits(bytes: &[u8], filename: &str) -> Result<LoadedImage, IoError> {
    decode_fits_with_limit(bytes, filename, None)
}

/// Variant of `decode_fits` enforcing an optional pixel ceiling before image allocation.
pub fn decode_fits_with_limit(
    bytes: &[u8],
    filename: &str,
    max_pixels: Option<usize>,
) -> Result<LoadedImage, IoError> {
    let mut header = parse_hdu_header(bytes, 0)?;
    let mut saw_compressed_tile = false;

    loop {
        let is_table = matches!(header.xtension.as_deref(), Some("TABLE" | "BINTABLE"));
        if header.zimage {
            saw_compressed_tile = true;
        }
        if !is_table && !header.zimage && header.naxis >= 2 {
            break;
        }
        let next_offset = header.data_offset + padded_fits_size(hdu_data_bytes(&header));
        if next_offset >= bytes.len() {
            return Err(IoError::UnsupportedFits(if saw_compressed_tile {
                "Rice/tile-compressed FITS (ZIMAGE=T) is not supported directly yet — decompress first with funpack or Siril".to_owned()
            } else {
                "no image HDU with NAXIS >= 2 found".to_owned()
            }));
        }
        header = parse_hdu_header(bytes, next_offset)?;
    }

    if header.naxis < 2 || header.axes[0] == 0 || header.axes[1] == 0 {
        return Err(IoError::UnsupportedFits(format!(
            "unsupported NAXIS={} axes={:?}",
            header.naxis, header.axes
        )));
    }

    let width = u32::try_from(header.axes[0])
        .map_err(|_| IoError::UnsupportedFits("FITS NAXIS1 overflows u32".to_owned()))?;
    let height = u32::try_from(header.axes[1])
        .map_err(|_| IoError::UnsupportedFits("FITS NAXIS2 overflows u32".to_owned()))?;
    let channels = if header.naxis >= 3 {
        header.axes[2].max(1)
    } else {
        1
    };

    if channels != 1 && channels != 3 && channels != 4 {
        return Err(IoError::UnsupportedFits(format!(
            "unsupported NAXIS3 = {channels} (expected 1, 3, or 4)"
        )));
    }

    let plane_len = crate::check_pixel_limit(width, height, max_pixels, "FITS")?;
    let total_samples = plane_len
        .checked_mul(channels)
        .ok_or_else(|| IoError::UnsupportedPixelLayout("FITS sample count overflow".to_owned()))?;
    let data = &bytes[header.data_offset..];
    let mut samples = decode_raw_samples(data, total_samples, &header)?;

    let bit_label = match header.bitpix {
        8 => "8-bit FITS",
        16 => "16-bit FITS",
        32 => "32-bit Int FITS",
        -32 => "32-bit Float FITS",
        -64 => "64-bit Float FITS",
        _ => "FITS",
    };

    let metadata = ImageMetadata {
        name: filename.to_owned(),
        bit_depth_label: bit_label.to_owned(),
        bayer: header.bayer,
        fits_headers: header.cards.into_iter().take(64).collect(),
        is_mono_source: channels == 1,
    };

    if channels == 1 {
        if !header.top_down {
            flip_rows_vertical(&mut samples, width as usize, height as usize);
        }
        let image = if header.bayer != BayerPattern::None {
            debayer_bilinear(&samples, width, height, header.bayer, metadata)?
        } else {
            AstroImage::from_mono(width, height, samples.clone(), ColorSpace::Linear, metadata)?
        };
        return Ok(LoadedImage {
            image,
            raw_mono: Some(samples),
        });
    }

    let mut r = samples[0..plane_len].to_vec();
    let mut g = samples[plane_len..plane_len * 2].to_vec();
    let mut b = samples[plane_len * 2..plane_len * 3].to_vec();
    if !header.top_down {
        flip_rows_vertical(&mut r, width as usize, height as usize);
        flip_rows_vertical(&mut g, width as usize, height as usize);
        flip_rows_vertical(&mut b, width as usize, height as usize);
    }

    let image = AstroImage::from_planes(width, height, r, g, b, ColorSpace::Linear, metadata)?;
    Ok(LoadedImage {
        image,
        raw_mono: None,
    })
}

fn push_fits_card(buf: &mut Vec<u8>, card: &str) {
    let mut bytes = [b' '; FITS_CARD_BYTES];
    let src = card.as_bytes();
    let n = src.len().min(FITS_CARD_BYTES);
    bytes[..n].copy_from_slice(&src[..n]);
    buf.extend_from_slice(&bytes);
}

/// Encodes a planar RGB `AstroImage` as an unsigned 16-bit (`BITPIX=16, BZERO=32768`) FITS file.
pub fn encode_fits_u16(image: &AstroImage) -> Vec<u8> {
    let mut out = Vec::new();
    push_fits_card(&mut out, "SIMPLE  =                    T / Standard FITS format");
    push_fits_card(&mut out, "BITPIX  =                   16 / 16-bit integer pixels");
    push_fits_card(&mut out, "NAXIS   =                    3 / Number of axes");
    push_fits_card(&mut out, &format!("NAXIS1  = {:>20} / Image width", image.width));
    push_fits_card(&mut out, &format!("NAXIS2  = {:>20} / Image height", image.height));
    push_fits_card(&mut out, "NAXIS3  =                    3 / RGB planes");
    push_fits_card(&mut out, "BSCALE  =                  1.0 / Physical scale");
    push_fits_card(&mut out, "BZERO   =              32768.0 / Unsigned 16-bit offset");
    push_fits_card(&mut out, "ROWORDER= 'TOP-DOWN'           / Top-to-bottom row order");
    push_fits_card(&mut out, "CREATOR = 'Astrophoto Studio 0.1'   / Astrophoto Studio FITS writer");
    const ALLOWED_KEYS: &[&str] = &[
        "OBJECT", "TELESCOP", "INSTRUME", "FILTER", "ORIGIN", "CREDIT", "LICENSE", "RA", "DEC",
        "EXPTIME",
    ];
    for (raw_key, raw_val) in &image.metadata.fits_headers {
        let key = raw_key.trim().to_ascii_uppercase();
        if !ALLOWED_KEYS.contains(&key.as_str()) {
            continue;
        }
        let val: String = raw_val
            .chars()
            .filter(|c| c.is_ascii() && !c.is_ascii_control())
            .collect();
        let val = val.trim().replace('\'', " ");
        if val.is_empty() {
            continue;
        }
        let max_val_len = 66;
        let clipped: String = val.chars().take(max_val_len).collect();
        push_fits_card(&mut out, &format!("{key:<8}= '{clipped}'"));
    }
    push_fits_card(&mut out, "END");

    while out.len() % FITS_BLOCK_BYTES != 0 {
        out.push(b' ');
    }

    for plane in [&image.r, &image.g, &image.b] {
        for &v in plane {
            let u = (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
            let signed = (u as i32 - 32768) as i16;
            out.extend_from_slice(&signed.to_be_bytes());
        }
    }

    while out.len() % FITS_BLOCK_BYTES != 0 {
        out.push(0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_u16_roundtrip_exact() {
        let mut img = AstroImage::new_zeros(12, 8, ColorSpace::Linear).unwrap();
        for y in 0..8 {
            for x in 0..12 {
                let i = y * 12 + x;
                img.r[i] = x as f32 / 11.0;
                img.g[i] = y as f32 / 7.0;
                img.b[i] = 0.35;
            }
        }
        let encoded = encode_fits_u16(&img);
        assert_eq!(encoded.len() % FITS_BLOCK_BYTES, 0);
        let loaded = decode_fits(&encoded, "test.fits").unwrap();
        assert_eq!(loaded.image.width, 12);
        assert_eq!(loaded.image.height, 8);
        assert!(loaded.raw_mono.is_none());
        for i in 0..img.pixel_count() {
            assert!((img.r[i] - loaded.image.r[i]).abs() < 1.5 / 65535.0);
            assert!((img.g[i] - loaded.image.g[i]).abs() < 1.5 / 65535.0);
            assert!((img.b[i] - loaded.image.b[i]).abs() < 1.5 / 65535.0);
        }
    }

    #[test]
    fn fits_float32_and_bayer_and_mef_decode() {
        // Test 32-bit float MEF with empty primary HDU + BAYERPAT='RGGB'
        let mut buf = Vec::new();
        push_fits_card(&mut buf, "SIMPLE  =                    T");
        push_fits_card(&mut buf, "BITPIX  =                   16");
        push_fits_card(&mut buf, "NAXIS   =                    0");
        push_fits_card(&mut buf, "END");
        while buf.len() % FITS_BLOCK_BYTES != 0 {
            buf.push(b' ');
        }

        push_fits_card(&mut buf, "XTENSION= 'IMAGE   '");
        push_fits_card(&mut buf, "BITPIX  =                  -32");
        push_fits_card(&mut buf, "NAXIS   =                    2");
        push_fits_card(&mut buf, "NAXIS1  =                    4");
        push_fits_card(&mut buf, "NAXIS2  =                    4");
        push_fits_card(&mut buf, "BAYERPAT= 'RGGB    '");
        push_fits_card(&mut buf, "ROWORDER= 'TOP-DOWN'");
        push_fits_card(&mut buf, "END");
        while buf.len() % FITS_BLOCK_BYTES != 0 {
            buf.push(b' ');
        }

        for y in 0..4 {
            for x in 0..4 {
                let val: f32 = match (x & 1, y & 1) {
                    (0, 0) => 0.8,
                    (1, 1) => 0.2,
                    _ => 0.4,
                };
                buf.extend_from_slice(&val.to_be_bytes());
            }
        }
        while buf.len() % FITS_BLOCK_BYTES != 0 {
            buf.push(0);
        }

        let loaded = decode_fits(&buf, "mef.fits").unwrap();
        assert_eq!(loaded.image.width, 4);
        assert_eq!(loaded.image.height, 4);
        assert_eq!(loaded.image.metadata.bayer, BayerPattern::Rggb);
        assert!(loaded.raw_mono.is_some());
        let p = loaded.image.sample_pixel(0, 0).unwrap();
        assert!((p[0] - 0.8).abs() < 1e-5);
        assert!((p[1] - 0.4).abs() < 1e-5);
        assert!((p[2] - 0.2).abs() < 1e-5);
    }

    #[test]
    fn fits_skips_bintable_to_find_image_and_explains_zimage() {
        let mut buf = Vec::new();
        push_fits_card(&mut buf, "SIMPLE  =                    T");
        push_fits_card(&mut buf, "BITPIX  =                    8");
        push_fits_card(&mut buf, "NAXIS   =                    0");
        push_fits_card(&mut buf, "END");
        while buf.len() % FITS_BLOCK_BYTES != 0 {
            buf.push(b' ');
        }

        // Non-image BINTABLE extension with 2880-byte payload
        push_fits_card(&mut buf, "XTENSION= 'BINTABLE'");
        push_fits_card(&mut buf, "BITPIX  =                    8");
        push_fits_card(&mut buf, "NAXIS   =                    2");
        push_fits_card(&mut buf, "NAXIS1  =                    4");
        push_fits_card(&mut buf, "NAXIS2  =                    1");
        push_fits_card(&mut buf, "PCOUNT  =                    0");
        push_fits_card(&mut buf, "GCOUNT  =                    1");
        push_fits_card(&mut buf, "END");
        while buf.len() % FITS_BLOCK_BYTES != 0 {
            buf.push(b' ');
        }
        buf.resize(buf.len() + FITS_BLOCK_BYTES, 0);

        let mut zimg_only = buf.clone();
        push_fits_card(&mut zimg_only, "XTENSION= 'BINTABLE'");
        push_fits_card(&mut zimg_only, "ZIMAGE  =                    T");
        push_fits_card(&mut zimg_only, "BITPIX  =                    8");
        push_fits_card(&mut zimg_only, "NAXIS   =                    2");
        push_fits_card(&mut zimg_only, "NAXIS1  =                    8");
        push_fits_card(&mut zimg_only, "NAXIS2  =                    1");
        push_fits_card(&mut zimg_only, "END");
        while zimg_only.len() % FITS_BLOCK_BYTES != 0 {
            zimg_only.push(b' ');
        }
        let zerr = decode_fits(&zimg_only, "fpack.fits").unwrap_err().to_string();
        assert!(zerr.contains("funpack") || zerr.contains("ZIMAGE"), "{zerr}");

        push_fits_card(&mut buf, "XTENSION= 'IMAGE   '");
        push_fits_card(&mut buf, "BITPIX  =                   16");
        push_fits_card(&mut buf, "NAXIS   =                    2");
        push_fits_card(&mut buf, "NAXIS1  =                    2");
        push_fits_card(&mut buf, "NAXIS2  =                    2");
        push_fits_card(&mut buf, "BZERO   =              32768.0");
        push_fits_card(&mut buf, "ROWORDER= 'TOP-DOWN'");
        push_fits_card(&mut buf, "END");
        while buf.len() % FITS_BLOCK_BYTES != 0 {
            buf.push(b' ');
        }
        for _ in 0..4 {
            buf.extend_from_slice(&0_i16.to_be_bytes());
        }
        while buf.len() % FITS_BLOCK_BYTES != 0 {
            buf.push(0);
        }
        let loaded = decode_fits(&buf, "after_table.fits").unwrap();
        assert_eq!((loaded.image.width, loaded.image.height), (2, 2));
    }
}
