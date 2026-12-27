//! Async upload/decode/export/OPFS/AI event polling, URL query parsing, and image preparation.

use std::sync::Arc;

use astro_core::{
    AstroImage, ColorSpace, CurveChannel, DagPipelineCache, ImageMetadata, PipelineParams,
    PipelineStep, PresetId, compute_auto_stf, compute_stats, diagnose_image,
    is_likely_pre_stretched, measure_effective_patch_noise, preset_from_slug,
    recommend_preset_with_noise,
};
use astro_io::encode_fits_u16;

use crate::export::ExportFormat;
use crate::file_dialog::{
    PendingFileLoad, consume_staged_upload_if_present, trigger_browser_image_fallback,
};
use crate::opfs::save_checkpoint_async;
use crate::samples::StudioSample;
use crate::state::{
    AstroStudioApp, CompareReference, EditorExperience, MOBILE_PROXY_MAX_LONG_EDGE, MobileTab,
    PROXY_MAX_LONG_EDGE, PendingUrlSampleSetup, PipelineViewMode, UploadBanner, WorkspaceMode,
};
use crate::upload_job::{ExportJob, PreparedUpload, UploadError, UploadJob, UploadTickOutcome};

impl AstroStudioApp {
    pub fn set_loaded_image(
        &mut self,
        image: AstroImage,
        raw_mono: Option<Vec<f32>>,
        reset_fit: bool,
        is_custom_upload: bool,
        ctx: &egui::Context,
    ) {
        let proxy_edge = if is_compact_viewport() {
            MOBILE_PROXY_MAX_LONG_EDGE
        } else {
            PROXY_MAX_LONG_EDGE
        };
        let proxy = image.downscale_proxy(proxy_edge);
        let before_rgba = Arc::new(proxy.to_rgba32f_interleaved());
        let before_stats = compute_stats(&proxy);
        let diagnostics = diagnose_image(&proxy, &before_stats);
        let native_patch_noise = measure_effective_patch_noise(&image);
        let prepared = PreparedUpload {
            full_image: image,
            proxy_image: proxy,
            raw_mono,
            before_rgba,
            before_stats,
            diagnostics,
            native_patch_noise,
            elapsed_sec: 0.0,
        };
        self.apply_prepared_image(prepared, reset_fit, is_custom_upload, ctx);
    }

    pub fn set_prepared_image(&mut self, prepared: PreparedUpload, ctx: &egui::Context) {
        let name = prepared.full_image.metadata.name.clone();
        let dims = format!("{}x{}", prepared.full_image.width, prepared.full_image.height);
        let fmt = prepared.full_image.metadata.bit_depth_label.clone();
        let secs = prepared.elapsed_sec;
        self.apply_prepared_image(prepared, true, true, ctx);
        self.status_message = format!("Loaded {name} ({dims}, {fmt}) in {secs:.1}s");
    }

    pub fn set_prepared_sample(
        &mut self,
        prepared: PreparedUpload,
        target: StudioSample,
        setup: Option<PendingUrlSampleSetup>,
        ctx: &egui::Context,
    ) {
        let dims = format!("{}x{}", prepared.full_image.width, prepared.full_image.height);
        let fmt = prepared.full_image.metadata.bit_depth_label.clone();
        self.selected_sample = Some(target);
        self.workspace_mode = WorkspaceMode::Studio;
        self.mobile_tab = MobileTab::View;
        self.upload_banner = None;
        self.apply_prepared_image(prepared, true, false, ctx);
        if let Some(cfg) = setup {
            if let Some(preset) = cfg.preset {
                self.apply_preset_with_step_jump(preset, false);
                self.finish_pipeline_job_sync();
                self.available_saved_recipe = None;
            }
            if let Some(step) = cfg.step {
                self.select_step(step);
                self.finish_pipeline_job_sync();
                if cfg.enable_step
                    && step.is_processing_stage()
                    && !self.params.is_step_enabled(step)
                {
                    self.toggle_step_enabled(step);
                    self.finish_pipeline_job_sync();
                    self.auto_tune_active_step();
                    self.finish_pipeline_job_sync();
                }
            }
            self.history.clear();
            self.recipe_autosave_dirty = false;
            self.recipe_saved_label = None;
        }
        self.status_message = format!(
            "Loaded {} — {} ({dims}, {fmt})",
            target.label(),
            target.credit_short()
        );
    }

