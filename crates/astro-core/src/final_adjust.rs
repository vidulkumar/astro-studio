//! Step 15: Fritsch-Carlson Monotone Cubic-Spline Curves, Levels & Crop/Rotate (Non-Linear).

use serde::{Deserialize, Serialize};

use crate::image::AstroImage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum CurveChannel {
    #[default]
    Master,
    Red,
    Green,
    Blue,
}

impl CurveChannel {
    pub const ALL: [Self; 4] = [Self::Master, Self::Red, Self::Green, Self::Blue];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Master => "RGB/L",
            Self::Red => "Red",
            Self::Green => "Green",
            Self::Blue => "Blue",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplineCurve {
    pub points: Vec<[f32; 2]>,
}

impl Default for SplineCurve {
    fn default() -> Self {
        Self::identity()
    }
}

impl SplineCurve {
    pub fn identity() -> Self {
        Self {
            points: vec![[0.0, 0.0], [1.0, 1.0]],
        }
    }

    pub fn gentle_s_curve() -> Self {
        Self {
            points: vec![
                [0.0, 0.0],
                [0.25, 0.22],
                [0.50, 0.52],
                [0.75, 0.79],
                [1.0, 1.0],
            ],
        }
    }

    pub fn high_contrast_s() -> Self {
        Self {
            points: vec![
                [0.0, 0.0],
                [0.22, 0.16],
                [0.50, 0.53],
                [0.78, 0.85],
                [1.0, 1.0],
            ],
        }
    }

    pub fn shadow_lift() -> Self {
        Self {
            points: vec![[0.0, 0.0], [0.22, 0.28], [0.60, 0.66], [1.0, 1.0]],
        }
    }

    pub fn is_identity(&self) -> bool {
        self.points
            .iter()
            .all(|&[x, y]| (x - y).abs() < 1e-4)
    }

    /// Inserts a control point or moves the closest existing point if within `merge_dist`.
    pub fn upsert_point(&mut self, x: f32, y: f32, merge_dist: f32) -> usize {
        let nx = x.clamp(0.0, 1.0);
        let ny = y.clamp(0.0, 1.0);
        if let Some((idx, _)) = self.points.iter().enumerate().min_by(|(_, a), (_, b)| {
            (a[0] - nx).abs().total_cmp(&(b[0] - nx).abs())
        }) && (self.points[idx][0] - nx).abs() < merge_dist
        {
            let locked_x = if idx == 0 {
                0.0
            } else if idx + 1 == self.points.len() {
                1.0
            } else {
                let min_x = self.points[idx - 1][0] + 0.015;
                let max_x = self.points[idx + 1][0] - 0.015;
                nx.clamp(min_x, max_x)
            };
            self.points[idx] = [locked_x, ny];
            return idx;
        }
        self.points.push([nx, ny]);
        self.points.sort_by(|a, b| a[0].total_cmp(&b[0]));
        self.points
            .iter()
            .position(|p| (p[0] - nx).abs() < 1e-4)
            .unwrap_or(0)
    }

    pub fn remove_interior_point(&mut self, idx: usize) {
        if idx > 0 && idx + 1 < self.points.len() {
            self.points.remove(idx);
        }
    }

    /// Evaluates the Fritsch-Carlson monotone cubic Hermite spline at `x in [0, 1]`.
    pub fn eval(&self, x: f32) -> f32 {
        let pts = &self.points;
        let n = pts.len();
        if n == 0 {
            return x.clamp(0.0, 1.0);
        }
        if n == 1 {
            return pts[0][1].clamp(0.0, 1.0);
        }
        let x = x.clamp(0.0, 1.0);
        if x <= pts[0][0] {
            return pts[0][1].clamp(0.0, 1.0);
        }
        if x >= pts[n - 1][0] {
            return pts[n - 1][1].clamp(0.0, 1.0);
        }

        let m = compute_pchip_tangents(pts);
        let seg = (0..(n - 1))
            .rfind(|&k| pts[k][0] <= x)
            .unwrap_or(0);
        let h = (pts[seg + 1][0] - pts[seg][0]).max(1e-6);
        let t = ((x - pts[seg][0]) / h).clamp(0.0, 1.0);
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;

        (h00 * pts[seg][1] + h10 * h * m[seg] + h01 * pts[seg + 1][1] + h11 * h * m[seg + 1])
            .clamp(0.0, 1.0)
    }

