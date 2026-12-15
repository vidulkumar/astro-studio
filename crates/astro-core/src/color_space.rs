//! Shared Rec.709 luminance, smoothstep, HSL, and D65 CIE L*a*b* color-space transforms.

const D65_XN: f32 = 0.950_47;
const D65_YN: f32 = 1.000_00;
const D65_ZN: f32 = 1.088_83;
const LAB_EPS: f32 = 216.0 / 24_389.0;
const LAB_KAPPA: f32 = 24_389.0 / 27.0;

#[inline]
pub fn rec709_luma(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

#[inline]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let span = (edge1 - edge0).max(1e-6);
    let t = ((x - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

#[inline]
fn lab_f(t: f32) -> f32 {
    if t > LAB_EPS {
        t.cbrt()
    } else {
        (LAB_KAPPA * t + 16.0) / 116.0
    }
}

#[inline]
fn lab_f_inv(t: f32) -> f32 {
    let t3 = t * t * t;
    if t3 > LAB_EPS {
        t3
    } else {
        (116.0 * t - 16.0) / LAB_KAPPA
    }
}

/// Converts normalized linear RGB `[0, 1]^3` into D65 CIE `L*` `[0, 100]`, `a*`, `b*`.
fn xyz_linear_to_lab(rgb: [f32; 3]) -> [f32; 3] {
    let r = rgb[0].clamp(0.0, 1.0);
    let g = rgb[1].clamp(0.0, 1.0);
    let b = rgb[2].clamp(0.0, 1.0);

    let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / D65_XN;
    let y = (0.212_672_9 * r + 0.715_152_2 * g + 0.072_175_0 * b) / D65_YN;
    let z = (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) / D65_ZN;

    let fx = lab_f(x);
    let fy = lab_f(y);
    let fz = lab_f(z);

    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

fn lab_to_xyz_linear(lab: [f32; 3]) -> [f32; 3] {
    let fy = (lab[0] + 16.0) / 116.0;
    let fx = fy + lab[1] / 500.0;
    let fz = fy - lab[2] / 200.0;

    let x = D65_XN * lab_f_inv(fx);
    let y = D65_YN * lab_f_inv(fy);
    let z = D65_ZN * lab_f_inv(fz);

    [
        (3.240_454_2 * x - 1.537_138_5 * y - 0.498_531_4 * z).clamp(0.0, 1.0),
        (-0.969_266 * x + 1.876_010_8 * y + 0.041_556_0 * z).clamp(0.0, 1.0),
        (0.055_643_4 * x - 0.204_025_9 * y + 1.057_225_2 * z).clamp(0.0, 1.0),
    ]
}

/// Converts normalized linear RGB `[0, 1]^3` into D65 CIE `L*a*b*`.
pub fn linear_rgb_to_lab(rgb: [f32; 3]) -> [f32; 3] {
    xyz_linear_to_lab(rgb)
}

/// Converts D65 CIE `L*a*b*` back into clamped linear RGB `[0, 1]^3`.
pub fn lab_to_linear_rgb(lab: [f32; 3]) -> [f32; 3] {
    lab_to_xyz_linear(lab)
}

/// Converts normalized sRGB `[0, 1]^3` into D65 CIE `L*` `[0, 100]`, `a*`, `b*`.
pub fn rgb_to_lab(rgb: [f32; 3]) -> [f32; 3] {
    xyz_linear_to_lab([
        srgb_to_linear(rgb[0]),
        srgb_to_linear(rgb[1]),
        srgb_to_linear(rgb[2]),
    ])
}

/// Converts D65 CIE `L*a*b*` back into clamped sRGB `[0, 1]^3`.
pub fn lab_to_rgb(lab: [f32; 3]) -> [f32; 3] {
    let lin = lab_to_xyz_linear(lab);
    [
        linear_to_srgb(lin[0]),
        linear_to_srgb(lin[1]),
        linear_to_srgb(lin[2]),
    ]
}

/// Converts RGB `[0, 1]^3` into `[h, s, l]` where `h`, `s`, `l` are all in `[0, 1]`.
pub fn rgb_to_hsl(rgb: [f32; 3]) -> [f32; 3] {
    let r = rgb[0].clamp(0.0, 1.0);
    let g = rgb[1].clamp(0.0, 1.0);
    let b = rgb[2].clamp(0.0, 1.0);

    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = 0.5 * (max + min);
    let d = max - min;

    if d < 1e-6 {
        return [0.0, 0.0, l];
    }

    let s = if l > 0.5 {
        d / (2.0 - max - min).max(1e-6)
    } else {
        d / (max + min).max(1e-6)
    };

    let mut h = if (max - r).abs() < 1e-7 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-7 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h = (h / 6.0).rem_euclid(1.0);

    [h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0)]
}

fn hue_to_rgb(p: f32, q: f32, mut t: f32) -> f32 {
    if t < 0.0 {
        t += 1.0;
    }
    if t > 1.0 {
        t -= 1.0;
    }
    if t < 1.0 / 6.0 {
        return p + (q - p) * 6.0 * t;
    }
    if t < 0.5 {
        return q;
    }
    if t < 2.0 / 3.0 {
        return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
    }
    p
}

/// Converts HSL `[0, 1]^3` back into RGB `[0, 1]^3`.
pub fn hsl_to_rgb(hsl: [f32; 3]) -> [f32; 3] {
    let h = hsl[0].rem_euclid(1.0);
    let s = hsl[1].clamp(0.0, 1.0);
    let l = hsl[2].clamp(0.0, 1.0);

    if s < 1e-6 {
        return [l, l, l];
    }

    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;

    [
        hue_to_rgb(p, q, h + 1.0 / 3.0),
        hue_to_rgb(p, q, h),
        hue_to_rgb(p, q, h - 1.0 / 3.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsl_and_lab_roundtrip_accurately() {
        for sample in [
            [0.12_f32, 0.34, 0.78],
            [0.85, 0.42, 0.21],
            [0.45, 0.45, 0.45],
            [0.02, 0.61, 0.31],
        ] {
            let hsl = rgb_to_hsl(sample);
            let back_hsl = hsl_to_rgb(hsl);
            let lab = rgb_to_lab(sample);
            let back_lab = lab_to_rgb(lab);
            let lin_lab = linear_rgb_to_lab(sample);
            let back_lin_lab = lab_to_linear_rgb(lin_lab);
            for c in 0..3 {
                assert!((sample[c] - back_hsl[c]).abs() < 1e-4);
                assert!((sample[c] - back_lab[c]).abs() < 1e-4);
                assert!((sample[c] - back_lin_lab[c]).abs() < 1e-4);
            }
        }
        let dark_astro = [0.015_f32, 0.022, 0.018];
        let dark_lab = linear_rgb_to_lab(dark_astro);
        assert!(dark_lab[0] > 10.0, "expected linear L* > 10, got {}", dark_lab[0]);
        let back_dark = lab_to_linear_rgb(dark_lab);
        for c in 0..3 {
            assert!((dark_astro[c] - back_dark[c]).abs() < 1e-4);
        }
    }
}
