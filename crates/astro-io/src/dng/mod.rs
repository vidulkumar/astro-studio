//! Panic-free, chunkable Pure-Rust DNG decoder supporting uncompressed, Lossless JPEG (`SOF3`),
//! Lossy JPEG, Deflate (`Predictor` 1/2/3), BigTIFF/SubIFDs, ActiveArea cropping, Linear DNG,
//! and embedded JPEG preview fallback for JPEG-XL (`52546`) DNGs.

mod ljpeg;
mod tiff_parser;
mod unpack;

use std::sync::Arc;

use astro_core::{
    AstroImage, BayerPattern, ColorSpace, ImageMetadata, debayer_bilinear_rows,
    debayer_superpixel_2x2_rows,
};
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace as ZuneColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use self::ljpeg::{JpegStreamKind, decode_lossless_jpeg, sniff_jpeg_stream_kind};
use self::tiff_parser::{Endian, TiffDocument, TiffIfd, tag};
use self::unpack::{
    SampleKind, apply_tiff_predictor_and_unpack, inflate_zlib, row_byte_stride,
    unpack_uncompressed_samples,
};
use crate::LoadedImage;
use crate::error::IoError;
use crate::jpeg_io::decode_jpeg;

#[derive(Debug, Clone)]
struct WorkUnit {
    offset: usize,
    byte_count: usize,
    src_x: usize,
    src_y: usize,
    unit_w: usize,
    unit_h: usize,
    plane_idx: usize,
}

#[derive(Debug, Clone)]
struct ActiveRect {
    top: usize,
    left: usize,
    width: usize,
    height: usize,
}