    fn apply_prepared_image(
        &mut self,
        prepared: PreparedUpload,
        reset_fit: bool,
        is_custom_upload: bool,
        ctx: &egui::Context,
    ) {
        self.upload_job = None;
        self.last_upload_snapshot = None;
        self.upload_error = None;
        self.is_custom_upload = is_custom_upload;
        if is_custom_upload {
            self.selected_sample = None;
        }
        let image = prepared.full_image;
        let proxy = prepared.proxy_image;
        let before_rgba = prepared.before_rgba;
        let before_stats = prepared.before_stats;
        self.selected_bayer = image.metadata.bayer;
        self.raw_mono_bayer = prepared.raw_mono;
        self.proxy_source_gen = self.proxy_source_gen.saturating_add(1);
        self.diagnostics = prepared.diagnostics;
        self.recommended_preset = Some(recommend_preset_with_noise(
            &proxy,
            &before_stats,
            Some(prepared.native_patch_noise),
        ));

        let is_linear_dark = !is_likely_pre_stretched(&image, &before_stats);
        self.is_source_linear_dark = is_linear_dark;

        if reset_fit {
            self.compare.blink_before = false;
            self.compare.wipe_enabled = false;
            self.compare.side_by_side = false;
            self.compare.clipping_overlay = false;
            self.tour_playing = false;
            self.params = PipelineParams::clean_start(is_linear_dark);
            self.active_preset = Some(PresetId::CleanStart);
            self.preset_customized = false;
            self.auto_synced_steps = [false; 18];
            self.step_auto_notes.clear();
            self.pending_downstream_resync_after = None;
            self.history.clear();
            self.frame_pre_edit_snapshot = None;
            self.pending_edit_label = None;
            self.recipe_autosave_dirty = false;
            self.recipe_saved_label = None;
            self.available_saved_recipe = crate::storage::load_recipe(&image.metadata.name)
                .filter(|r| {
                    crate::storage::is_recipe_compatible(
                        r,
                        &image.metadata.name,
                        image.width,
                        image.height,
                    )
                });
            self.view_mode = PipelineViewMode::UpToSelected;
            self.compare_ref = CompareReference::Original;
            self.active_curve_channel = CurveChannel::Master;
            self.active_step = PipelineStep::AutoStretch;
            self.viewport.pan = [0.0, 0.0];
        }

        if is_custom_upload && reset_fit {
            self.workspace_mode = WorkspaceMode::Studio;
            self.mobile_tab = MobileTab::View;

            let now = Some(ctx.input(|i| i.time));
            let msg = if is_linear_dark {
                format!(
                    "Loaded {} ({}x{}, {}) — Clean Start (Auto-STF preview active)",
                    image.metadata.name, image.width, image.height, image.metadata.bit_depth_label
                )
            } else {
                format!(
                    "Loaded {} ({}x{}, {}) — Clean Start (pre-stretched photo)",
                    image.metadata.name, image.width, image.height, image.metadata.bit_depth_label
                )
            };
            self.upload_banner = Some(if is_linear_dark {
                UploadBanner::success(msg, now)
            } else {
                UploadBanner::info(msg, now)
            });
        }

        self.before_stf_params = compute_auto_stf(&before_stats, &self.params.stf);
        self.before_stf_enabled = self.params.stf.enabled;
        self.before_is_original = true;
        self.before_dims = [proxy.width, proxy.height];
        self.before_rgba_cache = Some(before_rgba);
        self.before_upload_gen = self.before_upload_gen.saturating_add(1);
        self.source_stats_cache = Some(before_stats);
        self.active_cached_gen = 0;
        self.before_cached_gen = 0;
        self.pipeline_job = None;
        self.pending_commit = None;

        if let Some(dag) = &mut self.proxy_dag {
            dag.set_source(proxy, self.proxy_source_gen);
        } else {
            self.proxy_dag = Some(DagPipelineCache::new(proxy, self.proxy_source_gen));
        }
        if let Some(dag) = &self.proxy_dag {
            self.before_cached_gen =
                dag.stage_output_gen(PipelineStep::SingleExposure, &self.params);
        }

        self.pending_auto_ghs = false;
        if reset_fit {
            self.ghs_initialized = false;
        }
        // Keep auto-OPFS checkpoints within ~32 MB so large 24MP+ DSLR uploads never risk browser OOM.
        self.pending_opfs_checkpoint = self.opfs.available && image.pixel_count() <= 4_000_000;
        self.warmup_frames_seen = 0;
        self.dirty_thumbnails_from_step = Some(1);
        self.deferred_thumbnails_from_step = None;
        self.stf_thumbnails_pending = false;
        self.ready_notified = false;
        set_body_ready_flag(false);

        self.rebuild_curve_lut();
        self.full_image = Some(image);
        if reset_fit {
            self.viewport.fit_requested = true;
        }
        self.refresh_active_stage(true);
    }

