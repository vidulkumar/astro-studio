use serde::{Deserialize, Serialize};

use crate::image::{AstroImage, BayerPattern, ColorSpace, ImageMetadata};

/// Deterministic procedural sample targets used as internal unit/integration test fixtures.
/// The web app (`/studio` and `/`) loads genuine public-domain observatory `.fits.gz` datasets instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SampleTarget {
    #[default]
    RhoOphiuchi,
    OrionM42,
    AndromedaM31,
}

impl SampleTarget {
    pub const ALL: [Self; 3] = [Self::RhoOphiuchi, Self::OrionM42, Self::AndromedaM31];

    pub const fn label(self) -> &'static str {
        match self {
            Self::RhoOphiuchi => "Rho Ophiuchi Complex",
            Self::OrionM42 => "Orion Nebula (M42)",
            Self::AndromedaM31 => "Andromeda Galaxy (M31)",
        }
    }

    pub const fn filename(self) -> &'static str {
        match self {
            Self::RhoOphiuchi => "rho_ophiuchi_sample_16bit.fits",
            Self::OrionM42 => "orion_m42_sample_16bit.fits",
            Self::AndromedaM31 => "andromeda_m31_sample_16bit.fits",
        }
    }
}

struct XorShift64(u64);

impl XorShift64 {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1_u32 << 24) as f32
    }
}

#[inline]
fn hash2(ix: i32, iy: i32) -> f32 {
    let mut n = (ix.wrapping_mul(374_761_393)) ^ (iy.wrapping_mul(668_265_263));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    ((n ^ (n >> 16)) as u32 & 0x00ff_ffff) as f32 / 16_777_215.0
}

#[inline]
fn value_noise(x: f32, y: f32) -> f32 {
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);

    let v00 = hash2(x0, y0);
    let v10 = hash2(x0 + 1, y0);
    let v01 = hash2(x0, y0 + 1);
    let v11 = hash2(x0 + 1, y0 + 1);

    let ix0 = v00 + (v10 - v00) * sx;
    let ix1 = v01 + (v11 - v01) * sx;
    ix0 + (ix1 - ix0) * sy
}

fn fbm(mut x: f32, mut y: f32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    for _ in 0..4 {
        sum += amp * value_noise(x, y);
        x = x * 2.03 + 11.7;
        y = y * 2.03 + 5.3;
        amp *= 0.5;
    }
    sum
}

fn add_moffat_stars(
    r: &mut [f32],
    g: &mut [f32],
    b: &mut [f32],
    w: u32,
    h: u32,
    rng: &mut XorShift64,
    hero_stars: &[(f32, f32, f32, f32, [f32; 3])],
) {
    let mut stars = hero_stars.to_vec();
    let field_count = ((w as f32 * h as f32) / 4200.0).clamp(90.0, 320.0) as usize;
    for _ in 0..field_count {
        let sx = rng.next_f32() * w as f32;
        let sy = rng.next_f32() * h as f32;
        let radius = 1.1 + rng.next_f32() * 1.8;
        let mag = 0.08 + rng.next_f32().powf(3.2) * 0.88;
        let temp = rng.next_f32();
        let tint = if temp < 0.32 {
            [0.72, 0.85, 1.0]
        } else if temp < 0.72 {
            [1.0, 0.97, 0.91]
        } else {
            [1.0, 0.76, 0.48]
        };
        stars.push((sx, sy, radius, mag, tint));
    }

    for (sx, sy, alpha, amp, tint) in stars {
        let reach = (alpha * 5.0).ceil() as i32;
        let x0 = (sx as i32 - reach).max(0) as u32;
        let x1 = (sx as i32 + reach).min(w as i32 - 1) as u32;
        let y0 = (sy as i32 - reach).max(0) as u32;
        let y1 = (sy as i32 + reach).min(h as i32 - 1) as u32;
        let inv_a2 = 1.0 / (alpha * alpha);

        for py in y0..=y1 {
            let dy = py as f32 - sy;
            for px in x0..=x1 {
                let dx = px as f32 - sx;
                let r2 = dx * dx + dy * dy;
                let moffat = amp * (1.0 + r2 * inv_a2).powf(-2.6);
                let idx = py as usize * w as usize + px as usize;
                r[idx] = (r[idx] + moffat * tint[0]).clamp(0.0, 1.0);
                g[idx] = (g[idx] + moffat * tint[1]).clamp(0.0, 1.0);
                b[idx] = (b[idx] + moffat * tint[2]).clamp(0.0, 1.0);
            }
        }
    }
}

