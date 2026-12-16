//! Non-blocking upload, decode, proxy generation, and full-res export state machines with
//! honest wall-clock `%`, expected total time, and remaining time (ETA) estimation.

use std::sync::Arc;

use astro_core::{
    AstroImage, ImageDiagnostic, ImageStats, PipelineParams, PipelineStep, StreamingPipelineExport,
    compute_stats, diagnose_image, measure_effective_patch_noise,
};
use astro_io::{DecodeStepOutcome, IncrementalDecodeJob, IoError, LoadedImage};

use crate::export::{ExportFormat, export_image};

const FRAME_BUDGET_SEC: f64 = 0.014;
const PROXY_BAND_ROWS: u32 = 64;

#[cfg(target_arch = "wasm32")]
pub fn now_sec() -> f64 {
    js_sys::Date::now() * 0.001
}

#[cfg(not(target_arch = "wasm32"))]
pub fn now_sec() -> f64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

#[derive(Debug, Clone)]
pub struct UploadError {
    pub filename: String,
    pub message: String,
    pub hint: String,
}

impl UploadError {
    pub fn from_message(filename: impl Into<String>, message: impl Into<String>) -> Self {
        let filename = filename.into();
        let message = message.into();
        let lower = message.to_ascii_lowercase();
        let hint = if lower.contains("cr3") {
            "Convert Canon CR3 to DNG using Adobe DNG Converter or dnglab, then upload the DNG."
        } else if lower.contains("jpeg-xl") || lower.contains("52546") {
            "DNG 1.7 JPEG-XL compression lacks a raw decoder here — re-export as Lossless/Uncompressed DNG."
        } else if lower.contains("x-trans") {
            "Fujifilm X-Trans sensors aren't demosaiced yet; export Linear DNG or 16-bit TIFF from Silkypix/Iridient."
        } else if lower.contains("truncated") || lower.contains("eof") {
            "The file looks incomplete or cut off — check that the full download finished on your device."
        } else {
            "Try saving as 16-bit FITS, 16-bit TIFF, XISF, PNG, or Lossless/Uncompressed DNG."
        }
        .to_owned();
        Self {
            filename,
            message,
            hint,
        }
    }
}

#[derive(Debug, Clone)]
pub struct UploadProgressSnapshot {
    pub filename: String,
    pub total_bytes: u64,
    pub fraction: f32,
    pub stage_label: String,
    pub elapsed_sec: f64,
    pub expected_sec: f64,
    pub remaining_sec: f64,
}

pub struct PreparedUpload {
    pub full_image: AstroImage,
    pub proxy_image: AstroImage,
    pub raw_mono: Option<Vec<f32>>,
    pub before_rgba: Arc<Vec<f32>>,
    pub before_stats: ImageStats,
    pub diagnostics: Vec<ImageDiagnostic>,
    pub native_patch_noise: (f32, f32),
    pub elapsed_sec: f64,
}

pub enum UploadTickOutcome {
    Pending,
    Completed(Box<PreparedUpload>),
    NeedsBrowserFallback {
        filename: String,
        bytes: Vec<u8>,
        orig_err: String,
    },
    Failed(UploadError),
}

enum UploadPhase {
    Reading {
        loaded_bytes: u64,
    },
    Decoding {
        fallback_bytes: Option<Vec<u8>>,
        decoder: Box<IncrementalDecodeJob>,
        last_frac: f32,
        last_stage: String,
    },
    BuildingProxy {
        loaded: Box<LoadedImage>,
        dst_w: u32,
        dst_h: u32,
        r: Vec<f32>,
        g: Vec<f32>,
        b: Vec<f32>,
        next_y: u32,
    },
    Analyzing {
        loaded: Box<LoadedImage>,
        proxy: Box<AstroImage>,
    },
    BrowserFallback,
}

pub struct UploadJob {
    pub filename: String,
    pub total_bytes: u64,
    pub started_sec: f64,
    pub smoothed_expected_sec: f64,
    phase: UploadPhase,
}

impl UploadJob {
    pub fn new_reading(filename: String, total_bytes: u64) -> Self {
        let started_sec = now_sec();
        Self {
            filename,
            total_bytes,
            started_sec,
            smoothed_expected_sec: initial_expected_prior(total_bytes, None),
            phase: UploadPhase::Reading { loaded_bytes: 0 },
        }
    }