    pub fn export_current_full_res(&mut self, format: ExportFormat, ctx: &egui::Context) {
        self.pending_commit = None;
        self.finish_pipeline_job_sync();
        self.flush_pending_downstream_resync_full_sync();
        let eval_step = self.effective_eval_step();
        if eval_step.is_non_linear() && self.params.ghs.enabled {
            self.ensure_auto_ghs_computed();
        }
        let proxy_edge = self
            .proxy_dag
            .as_ref()
            .map(|d| d.source().width.max(d.source().height))
            .unwrap_or_else(|| {
                if is_compact_viewport() {
                    MOBILE_PROXY_MAX_LONG_EDGE
                } else {
                    PROXY_MAX_LONG_EDGE
                }
            });
        let Some(full) = &self.full_image else {
            self.status_message = "No image loaded to export".to_owned();
            return;
        };
        self.export_job = Some(ExportJob::start(
            full.clone(),
            self.params.clone(),
            eval_step,
            format,
            proxy_edge,
        ));
        self.status_message = format!(
            "Preparing full-resolution {} export...",
            format.extension().to_uppercase()
        );
        ctx.request_repaint();
    }

    fn record_upload_error(&mut self, filename: String, err_msg: String) {
        let uerr = UploadError::from_message(filename.clone(), err_msg);
        let msg = format!("Could not open {filename}: {}", uerr.message);
        if self.full_image.is_some() {
            self.upload_banner = Some(UploadBanner::error(msg.clone()));
        } else {
            self.ready_notified = true;
            set_body_ready_flag(true);
        }
        self.upload_error = Some(uerr);
        self.status_message = msg;
    }