    pub fn build_lut_256(&self) -> [f32; 256] {
        let mut lut = [0.0_f32; 256];
        for (i, dst) in lut.iter_mut().enumerate() {
            *dst = self.eval(i as f32 / 255.0);
        }
        lut
    }
}

fn compute_pchip_tangents(pts: &[[f32; 2]]) -> Vec<f32> {
    let n = pts.len();
    let mut h = Vec::with_capacity(n - 1);
    let mut d = Vec::with_capacity(n - 1);
    for k in 0..(n - 1) {
        let hk = (pts[k + 1][0] - pts[k][0]).max(1e-6);
        let dk = (pts[k + 1][1] - pts[k][1]) / hk;
        h.push(hk);
        d.push(dk);
    }

    let mut m = vec![0.0_f32; n];
    m[0] = d[0];
    m[n - 1] = d[n - 2];

    for k in 1..(n - 1) {
        if d[k - 1] * d[k] <= 0.0 || d[k - 1].abs() < 1e-8 || d[k].abs() < 1e-8 {
            m[k] = 0.0;
        } else {
            let w1 = 2.0 * h[k] + h[k - 1];
            let w2 = h[k] + 2.0 * h[k - 1];
            m[k] = (w1 + w2) / (w1 / d[k - 1] + w2 / d[k]);
        }
    }

    // Clamp endpoint tangents strictly to prevent any boundary overshoot.
    m[0] = endpoint_slope(h[0], h.get(1).copied().unwrap_or(h[0]), d[0], d.get(1).copied().unwrap_or(d[0]));
    m[n - 1] = endpoint_slope(
        h[n - 2],
        if n >= 3 { h[n - 3] } else { h[n - 2] },
        d[n - 2],
        if n >= 3 { d[n - 3] } else { d[n - 2] },
    );
    m
}

fn endpoint_slope(h0: f32, h1: f32, d0: f32, d1: f32) -> f32 {
    let s = ((2.0 * h0 + h1) * d0 - h0 * d1) / (h0 + h1).max(1e-6);
    if s * d0 <= 0.0 {
        0.0
    } else if d0 * d1 <= 0.0 && s.abs() > (3.0 * d0).abs() {
        3.0 * d0
    } else {
        s
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CropRotateConfig {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub rotation_deg: f32,
}

impl Default for CropRotateConfig {
    fn default() -> Self {
        Self {
            left: 0.0,
            top: 0.0,
            right: 1.0,
            bottom: 1.0,
            rotation_deg: 0.0,
        }
    }
}

impl CropRotateConfig {
    pub fn is_identity(self) -> bool {
        self.left.abs() < 1e-4
            && self.top.abs() < 1e-4
            && (self.right - 1.0).abs() < 1e-4
            && (self.bottom - 1.0).abs() < 1e-4
            && self.rotation_deg.abs() < 0.05
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FinalAdjustConfig {
    pub enabled: bool,
    pub black_clip: f32,
    pub white_clip: f32,
    pub gamma: f32,
    pub master_curve: SplineCurve,
    pub red_curve: SplineCurve,
    pub green_curve: SplineCurve,
    pub blue_curve: SplineCurve,
    pub crop_rotate: CropRotateConfig,
}

impl Default for FinalAdjustConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            black_clip: 0.015,
            white_clip: 0.995,
            gamma: 1.0,
            master_curve: SplineCurve::gentle_s_curve(),
            red_curve: SplineCurve::identity(),
            green_curve: SplineCurve::identity(),
            blue_curve: SplineCurve::identity(),
            crop_rotate: CropRotateConfig::default(),
        }
    }
}

/// Builds a 256x1 RGBA32F LUT encoding `[R, G, B, Master]` curves for instant GPU evaluation.
pub fn build_combined_curve_lut_rgba(cfg: &FinalAdjustConfig) -> Vec<f32> {
    let r = cfg.red_curve.build_lut_256();
    let g = cfg.green_curve.build_lut_256();
    let b = cfg.blue_curve.build_lut_256();
    let m = cfg.master_curve.build_lut_256();

    let mut rgba = Vec::with_capacity(256 * 4);
    for i in 0..256 {
        rgba.push(r[i]);
        rgba.push(g[i]);
        rgba.push(b[i]);
        rgba.push(m[i]);
    }
    rgba
}

#[inline]
fn sample_lut(lut: &[f32; 256], x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0) * 255.0;
    let i0 = t.floor() as usize;
    let i1 = (i0 + 1).min(255);
    let f = t - i0 as f32;
    lut[i0] + f * (lut[i1] - lut[i0])
}

/// Applies Levels + Cubic-Spline RGB/Master curves + bilinear Crop/Rotate on CPU.
pub fn apply_final_adjustment(img: &AstroImage, cfg: &FinalAdjustConfig) -> AstroImage {
    if !cfg.enabled {
        return img.clone();
    }

    let cropped = if cfg.crop_rotate.is_identity() {
        img.clone()
    } else {
        crop_and_rotate(img, cfg.crop_rotate)
    };

    let m_lut = cfg.master_curve.build_lut_256();
    let r_lut = cfg.red_curve.build_lut_256();
    let g_lut = cfg.green_curve.build_lut_256();
    let b_lut = cfg.blue_curve.build_lut_256();

    let black = cfg.black_clip.clamp(0.0, 0.6);
    let white = cfg.white_clip.clamp(black + 0.05, 1.0);
    let inv_span = 1.0 / (white - black);
    let inv_gamma = 1.0 / cfg.gamma.clamp(0.4, 2.5);

    let map_chan = |val: f32, ch_lut: &[f32; 256]| -> f32 {
        let leveled = ((val - black) * inv_span).clamp(0.0, 1.0).powf(inv_gamma);
        let ch_mapped = sample_lut(ch_lut, leveled);
        sample_lut(&m_lut, ch_mapped)
    };

    let n = cropped.pixel_count();
    let mut r = Vec::with_capacity(n);
    let mut g = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);
    for i in 0..n {
        r.push(map_chan(cropped.r[i], &r_lut));
        g.push(map_chan(cropped.g[i], &g_lut));
        b.push(map_chan(cropped.b[i], &b_lut));
    }