    pub fn new_decoding(filename: String, bytes: Vec<u8>, max_dng_pixels: Option<usize>) -> Self {
        let total_bytes = bytes.len() as u64;
        let started_sec = now_sec();
        let fallback_bytes = should_keep_browser_fallback(&filename, bytes.len())
            .then(|| bytes.clone());
        let decoder = IncrementalDecodeJob::start(filename.clone(), bytes, max_dng_pixels);
        Self {
            filename,
            total_bytes,
            started_sec,
            smoothed_expected_sec: initial_expected_prior(total_bytes, None),
            phase: UploadPhase::Decoding {
                fallback_bytes,
                decoder: Box::new(decoder),
                last_frac: 0.0,
                last_stage: "Opening image file...".to_owned(),
            },
        }
    }

    pub fn update_read_progress(&mut self, loaded: u64, total: u64) {
        if total > 0 {
            self.total_bytes = total;
        }
        if let UploadPhase::Reading { loaded_bytes } = &mut self.phase {
            *loaded_bytes = loaded;
        }
    }

    pub fn transition_to_decoding(&mut self, bytes: Vec<u8>, max_dng_pixels: Option<usize>) {
        self.total_bytes = bytes.len() as u64;
        let fallback_bytes = should_keep_browser_fallback(&self.filename, bytes.len())
            .then(|| bytes.clone());
        let decoder = IncrementalDecodeJob::start(self.filename.clone(), bytes, max_dng_pixels);
        self.phase = UploadPhase::Decoding {
            fallback_bytes,
            decoder: Box::new(decoder),
            last_frac: 0.02,
            last_stage: "Inspecting format header...".to_owned(),
        };
    }

    pub fn transition_to_browser_fallback(&mut self, _orig_err: String) {
        self.phase = UploadPhase::BrowserFallback;
    }

    pub fn snapshot(&mut self) -> UploadProgressSnapshot {
        let elapsed_sec = (now_sec() - self.started_sec).max(0.0);
        let pixel_est = match &self.phase {
            UploadPhase::Decoding { decoder, .. } => decoder.pixel_count_estimate(),
            UploadPhase::BuildingProxy { loaded, .. } => Some(loaded.image.pixel_count()),
            UploadPhase::Analyzing { loaded, .. } => Some(loaded.image.pixel_count()),
            _ => None,
        };
        let (fraction, stage_label) = match &self.phase {
            UploadPhase::Reading { loaded_bytes } => {
                let ratio = if self.total_bytes > 0 {
                    (*loaded_bytes as f32 / self.total_bytes as f32).clamp(0.0, 1.0)
                } else {
                    0.05
                };
                let mb_l = *loaded_bytes as f64 / (1024.0 * 1024.0);
                let mb_t = self.total_bytes as f64 / (1024.0 * 1024.0);
                let label = if self.total_bytes > 0 {
                    format!("Reading file ({mb_l:.1} / {mb_t:.1} MB)...")
                } else {
                    format!("Reading {}...", self.filename)
                };
                (ratio * 0.18, label)
            }
            UploadPhase::Decoding {
                last_frac,
                last_stage,
                ..
            } => (0.18 + (*last_frac).clamp(0.0, 1.0) * 0.64, last_stage.clone()),
            UploadPhase::BuildingProxy { next_y, dst_h, .. } => {
                let ratio = (*next_y as f32 / (*dst_h).max(1) as f32).clamp(0.0, 1.0);
                (
                    0.82 + ratio * 0.11,
                    format!("Preparing GPU preview ({}/{})...", *next_y, *dst_h),
                )
            }
            UploadPhase::Analyzing { .. } => (0.95, "Computing statistics & STF...".to_owned()),
            UploadPhase::BrowserFallback => {
                (0.70, "Decoding via browser image codec...".to_owned())
            }
        };

        let prior = initial_expected_prior(self.total_bytes, pixel_est);
        let observed = if fraction >= 0.04 {
            elapsed_sec / f64::from(fraction)
        } else {
            prior
        };
        let weight = ((f64::from(fraction) - 0.03) / 0.35).clamp(0.0, 1.0);
        let raw_expected = (prior * (1.0 - weight) + observed * weight).max(elapsed_sec + 0.05);
        self.smoothed_expected_sec =
            (0.72 * self.smoothed_expected_sec + 0.28 * raw_expected).max(elapsed_sec + 0.05);
        let remaining_sec = (self.smoothed_expected_sec - elapsed_sec).max(0.0);

        UploadProgressSnapshot {
            filename: self.filename.clone(),
            total_bytes: self.total_bytes,
            fraction,
            stage_label,
            elapsed_sec,
            expected_sec: self.smoothed_expected_sec,
            remaining_sec,
        }
    }

