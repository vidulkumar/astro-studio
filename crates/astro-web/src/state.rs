use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use astro_core::{
    AstroImage, BayerPattern, ColorSpace, CurveChannel, DagPipelineCache, ImageDiagnostic,
    ImageMetadata, ImageStats, PipelineParams, PipelineStep, SampleTarget, StfParams,
    apply_stf_cpu, build_combined_curve_lut_rgba, compute_auto_stf, compute_stats,
    debayer_bilinear, diagnose_image, generate_sample_target,
};
use astro_gpu::{CompareOverlayConfig, LiveFinishingConfig, ViewportState};
use astro_io::encode_fits_u16;

use crate::ai_bridge::{
    AiEvent, AiStatus, has_webgpu, is_ai_available, refresh_cached_models_async,
};
use crate::export::ExportFormat;
use crate::file_dialog::{
    PendingFileLoad, consume_staged_upload_if_present, trigger_browser_image_fallback,
};
use crate::opfs::{OpfsEvent, OpfsStatus, is_opfs_available, save_checkpoint_async};
use crate::theme::{ThemePreset, ThemeTokens};
use crate::upload_job::{
    ExportJob, PreparedUpload, UploadError, UploadJob, UploadProgressSnapshot, UploadTickOutcome,
    now_sec,
};

pub const PROXY_MAX_LONG_EDGE: u32 = 2048;
pub const MOBILE_PROXY_MAX_LONG_EDGE: u32 = 960;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct UploadBanner {
    pub kind: BannerKind,
    pub text: String,
    pub created_at_sec: Option<f64>,
}

impl UploadBanner {
    pub fn info(text: impl Into<String>, now_sec: Option<f64>) -> Self {
        Self {
            kind: BannerKind::Info,
            text: text.into(),
            created_at_sec: now_sec,
        }
    }