/// Generates a deterministic, realistic linear deep-sky scene inspired by the Rho Ophiuchi complex.
pub fn generate_synthetic_nebula(width: u32, height: u32) -> AstroImage {
    let w = width.max(1);
    let h = height.max(1);
    let n = w as usize * h as usize;
    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];

    let mut rng = XorShift64(0x5248_4f5f_4f50_4849);
    let inv_w = 1.0 / w as f32;
    let inv_h = 1.0 / h as f32;

    for y in 0..h {
        let ny = y as f32 * inv_h;
        for x in 0..w {
            let nx = x as f32 * inv_w;
            let idx = y as usize * w as usize + x as usize;

            let grad = 0.0018 * (1.0 - ny) + 0.0012 * nx;
            let mut pr = 0.0072 + grad * 0.9;
            let mut pg = 0.0118 + grad * 1.1;
            let mut pb = 0.0094 + grad * 0.85;

            let cloud = fbm(nx * 4.5 + 1.3, ny * 4.5 + 2.7);
            let filament = fbm(nx * 9.0 + cloud * 1.8, ny * 9.0 - cloud * 1.4);

            let dx_warm = (nx - 0.36) * 1.25;
            let dy_warm = ny - 0.56;
            let warm_env = (-((dx_warm * dx_warm + dy_warm * dy_warm) * 7.5)).exp();
            let warm_dust = warm_env * (0.35 + 0.85 * cloud);
            pr += 0.042 * warm_dust;
            pg += 0.024 * warm_dust;
            pb += 0.006 * warm_dust;

            let dx_blue = nx - 0.64;
            let dy_blue = ny - 0.38;
            let blue_env = (-((dx_blue * dx_blue + dy_blue * dy_blue) * 12.0)).exp();
            let blue_glow = blue_env * (0.4 + 0.7 * filament);
            pr += 0.010 * blue_glow;
            pg += 0.022 * blue_glow;
            pb += 0.046 * blue_glow;

            let ridge_dist = (ny - (0.72 - 0.45 * nx)).abs();
            let ha_band = (-(ridge_dist * ridge_dist * 45.0)).exp() * (0.3 + 0.9 * filament);
            pr += 0.030 * ha_band;
            pg += 0.004 * ha_band;
            pb += 0.009 * ha_band;

            let dust_lane = (-(ny - (0.30 + 0.35 * nx + 0.09 * (cloud - 0.5))).powi(2) * 110.0).exp()
                * (0.45 + 0.55 * cloud);
            let absorb = (1.0 - 0.55 * dust_lane).clamp(0.35, 1.0);
            pr *= absorb;
            pg *= absorb;
            pb *= absorb;

            let shot = (rng.next_f32() - 0.5) * 0.0014;
            r[idx] = (pr + shot).clamp(0.0, 1.0);
            g[idx] = (pg + shot * 0.9).clamp(0.0, 1.0);
            b[idx] = (pb + shot * 1.1).clamp(0.0, 1.0);
        }
    }

    let hero = [
        (w as f32 * 0.36, h as f32 * 0.56, 4.2, 0.95, [1.0, 0.68, 0.34]),
        (w as f32 * 0.64, h as f32 * 0.38, 3.6, 0.92, [0.65, 0.82, 1.0]),
        (w as f32 * 0.49, h as f32 * 0.43, 2.9, 0.84, [0.95, 0.94, 0.98]),
    ];
    add_moffat_stars(&mut r, &mut g, &mut b, w, h, &mut rng, &hero);

    let metadata = ImageMetadata {
        name: "rho_ophiuchi_sample_16bit.fits".to_owned(),
        bit_depth_label: "16-bit FITS (Linear)".to_owned(),
        bayer: BayerPattern::None,
        fits_headers: vec![
            ("OBJECT".to_owned(), "Rho Ophiuchi Complex (Sample)".to_owned()),
            ("INSTRUME".to_owned(), "Astrophoto Studio Synthetic 16-bit".to_owned()),
            ("EXPTIME".to_owned(), "180.0".to_owned()),
        ],
        is_mono_source: false,
    };

    AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, metadata)
        .expect("synthetic nebula dimensions are valid")
}

