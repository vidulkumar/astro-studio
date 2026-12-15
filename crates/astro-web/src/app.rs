use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use astro_core::{
    AstroImage, BayerPattern, ImageStats, PipelinePhase, PipelineStep, StfConfig, StfParams,
    apply_stf_cpu, compute_auto_stf, compute_stats, debayer_bilinear, generate_synthetic_nebula,
};
use astro_gpu::{AstroViewportCallback, PendingGpuImage, ViewportState, init_gpu_resources};
use astro_io::{decode_fits, encode_fits_u16, load_image_from_bytes};
use egui::{Color32, RichText, Sense, Stroke, Vec2};

use crate::file_dialog::{PendingFileLoad, process_dropped_file, trigger_open_file_dialog};
use crate::widgets::draw_histogram;

const PROXY_MAX_LONG_EDGE: u32 = 2048;

pub struct AstroStudioApp {
    full_image: Option<AstroImage>,
    raw_mono_bayer: Option<Vec<f32>>,
    proxy_image: Option<Arc<AstroImage>>,
    proxy_rgba_cache: Option<Arc<Vec<f32>>>,
    upload_generation: u64,

    stats: Option<ImageStats>,
    stf_config: StfConfig,
    stf_params: StfParams,
    histogram_stretched: bool,

    viewport: ViewportState,
    last_canvas_px: [f32; 2],
    cursor_full_pos: Option<(u32, u32)>,

    active_step: PipelineStep,
    selected_bayer: BayerPattern,
    status_message: String,
    gpu_backend_label: String,
    cross_origin_isolated: Option<bool>,

    file_tx: Sender<PendingFileLoad>,
    file_rx: Receiver<PendingFileLoad>,
}