    pub fn success(text: impl Into<String>, now_sec: Option<f64>) -> Self {
        Self {
            kind: BannerKind::Success,
            text: text.into(),
            created_at_sec: now_sec,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            kind: BannerKind::Error,
            text: text.into(),
            created_at_sec: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkspaceMode {
    #[default]
    Studio,
    JourneyGrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MobileTab {
    #[default]
    View,
    Steps,
    Adjust,
    Compare,
    Journey,
}

pub struct StepThumbnail {
    pub texture: egui::TextureHandle,
    pub width: u32,
    pub height: u32,
}

pub struct AstroStudioApp {
    pub workspace_mode: WorkspaceMode,
    pub mobile_tab: MobileTab,
    pub theme_preset: ThemePreset,
    pub selected_sample: Option<SampleTarget>,
    pub is_custom_upload: bool,
    pub upload_job: Option<UploadJob>,
    pub last_upload_snapshot: Option<UploadProgressSnapshot>,
    pub upload_error: Option<UploadError>,
    pub export_job: Option<ExportJob>,
    pub upload_banner: Option<UploadBanner>,
    pub diagnostics: Vec<ImageDiagnostic>,

    pub full_image: Option<AstroImage>,
    pub raw_mono_bayer: Option<Vec<f32>>,
    pub proxy_dag: Option<DagPipelineCache>,
    pub proxy_source_gen: u64,

    pub active_rgba_cache: Option<Arc<Vec<f32>>>,
    pub active_dims: [u32; 2],
    pub active_upload_gen: u64,

    pub before_rgba_cache: Option<Arc<Vec<f32>>>,
    pub before_dims: [u32; 2],
    pub before_upload_gen: u64,
    pub before_stf_params: StfParams,

    pub curve_lut_rgba: Arc<Vec<f32>>,
    pub curve_lut_gen: u64,
    pub active_curve_channel: CurveChannel,

    pub params: PipelineParams,
    pub active_stats: Option<ImageStats>,
    pub active_stf_params: StfParams,
    pub histogram_stretched: bool,

    pub viewport: ViewportState,
    pub compare: CompareOverlayConfig,
    pub last_canvas_px: [f32; 2],
    pub cursor_full_pos: Option<(u32, u32)>,

    pub active_step: PipelineStep,
    pub selected_bayer: BayerPattern,
    pub show_all_filmstrip_steps: bool,
    pub filmstrip_collapsed: bool,

    pub tour_playing: bool,
    pub tour_last_tick: f64,

    pub thumbnails: HashMap<PipelineStep, StepThumbnail>,
    pub thumbnails_dirty: bool,
    pub pending_thumbnails: Vec<PipelineStep>,
    pub warmup_total_steps: usize,
    pub warmup_started_sec: Option<f64>,
    pub pending_auto_ghs: bool,
    pub pending_opfs_checkpoint: bool,
    pub warmup_frames_seen: u32,
    pub ready_notified: bool,
    pub stage_metrics: Vec<astro_core::StageMetric>,
    pub ui_probe: crate::ui_probe::UiProbe,

    pub status_message: String,
    pub gpu_backend_label: String,
    pub opfs: OpfsStatus,
    pub ai: AiStatus,

    pub file_tx: Sender<PendingFileLoad>,
    pub file_rx: Receiver<PendingFileLoad>,
    pub opfs_tx: Sender<OpfsEvent>,
    pub opfs_rx: Receiver<OpfsEvent>,
    pub ai_tx: Sender<AiEvent>,
    pub ai_rx: Receiver<AiEvent>,
}

impl AstroStudioApp {
    pub fn init(cc: &eframe::CreationContext<'_>, gpu_backend_label: String) -> Self {
        let (file_tx, file_rx) = channel();
        let (opfs_tx, opfs_rx) = channel();
        let (ai_tx, ai_rx) = channel();
        let default_params = PipelineParams::default();
        let curve_lut_rgba = Arc::new(build_combined_curve_lut_rgba(&default_params.final_adjust));

        let mut app = Self {
            workspace_mode: WorkspaceMode::Studio,
            mobile_tab: MobileTab::View,
            theme_preset: ThemePreset::default(),
            selected_sample: None,
            is_custom_upload: false,
            upload_job: None,
            last_upload_snapshot: None,
            upload_error: None,
            export_job: None,
            upload_banner: None,
            diagnostics: Vec::new(),
            full_image: None,
            raw_mono_bayer: None,
            proxy_dag: None,
            proxy_source_gen: 0,
            active_rgba_cache: None,
            active_dims: [1, 1],
            active_upload_gen: 0,
            before_rgba_cache: None,
            before_dims: [1, 1],
            before_upload_gen: 0,
            before_stf_params: StfParams::default(),
            curve_lut_rgba,
            curve_lut_gen: 1,
            active_curve_channel: CurveChannel::Master,
            params: default_params,
            active_stats: None,
            active_stf_params: StfParams::default(),
            histogram_stretched: true,
            viewport: ViewportState::default(),
            compare: CompareOverlayConfig::default(),
            last_canvas_px: [960.0, 680.0],
            cursor_full_pos: None,
            active_step: PipelineStep::AutoStretch,
            selected_bayer: BayerPattern::None,
            show_all_filmstrip_steps: false,
            filmstrip_collapsed: false,
            tour_playing: false,
            tour_last_tick: 0.0,
            thumbnails: HashMap::new(),
            thumbnails_dirty: false,
            pending_thumbnails: Vec::new(),
            warmup_total_steps: 0,
            warmup_started_sec: None,
            pending_auto_ghs: false,
            pending_opfs_checkpoint: false,
            warmup_frames_seen: 0,
            ready_notified: false,
            stage_metrics: Vec::new(),
            ui_probe: crate::ui_probe::UiProbe::default(),
            status_message: "Ready — upload an image or choose a sample".to_owned(),
            gpu_backend_label,
            opfs: OpfsStatus {
                available: is_opfs_available(),
                ..Default::default()
            },
            ai: AiStatus {
                available: is_ai_available(),
                webgpu_available: has_webgpu(),
                ..Default::default()
            },
            file_tx,
            file_rx,
            opfs_tx,
            opfs_rx,
            ai_tx,
            ai_rx,
        };

        app.theme().apply(&cc.egui_ctx);
        refresh_cached_models_async(app.ai_tx.clone(), cc.egui_ctx.clone());
        if consume_staged_upload_if_present(app.file_tx.clone(), cc.egui_ctx.clone()) {
            app.upload_job = Some(UploadJob::new_reading("uploaded image".to_owned(), 0));
            app.last_upload_snapshot = app.upload_job.as_mut().map(UploadJob::snapshot);
            app.status_message = "Loading uploaded image...".to_owned();
            set_body_ready_flag(false);
        } else if let Some(target) = initial_sample_from_url() {
            app.load_sample_target(target, &cc.egui_ctx);
        } else {
            app.ready_notified = true;
            set_body_ready_flag(true);
        }
        app
    }

    pub fn theme(&self) -> ThemeTokens {
        ThemeTokens::from_preset(self.theme_preset)
    }

    pub fn set_theme(&mut self, preset: ThemePreset, ctx: &egui::Context) {
        self.theme_preset = preset;
        self.theme().apply(ctx);
        self.status_message = format!("Theme skin: {}", preset.label());
    }

    pub fn rebuild_curve_lut(&mut self) {
        self.curve_lut_rgba = Arc::new(build_combined_curve_lut_rgba(&self.params.final_adjust));
        self.curve_lut_gen = self.curve_lut_gen.saturating_add(1);
    }

    pub fn is_live_gpu_finishing_active(&self) -> bool {
        matches!(
            self.active_step,
            PipelineStep::Vibrance
                | PipelineStep::ColourNeutralization
                | PipelineStep::FinalAdjustment
        ) && self.params.final_adjust.crop_rotate.is_identity()
    }

    pub fn live_finishing_config(&self) -> LiveFinishingConfig {
        if !self.is_live_gpu_finishing_active() {
            return LiveFinishingConfig::default();
        }
        let step_num = self.active_step.number();
        let vib = &self.params.vibrance;
        let scnr = &self.params.scnr;
        let fa = &self.params.final_adjust;
        LiveFinishingConfig {
            vibrance_enabled: step_num >= 13 && vib.enabled,
            vibrance: vib.vibrance,
            saturation: vib.saturation,
            cool_boost: vib.cool_boost,
            warm_boost: vib.warm_boost,
            protect_shadows: vib.protect_shadows,
            scnr_enabled: step_num >= 14 && scnr.enabled,
            scnr_amount: scnr.amount,
            scnr_channel: scnr.channel.as_u32(),
            scnr_method: scnr.method.as_u32(),
            preserve_lightness: scnr.preserve_lightness,
            final_enabled: step_num >= 15 && fa.enabled,
            black_clip: fa.black_clip,
            white_clip: fa.white_clip,
            gamma: fa.gamma,
            lut_active: true,
        }
    }

    pub fn load_sample_target(&mut self, target: SampleTarget, ctx: &egui::Context) {
        self.selected_sample = Some(target);
        self.upload_job = None;
        self.last_upload_snapshot = None;
        self.upload_error = None;
        let (w, h) = if is_compact_viewport() { (720, 480) } else { (1280, 854) };
        let mut synthetic = generate_sample_target(target, w, h);
        synthetic.metadata.name = target.filename().to_owned();
        synthetic.metadata.bit_depth_label = "16-bit FITS (Sample)".to_owned();
        self.upload_banner = None;
        self.set_loaded_image(synthetic, None, true, false, ctx);
        self.status_message = format!("Loaded 16-bit FITS sample: {}", target.label());
    }

    pub fn cancel_active_upload(&mut self) {
        self.upload_job = None;
        self.last_upload_snapshot = None;
        self.status_message = "Upload cancelled".to_owned();
    }

    pub fn ensure_auto_ghs_computed(&mut self) {
        if !self.pending_auto_ghs {
            return;
        }
        let prev_enabled = self.params.ghs.enabled;
        if let Some(dag) = &mut self.proxy_dag {
            dag.ensure_up_to(&self.params, PipelineStep::Denoise);
            let denoise_stats = compute_stats(
                dag.image_for_step_with_params(PipelineStep::Denoise, &self.params),
            );
            self.params.ghs = astro_core::suggest_auto_ghs(&denoise_stats);
            self.params.ghs.enabled = prev_enabled;
        }
        self.pending_auto_ghs = false;
    }

    pub fn enable_all_steps(&mut self) {
        for step in PipelineStep::ACTIVE_CURRENT {
            if step.number() >= 3 {
                self.params.set_step_enabled(step, true);
            }
        }
        self.pending_auto_ghs = true;
        self.ensure_auto_ghs_computed();
        self.refresh_active_stage(true);
        self.status_message = "Enabled all pipeline stages (Steps 3–15)".to_owned();
    }

    pub fn disable_all_steps(&mut self) {
        for step in PipelineStep::ACTIVE_CURRENT {
            if step.number() >= 4 {
                self.params.set_step_enabled(step, false);
            }
        }
        self.params.stf.enabled = true;
        self.pending_auto_ghs = false;
        self.refresh_active_stage(true);
        self.status_message = "Disabled Steps 4–15 (Auto-STF active)".to_owned();
    }

    pub fn solo_active_step(&mut self) {
        let step = self.active_step;
        for s in PipelineStep::ACTIVE_CURRENT {
            if s.number() >= 4 {
                self.params.set_step_enabled(s, s == step);
            }
        }
        self.params.stf.enabled = step != PipelineStep::SingleExposure;
        if step == PipelineStep::StretchGhs {
            self.pending_auto_ghs = true;
            self.ensure_auto_ghs_computed();
            self.params.ghs.enabled = true;
        }
        self.refresh_active_stage(true);
        self.status_message = format!("Isolated Step {}: {}", step.number(), step.name());
    }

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
        let prepared = PreparedUpload {
            full_image: image,
            proxy_image: proxy,
            raw_mono,
            before_rgba,
            before_stats,
            diagnostics,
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

        let avg_med = (before_stats.channels[0].median
            + before_stats.channels[1].median
            + before_stats.channels[2].median)
            / 3.0;
        let is_linear_dark = image.color_space == ColorSpace::Linear && avg_med < 0.14;

        if is_custom_upload && reset_fit {
            self.workspace_mode = WorkspaceMode::Studio;
            self.mobile_tab = MobileTab::View;
            self.compare.blink_before = false;
            self.compare.wipe_enabled = false;
            self.compare.clipping_overlay = false;
            self.tour_playing = false;
            self.params = PipelineParams::default();
            self.params.stf.enabled = is_linear_dark;
            self.active_curve_channel = CurveChannel::Master;
            self.active_step = PipelineStep::AutoStretch;
            self.viewport.pan = [0.0, 0.0];

            let now = Some(ctx.input(|i| i.time));
            let msg = if is_linear_dark {
                format!(
                    "Loaded {} ({}x{}, {}) — Auto-STF active for linear data",
                    image.metadata.name, image.width, image.height, image.metadata.bit_depth_label
                )
            } else {
                format!(
                    "Loaded {} ({}x{}, {}) — pre-stretched image (press A to toggle STF)",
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
        self.before_dims = [proxy.width, proxy.height];
        self.before_rgba_cache = Some(before_rgba);
        self.before_upload_gen = self.before_upload_gen.saturating_add(1);

        if let Some(dag) = &mut self.proxy_dag {
            dag.set_source(proxy, self.proxy_source_gen);
        } else {
            self.proxy_dag = Some(DagPipelineCache::new(proxy, self.proxy_source_gen));
        }

        self.pending_auto_ghs = true;
        // Keep auto-OPFS checkpoints within ~32 MB so large 24MP+ DSLR uploads never risk browser OOM.
        self.pending_opfs_checkpoint = self.opfs.available && image.pixel_count() <= 4_000_000;
        self.warmup_frames_seen = 0;
        self.ready_notified = false;
        set_body_ready_flag(false);

        if self.active_step.number() >= 10 {
            self.ensure_auto_ghs_computed();
        }
        self.rebuild_curve_lut();

        self.full_image = Some(image);
        if reset_fit {
            self.viewport.fit_requested = true;
        }
        self.refresh_active_stage(true);
    }

    pub fn refresh_active_stage(&mut self, mark_thumbnails_dirty: bool) {
        if self.active_step.number() >= 10 {
            self.ensure_auto_ghs_computed();
        }
        let live_finishing = self.is_live_gpu_finishing_active();
        let ensure_step = if live_finishing {
            PipelineStep::StarRecomposition
        } else {
            self.active_step
        };
        let Some(dag) = &mut self.proxy_dag else {
            return;
        };
        let (stats, mut stf_params) = dag.stats_and_stf_for_step(&self.params, self.active_step);
        let stats_clone = stats.clone();
        if live_finishing {
            dag.ensure_up_to(&self.params, ensure_step);
        }
        let tex_img = if live_finishing {
            let base = dag
                .star_recompose_result()
                .map(|r| &r.image)
                .unwrap_or_else(|| dag.source());
            let base_stats = compute_stats(base);
            stf_params = compute_auto_stf(&base_stats, &self.params.stf);
            base
        } else {
            dag.image_for_step_with_params(self.active_step, &self.params)
        };
        self.active_dims = [tex_img.width, tex_img.height];
        self.active_rgba_cache = Some(Arc::new(tex_img.to_rgba32f_interleaved()));
        self.active_upload_gen = self.active_upload_gen.saturating_add(1);
        self.active_stats = Some(stats_clone);
        self.active_stf_params = stf_params;
        if mark_thumbnails_dirty {
            self.thumbnails_dirty = true;
        }
    }

    /// Incrementally warms up OPFS checkpoints and step thumbnails after the initial paint
    /// so mobile devices render the canvas immediately instead of blocking during startup.
    pub fn step_background_warmup(&mut self, ctx: &egui::Context, is_compact: bool) {
        if self.full_image.is_none() || self.proxy_dag.is_none() {
            return;
        }
        if self.thumbnails_dirty {
            let mut queue = PipelineStep::ACTIVE_CURRENT.to_vec();
            queue.reverse();
            self.warmup_total_steps = queue.len();
            self.warmup_started_sec = Some(now_sec());
            self.pending_thumbnails = queue;
            self.thumbnails_dirty = false;
        }

        self.warmup_frames_seen = self.warmup_frames_seen.saturating_add(1);
        let work_left = !self.pending_thumbnails.is_empty() || self.pending_opfs_checkpoint;
        if !work_left {
            if !self.ready_notified {
                self.ready_notified = true;
                set_body_ready_flag(true);
            }
            return;
        }

        if self.warmup_frames_seen == 1 {
            ctx.request_repaint();
            return;
        }

        if ctx.input(|i| i.pointer.any_down()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
            return;
        }

        if self.pending_opfs_checkpoint {
            if let Some(full) = &self.full_image {
                let bytes = encode_fits_u16(full);
                save_checkpoint_async(
                    format!("step1_{}.fits", full.metadata.name),
                    bytes,
                    self.opfs_tx.clone(),
                    ctx.clone(),
                );
            }
            self.pending_opfs_checkpoint = false;
            if is_compact {
                ctx.request_repaint();
                return;
            }
        }

        let batch = 1;
        let thumb_edge = if is_compact { 220 } else { 300 };

        for _ in 0..batch {
            let Some(step) = self.pending_thumbnails.pop() else {
                break;
            };
            if step.number() >= 10 {
                self.ensure_auto_ghs_computed();
            }
            let Some(dag) = &mut self.proxy_dag else {
                break;
            };
            let (w, h, rgb) = dag.render_thumbnail_rgb8(&self.params, step, thumb_edge);
            let color_img = egui::ColorImage::from_rgb([w as usize, h as usize], &rgb);
            let name = format!("step_{}_thumb", step.number());
            if let Some(existing) = self.thumbnails.get_mut(&step) {
                existing.texture.set(color_img, egui::TextureOptions::LINEAR);
                existing.width = w;
                existing.height = h;
            } else {
                let texture = ctx.load_texture(name, color_img, egui::TextureOptions::LINEAR);
                self.thumbnails.insert(
                    step,
                    StepThumbnail {
                        texture,
                        width: w,
                        height: h,
                    },
                );
            }
        }

        if self.pending_thumbnails.is_empty() {
            if let Some(dag) = &mut self.proxy_dag {
                self.stage_metrics = dag.stage_metrics(&self.params);
            }
            if !self.pending_opfs_checkpoint && !self.ready_notified {
                self.ready_notified = true;
                set_body_ready_flag(true);
            }
        } else {
            ctx.request_repaint();
        }
    }

    pub fn select_step(&mut self, step: PipelineStep) {
        if self.active_step != step {
            if step.number() >= 10 {
                self.ensure_auto_ghs_computed();
            }
            self.active_step = step;
            self.refresh_active_stage(false);
        }
    }

    pub fn apply_bayer_change(&mut self, new_pattern: BayerPattern, ctx: &egui::Context) {
        self.selected_bayer = new_pattern;
        let Some(raw) = self.raw_mono_bayer.clone() else {
            return;
        };
        let Some(prev) = &self.full_image else {
            return;
        };
        match debayer_bilinear(&raw, prev.width, prev.height, new_pattern, prev.metadata.clone()) {
            Ok(debayered) => {
                let is_custom = self.is_custom_upload;
                self.set_loaded_image(debayered, Some(raw), false, is_custom, ctx);
                self.status_message = format!("Re-debayered with {}", new_pattern.label());
            }
            Err(err) => {
                self.status_message = format!("Debayer failed: {err}");
            }
        }
    }

    pub fn export_current_full_res(&mut self, format: ExportFormat, ctx: &egui::Context) {
        if self.active_step.number() >= 10 {
            self.ensure_auto_ghs_computed();
        }
        let Some(full) = &self.full_image else {
            self.status_message = "No image loaded to export".to_owned();
            return;
        };
        self.export_job = Some(ExportJob::start(
            full.clone(),
            self.params.clone(),
            self.active_step,
            format,
        ));
        self.status_message = format!(
            "Preparing full-resolution {} export...",
            format.extension().to_uppercase()
        );
        ctx.request_repaint();
    }

    pub fn poll_async_events(&mut self, ctx: &egui::Context) {
        let max_dng_pixels = if cfg!(target_arch = "wasm32") {
            Some(if is_compact_viewport() { 6_000_000 } else { 16_000_000 })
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
            received_file = true;
            match msg {
                PendingFileLoad::ReadProgress {
                    filename,
                    loaded,
                    total,
                } => {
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
                PendingFileLoad::RawBytes { filename, bytes } => {
                    self.upload_error = None;
                    self.upload_banner = None;
                    match &mut self.upload_job {
                        Some(job) if job.filename == filename || job.filename == "uploaded image" => {
                            job.filename = filename;
                            job.transition_to_decoding(bytes, max_dng_pixels);
                        }
                        _ => {
                            self.upload_job = Some(UploadJob::new_decoding(
                                filename,
                                bytes,
                                max_dng_pixels,
                            ));
                        }
                    }
                }
                PendingFileLoad::DecodedRgba {
                    filename,
                    width,
                    height,
                    rgba8,
                    format_label,
                } => {
                    self.upload_job = None;
                    self.last_upload_snapshot = None;
                    match rgba8_to_astro_image(&filename, width, height, &rgba8, format_label) {
                        Ok(img) => {
                            let fmt = img.metadata.bit_depth_label.clone();
                            self.set_loaded_image(img, None, true, true, ctx);
                            self.status_message =
                                format!("Loaded {filename} ({width}x{height}, {fmt})");
                        }
                        Err(err) => {
                            let uerr = UploadError::from_message(filename.clone(), err);
                            let msg = format!("Could not open {filename}: {}", uerr.message);
                            if self.full_image.is_some() {
                                self.upload_banner = Some(UploadBanner::error(msg.clone()));
                            }
                            self.upload_error = Some(uerr);
                            self.status_message = msg;
                        }
                    }
                }
                PendingFileLoad::Error { filename, message } => {
                    self.upload_job = None;
                    self.last_upload_snapshot = None;
                    let uerr = UploadError::from_message(filename.clone(), message);
                    let msg = format!("Could not open {filename}: {}", uerr.message);
                    if self.full_image.is_some() {
                        self.upload_banner = Some(UploadBanner::error(msg.clone()));
                    }
                    self.upload_error = Some(uerr);
                    self.status_message = msg;
                }
                PendingFileLoad::ClearLoading => {
                    if self.upload_job.is_some() {
                        self.upload_job = None;
                        self.last_upload_snapshot = None;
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
                        filename,
                        bytes,
                        orig_err,
                        self.file_tx.clone(),
                        ctx.clone(),
                    );
                    ctx.request_repaint();
                }
                UploadTickOutcome::Failed(uerr) => {
                    self.last_upload_snapshot = None;
                    let msg = format!("Could not open {}: {}", uerr.filename, uerr.message);
                    if self.full_image.is_some() {
                        self.upload_banner = Some(UploadBanner::error(msg.clone()));
                    }
                    self.upload_error = Some(uerr);
                    self.status_message = msg;
                    ctx.request_repaint();
                }
                UploadTickOutcome::Completed(prepared) => {
                    self.set_prepared_image(*prepared, ctx);
                    ctx.request_repaint();
                }
            }
        }

        if let Some(mut export) = self.export_job.take() {
            if let Some((res, processed)) = export.step_one() {
                let name = export.filename;
                if self.opfs.available {
                    save_checkpoint_async(
                        format!("export_step{}_{}.fits", self.active_step.number(), name),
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

    pub fn should_apply_stf_on_gpu(&self) -> bool {
        DagPipelineCache::should_apply_stf_view(self.active_step, &self.params)
    }

    pub fn sample_cursor_display(&self, fx: u32, fy: u32) -> Option<([f32; 3], [f32; 3])> {
        let full = self.full_image.as_ref()?;
        let dag = self.proxy_dag.as_ref()?;
        let active = dag.image_for_step_with_params(self.active_step, &self.params);
        let px = ((fx as f64 * active.width as f64) / full.width as f64)
            .floor()
            .min((active.width - 1) as f64) as u32;
        let py = ((fy as f64 * active.height as f64) / full.height as f64)
            .floor()
            .min((active.height - 1) as f64) as u32;
        let val = active.sample_pixel(px, py)?;
        let disp = if self.should_apply_stf_on_gpu() {
            apply_stf_cpu(val, &self.active_stf_params)
        } else {
            val
        };
        Some((val, disp))
    }
}

#[cfg(target_arch = "wasm32")]
fn is_compact_viewport() -> bool {
    web_sys::window()
        .and_then(|w| w.inner_width().ok())
        .and_then(|v| v.as_f64())
        .is_some_and(|w| w < 780.0)
}

#[cfg(not(target_arch = "wasm32"))]
fn is_compact_viewport() -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
fn set_body_ready_flag(ready: bool) {
    if let Some(body) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.body()) {
        let _ = body.set_attribute("data-astro-ready", if ready { "1" } else { "0" });
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn set_body_ready_flag(_ready: bool) {}

fn initial_sample_from_url() -> Option<SampleTarget> {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(search) = window.location().search()
    {
        let q = search.to_ascii_lowercase();
        if q.contains("target=m42") || q.contains("target=orion") {
            return Some(SampleTarget::OrionM42);
        }
        if q.contains("target=m31") || q.contains("target=andromeda") {
            return Some(SampleTarget::AndromedaM31);
        }
        if q.contains("target=rho") {
            return Some(SampleTarget::RhoOphiuchi);
        }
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