    pub fn poll_async_events(&mut self, ctx: &egui::Context) {
        let max_decode_pixels = if cfg!(target_arch = "wasm32") {
            Some(if is_compact_viewport() { 8_000_000 } else { 24_000_000 })
        } else {
            None
        };
        let proxy_edge = if is_compact_viewport() {
            MOBILE_PROXY_MAX_LONG_EDGE
        } else {
            PROXY_MAX_LONG_EDGE
        };

        let mut received_file = false;
        while let Ok(msg) = self.file_rx.try_recv() {
            if msg.load_id() != self.active_load_id {
                continue;
            }
            received_file = true;
            match msg {
                PendingFileLoad::ReadProgress { filename, loaded, total, .. } => {
                    self.upload_error = None;
                    self.upload_banner = None;
                    let recreate = self
                        .upload_job
                        .as_ref()
                        .is_none_or(|j| j.filename != filename);
                    if recreate {
                        self.upload_job = Some(UploadJob::new_reading(filename, total));
                    }
                    if let Some(job) = &mut self.upload_job {
                        job.update_read_progress(loaded, total);
                    }
                }
                PendingFileLoad::RawBytes { filename, bytes, .. } => {
                    self.upload_error = None;
                    self.upload_banner = None;
                    match &mut self.upload_job {
                        Some(job) if job.filename == filename || job.filename == "uploaded image" => {
                            job.filename = filename;
                            job.transition_to_decoding(bytes, max_decode_pixels);
                        }
                        _ => {
                            self.upload_job =
                                Some(UploadJob::new_decoding(filename, bytes, max_decode_pixels));
                        }
                    }
                }
                PendingFileLoad::DecodedRgba {
                    filename,
                    width,
                    height,
                    rgba8,
                    format_label,
                    ..
                } => {
                    self.upload_job = None;
                    self.last_upload_snapshot = None;
                    if let Some(cap) = max_decode_pixels
                        && (width as usize).saturating_mul(height as usize) > cap
                    {
                        self.record_upload_error(
                            filename,
                            format!(
                                "Image {width}x{height} exceeds browser cap ({:.1} MP) — use desktop/CLI or resize first",
                                cap as f64 / 1_000_000.0
                            ),
                        );
                    } else {
                        match rgba8_to_astro_image(&filename, width, height, &rgba8, format_label) {
                            Ok(img) => {
                                let fmt = img.metadata.bit_depth_label.clone();
                                self.set_loaded_image(img, None, true, true, ctx);
                                self.status_message =
                                    format!("Loaded {filename} ({width}x{height}, {fmt})");
                            }
                            Err(err) => self.record_upload_error(filename, err),
                        }
                    }
                }
                PendingFileLoad::Error { filename, message, .. } => {
                    self.upload_job = None;
                    self.last_upload_snapshot = None;
                    self.pending_sample_target = None;
                    self.pending_url_sample_setup = None;
                    self.record_upload_error(filename, message);
                }
                PendingFileLoad::ClearLoading { .. } => {
                    if self.upload_job.is_some() {
                        self.upload_job = None;
                        self.last_upload_snapshot = None;
                        self.pending_sample_target = None;
                        self.pending_url_sample_setup = None;
                        if self.full_image.is_none() {
                            self.ready_notified = true;
                            set_body_ready_flag(true);
                        }
                        self.status_message = "Ready".to_owned();
                    }
                }
            }
        }
        if received_file {
            ctx.request_repaint();
        }

        if let Some(mut job) = self.upload_job.take() {
            match job.step_budget(proxy_edge) {
                UploadTickOutcome::Pending => {
                    self.last_upload_snapshot = Some(job.snapshot());
                    if let Some(s) = &self.last_upload_snapshot {
                        self.status_message = format!(
                            "{} ({:.0}% — ~{:.1}s left)",
                            s.stage_label,
                            s.fraction * 100.0,
                            s.remaining_sec
                        );
                    }
                    self.upload_job = Some(job);
                    ctx.request_repaint();
                }
                UploadTickOutcome::NeedsBrowserFallback {
                    filename,
                    bytes,
                    orig_err,
                } => {
                    job.transition_to_browser_fallback(orig_err.clone());
                    self.last_upload_snapshot = Some(job.snapshot());
                    self.upload_job = Some(job);
                    self.status_message = format!("Trying browser decoder for {filename}...");
                    trigger_browser_image_fallback(
                        self.active_load_id,
                        filename,
                        bytes,
                        orig_err,
                        max_decode_pixels,
                        self.file_tx.clone(),
                        ctx.clone(),
                    );
                    ctx.request_repaint();
                }
                UploadTickOutcome::Failed(uerr) => {
                    self.last_upload_snapshot = None;
                    self.pending_sample_target = None;
                    self.pending_url_sample_setup = None;
                    self.record_upload_error(uerr.filename, uerr.message);
                    ctx.request_repaint();
                }
                UploadTickOutcome::Completed(prepared) => {
                    let matched_sample = self
                        .pending_sample_target
                        .take()
                        .and_then(|(id, target)| (id == self.active_load_id).then_some(target));
                    if let Some(target) = matched_sample {
                        let setup = self.pending_url_sample_setup.take();
                        self.set_prepared_sample(*prepared, target, setup, ctx);
                    } else {
                        self.pending_url_sample_setup = None;
                        self.set_prepared_image(*prepared, ctx);
                    }
                    ctx.request_repaint();
                }
            }
        }

        if let Some(mut export) = self.export_job.take() {
            if let Some((res, processed)) = export.step_one() {
                let name = export.filename;
                if self.opfs.available && processed.pixel_count() <= 4_000_000 {
                    save_checkpoint_async(
                        format!("export_step{}_{}.fits", export.target_step.number(), name),
                        encode_fits_u16(&processed),
                        self.opfs_tx.clone(),
                        ctx.clone(),
                    );
                }
                match res {
                    Ok(msg) => self.status_message = msg,
                    Err(err) => self.status_message = format!("Export failed: {err}"),
                }
            } else {
                self.export_job = Some(export);
                ctx.request_repaint();
            }
        }

        while let Ok(ev) = self.opfs_rx.try_recv() {
            self.opfs.total_bytes = ev.total_bytes;
            self.opfs.last_checkpoint = Some(ev.label);
        }

        while let Ok(ev) = self.ai_rx.try_recv() {
            self.ai.starless_onnx_bytes = ev.starless_bytes;
            self.ai.denoise_onnx_bytes = ev.denoise_bytes;
            if let Some(msg) = ev.message {
                self.ai.last_message = Some(msg.clone());
                self.status_message = msg;
            }
        }
    }
}