impl AstroStudioApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_dark_theme(&cc.egui_ctx);

        let gpu_backend_label = cc
            .wgpu_render_state
            .as_ref()
            .map(init_gpu_resources)
            .unwrap_or_else(|| "Unavailable".to_owned());

        let (file_tx, file_rx) = channel();

        let mut app = Self {
            full_image: None,
            raw_mono_bayer: None,
            proxy_image: None,
            proxy_rgba_cache: None,
            upload_generation: 0,
            stats: None,
            stf_config: StfConfig::default(),
            stf_params: StfParams::default(),
            histogram_stretched: true,
            viewport: ViewportState::default(),
            last_canvas_px: [1280.0, 800.0],
            cursor_full_pos: None,
            active_step: PipelineStep::AutoStretch,
            selected_bayer: BayerPattern::None,
            status_message: "Ready".to_owned(),
            gpu_backend_label,
            cross_origin_isolated: detect_cross_origin_isolated(),
            file_tx,
            file_rx,
        };

        app.load_sample_fits();
        app
    }

    fn load_sample_fits(&mut self) {
        let synthetic = generate_synthetic_nebula(1280, 854);
        let fits_bytes = encode_fits_u16(&synthetic);
        match decode_fits(&fits_bytes, "rho_ophiuchi_sample_16bit.fits") {
            Ok(mut loaded) => {
                loaded.image.metadata.fits_headers = synthetic.metadata.fits_headers;
                self.set_loaded_image(loaded.image, loaded.raw_mono, true);
                self.status_message =
                    "Loaded built-in 16-bit FITS sample (Rho Ophiuchi Complex)".to_owned();
            }
            Err(err) => {
                self.status_message = format!("Failed to load sample FITS: {err}");
            }
        }
    }

    fn set_loaded_image(
        &mut self,
        image: AstroImage,
        raw_mono: Option<Vec<f32>>,
        reset_fit: bool,
    ) {
        self.selected_bayer = image.metadata.bayer;
        self.raw_mono_bayer = raw_mono;
        let proxy = Arc::new(image.downscale_proxy(PROXY_MAX_LONG_EDGE));
        let rgba = Arc::new(proxy.to_rgba32f_interleaved());
        let stats = compute_stats(&proxy);
        self.stf_params = compute_auto_stf(&stats, &self.stf_config);

        self.stats = Some(stats);
        self.proxy_image = Some(proxy);
        self.proxy_rgba_cache = Some(rgba);
        self.full_image = Some(image);
        self.upload_generation = self.upload_generation.saturating_add(1);
        if reset_fit {
            self.viewport.fit_requested = true;
        }
    }

    fn recompute_stf(&mut self) {
        if let Some(stats) = &self.stats {
            self.stf_params = compute_auto_stf(stats, &self.stf_config);
        }
    }

    fn apply_bayer_change(&mut self, new_pattern: BayerPattern) {
        self.selected_bayer = new_pattern;
        let Some(raw) = self.raw_mono_bayer.clone() else {
            return;
        };
        let Some(prev) = &self.full_image else {
            return;
        };
        match debayer_bilinear(&raw, prev.width, prev.height, new_pattern, prev.metadata.clone()) {
            Ok(debayered) => {
                self.set_loaded_image(debayered, Some(raw), false);
                self.status_message = format!("Re-debayered with {}", new_pattern.label());
            }
            Err(err) => {
                self.status_message = format!("Debayer failed: {err}");
            }
        }
    }

    fn poll_pending_files(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.file_rx.try_recv() {
            match msg.bytes {
                Ok(bytes) => match load_image_from_bytes(&msg.filename, &bytes) {
                    Ok(loaded) => {
                        let dims = format!("{}x{}", loaded.image.width, loaded.image.height);
                        let fmt = loaded.image.metadata.bit_depth_label.clone();
                        self.set_loaded_image(loaded.image, loaded.raw_mono, true);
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

        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for handle in dropped {
            self.status_message = format!("Reading {}...", handle.path().display());
            process_dropped_file(handle, self.file_tx.clone(), ctx.clone());
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        ctx.input(|i| {
            if i.key_pressed(egui::Key::A) {
                self.stf_config.enabled = !self.stf_config.enabled;
            }
            if i.key_pressed(egui::Key::L) {
                self.stf_config.linked = !self.stf_config.linked;
                self.recompute_stf();
            }
            if i.key_pressed(egui::Key::F)
                && let Some(proxy) = &self.proxy_image
            {
                self.viewport
                    .fit_to_viewport(self.last_canvas_px, [proxy.width, proxy.height]);
            }
            if i.key_pressed(egui::Key::Num1) {
                self.viewport.zoom = 1.0;
                self.viewport.pan = [0.0, 0.0];
            }
        });
    }

    fn render_top_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("top_bar")
            .exact_size(40.0)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("ASTRO STUDIO")
                            .strong()
                            .size(15.0)
                            .color(Color32::from_rgb(125, 211, 252)),
                    );
                    ui.label(
                        RichText::new("Phase 1")
                            .small()
                            .color(Color32::from_rgb(148, 163, 184)),
                    );
                    ui.separator();

                    if ui.button("Open FITS / TIFF / PNG").clicked() {
                        trigger_open_file_dialog(self.file_tx.clone(), ui.ctx().clone());
                    }
                    if ui.button("Sample 16-bit FITS").clicked() {
                        self.load_sample_fits();
                    }

                    ui.separator();
                    if ui.button("Fit (F)").clicked()
                        && let Some(proxy) = &self.proxy_image
                    {
                        self.viewport.fit_to_viewport(
                            self.last_canvas_px,
                            [proxy.width, proxy.height],
                        );
                    }
                    if ui.button("1:1 (1)").clicked() {
                        self.viewport.zoom = 1.0;
                        self.viewport.pan = [0.0, 0.0];
                    }
                    ui.label(
                        RichText::new(format!("{:.0}%", self.viewport.zoom * 100.0))
                            .monospace()
                            .color(Color32::from_rgb(203, 213, 225)),
                    );

                    ui.separator();
                    let stf_label = if self.stf_config.enabled {
                        "STF Stretch: ON (A)"
                    } else {
                        "STF Stretch: OFF (A)"
                    };
                    if ui
                        .selectable_label(self.stf_config.enabled, stf_label)
                        .clicked()
                    {
                        self.stf_config.enabled = !self.stf_config.enabled;
                    }
                    if ui
                        .selectable_label(self.stf_config.linked, "Linked RGB (L)")
                        .clicked()
                    {
                        self.stf_config.linked = !self.stf_config.linked;
                        self.recompute_stf();
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(isolated) = self.cross_origin_isolated {
                            let (text, color) = if isolated {
                                ("COOP/COEP Isolated", Color32::from_rgb(74, 222, 128))
                            } else {
                                ("Not Isolated", Color32::from_rgb(251, 191, 36))
                            };
                            ui.label(RichText::new(text).small().color(color));
                            ui.separator();
                        }
                        ui.label(
                            RichText::new(format!("GPU: {}", self.gpu_backend_label))
                                .small()
                                .color(Color32::from_rgb(148, 163, 184)),
                        );
                    });
                });
            });
    }

    fn render_pipeline_sidebar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("pipeline_sidebar")
            .resizable(true)
            .default_size(236.0)
            .min_size(200.0)
            .max_size(320.0)
            .show(ui, |ui| {
                ui.add_space(4.0);
                ui.label(
                    RichText::new("15-STEP DAG PIPELINE")
                        .small()
                        .strong()
                        .color(Color32::from_rgb(148, 163, 184)),
                );
                ui.separator();

                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut last_group = "";
                    for step in PipelineStep::ALL {
                        let group = match step.number() {
                            1..=6 => "LINEAR TRUNK",
                            7 => "DAG STAR FORK",
                            8..=11 => "STARLESS BRANCH",
                            12 => "MERGE",
                            _ => "NON-LINEAR FINISHING",
                        };
                        if group != last_group {
                            if !last_group.is_empty() {
                                ui.add_space(6.0);
                            }
                            ui.label(
                                RichText::new(group)
                                    .small()
                                    .strong()
                                    .color(Color32::from_rgb(100, 116, 139)),
                            );
                            last_group = group;
                        }

                        let selected = self.active_step == step;
                        let active = step.is_active_phase1();
                        let badge_color = match step.phase() {
                            PipelinePhase::Phase1 => Color32::from_rgb(56, 189, 248),
                            _ => Color32::from_rgb(100, 116, 139),
                        };

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(step.phase().badge())
                                    .small()
                                    .monospace()
                                    .color(badge_color),
                            );
                            let label_text = format!("{:>2}. {}", step.number(), step.name());
                            let text = if active {
                                RichText::new(label_text)
                            } else {
                                RichText::new(label_text).color(Color32::from_rgb(148, 163, 184))
                            };
                            if ui.selectable_label(selected, text).clicked() {
                                self.active_step = step;
                            }
                        });
                    }
                });
            });
    }

    fn render_inspector(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("inspector_panel")
            .resizable(true)
            .default_size(300.0)
            .min_size(260.0)
            .max_size(380.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add_space(4.0);
                    ui.heading(format!(
                        "{}. {}",
                        self.active_step.number(),
                        self.active_step.name()
                    ));
                    ui.label(
                        RichText::new(format!(
                            "{} | {} | {}",
                            self.active_step.color_space().label(),
                            self.active_step.branch().label(),
                            self.active_step.phase().badge()
                        ))
                        .small()
                        .color(Color32::from_rgb(125, 211, 252)),
                    );
                    ui.label(
                        RichText::new(self.active_step.summary())
                            .small()
                            .color(Color32::from_rgb(148, 163, 184)),
                    );

                    if !self.active_step.is_active_phase1() {
                        ui.add_space(6.0);
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Scheduled for {} in the Astro Studio Master Plan.",
                                    self.active_step.phase().badge()
                                ))
                                .small()
                                .color(Color32::from_rgb(251, 191, 36)),
                            );
                            ui.label(
                                RichText::new(
                                    "Step 1 I/O & Step 3 GPU Auto-Stretch below remain live on any loaded FITS/TIFF/PNG.",
                                )
                                .small()
                                .color(Color32::from_rgb(148, 163, 184)),
                            );
                            if matches!(
                                self.active_step,
                                PipelineStep::StarRemoval | PipelineStep::Denoise
                            ) && let Some(full) = &self.full_image
                                && let Ok(tiles) =
                                    astro_ai::compute_tiles(full.width, full.height, 512, 64)
                            {
                                ui.label(
                                    RichText::new(format!(
                                        "Planned 512x512 Hann tiles for {}x{}: {}",
                                        full.width,
                                        full.height,
                                        tiles.len()
                                    ))
                                    .small()
                                    .monospace()
                                    .color(Color32::from_rgb(125, 211, 252)),
                                );
                            }
                        });
                    }

                    ui.separator();
                    self.render_stf_section(ui);
                    ui.separator();
                    self.render_exposure_metadata_section(ui);
                });
            });
    }

    fn render_stf_section(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("STEP 3 — AUTO STRETCH (STF)")
                .small()
                .strong()
                .color(Color32::from_rgb(148, 163, 184)),
        );
        ui.add_space(4.0);

        let mut recompute = false;
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.stf_config.enabled, "Enable STF (View Only)");
            if ui.checkbox(&mut self.stf_config.linked, "Linked RGB").changed() {
                recompute = true;
            }
        });

        if ui
            .add(
                egui::Slider::new(&mut self.stf_config.target_background, 0.10..=0.40)
                    .text("Target Bg")
                    .fixed_decimals(3),
            )
            .changed()
        {
            recompute = true;
        }

        if ui
            .add(
                egui::Slider::new(&mut self.stf_config.shadows_clipping, -5.0..=-0.5)
                    .text("Shadows Sigma")
                    .fixed_decimals(2),
            )
            .changed()
        {
            recompute = true;
        }

        if ui.button("Reset STF Defaults").clicked() {
            self.stf_config = StfConfig::default();
            recompute = true;
        }

        if recompute {
            self.recompute_stf();
        }

        ui.add_space(6.0);
        if let Some(stats) = &self.stats {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("RGB Histogram")
                        .small()
                        .color(Color32::from_rgb(148, 163, 184)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.checkbox(&mut self.histogram_stretched, "Stretched");
                });
            });
            draw_histogram(
                ui,
                stats,
                &self.stf_params,
                self.histogram_stretched && self.stf_config.enabled,
            );

            ui.add_space(4.0);
            for (idx, name) in ["R", "G", "B"].iter().enumerate() {
                let ch = self.stf_params.channels[idx];
                let st = stats.channels[idx];
                ui.label(
                    RichText::new(format!(
                        "{name}: med {:.4} | mad {:.4} | S {:.4} M {:.4}",
                        st.median, st.mad, ch.shadows, ch.midtones
                    ))
                    .small()
                    .monospace()
                    .color(Color32::from_rgb(186, 200, 220)),
                );
            }
        }
    }

    fn render_exposure_metadata_section(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("STEP 1 — EXPOSURE & MEMORY")
                .small()
                .strong()
                .color(Color32::from_rgb(148, 163, 184)),
        );
        ui.add_space(4.0);

        let Some(full) = &self.full_image else {
            ui.label("No image loaded.");
            return;
        };

        let proxy_dims = self
            .proxy_image
            .as_ref()
            .map(|p| format!("{} x {}", p.width, p.height))
            .unwrap_or_else(|| "-".to_owned());
        let proxy_mb = self
            .proxy_image
            .as_ref()
            .map(|p| p.memory_bytes() as f64 / (1024.0 * 1024.0))
            .unwrap_or(0.0);
        let full_mb = full.memory_bytes() as f64 / (1024.0 * 1024.0);

        ui.label(RichText::new(&full.metadata.name).strong());
        ui.label(
            RichText::new(format!(
                "Source: {} ({})",
                full.metadata.bit_depth_label,
                full.color_space.label()
            ))
            .small(),
        );
        ui.label(
            RichText::new(format!(
                "Full Res: {} x {} ({full_mb:.1} MB planar f32)",
                full.width, full.height
            ))
            .small()
            .monospace(),
        );
        ui.label(
            RichText::new(format!("GPU Proxy: {proxy_dims} ({proxy_mb:.1} MB)"))
                .small()
                .monospace(),
        );

        let mut bayer_to_apply: Option<BayerPattern> = None;
        let has_raw_mono = self.raw_mono_bayer.is_some();
        if has_raw_mono {
            ui.add_space(4.0);
            let mut next_bayer = self.selected_bayer;
            egui::ComboBox::from_label("Bayer CFA")
                .selected_text(next_bayer.label())
                .show_ui(ui, |ui| {
                    for pattern in BayerPattern::ALL {
                        ui.selectable_value(&mut next_bayer, pattern, pattern.label());
                    }
                });
            if next_bayer != self.selected_bayer {
                bayer_to_apply = Some(next_bayer);
            }
        }

        if !full.metadata.fits_headers.is_empty() {
            ui.add_space(4.0);
            egui::CollapsingHeader::new("FITS Headers")
                .default_open(false)
                .show(ui, |ui| {
                    for (k, v) in &full.metadata.fits_headers {
                        ui.label(
                            RichText::new(format!("{k:<8} = {v}"))
                                .small()
                                .monospace()
                                .color(Color32::from_rgb(148, 163, 184)),
                        );
                    }
                });
        }

        if let Some(pattern) = bayer_to_apply {
            self.apply_bayer_change(pattern);
        }
    }

    fn render_status_bar(&self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status_bar")
            .exact_size(26.0)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new(&self.status_message)
                            .small()
                            .color(Color32::from_rgb(203, 213, 225)),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let (Some((fx, fy)), Some(full)) = (self.cursor_full_pos, &self.full_image)
                        {
                            if let Some(lin) = full.sample_pixel(fx, fy) {
                                let disp = if self.stf_config.enabled {
                                    apply_stf_cpu(lin, &self.stf_params)
                                } else {
                                    lin
                                };
                                ui.label(
                                    RichText::new(format!(
                                        "({fx:>4}, {fy:>4})  Linear [{:.4}, {:.4}, {:.4}]  View [{:.3}, {:.3}, {:.3}]",
                                        lin[0], lin[1], lin[2], disp[0], disp[1], disp[2]
                                    ))
                                    .small()
                                    .monospace()
                                    .color(Color32::from_rgb(125, 211, 252)),
                                );
                            }
                        } else {
                            ui.label(
                                RichText::new("Drag to pan | Scroll to zoom | Drop FITS/TIFF/PNG")
                                    .small()
                                    .color(Color32::from_rgb(100, 116, 139)),
                            );
                        }
                    });
                });
            });
    }

    fn render_viewport(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let avail = ui.available_size();
            let (rect, response) =
                ui.allocate_exact_size(avail.max(Vec2::splat(1.0)), Sense::click_and_drag());

            let ppp = ui.ctx().pixels_per_point();
            let canvas_px = [
                (rect.width() * ppp).max(1.0),
                (rect.height() * ppp).max(1.0),
            ];
            self.last_canvas_px = canvas_px;

            if let Some(proxy) = &self.proxy_image {
                let tex_dims = [proxy.width, proxy.height];
                if self.viewport.fit_requested {
                    self.viewport.fit_to_viewport(canvas_px, tex_dims);
                }

                if response.double_clicked() {
                    self.viewport.fit_to_viewport(canvas_px, tex_dims);
                }
                if response.dragged_by(egui::PointerButton::Primary)
                    || response.dragged_by(egui::PointerButton::Middle)
                {
                    let delta = response.drag_delta();
                    self.viewport
                        .pan_by_screen_delta([delta.x * ppp, delta.y * ppp]);
                }

                if response.hovered() {
                    let scroll = ui.ctx().input(|i| i.smooth_scroll_delta.y);
                    if scroll.abs() > 0.01 {
                        let factor = (1.0 + scroll * 0.0022).clamp(0.75, 1.35);
                        let uv = response
                            .hover_pos()
                            .map(|p| {
                                [
                                    ((p.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0),
                                    ((p.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0),
                                ]
                            })
                            .unwrap_or([0.5, 0.5]);
                        self.viewport.zoom_at_uv(factor, uv, canvas_px);
                    }
                }

                self.cursor_full_pos = response.hover_pos().and_then(|pos| {
                    let uv = [
                        (pos.x - rect.left()) / rect.width().max(1.0),
                        (pos.y - rect.top()) / rect.height().max(1.0),
                    ];
                    let (tx, ty) = self.viewport.uv_to_texture_pixel(uv, canvas_px, tex_dims)?;
                    let full = self.full_image.as_ref()?;
                    let fx = ((tx as f64 * full.width as f64) / proxy.width as f64)
                        .floor()
                        .min((full.width - 1) as f64) as u32;
                    let fy = ((ty as f64 * full.height as f64) / proxy.height as f64)
                        .floor()
                        .min((full.height - 1) as f64) as u32;
                    Some((fx, fy))
                });

                let pending_image = self.proxy_rgba_cache.as_ref().map(|rgba| PendingGpuImage {
                    generation: self.upload_generation,
                    width: proxy.width,
                    height: proxy.height,
                    rgba32f: Arc::clone(rgba),
                });

                let callback = egui_wgpu::Callback::new_paint_callback(
                    rect,
                    AstroViewportCallback {
                        viewport_px: canvas_px,
                        viewport_state: self.viewport,
                        stf_enabled: self.stf_config.enabled,
                        stf_params: self.stf_params,
                        pending_image,
                    },
                );
                ui.painter().add(callback);
            } else {
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_rgb(11, 13, 18));
            }

            // Visual drop indicator when dragging files over the app.
            let is_hovering_file = !ui.ctx().input(|i| i.raw.hovered_files.is_empty());
            if is_hovering_file {
                ui.painter().rect_filled(
                    rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(14, 165, 233, 45),
                );
                ui.painter().rect_stroke(
                    rect.shrink(6.0),
                    8.0,
                    Stroke::new(2.0, Color32::from_rgb(56, 189, 248)),
                    egui::StrokeKind::Inside,
                );
            }
        });
    }
}

impl eframe::App for AstroStudioApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_pending_files(&ctx);
        self.handle_shortcuts(&ctx);

        self.render_top_bar(ui);
        self.render_status_bar(ui);
        self.render_pipeline_sidebar(ui);
        self.render_inspector(ui);
        self.render_viewport(ui);
    }
}

fn configure_dark_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = Color32::from_rgb(17, 21, 30);
    visuals.panel_fill = Color32::from_rgb(17, 21, 30);
    visuals.faint_bg_color = Color32::from_rgb(24, 30, 42);
    visuals.extreme_bg_color = Color32::from_rgb(9, 12, 18);
    visuals.selection.bg_fill = Color32::from_rgb(14, 116, 144);
    ctx.set_visuals(visuals);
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
