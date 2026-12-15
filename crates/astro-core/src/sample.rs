use crate::image::{AstroImage, BayerPattern, ColorSpace, ImageMetadata};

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

/// Generates a deterministic, realistic linear deep-sky scene inspired by the Rho Ophiuchi complex.
/// Raw pixel values lie mostly in `0.006..0.06` (near-black unstretched) so Step 3 STF reveals
/// reflection nebulosity, dust lanes, green sky-gradient cast (Linked vs Unlinked test), and Moffat stars.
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

            // Uncalibrated linear sky pedestal with slight green sky-cast and light-pollution ramp.
            let grad = 0.0018 * (1.0 - ny) + 0.0012 * nx;
            let mut pr = 0.0072 + grad * 0.9;
            let mut pg = 0.0118 + grad * 1.1;
            let mut pb = 0.0094 + grad * 0.85;

            let cloud = fbm(nx * 4.5 + 1.3, ny * 4.5 + 2.7);
            let filament = fbm(nx * 9.0 + cloud * 1.8, ny * 9.0 - cloud * 1.4);

            // Warm golden-amber reflection cloud around Antares (left-lower region).
            let dx_warm = (nx - 0.36) * 1.25;
            let dy_warm = ny - 0.56;
            let warm_env = (-((dx_warm * dx_warm + dy_warm * dy_warm) * 7.5)).exp();
            let warm_dust = warm_env * (0.35 + 0.85 * cloud);
            pr += 0.042 * warm_dust;
            pg += 0.024 * warm_dust;
            pb += 0.006 * warm_dust;

            // Blue reflection nebula around Rho Oph core (upper-right).
            let dx_blue = nx - 0.64;
            let dy_blue = ny - 0.38;
            let blue_env = (-((dx_blue * dx_blue + dy_blue * dy_blue) * 12.0)).exp();
            let blue_glow = blue_env * (0.4 + 0.7 * filament);
            pr += 0.010 * blue_glow;
            pg += 0.022 * blue_glow;
            pb += 0.046 * blue_glow;

            // Crimson Ha emission ridge sweeping diagonally.
            let ridge_dist = (ny - (0.72 - 0.45 * nx)).abs();
            let ha_band = (-(ridge_dist * ridge_dist * 45.0)).exp() * (0.3 + 0.9 * filament);
            pr += 0.030 * ha_band;
            pg += 0.004 * ha_band;
            pb += 0.009 * ha_band;

            // Dark molecular dust lane absorbing background nebulosity.
            let dust_lane = (-(ny - (0.30 + 0.35 * nx + 0.09 * (cloud - 0.5))).powi(2) * 110.0).exp()
                * (0.45 + 0.55 * cloud);
            let absorb = (1.0 - 0.55 * dust_lane).clamp(0.35, 1.0);
            pr *= absorb;
            pg *= absorb;
            pb *= absorb;

            // Subtle linear sensor read/shot noise.
            let shot = (rng.next_f32() - 0.5) * 0.0014;
            r[idx] = (pr + shot).clamp(0.0, 1.0);
            g[idx] = (pg + shot * 0.9).clamp(0.0, 1.0);
            b[idx] = (pb + shot * 1.1).clamp(0.0, 1.0);
        }
    }

    // Add bright hero stars (Antares + Rho Oph) + field stars with 2D Moffat profiles.
    let mut stars: Vec<(f32, f32, f32, f32, [f32; 3])> = vec![
        (w as f32 * 0.36, h as f32 * 0.56, 4.2, 0.95, [1.0, 0.68, 0.34]),
        (w as f32 * 0.64, h as f32 * 0.38, 3.6, 0.92, [0.65, 0.82, 1.0]),
        (w as f32 * 0.49, h as f32 * 0.43, 2.9, 0.84, [0.95, 0.94, 0.98]),
    ];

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

    let metadata = ImageMetadata {
        name: "rho_ophiuchi_sample_16bit.fits".to_owned(),
        bit_depth_label: "16-bit FITS (Linear)".to_owned(),
        bayer: BayerPattern::None,
        fits_headers: vec![
            ("OBJECT".to_owned(), "Rho Ophiuchi Complex (Sample)".to_owned()),
            ("INSTRUME".to_owned(), "Astro Studio Synthetic 16-bit".to_owned()),
            ("EXPTIME".to_owned(), "180.0".to_owned()),
        ],
        is_mono_source: false,
    };

    AstroImage::from_planes(w, h, r, g, b, ColorSpace::Linear, metadata)
        .expect("synthetic nebula dimensions are valid")
}
