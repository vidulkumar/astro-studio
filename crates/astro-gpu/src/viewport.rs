use std::borrow::Cow;
use std::sync::Arc;

use astro_core::StfParams;
use bytemuck::{Pod, Zeroable};
use egui_wgpu::{CallbackResources, CallbackTrait, RenderState, ScreenDescriptor};
use wgpu::util::DeviceExt;

pub const DISPLAY_STF_WGSL: &str = include_str!("shaders/display_stf.wgsl");

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct DisplayUniforms {
    pub viewport_size: [f32; 4],
    pub view_transform: [f32; 4],
    pub stf_shadows: [f32; 4],
    pub stf_midtones: [f32; 4],
    pub stf_highlights: [f32; 4],
}

#[derive(Debug, Clone, Copy)]
pub struct ViewportState {
    /// Offset from image center in texture pixels.
    pub pan: [f32; 2],
    /// Scale factor in physical screen pixels per texture pixel.
    pub zoom: f32,
    pub fit_requested: bool,
}

impl Default for ViewportState {
    fn default() -> Self {
        Self {
            pan: [0.0, 0.0],
            zoom: 1.0,
            fit_requested: true,
        }
    }
}

impl ViewportState {
    pub fn fit_to_viewport(&mut self, canvas_px: [f32; 2], img_px: [u32; 2]) {
        let cw = canvas_px[0].max(1.0);
        let ch = canvas_px[1].max(1.0);
        let iw = img_px[0].max(1) as f32;
        let ih = img_px[1].max(1) as f32;
        self.zoom = (cw / iw).min(ch / ih) * 0.96;
        self.pan = [0.0, 0.0];
        self.fit_requested = false;
    }

    /// Adjusts `zoom` while preserving the texture coordinate under `uv` (`[0..1]^2`).
    pub fn zoom_at_uv(&mut self, factor: f32, uv: [f32; 2], canvas_px: [f32; 2]) {
        let old_zoom = self.zoom.max(0.02);
        let new_zoom = (old_zoom * factor).clamp(0.05, 32.0);
        let dx = (uv[0] - 0.5) * canvas_px[0];
        let dy = (uv[1] - 0.5) * canvas_px[1];
        let inv_diff = (1.0 / old_zoom) - (1.0 / new_zoom);
        self.pan[0] += dx * inv_diff;
        self.pan[1] += dy * inv_diff;
        self.zoom = new_zoom;
    }

    pub fn pan_by_screen_delta(&mut self, delta_px: [f32; 2]) {
        let z = self.zoom.max(0.02);
        self.pan[0] -= delta_px[0] / z;
        self.pan[1] -= delta_px[1] / z;
    }

    /// Maps normalized viewport UV (`[0..1]^2`) to integer texture pixel coordinates if inside bounds.
    pub fn uv_to_texture_pixel(
        &self,
        uv: [f32; 2],
        canvas_px: [f32; 2],
        img_px: [u32; 2],
    ) -> Option<(u32, u32)> {
        if img_px[0] == 0 || img_px[1] == 0 {
            return None;
        }
        let z = self.zoom.max(0.01);
        let dx = (uv[0] - 0.5) * canvas_px[0];
        let dy = (uv[1] - 0.5) * canvas_px[1];
        let tx = img_px[0] as f32 * 0.5 + self.pan[0] + dx / z;
        let ty = img_px[1] as f32 * 0.5 + self.pan[1] + dy / z;
        if tx >= 0.0 && ty >= 0.0 && tx < img_px[0] as f32 && ty < img_px[1] as f32 {
            Some((tx.floor() as u32, ty.floor() as u32))
        } else {
            None
        }
    }
}

#[derive(Clone)]
pub struct PendingGpuImage {
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub rgba32f: Arc<Vec<f32>>,
}

pub struct AstroGpuResources {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    uniform_buffer: wgpu::Buffer,
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    uploaded_generation: u64,
    image_size: [u32; 2],
    is_srgb_target: bool,
    pub backend_name: String,
}

fn create_image_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    rgba32f: &[f32],
) -> wgpu::Texture {
    let w = width.max(1);
    let h = height.max(1);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("astro_studio_proxy_rgba32f"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(rgba32f),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 16),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    texture
}

fn build_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    texture: &wgpu::Texture,
) -> wgpu::BindGroup {
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("astro_display_bind_group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            },
        ],
    })
}

pub fn format_backend_name(backend: wgpu::Backend) -> String {
    match backend {
        wgpu::Backend::BrowserWebGpu => "WebGPU".to_owned(),
        wgpu::Backend::Gl => "WebGL2 / OpenGL".to_owned(),
        wgpu::Backend::Vulkan => "Vulkan".to_owned(),
        wgpu::Backend::Dx12 => "DirectX 12".to_owned(),
        wgpu::Backend::Metal => "Metal".to_owned(),
        wgpu::Backend::Noop => "Noop".to_owned(),
    }
}