fn generate_orion_m42(width: u32, height: u32) -> AstroImage {
    let w = width.max(1);
    let h = height.max(1);
    let n = w as usize * h as usize;
    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];

    let mut rng = XorShift64(0x4f52_494f_4e4d_3432);
    let inv_w = 1.0 / w as f32;
    let inv_h = 1.0 / h as f32;

    for y in 0..h {
        let ny = y as f32 * inv_h;
        for x in 0..w {
            let nx = x as f32 * inv_w;
            let idx = y as usize * w as usize + x as usize;

            let lp = 0.008 * ny + 0.005 * (1.0 - nx);
            let mut pr = 0.0085 + lp * 1.1;
            let mut pg = 0.0120 + lp * 1.15;
            let mut pb = 0.0095 + lp * 0.9;

            let n1 = fbm(nx * 5.0 + 3.1, ny * 5.0 + 1.9);
            let n2 = fbm(nx * 11.0 - n1 * 1.4, ny * 11.0 + n1 * 1.2);

            let dx = (nx - 0.50) * 1.1;
            let dy = ny - 0.55;
            let r2 = dx * dx + dy * dy;

            // HDR Trapezium core for GHS Highlight Protection validation.
            let core = (-r2 * 52.0).exp() * (0.75 + 0.35 * n2);
            pr += 0.62 * core;
            pg += 0.68 * core;
            pb += 0.72 * core;

            // Teal [OIII] inner nebula wings.
            let oiii = (-r2 * 14.0).exp() * (0.4 + 0.8 * n1);
            pr += 0.018 * oiii;
            pg += 0.075 * oiii;
            pb += 0.095 * oiii;

            // Crimson Ha outer batwing shell.
            let wing_dist = (dy - 0.14 * (dx * 3.0).cos()).abs();
            let ha_wing = (-(dx * dx * 5.5 + wing_dist * wing_dist * 18.0)).exp()
                * (0.35 + 0.85 * n2);
            pr += 0.068 * ha_wing;
            pg += 0.012 * ha_wing;
            pb += 0.026 * ha_wing;

            // Running Man blue reflection halo above M42.
            let rdx = nx - 0.54;
            let rdy = ny - 0.22;
            let running_man = (-(rdx * rdx + rdy * rdy) * 26.0).exp() * (0.5 + 0.6 * n1);
            pr += 0.014 * running_man;
            pg += 0.028 * running_man;
            pb += 0.056 * running_man;

            // Dark dust bay cutting across lower-left core.
            let bay = (-((nx - 0.43).powi(2) * 85.0 + (ny - 0.56).powi(2) * 130.0)).exp();
            let absorb = (1.0 - 0.62 * bay).clamp(0.32, 1.0);
            pr *= absorb;
            pg *= absorb;
            pb *= absorb;

            let shot = (rng.next_f32() - 0.5) * 0.0014;
            r[idx] = (pr + shot).clamp(0.0, 1.0);
            g[idx] = (pg + shot * 0.9).clamp(0.0, 1.0);
            b[idx] = (pb + shot * 1.1).clamp(0.0, 1.0);
        }
    }

    let hero = [
        (w as f32 * 0.495, h as f32 * 0.545, 2.2, 0.82, [0.95, 0.98, 1.0]),
        (w as f32 * 0.506, h as f32 * 0.553, 2.0, 0.74, [0.85, 0.95, 1.0]),
        (w as f32 * 0.54, h as f32 * 0.22, 3.2, 0.88, [0.68, 0.84, 1.0]),
    ];
    add_moffat_stars(&mut r, &mut g, &mut b, w, h, &mut rng, &hero);

    let metadata = ImageMetadata {
        name: SampleTarget::OrionM42.filename().to_owned(),
        bit_depth_label: "16-bit FITS (Linear HDR)".to_owned(),
        bayer: BayerPattern::None,
        fits_headers: vec![
            ("OBJECT".to_owned(), "M42 Great Orion Nebula (Sample)".to_owned()),
            ("INSTRUME".to_owned(), "Astrophoto Studio Synthetic HDR".to_owned()),
            ("EXPTIME".to_owned(), "240.0".to_owned()),
        ],
        is_mono_source: false,
    };

    AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, metadata)
        .expect("orion dimensions valid")
}

