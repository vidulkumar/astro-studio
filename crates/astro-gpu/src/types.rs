use std::sync::Arc;

use astro_core::StfParams;
use bytemuck::{Pod, Zeroable};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChannelViewMode {
    #[default]
    Rgb = 0,
    Red = 1,
    Green = 2,
    Blue = 3,
    Luminance = 4,
}

impl ChannelViewMode {
    pub const ALL: [Self; 5] = [
        Self::Rgb,
        Self::Red,
        Self::Green,
        Self::Blue,
        Self::Luminance,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rgb => "RGB",
            Self::Red => "Red (R)",
            Self::Green => "Green (G)",
            Self::Blue => "Blue (B)",
            Self::Luminance => "Luminance (L)",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CompareOverlayConfig {
    pub wipe_enabled: bool,
    pub wipe_x_uv: f32,
    pub side_by_side: bool,
    pub blink_before: bool,
    pub before_stf_enabled: bool,
    pub before_stf_params: StfParams,
    pub channel_mode: ChannelViewMode,
    pub clipping_overlay: bool,
}

impl Default for CompareOverlayConfig {
    fn default() -> Self {
        Self {
            wipe_enabled: false,
            wipe_x_uv: 0.5,
            side_by_side: false,
            blink_before: false,
            before_stf_enabled: true,
            before_stf_params: StfParams::default(),
            channel_mode: ChannelViewMode::Rgb,
            clipping_overlay: false,
        }
    }
}

/// Real-time GPU finishing parameters for Steps 13 (Vibrance), 14 (SCNR), and 15 (Levels/Curves).
#[derive(Debug, Clone, Copy)]
pub struct LiveFinishingConfig {
    pub vibrance_enabled: bool,
    pub vibrance: f32,
    pub saturation: f32,
    pub cool_boost: f32,
    pub warm_boost: f32,
    pub protect_shadows: bool,
    pub scnr_enabled: bool,
    pub scnr_amount: f32,
    pub scnr_channel: u32,
    pub scnr_method: u32,
    pub scnr_shadow_only: f32,
    pub preserve_lightness: bool,
    pub final_enabled: bool,
    pub black_clip: f32,
    pub white_clip: f32,
    pub gamma: f32,
    pub lut_active: bool,
}

impl Default for LiveFinishingConfig {
    fn default() -> Self {
        Self {
            vibrance_enabled: false,
            vibrance: 0.0,
            saturation: 0.0,
            cool_boost: 0.0,
            warm_boost: 0.0,
            protect_shadows: true,
            scnr_enabled: false,
            scnr_amount: 0.0,
            scnr_channel: 1,
            scnr_method: 0,
            scnr_shadow_only: 0.0,
            preserve_lightness: true,
            final_enabled: false,
            black_clip: 0.0,
            white_clip: 1.0,
            gamma: 1.0,
            lut_active: false,
        }
    }
}

impl LiveFinishingConfig {
    pub fn flags_mask(self) -> u32 {
        let mut mask = 0_u32;
        if self.vibrance_enabled {
            mask |= 1;
        }
        if self.protect_shadows {
            mask |= 2;
        }
        if self.scnr_enabled {
            mask |= 4;
        }
        if self.preserve_lightness {
            mask |= 8;
        }
        if self.final_enabled {
            mask |= 16;
        }
        mask
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct DisplayUniforms {
    pub viewport_size: [f32; 4],
    pub view_transform: [f32; 4],
    pub stf_shadows: [f32; 4],
    pub stf_midtones: [f32; 4],
    pub stf_highlights: [f32; 4],
    pub before_shadows: [f32; 4],
    pub before_midtones: [f32; 4],
    pub before_highlights: [f32; 4],
    pub overlay_meta: [f32; 4],
    pub finishing_vib: [f32; 4],
    pub finishing_scnr: [f32; 4],
    pub finishing_levels: [f32; 4],
}

#[derive(Debug, Clone, Copy)]
pub struct ViewportState {
    pub pan: [f32; 2],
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

    pub fn image_norm_to_screen_uv(
        &self,
        norm: [f32; 2],
        canvas_px: [f32; 2],
        img_px: [u32; 2],
    ) -> [f32; 2] {
        let z = self.zoom.max(0.01);
        let tx = norm[0] * img_px[0].max(1) as f32;
        let ty = norm[1] * img_px[1].max(1) as f32;
        let dx = (tx - img_px[0] as f32 * 0.5 - self.pan[0]) * z;
        let dy = (ty - img_px[1] as f32 * 0.5 - self.pan[1]) * z;
        [
            0.5 + dx / canvas_px[0].max(1.0),
            0.5 + dy / canvas_px[1].max(1.0),
        ]
    }
}

#[derive(Clone)]
pub struct PendingGpuImage {
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub rgba32f: Arc<Vec<f32>>,
}

#[derive(Clone)]
pub struct PendingCurveLut {
    pub generation: u64,
    pub rgba32f: Arc<Vec<f32>>,
}