pub(crate) fn consume_staged_upload_if_present_wrap(
    app: &AstroStudioApp,
    load_id: u64,
    ctx: &egui::Context,
) -> bool {
    consume_staged_upload_if_present(load_id, app.file_tx.clone(), ctx.clone())
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn is_compact_viewport() -> bool {
    web_sys::window()
        .and_then(|w| w.inner_width().ok())
        .and_then(|v| v.as_f64())
        .is_some_and(|w| w < 780.0)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn is_compact_viewport() -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn set_body_ready_flag(ready: bool) {
    if let Some(body) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.body()) {
        let _ = body.set_attribute("data-astro-ready", if ready { "1" } else { "0" });
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn set_body_ready_flag(_ready: bool) {}

pub(crate) fn initial_sample_from_url() -> Option<StudioSample> {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(search) = window.location().search()
    {
        return StudioSample::from_url_query(&search);
    }
    None
}

pub(crate) fn initial_mode_from_url() -> Option<EditorExperience> {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(search) = window.location().search()
    {
        for part in search.trim_start_matches('?').split('&') {
            if let Some(val) = part.strip_prefix("mode=") {
                if val.eq_ignore_ascii_case("beginner") {
                    return Some(EditorExperience::Beginner);
                }
                if val.eq_ignore_ascii_case("advanced") {
                    return Some(EditorExperience::Advanced);
                }
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = EditorExperience::Beginner;
    }
    None
}

pub(crate) fn initial_step_from_url() -> Option<PipelineStep> {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(search) = window.location().search()
    {
        for part in search.trim_start_matches('?').split('&') {
            if let Some(val) = part.strip_prefix("step=") {
                if let Ok(num) = val.parse::<u8>()
                    && let Some(step) = PipelineStep::ALL.iter().copied().find(|s| s.number() == num)
                {
                    return Some(step);
                }
                if let Some(step) = PipelineStep::ALL
                    .iter()
                    .copied()
                    .find(|s| s.slug().eq_ignore_ascii_case(val))
                {
                    return Some(step);
                }
            }
        }
    }
    None
}

pub(crate) fn initial_enable_from_url() -> bool {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(search) = window.location().search()
    {
        return search
            .trim_start_matches('?')
            .split('&')
            .any(|part| part.eq_ignore_ascii_case("enable=1") || part.eq_ignore_ascii_case("enable=true"));
    }
    false
}

pub(crate) fn initial_preset_from_url() -> Option<PresetId> {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(search) = window.location().search()
    {
        for part in search.trim_start_matches('?').split('&') {
            if let Some(val) = part.strip_prefix("preset=") {
                return preset_from_slug(val);
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = preset_from_slug;
    }
    None
}

fn rgba8_to_astro_image(
    filename: &str,
    width: u32,
    height: u32,
    rgba8: &[u8],
    format_label: String,
) -> Result<AstroImage, String> {
    let n = width as usize * height as usize;
    if rgba8.len() < n * 4 {
        return Err("truncated RGBA bitmap from browser decoder".to_owned());
    }
    let mut r = Vec::with_capacity(n);
    let mut g = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);
    for px in rgba8.as_chunks::<4>().0.iter().take(n) {
        r.push(f32::from(px[0]) / 255.0);
        g.push(f32::from(px[1]) / 255.0);
        b.push(f32::from(px[2]) / 255.0);
    }
    let metadata = ImageMetadata {
        name: filename.to_owned(),
        bit_depth_label: format_label,
        ..Default::default()
    };
    AstroImage::from_planes(width, height, r, g, b, ColorSpace::NonLinear, metadata)
        .map_err(|err| err.to_string())
}