/// Initializes the shared `wgpu` pipeline and placeholder `Rgba32Float` texture inside `egui_wgpu`.
pub fn init_gpu_resources(render_state: &RenderState) -> String {
    let device = &render_state.device;
    let queue = &render_state.queue;
    let target_format = render_state.target_format;
    let backend_name = format_backend_name(render_state.adapter.get_info().backend);

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("display_stf_wgsl"),
        source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(DISPLAY_STF_WGSL)),
    });

    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("astro_display_bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ],
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("astro_display_pipeline_layout"),
        bind_group_layouts: &[Some(&bind_group_layout)],
        immediate_size: 0,
    });

    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("astro_display_stf_pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: 1,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: target_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    });

    let initial_uniforms = DisplayUniforms {
        viewport_size: [1.0, 1.0, 1.0, 1.0],
        view_transform: [0.0, 0.0, 1.0, 0.0],
        stf_shadows: [0.0, 0.0, 0.0, if target_format.is_srgb() { 1.0 } else { 0.0 }],
        stf_midtones: [0.5, 0.5, 0.5, 0.0],
        stf_highlights: [1.0, 1.0, 1.0, 0.0],
    };

    let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("astro_display_uniforms"),
        contents: bytemuck::bytes_of(&initial_uniforms),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });

    let texture = create_image_texture(device, queue, 1, 1, &[0.0, 0.0, 0.0, 1.0]);
    let bind_group = build_bind_group(device, &bind_group_layout, &uniform_buffer, &texture);

    let resources = AstroGpuResources {
        pipeline,
        bind_group_layout,
        uniform_buffer,
        texture,
        bind_group,
        uploaded_generation: 0,
        image_size: [1, 1],
        is_srgb_target: target_format.is_srgb(),
        backend_name: backend_name.clone(),
    };

    render_state
        .renderer
        .write()
        .callback_resources
        .insert(resources);

    backend_name
}

pub struct AstroViewportCallback {
    pub viewport_px: [f32; 2],
    pub viewport_state: ViewportState,
    pub stf_enabled: bool,
    pub stf_params: StfParams,
    pub pending_image: Option<PendingGpuImage>,
}

impl CallbackTrait for AstroViewportCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(res) = callback_resources.get_mut::<AstroGpuResources>() else {
            return Vec::new();
        };

        if let Some(pending) = &self.pending_image
            && pending.generation != res.uploaded_generation
        {
            res.texture = create_image_texture(
                device,
                queue,
                pending.width,
                pending.height,
                &pending.rgba32f,
            );
            res.bind_group = build_bind_group(
                device,
                &res.bind_group_layout,
                &res.uniform_buffer,
                &res.texture,
            );
            res.image_size = [pending.width, pending.height];
            res.uploaded_generation = pending.generation;
        }

        let uniforms = DisplayUniforms {
            viewport_size: [
                self.viewport_px[0].max(1.0),
                self.viewport_px[1].max(1.0),
                res.image_size[0] as f32,
                res.image_size[1] as f32,
            ],
            view_transform: [
                self.viewport_state.pan[0],
                self.viewport_state.pan[1],
                self.viewport_state.zoom.max(0.01),
                if self.stf_enabled { 1.0 } else { 0.0 },
            ],
            stf_shadows: [
                self.stf_params.channels[0].shadows,
                self.stf_params.channels[1].shadows,
                self.stf_params.channels[2].shadows,
                if res.is_srgb_target { 1.0 } else { 0.0 },
            ],
            stf_midtones: [
                self.stf_params.channels[0].midtones,
                self.stf_params.channels[1].midtones,
                self.stf_params.channels[2].midtones,
                0.0,
            ],
            stf_highlights: [
                self.stf_params.channels[0].highlights,
                self.stf_params.channels[1].highlights,
                self.stf_params.channels[2].highlights,
                0.0,
            ],
        };

        queue.write_buffer(&res.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        let Some(res) = callback_resources.get::<AstroGpuResources>() else {
            return;
        };
        render_pass.set_pipeline(&res.pipeline);
        render_pass.set_bind_group(0, &res.bind_group, &[]);
        render_pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_uniforms_alignment_is_multiple_of_16() {
        assert_eq!(size_of::<DisplayUniforms>(), 80);
        assert_eq!(size_of::<DisplayUniforms>() % 16, 0);
    }

    #[test]
    fn viewport_center_roundtrips_at_any_zoom() {
        let mut vp = ViewportState {
            pan: [0.0, 0.0],
            zoom: 1.0,
            fit_requested: false,
        };
        let canvas = [1200.0, 800.0];
        let img = [2000, 1000];
        let px = vp.uv_to_texture_pixel([0.5, 0.5], canvas, img).unwrap();
        assert_eq!(px, (1000, 500));

        vp.zoom_at_uv(2.5, [0.5, 0.5], canvas);
        let px2 = vp.uv_to_texture_pixel([0.5, 0.5], canvas, img).unwrap();
        assert_eq!(px2, (1000, 500));
    }

    #[test]
    fn wgsl_contains_expected_entrypoints() {
        assert!(DISPLAY_STF_WGSL.contains("fn vs_main"));
        assert!(DISPLAY_STF_WGSL.contains("fn fs_main"));
        assert!(DISPLAY_STF_WGSL.contains("textureLoad"));
    }
}