fn generate_andromeda_m31(width: u32, height: u32) -> AstroImage {
    let w = width.max(1);
    let h = height.max(1);
    let n = w as usize * h as usize;
    let mut r = vec![0.0_f32; n];
    let mut g = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];

    let mut rng = XorShift64(0x414e_4452_4f4d_3331);
    let inv_w = 1.0 / w as f32;
    let inv_h = 1.0 / h as f32;
    let angle = -0.56_f32;
    let cos_a = angle.cos();
    let sin_a = angle.sin();

    for y in 0..h {
        let ny = y as f32 * inv_h;
        for x in 0..w {
            let nx = x as f32 * inv_w;
            let idx = y as usize * w as usize + x as usize;

            // Strong corner-to-corner light-pollution gradient ideal for Step 4 Background Extraction.
            let lp = 0.026 * (1.0 - nx) + 0.016 * ny;
            let mut pr = 0.009 + lp * 1.18;
            let mut pg = 0.011 + lp * 0.98;
            let mut pb = 0.009 + lp * 0.68;

            let dx = nx - 0.50;
            let dy = ny - 0.50;
            let u = dx * cos_a - dy * sin_a;
            let v = (dx * sin_a + dy * cos_a) * 2.85;
            let ell = (u * u + v * v).sqrt();

            let bulge = (-ell * 9.5).exp() * 0.55;
            let disk = (-ell * 3.8).exp() * 0.095;
            let knots = fbm(u * 14.0 + 3.0, v * 14.0 + 7.0);
            let outer_ring = (-((ell - 0.24).powi(2) * 180.0)).exp() * (0.4 + 0.8 * knots);

            // Dust lanes along spiral arms.
            let lane1 = (-((ell - 0.14).powi(2) * 650.0)).exp() * (0.55 + 0.45 * knots);
            let lane2 = (-((ell - 0.20).powi(2) * 520.0)).exp() * (0.55 + 0.45 * knots);
            let absorb = (1.0 - 0.48 * (lane1 + lane2).min(1.0)).clamp(0.45, 1.0);

            pr += (bulge * 1.08 + disk * 0.85 + outer_ring * 0.018) * absorb;
            pg += (bulge * 0.96 + disk * 0.88 + outer_ring * 0.030) * absorb;
            pb += (bulge * 0.72 + disk * 1.05 + outer_ring * 0.056) * absorb;

            // M32 & M110 satellite galaxy companions.
            let m32 = (-((nx - 0.54).powi(2) + (ny - 0.66).powi(2)) * 900.0).exp() * 0.18;
            let m110 = (-((nx - 0.36).powi(2) + (ny - 0.29).powi(2)) * 320.0).exp() * 0.07;
            pr += (m32 + m110) * 1.05;
            pg += (m32 + m110) * 0.98;
            pb += (m32 + m110) * 0.82;

            let shot = (rng.next_f32() - 0.5) * 0.0012;
            r[idx] = (pr + shot).clamp(0.0, 1.0);
            g[idx] = (pg + shot * 0.9).clamp(0.0, 1.0);
            b[idx] = (pb + shot * 1.1).clamp(0.0, 1.0);
        }
    }

    let hero = [
        (w as f32 * 0.22, h as f32 * 0.25, 3.2, 0.85, [1.0, 0.82, 0.54]),
        (w as f32 * 0.79, h as f32 * 0.72, 2.8, 0.78, [0.72, 0.86, 1.0]),
    ];
    add_moffat_stars(&mut r, &mut g, &mut b, w, h, &mut rng, &hero);

    let metadata = ImageMetadata {
        name: SampleTarget::AndromedaM31.filename().to_owned(),
        bit_depth_label: "16-bit FITS (Linear + LP Gradient)".to_owned(),
        bayer: BayerPattern::None,
        fits_headers: vec![
            ("OBJECT".to_owned(), "M31 Andromeda Galaxy (Sample)".to_owned()),
            ("INSTRUME".to_owned(), "Astrophoto Studio Synthetic Widefield".to_owned()),
            ("EXPTIME".to_owned(), "120.0".to_owned()),
        ],
        is_mono_source: false,
    };

    AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, metadata)
        .expect("andromeda dimensions valid")
}

pub fn generate_sample_target(target: SampleTarget, width: u32, height: u32) -> AstroImage {
    match target {
        SampleTarget::RhoOphiuchi => generate_synthetic_nebula(width, height),
        SampleTarget::OrionM42 => generate_orion_m42(width, height),
        SampleTarget::AndromedaM31 => generate_andromeda_m31(width, height),
    }
}
