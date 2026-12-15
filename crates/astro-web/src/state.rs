use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use astro_core::{
    AstroImage, BayerPattern, CurveChannel, DagPipelineCache, ImageStats, PipelineParams,
    PipelineStep, SampleTarget, StfParams, apply_stf_cpu, build_combined_curve_lut_rgba,
    compute_auto_stf, compute_stats, debayer_bilinear, generate_sample_target,
};
use astro_gpu::{CompareOverlayConfig, LiveFinishingConfig, ViewportState};
use astro_io::{encode_fits_u16, load_image_from_bytes};

use crate::ai_bridge::{
    AiEvent, AiStatus, has_webgpu, is_ai_available, refresh_cached_models_async,
};
use crate::export::{ExportFormat, export_image};
use crate::file_dialog::PendingFileLoad;
use crate::opfs::{OpfsEvent, OpfsStatus, is_opfs_available, save_checkpoint_async};
use crate::theme::{ThemePreset, ThemeTokens};

pub const PROXY_MAX_LONG_EDGE: u32 = 2048;
pub const MOBILE_PROXY_MAX_LONG_EDGE: u32 = 960;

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
    pub selected_sample: SampleTarget,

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
    pub pending_auto_ghs: bool,
    pub pending_opfs_checkpoint: bool,
    pub warmup_frames_seen: u32,
    pub ready_notified: bool,
    pub stage_metrics: Vec<astro_core::StageMetric>,

    pub status_message: String,
    pub gpu_backend_label: String,
    pub cross_origin_isolated: Option<bool>,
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
            selected_sample: SampleTarget::RhoOphiuchi,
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
            thumbnails_dirty: true,
            pending_thumbnails: Vec::new(),
            pending_auto_ghs: false,
            pending_opfs_checkpoint: false,
            warmup_frames_seen: 0,
            ready_notified: false,
            stage_metrics: Vec::new(),
            status_message: "Ready".to_owned(),
            gpu_backend_label,
            cross_origin_isolated: detect_cross_origin_isolated(),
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
        app.load_sample_target(initial_sample_from_url(), &cc.egui_ctx);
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
        self.selected_sample = target;
        let (w, h) = if is_compact_viewport() { (720, 480) } else { (1280, 854) };
        let mut synthetic = generate_sample_target(target, w, h);
        synthetic.metadata.name = target.filename().to_owned();
        synthetic.metadata.bit_depth_label = "16-bit FITS (Sample)".to_owned();
        self.set_loaded_image(synthetic, None, true, ctx);
        self.status_message = format!("Loaded 16-bit FITS sample: {}", target.label());
    }

    pub fn ensure_auto_ghs_computed(&mut self) {
        if !self.pending_auto_ghs {
            return;
        }
        if let Some(dag) = &mut self.proxy_dag {
            dag.ensure_up_to(&self.params, PipelineStep::Denoise);
            let denoise_stats = compute_stats(
                dag.image_for_step_with_params(PipelineStep::Denoise, &self.params),
            );
            self.params.ghs = astro_core::suggest_auto_ghs(&denoise_stats);
        }
        self.pending_auto_ghs = false;
    }

    pub fn set_loaded_image(
        &mut self,
        image: AstroImage,
        raw_mono: Option<Vec<f32>>,
        reset_fit: bool,
        _ctx: &egui::Context,
    ) {
        self.selected_bayer = image.metadata.bayer;
        self.raw_mono_bayer = raw_mono;
        self.proxy_source_gen = self.proxy_source_gen.saturating_add(1);
        let proxy_edge = if is_compact_viewport() {
            MOBILE_PROXY_MAX_LONG_EDGE
        } else {
            PROXY_MAX_LONG_EDGE
        };
        let proxy = image.downscale_proxy(proxy_edge);

        let before_rgba = Arc::new(proxy.to_rgba32f_interleaved());
        let before_stats = compute_stats(&proxy);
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
        self.pending_opfs_checkpoint = self.opfs.available;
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
        let (stats, stf_params) = dag.stats_and_stf_for_step(&self.params, self.active_step);
        let stats_clone = stats.clone();
        if live_finishing {
            dag.ensure_up_to(&self.params, ensure_step);
        }
        let tex_img = if live_finishing {
            dag.star_recompose_result()
                .map(|r| &r.image)
                .unwrap_or_else(|| dag.source())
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
        if self.thumbnails_dirty {
            let mut queue = PipelineStep::ACTIVE_CURRENT.to_vec();
            queue.reverse();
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

        let batch = if !is_compact {
            4
        } else if self.workspace_mode == WorkspaceMode::JourneyGrid {
            2
        } else {
            1
        };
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
                self.set_loaded_image(debayered, Some(raw), false, ctx);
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
        let mut full_dag = DagPipelineCache::new(full.clone(), 1);
        full_dag.ensure_up_to(&self.params, self.active_step);
        let processed = full_dag
            .image_for_step_with_params(self.active_step, &self.params)
            .clone();
        let name = full.metadata.name.clone();
        if self.opfs.available {
            save_checkpoint_async(
                format!("export_step{}_{}.fits", self.active_step.number(), name),
                encode_fits_u16(&processed),
                self.opfs_tx.clone(),
                ctx.clone(),
            );
        }
        match export_image(&processed, &name, format) {
            Ok(msg) => self.status_message = msg,
            Err(err) => self.status_message = format!("Export failed: {err}"),
        }
    }

    pub fn poll_async_events(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.file_rx.try_recv() {
            match msg.bytes {
                Ok(bytes) => match load_image_from_bytes(&msg.filename, &bytes) {
                    Ok(loaded) => {
                        let dims = format!("{}x{}", loaded.image.width, loaded.image.height);
                        let fmt = loaded.image.metadata.bit_depth_label.clone();
                        self.set_loaded_image(loaded.image, loaded.raw_mono, true, ctx);
                        self.status_message = format!("Loaded {} ({dims}, {fmt})", msg.filename);
                    }
                    Err(err) => {
                        self.status_message = format!("Error loading {}: {err}", msg.filename);
                    }
                },
                Err(err) => {
                    self.status_message = format!("File read failed for {}: {err}", msg.filename);
                }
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
fn detect_cross_origin_isolated() -> Option<bool> {
    let window = web_sys::window()?;
    js_sys::Reflect::get(&window, &"crossOriginIsolated".into())
        .ok()
        .and_then(|v| v.as_bool())
}

#[cfg(not(target_arch = "wasm32"))]
fn detect_cross_origin_isolated() -> Option<bool> {
    None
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

fn initial_sample_from_url() -> SampleTarget {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(search) = window.location().search()
    {
        let q = search.to_ascii_lowercase();
        if q.contains("target=m42") || q.contains("target=orion") {
            return SampleTarget::OrionM42;
        }
        if q.contains("target=m31") || q.contains("target=andromeda") {
            return SampleTarget::AndromedaM31;
        }
    }
    SampleTarget::RhoOphiuchi
}