    pub fn step_budget(&mut self, proxy_max_edge: u32) -> UploadTickOutcome {
        let t0 = now_sec();
        match &mut self.phase {
            UploadPhase::Reading { .. } | UploadPhase::BrowserFallback => {
                UploadTickOutcome::Pending
            }
            UploadPhase::Decoding {
                fallback_bytes,
                decoder,
                last_frac,
                last_stage,
            } => {
                loop {
                    match decoder.step(1) {
                        Ok(DecodeStepOutcome::InProgress(p)) => {
                            *last_frac = p.fraction;
                            *last_stage = p.stage;
                            if now_sec() - t0 >= FRAME_BUDGET_SEC {
                                return UploadTickOutcome::Pending;
                            }
                        }
                        Ok(DecodeStepOutcome::Finished(loaded)) => {
                            let (dst_w, dst_h) = AstroImage::proxy_dimensions(
                                loaded.image.width,
                                loaded.image.height,
                                proxy_max_edge,
                            );
                            if (dst_w, dst_h) == (loaded.image.width, loaded.image.height) {
                                let proxy = Box::new(loaded.image.clone());
                                self.phase = UploadPhase::Analyzing {
                                    loaded: Box::new(loaded),
                                    proxy,
                                };
                            } else {
                                let len = dst_w as usize * dst_h as usize;
                                self.phase = UploadPhase::BuildingProxy {
                                    loaded: Box::new(loaded),
                                    dst_w,
                                    dst_h,
                                    r: vec![0.0; len],
                                    g: vec![0.0; len],
                                    b: vec![0.0; len],
                                    next_y: 0,
                                };
                            }
                            return UploadTickOutcome::Pending;
                        }
                        Err(err) => {
                            let err_msg = err.to_string();
                            let try_browser = matches!(
                                err,
                                IoError::JpegDecode(_)
                                    | IoError::PngDecode(_)
                                    | IoError::UnsupportedFormat(_)
                            ) && !err_msg.contains("CR3")
                                && !err_msg.contains("planetary video");
                            if try_browser
                                && let Some(taken) = fallback_bytes.take()
                            {
                                return UploadTickOutcome::NeedsBrowserFallback {
                                    filename: self.filename.clone(),
                                    bytes: taken,
                                    orig_err: err_msg,
                                };
                            }
                            return UploadTickOutcome::Failed(UploadError::from_message(
                                self.filename.clone(),
                                err_msg,
                            ));
                        }
                    }
                }
            }
            UploadPhase::BuildingProxy {
                loaded,
                dst_w,
                dst_h,
                r,
                g,
                b,
                next_y,
            } => {
                let dw = *dst_w as usize;
                let dh = *dst_h;
                while *next_y < dh {
                    let y0 = *next_y;
                    let y1 = (y0 + PROXY_BAND_ROWS).min(dh);
                    let s = y0 as usize * dw;
                    let e = y1 as usize * dw;
                    loaded.image.downscale_proxy_rows(
                        *dst_w,
                        dh,
                        y0,
                        y1,
                        &mut r[s..e],
                        &mut g[s..e],
                        &mut b[s..e],
                    );
                    *next_y = y1;
                    if now_sec() - t0 >= FRAME_BUDGET_SEC && *next_y < dh {
                        return UploadTickOutcome::Pending;
                    }
                }
                let proxy_img = match AstroImage::from_planes(
                    *dst_w,
                    dh,
                    std::mem::take(r),
                    std::mem::take(g),
                    std::mem::take(b),
                    loaded.image.color_space,
                    loaded.image.metadata.clone(),
                ) {
                    Ok(img) => img,
                    Err(err) => {
                        return UploadTickOutcome::Failed(UploadError::from_message(
                            self.filename.clone(),
                            err.to_string(),
                        ));
                    }
                };
                let loaded_box = Box::new(LoadedImage {
                    image: AstroImage::new_zeros(1, 1, proxy_img.color_space).unwrap(),
                    raw_mono: None,
                });
                let mut owned_loaded = loaded_box;
                std::mem::swap(&mut owned_loaded, loaded);
                self.phase = UploadPhase::Analyzing {
                    loaded: owned_loaded,
                    proxy: Box::new(proxy_img),
                };
                UploadTickOutcome::Pending
            }
            UploadPhase::Analyzing { loaded, proxy } => {
                let before_rgba = Arc::new(proxy.to_rgba32f_interleaved());
                let before_stats = compute_stats(proxy);
                let diagnostics = diagnose_image(proxy, &before_stats);
                let dummy = LoadedImage {
                    image: AstroImage::new_zeros(1, 1, proxy.color_space).unwrap(),
                    raw_mono: None,
                };
                let owned_loaded = std::mem::replace(loaded.as_mut(), dummy);
                let native_patch_noise = measure_effective_patch_noise(&owned_loaded.image);
                let elapsed_sec = (now_sec() - self.started_sec).max(0.01);
                UploadTickOutcome::Completed(Box::new(PreparedUpload {
                    full_image: owned_loaded.image,
                    proxy_image: proxy.as_ref().clone(),
                    raw_mono: owned_loaded.raw_mono,
                    before_rgba,
                    before_stats,
                    diagnostics,
                    native_patch_noise,
                    elapsed_sec,
                }))
            }
        }
    }
}