enum DngStorage {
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

#[derive(Debug, Clone)]
struct DngLevels {
    black: [f32; 4],
    range: [f32; 4],
    repeat_rows: usize,
    repeat_cols: usize,
}

impl DngLevels {
    fn from_ifds(doc: &TiffDocument, raw: &TiffIfd, buf: &[u8], bps: u16, sample_kind: SampleKind) -> Self {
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
    fn normalize_at(&self, ay: usize, ax: usize, comp: usize, raw_val: f32) -> f32 {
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

pub enum DngStepOutcome {
    InProgress {
        done: usize,
        total: usize,
        stage: String,
    },
    Finished(LoadedImage),
}

pub struct DngSession {
    data: Arc<Vec<u8>>,
    filename: String,
    endian: Endian,
    cpp: usize,
    bps: u16,
    compression: u32,
    predictor: u32,
    planar_config: u32,
    sample_kind: SampleKind,
    active: ActiveRect,
    cfa_raw_dim: (usize, usize),
    cfa_raw_bytes: [u8; 4],
    orientation: u32,
    metadata: ImageMetadata,
    units: Vec<WorkUnit>,
    next_unit: usize,
    storage: DngStorage,
    fallback_preview: Option<LoadedImage>,
}

/// Checks whether bytes look like a TIFF container carrying Adobe's `DNGVersion` tag.
pub fn has_dng_version_tag(bytes: &[u8]) -> bool {
    let Ok(doc) = TiffDocument::parse(bytes) else {
        return false;
    };
    doc.root().tag(tag::DNG_VERSION).is_some()
}

pub fn decode_dng(bytes: &[u8], filename: &str, max_pixels: Option<usize>) -> Result<LoadedImage, IoError> {
    let arc = Arc::new(bytes.to_vec());
    let mut session = DngSession::start(arc, filename, max_pixels)?;
    loop {
        match session.step(64)? {
            DngStepOutcome::Finished(loaded) => return Ok(loaded),
            DngStepOutcome::InProgress { .. } => {}
        }
    }
}

impl DngSession {
    pub fn start(data: Arc<Vec<u8>>, filename: &str, max_pixels: Option<usize>) -> Result<Self, IoError> {
        let buf = data.as_slice();
        let doc = TiffDocument::parse(buf)?;
        let raw_idx = doc
            .select_raw_ifd(buf)
            .ok_or_else(|| IoError::CameraRaw("no readable image IFD found inside DNG".to_owned()))?;
        let raw_ifd = &doc.ifds[raw_idx];

        let raw_width = raw_ifd
            .u32_first(buf, tag::IMAGE_WIDTH)
            .ok_or_else(|| IoError::CameraRaw("DNG missing ImageWidth".to_owned()))? as usize;
        let raw_height = raw_ifd
            .u32_first(buf, tag::IMAGE_LENGTH)
            .ok_or_else(|| IoError::CameraRaw("DNG missing ImageLength".to_owned()))? as usize;
        let cpp = raw_ifd.u32_first(buf, tag::SAMPLES_PER_PIXEL).unwrap_or(1).clamp(1, 4) as usize;
        let bps = raw_ifd.u32_first(buf, tag::BITS_PER_SAMPLE).unwrap_or(16).clamp(1, 32) as u16;
        let compression = raw_ifd.u32_first(buf, tag::COMPRESSION).unwrap_or(1);
        let photo = raw_ifd.u32_first(buf, tag::PHOTOMETRIC).unwrap_or(32803);
        let predictor = raw_ifd.u32_first(buf, tag::PREDICTOR).unwrap_or(1);
        let planar_config = raw_ifd.u32_first(buf, tag::PLANAR_CONFIG).unwrap_or(1);
        let orientation = doc.find_tag_u32(buf, raw_ifd, tag::ORIENTATION).unwrap_or(1);
        let sample_fmt = raw_ifd.u32_first(buf, tag::SAMPLE_FORMAT).unwrap_or(1);
        let sample_kind = match sample_fmt {
            2 => SampleKind::SignedInt,
            3 => SampleKind::Float,
            _ => SampleKind::UnsignedInt,
        };

        let make = doc.find_tag_ascii(buf, raw_ifd, tag::MAKE).unwrap_or_default();
        let model = doc.find_tag_ascii(buf, raw_ifd, tag::MODEL).unwrap_or_default();
        let camera = format!("{make} {model}").trim().to_owned();
        let cam_label = if camera.is_empty() { "DNG".to_owned() } else { camera };

        // Compression 52546 = JPEG-XL (DNG 1.7). Use embedded JPEG preview if present.
        if compression == 52546 {
            if let Some((poff, plen)) = doc.select_jpeg_preview_ifd(buf, raw_idx)
                && let Ok(mut img) = decode_jpeg(&buf[poff..poff + plen], filename)
            {
                img.metadata.bit_depth_label = format!(
                    "DNG Preview ({cam_label}, JPEG-XL RAW preview)"
                );
                img.metadata.fits_headers.push(("INSTRUME".to_owned(), cam_label));
                img.metadata.fits_headers.push(("DNGCOMP".to_owned(), "JPEG-XL (52546 preview)".to_owned()));
                return Ok(Self::from_preview_fallback(data, filename, doc.endian, img));
            }
            return Err(IoError::CameraRaw(format!(
                "{filename} uses DNG 1.7 JPEG-XL compression (52546) without an embedded preview; convert to Lossless/Uncompressed DNG with Adobe DNG Converter or dnglab"
            )));
        }

        if !matches!(compression, 1 | 6 | 7 | 8 | 32946 | 34892) {
            return Err(IoError::CameraRaw(format!(
                "unsupported DNG compression {compression}"
            )));
        }

        let active = compute_active_rect(raw_ifd, buf, raw_width, raw_height);
        let active_pixels = active
            .width
            .checked_mul(active.height)
            .ok_or_else(|| IoError::CameraRaw("DNG dimensions overflow".to_owned()))?;
        if active_pixels == 0 || active_pixels > 160_000_000 {
            return Err(IoError::CameraRaw(format!(
                "invalid DNG active dimensions {}x{}",
                active.width, active.height
            )));
        }

        let levels = DngLevels::from_ifds(&doc, raw_ifd, buf, bps, sample_kind);
        let wb = compute_wb_gains(doc.find_tag_f32_vec(buf, raw_ifd, tag::AS_SHOT_NEUTRAL));
        let lin_lut: Vec<f32> = doc.find_tag_f32_vec(buf, raw_ifd, tag::LINEARIZATION_TABLE);

        let is_cfa = photo == 32803 && cpp == 1;
        let CfaMeta {
            bayer: cfa_2x2,
            dim: cfa_raw_dim,
            bytes: cfa_raw_bytes,
        } = if is_cfa {
            parse_cfa_info(raw_ifd, buf, active.top, active.left)?
        } else {
            CfaMeta {
                bayer: None,
                dim: (2, 2),
                bytes: [0, 1, 1, 2],
            }
        };

        let units = build_work_units(raw_ifd, buf, raw_width, raw_height, cpp, bps, compression, planar_config)?;
        if units.is_empty() {
            return Err(IoError::CameraRaw("DNG contains zero readable strips or tiles".to_owned()));
        }

        let use_superpixel = is_cfa && max_pixels.is_some_and(|cap| active_pixels > cap);
        let comp_name = match compression {
            1 => "Uncompressed",
            7 => "Lossless JPEG",
            8 | 32946 => "Deflate",
            6 | 34892 => "Lossy JPEG",
            _ => "DNG",
        };
        let mut headers = vec![
            ("INSTRUME".to_owned(), cam_label.clone()),
            ("RAWBITS".to_owned(), bps.to_string()),
            ("DNGCOMP".to_owned(), comp_name.to_owned()),
        ];
        if let Some(pat) = cfa_2x2 {
            headers.push(("CFA".to_owned(), pat.label().to_owned()));
        }
        let metadata = ImageMetadata {
            name: filename.to_owned(),
            bit_depth_label: format!("{bps}-bit DNG ({cam_label}, {comp_name})"),
            bayer: cfa_2x2.unwrap_or(BayerPattern::None),
            fits_headers: headers,
            is_mono_source: cpp == 1,
        };

        let storage = if is_cfa {
            DngStorage::CfaMosaic {
                mosaic: vec![0.0_f32; active_pixels],
                rgb_out: None,
                debayer_y: 0,
                debayer_h: if use_superpixel {
                    (active.height as u32 / 2).max(1)
                } else {
                    active.height as u32
                },
                use_superpixel,
                bayer: cfa_2x2.unwrap_or(BayerPattern::Rggb),
                levels,
                wb,
                lin_lut,
            }
        } else if cpp >= 3 {
            DngStorage::PlanarRgb {
                planes: [
                    vec![0.0_f32; active_pixels],
                    vec![0.0_f32; active_pixels],
                    vec![0.0_f32; active_pixels],
                ],
                levels,
                wb,
                lin_lut,
            }
        } else {
            DngStorage::Mono {
                mono: vec![0.0_f32; active_pixels],
                levels,
                lin_lut,
            }
        };

        Ok(Self {
            data,
            filename: filename.to_owned(),
            endian: doc.endian,
            cpp,
            bps,
            compression,
            predictor,
            planar_config,
            sample_kind,
            active,
            cfa_raw_dim,
            cfa_raw_bytes,
            orientation,
            metadata,
            units,
            next_unit: 0,
            storage,
            fallback_preview: None,
        })
    }

    fn from_preview_fallback(
        data: Arc<Vec<u8>>,
        filename: &str,
        endian: Endian,
        image: AstroImage,
    ) -> Self {
        Self {
            data,
            filename: filename.to_owned(),
            endian,
            cpp: 3,
            bps: 8,
            compression: 52546,
            predictor: 1,
            planar_config: 1,
            sample_kind: SampleKind::UnsignedInt,
            active: ActiveRect {
                top: 0,
                left: 0,
                width: image.width as usize,
                height: image.height as usize,
            },
            cfa_raw_dim: (2, 2),
            cfa_raw_bytes: [0, 1, 1, 2],
            orientation: 1,
            metadata: image.metadata.clone(),
            units: Vec::new(),
            next_unit: 0,
            storage: DngStorage::Mono {
                mono: Vec::new(),
                levels: DngLevels {
                    black: [0.0; 4],
                    range: [1.0; 4],
                    repeat_rows: 1,
                    repeat_cols: 1,
                },
                lin_lut: Vec::new(),
            },
            fallback_preview: Some(image.into()),
        }
    }

    pub fn pixel_count_estimate(&self) -> usize {
        self.active.width.saturating_mul(self.active.height)
    }

    pub fn step(&mut self, max_units: usize) -> Result<DngStepOutcome, IoError> {
        if let Some(fallback) = self.fallback_preview.take() {
            return Ok(DngStepOutcome::Finished(fallback));
        }

        let budget = max_units.max(1);
        let mut processed = 0usize;
        while self.next_unit < self.units.len() && processed < budget {
            let unit = self.units[self.next_unit].clone();
            self.decode_unit(&unit)?;
            self.next_unit += 1;
            processed += 1;
        }

        let unit_total = self.units.len().max(1);
        if self.next_unit < self.units.len() {
            return Ok(DngStepOutcome::InProgress {
                done: self.next_unit,
                total: unit_total + debayer_band_count(&self.storage),
                stage: format!(
                    "Decoding DNG tiles ({}/{})...",
                    self.next_unit, self.units.len()
                ),
            });
        }

        // Phase 2: incremental debayering if CFA mosaic.
        if let DngStorage::CfaMosaic {
            mosaic,
            rgb_out,
            debayer_y,
            debayer_h,
            use_superpixel,
            bayer,
            ..
        } = &mut self.storage
        {
            let out_w = if *use_superpixel {
                (self.active.width as u32 / 2).max(1)
            } else {
                self.active.width as u32
            };
            let out_h = (*debayer_h).max(1);
            if rgb_out.is_none() {
                let len = out_w as usize * out_h as usize;
                *rgb_out = Some([vec![0.0; len], vec![0.0; len], vec![0.0; len]]);
            }
            if *debayer_y < out_h {
                let band_rows = 256_u32;
                let y0 = *debayer_y;
                let y1 = (y0 + band_rows).min(out_h);
                let [r, g, b] = rgb_out.as_mut().expect("rgb_out initialized");
                let start = y0 as usize * out_w as usize;
                let end = y1 as usize * out_w as usize;
                if *use_superpixel {
                    debayer_superpixel_2x2_rows(
                        mosaic,
                        self.active.width as u32,
                        self.active.height as u32,
                        *bayer,
                        y0,
                        y1,
                        &mut r[start..end],
                        &mut g[start..end],
                        &mut b[start..end],
                    )?;
                } else {
                    debayer_bilinear_rows(
                        mosaic,
                        self.active.width as u32,
                        self.active.height as u32,
                        *bayer,
                        y0,
                        y1,
                        &mut r[start..end],
                        &mut g[start..end],
                        &mut b[start..end],
                    )?;
                }
                *debayer_y = y1;
                if *debayer_y < out_h {
                    let db_done = (*debayer_y as usize).div_ceil(band_rows as usize);
                    let db_total = (out_h as usize).div_ceil(band_rows as usize);
                    return Ok(DngStepOutcome::InProgress {
                        done: unit_total + db_done,
                        total: unit_total + db_total,
                        stage: format!("Demosaicing Bayer sensor ({}/{db_total})...", db_done),
                    });
                }
            }
        }

        let loaded = self.finalize_image()?;
        Ok(DngStepOutcome::Finished(loaded))
    }

    fn decode_unit(&mut self, unit: &WorkUnit) -> Result<(), IoError> {
        let end = unit.offset.checked_add(unit.byte_count).ok_or_else(|| {
            IoError::CameraRaw("DNG strip/tile offset overflow".to_owned())
        })?;
        let raw_slice = self.data.get(unit.offset..end).ok_or_else(|| IoError::TruncatedData {
            expected: end,
            actual: self.data.len(),
        })?;

        let sample_cpp = if self.planar_config == 2 { 1 } else { self.cpp };
        let (tile_w, tile_h, tile_cpp, pre_normalized, samples) = match self.compression {
            1 => {
                let s = unpack_uncompressed_samples(
                    raw_slice,
                    unit.unit_w,
                    unit.unit_h,
                    sample_cpp,
                    self.bps,
                    self.sample_kind,
                    self.endian,
                )?;
                (unit.unit_w, unit.unit_h, sample_cpp, false, s)
            }
            8 | 32946 => {
                let approx_bytes = row_byte_stride(unit.unit_w, sample_cpp, self.bps)
                    .unwrap_or(unit.unit_w * sample_cpp * 2)
                    .saturating_mul(unit.unit_h);
                let mut inflated = inflate_zlib(raw_slice, approx_bytes)?;
                let s = apply_tiff_predictor_and_unpack(
                    &mut inflated,
                    unit.unit_w,
                    unit.unit_h,
                    sample_cpp,
                    self.bps,
                    self.sample_kind,
                    self.predictor,
                    self.endian,
                )?;
                (unit.unit_w, unit.unit_h, sample_cpp, false, s)
            }
            7 => match sniff_jpeg_stream_kind(raw_slice)? {
                JpegStreamKind::Lossless => {
                    let frame = decode_lossless_jpeg(raw_slice, unit.unit_h)?;
                    let floats: Vec<f32> = frame.samples.into_iter().map(f32::from).collect();
                    if self.cpp == 1 && frame.components > 1 {
                        // Adobe split-Bayer encodes rows as `frame.width` pairs of `components`.
                        (frame.width * frame.components, frame.height, 1, false, floats)
                    } else {
                        (frame.width, frame.height, frame.components, false, floats)
                    }
                }
                JpegStreamKind::Lossy => {
                    let (w, h, floats) = decode_lossy_jpeg_tile(raw_slice)?;
                    (w, h, 3, true, floats)
                }
            },
            6 | 34892 => {
                let (w, h, floats) = decode_lossy_jpeg_tile(raw_slice)?;
                (w, h, 3, true, floats)
            }
            other => {
                return Err(IoError::CameraRaw(format!(
                    "unsupported DNG compression {other}"
                )));
            }
        };

        self.write_decoded_unit(unit, tile_w, tile_h, tile_cpp, pre_normalized, &samples);
        Ok(())
    }

    fn write_decoded_unit(
        &mut self,
        unit: &WorkUnit,
        tile_w: usize,
        tile_h: usize,
        tile_cpp: usize,
        pre_normalized: bool,
        samples: &[f32],
    ) {
        let active = &self.active;
        let max_y = unit.unit_h.min(tile_h);
        let max_x = unit.unit_w.min(tile_w);

        for ty in 0..max_y {
            let gy = unit.src_y + ty;
            if gy < active.top || gy >= active.top + active.height {
                continue;
            }
            let ay = gy - active.top;
            for tx in 0..max_x {
                let gx = unit.src_x + tx;
                if gx < active.left || gx >= active.left + active.width {
                    continue;
                }
                let ax = gx - active.left;
                let dst_idx = ay * active.width + ax;
                let src_base = (ty * tile_w + tx) * tile_cpp;
                if src_base >= samples.len() {
                    continue;
                }

                match &mut self.storage {
                    DngStorage::CfaMosaic {
                        mosaic,
                        levels,
                        wb,
                        lin_lut,
                        ..
                    } => {
                        let color = cfa_color_at_raw(
                            self.cfa_raw_dim,
                            &self.cfa_raw_bytes,
                            gy,
                            gx,
                        );
                        mosaic[dst_idx] = if pre_normalized {
                            samples[src_base].clamp(0.0, 1.0)
                        } else {
                            let raw_val = lookup_linearize(lin_lut, samples[src_base]);
                            let norm = levels.normalize_at(gy, gx, color, raw_val);
                            (norm * wb[color]).clamp(0.0, 1.0)
                        };
                    }
                    DngStorage::PlanarRgb {
                        planes,
                        levels,
                        wb,
                        lin_lut,
                    } => {
                        if self.planar_config == 2 {
                            let c = unit.plane_idx.min(2);
                            planes[c][dst_idx] = if pre_normalized {
                                samples[src_base].clamp(0.0, 1.0)
                            } else {
                                let raw_val = lookup_linearize(lin_lut, samples[src_base]);
                                let norm = levels.normalize_at(gy, gx, c, raw_val);
                                (norm * wb[c]).clamp(0.0, 1.0)
                            };
                        } else {
                            for c in 0..3.min(tile_cpp) {
                                planes[c][dst_idx] = if pre_normalized {
                                    samples[src_base + c].clamp(0.0, 1.0)
                                } else {
                                    let raw_val = lookup_linearize(lin_lut, samples[src_base + c]);
                                    let norm = levels.normalize_at(gy, gx, c, raw_val);
                                    (norm * wb[c]).clamp(0.0, 1.0)
                                };
                            }
                        }
                    }
                    DngStorage::Mono {
                        mono,
                        levels,
                        lin_lut,
                    } => {
                        mono[dst_idx] = if pre_normalized {
                            samples[src_base].clamp(0.0, 1.0)
                        } else {
                            let raw_val = lookup_linearize(lin_lut, samples[src_base]);
                            levels.normalize_at(gy, gx, 0, raw_val).clamp(0.0, 1.0)
                        };
                    }
                }
            }
        }
    }

    fn finalize_image(&mut self) -> Result<LoadedImage, IoError> {
        let mut metadata = self.metadata.clone();
        metadata.name = self.filename.clone();

        let (image, mut raw_mono) = match &mut self.storage {
            DngStorage::CfaMosaic {
                mosaic,
                rgb_out,
                debayer_h,
                use_superpixel,
                ..
            } => {
                let [r, g, b] = rgb_out
                    .take()
                    .ok_or_else(|| IoError::CameraRaw("DNG demosaic missing output".to_owned()))?;
                let (w, h) = if *use_superpixel {
                    metadata.bayer = BayerPattern::None;
                    ((self.active.width as u32 / 2).max(1), (*debayer_h).max(1))
                } else {
                    (self.active.width as u32, self.active.height as u32)
                };
                let img = AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, metadata)?;
                let kept_mosaic = if *use_superpixel {
                    None
                } else {
                    Some(std::mem::take(mosaic))
                };
                (img, kept_mosaic)
            }
            DngStorage::PlanarRgb { planes, .. } => {
                let r = std::mem::take(&mut planes[0]);
                let g = std::mem::take(&mut planes[1]);
                let b = std::mem::take(&mut planes[2]);
                let img = AstroImage::from_planes(
                    self.active.width as u32,
                    self.active.height as u32,
                    r,
                    g,
                    b,
                    ColorSpace::Linear,
                    metadata,
                )?;
                (img, None)
            }
            DngStorage::Mono { mono, .. } => {
                let m = std::mem::take(mono);
                let img = AstroImage::from_mono(
                    self.active.width as u32,
                    self.active.height as u32,
                    m,
                    ColorSpace::Linear,
                    metadata,
                )?;
                (img, None)
            }
        };

        let image = apply_orientation_if_needed(image, self.orientation, &mut raw_mono)?;
        Ok(LoadedImage { image, raw_mono })
    }
}

fn debayer_band_count(storage: &DngStorage) -> usize {
    match storage {
        DngStorage::CfaMosaic { debayer_h, .. } => (*debayer_h as usize).div_ceil(256),
        _ => 0,
    }
}

fn decode_lossy_jpeg_tile(src: &[u8]) -> Result<(usize, usize, Vec<f32>), IoError> {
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

fn compute_active_rect(raw: &TiffIfd, buf: &[u8], width: usize, height: usize) -> ActiveRect {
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

struct CfaMeta {
    bayer: Option<BayerPattern>,
    dim: (usize, usize),
    bytes: [u8; 4],
}

fn parse_cfa_info(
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
fn cfa_color_at_raw(dim: (usize, usize), pat: &[u8; 4], row: usize, col: usize) -> usize {
    let idx = (row % dim.0) * dim.1 + (col % dim.1);
    usize::from(pat[idx.min(3)]).min(3)
}

#[allow(clippy::too_many_arguments)]
fn build_work_units(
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

fn compute_wb_gains(neutral: Vec<f32>) -> [f32; 4] {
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
fn lookup_linearize(lut: &[f32], val: f32) -> f32 {
    if lut.is_empty() {
        return val;
    }
    let idx = (val.max(0.0) as usize).min(lut.len() - 1);
    lut[idx]
}

fn apply_orientation_if_needed(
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