    AstroImage::from_planes(
        cropped.width,
        cropped.height,
        r,
        g,
        b,
        cropped.color_space,
        cropped.metadata,
    )
    .expect("final adjust dimensions valid")
}

fn crop_and_rotate(img: &AstroImage, cr: CropRotateConfig) -> AstroImage {
    let sw = img.width as f32;
    let sh = img.height as f32;
    let l = cr.left.clamp(0.0, 0.90);
    let r = cr.right.clamp(l + 0.05, 1.0);
    let t = cr.top.clamp(0.0, 0.90);
    let b = cr.bottom.clamp(t + 0.05, 1.0);

    let out_w = ((r - l) * sw).round().max(16.0) as u32;
    let out_h = ((b - t) * sh).round().max(16.0) as u32;
    let cx = 0.5 * (l + r) * sw - 0.5;
    let cy = 0.5 * (t + b) * sh - 0.5;

    let theta = cr.rotation_deg.to_radians();
    let cos_t = theta.cos();
    let sin_t = theta.sin();

    let n = (out_w * out_h) as usize;
    let mut out_r = Vec::with_capacity(n);
    let mut out_g = Vec::with_capacity(n);
    let mut out_b = Vec::with_capacity(n);

    for oy in 0..out_h {
        let dy = (oy as f32 + 0.5) / out_h as f32 - 0.5;
        let wy = dy * (b - t) * sh;
        for ox in 0..out_w {
            let dx = (ox as f32 + 0.5) / out_w as f32 - 0.5;
            let wx = dx * (r - l) * sw;
            let sx = cx + wx * cos_t + wy * sin_t;
            let sy = cy - wx * sin_t + wy * cos_t;
            let px = sample_bilinear_zero(img, sx, sy);
            out_r.push(px[0]);
            out_g.push(px[1]);
            out_b.push(px[2]);
        }
    }

    AstroImage::from_planes(out_w, out_h, out_r, out_g, out_b, img.color_space, img.metadata.clone())
        .expect("cropped dimensions valid")
}

fn sample_bilinear_zero(img: &AstroImage, sx: f32, sy: f32) -> [f32; 3] {
    if sx < 0.0 || sy < 0.0 || sx > (img.width - 1) as f32 || sy > (img.height - 1) as f32 {
        return [0.0, 0.0, 0.0];
    }
    let w = img.width as usize;
    let x0 = sx.floor() as usize;
    let y0 = sy.floor() as usize;
    let x1 = (x0 + 1).min(img.width as usize - 1);
    let y1 = (y0 + 1).min(img.height as usize - 1);
    let fx = sx - x0 as f32;
    let fy = sy - y0 as f32;

    let blend = |plane: &[f32]| -> f32 {
        let v00 = plane[y0 * w + x0];
        let v10 = plane[y0 * w + x1];
        let v01 = plane[y1 * w + x0];
        let v11 = plane[y1 * w + x1];
        let top = v00 + fx * (v10 - v00);
        let bot = v01 + fx * (v11 - v01);
        top + fy * (bot - top)
    };
    [blend(&img.r), blend(&img.g), blend(&img.b)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{ColorSpace, ImageMetadata};

    #[test]
    fn spline_curve_is_monotone_and_interpolates_control_points() {
        let curve = SplineCurve::gentle_s_curve();
        for &[px, py] in &curve.points {
            assert!((curve.eval(px) - py).abs() < 1e-4);
        }
        let mut prev = -1.0_f32;
        for step in 0..=200 {
            let v = curve.eval(step as f32 / 200.0);
            assert!(v >= prev - 1e-6 && (0.0..=1.0).contains(&v));
            prev = v;
        }
    }

    #[test]
    fn final_adjustment_applies_crop_dimensions_and_lut() {
        let w = 100_u32;
        let h = 80_u32;
        let n = (w * h) as usize;
        let img = AstroImage::from_planes(
            w,
            h,
            vec![0.40; n],
            vec![0.40; n],
            vec![0.40; n],
            ColorSpace::NonLinear,
            ImageMetadata::default(),
        )
        .unwrap();

        let cfg = FinalAdjustConfig {
            crop_rotate: CropRotateConfig {
                left: 0.1,
                top: 0.1,
                right: 0.9,
                bottom: 0.85,
                rotation_deg: 2.5,
            },
            ..Default::default()
        };
        let out = apply_final_adjustment(&img, &cfg);
        assert_eq!(out.width, 80);
        assert_eq!(out.height, 60);
        let lut = build_combined_curve_lut_rgba(&cfg);
        assert_eq!(lut.len(), 256 * 4);
    }
}