pub struct ExportJob {
    pub filename: String,
    pub format: ExportFormat,
    pub target_step: PipelineStep,
    streamer: Option<StreamingPipelineExport>,
    total_steps: usize,
    completed_steps: usize,
    started_sec: f64,
    smoothed_expected_sec: f64,
}

impl ExportJob {
    pub fn start(
        full: AstroImage,
        params: PipelineParams,
        target_step: PipelineStep,
        format: ExportFormat,
        proxy_long_edge: u32,
    ) -> Self {
        let filename = full.metadata.name.clone();
        let full_long_edge = full.width.max(full.height);
        let scaled_params = params.scaled_for_dimensions(proxy_long_edge, full_long_edge);
        let streamer = StreamingPipelineExport::new(full, scaled_params, target_step);
        let total_steps = streamer.total_steps();
        let prior = (total_steps as f64 * 0.25 + 0.4).max(0.5);
        Self {
            filename,
            format,
            target_step,
            streamer: Some(streamer),
            total_steps,
            completed_steps: 0,
            started_sec: now_sec(),
            smoothed_expected_sec: prior,
        }
    }

    pub fn progress_info(&mut self) -> (f32, String, f64, f64) {
        let total = (self.total_steps + 1).max(1);
        let frac = (self.completed_steps as f32 / total as f32).clamp(0.05, 0.96);
        let elapsed = (now_sec() - self.started_sec).max(0.0);
        let obs = elapsed / f64::from(frac);
        let w = f64::from(frac).clamp(0.0, 1.0);
        let exp = (self.smoothed_expected_sec * (1.0 - w * 0.4) + obs * (w * 0.4)).max(elapsed + 0.1);
        self.smoothed_expected_sec = exp;
        let rem = (exp - elapsed).max(0.0);
        let label = if let Some(s) = self.streamer.as_ref().and_then(|st| st.next_step()) {
            format!("Rendering Step {} ({})...", s.number(), s.short_name())
        } else {
            format!("Encoding {}...", self.format.extension().to_uppercase())
        };
        (frac, label, exp, rem)
    }

    pub fn step_one(&mut self) -> Option<(Result<String, String>, AstroImage)> {
        let streamer = self.streamer.as_mut()?;
        if streamer.next_step().is_some() {
            streamer.step_one();
            self.completed_steps += 1;
            return None;
        }
        let streamer = self.streamer.take()?;
        let processed = streamer.finish();
        let res = export_image(&processed, &self.filename, self.format);
        Some((res, processed))
    }
}

fn should_keep_browser_fallback(filename: &str, byte_len: usize) -> bool {
    if byte_len > 20 * 1024 * 1024 {
        return false;
    }
    let lower = filename.to_ascii_lowercase();
    ![".dng", ".fits", ".fit", ".fts", ".xisf", ".gz"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn initial_expected_prior(total_bytes: u64, pixel_est: Option<usize>) -> f64 {
    if let Some(px) = pixel_est {
        ((px as f64 / 1_000_000.0) * 0.22 + 0.45).clamp(0.4, 30.0)
    } else {
        let mb = total_bytes as f64 / (1024.0 * 1024.0);
        (mb * 0.14 + 0.55).clamp(0.4, 25.0)
    }
}
