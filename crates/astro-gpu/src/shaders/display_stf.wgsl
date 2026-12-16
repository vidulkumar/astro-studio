struct DisplayUniforms {
    // (canvas_w, canvas_h, img_w, img_h)
    viewport_size: vec4<f32>,
    // (pan_x, pan_y, zoom, after_stf_enabled)
    view_transform: vec4<f32>,
    // (s_r, s_g, s_b, is_srgb_target)
    stf_shadows: vec4<f32>,
    // (m_r, m_g, m_b, wipe_enabled)
    stf_midtones: vec4<f32>,
    // (h_r, h_g, h_b, wipe_x_uv)
    stf_highlights: vec4<f32>,
    // (before_s_r, before_s_g, before_s_b, blink_before)
    before_shadows: vec4<f32>,
    // (before_m_r, before_m_g, before_m_b, before_stf_enabled)
    before_midtones: vec4<f32>,
    // (before_h_r, before_h_g, before_h_b, clipping_overlay)
    before_highlights: vec4<f32>,
    // (before_img_w, before_img_h, channel_mode, 0.0)
    overlay_meta: vec4<f32>,
    // (vibrance, saturation, cool_boost, warm_boost)
    finishing_vib: vec4<f32>,
    // (scnr_amount, scnr_channel, scnr_method, flags_mask)
    finishing_scnr: vec4<f32>,
    // (black_clip, white_clip, gamma, lut_active)
    finishing_levels: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: DisplayUniforms;
@group(0) @binding(1) var img_tex: texture_2d<f32>;
@group(0) @binding(2) var before_tex: texture_2d<f32>;
@group(0) @binding(3) var curve_lut_tex: texture_2d<f32>;

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VertexOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(3.0, 1.0),
    );
    let p = positions[idx];
    var out: VertexOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
    return out;
}

fn mtf(m: f32, x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    if m <= 0.0 {
        return 1.0;
    }
    if m >= 1.0 {
        return 0.0;
    }
    if abs(m - 0.5) < 1e-6 {
        return x;
    }
    let denom = (2.0 * m - 1.0) * x - m;
    if abs(denom) < 1e-12 {
        return 0.5;
    }
    return clamp((m - 1.0) * x / denom, 0.0, 1.0);
}

fn srgb_to_linear_chan(c: f32) -> f32 {
    if c <= 0.04045 {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

fn srgb_to_linear(rgb: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        srgb_to_linear_chan(rgb.r),
        srgb_to_linear_chan(rgb.g),
        srgb_to_linear_chan(rgb.b),
    );
}

fn apply_stf(rgb: vec3<f32>, s: vec3<f32>, m: vec3<f32>, h: vec3<f32>) -> vec3<f32> {
    let span = max(h - s, vec3<f32>(1e-6));
    let norm = clamp((rgb - s) / span, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec3<f32>(mtf(m.r, norm.r), mtf(m.g, norm.g), mtf(m.b, norm.b));
}

fn hue_bell(hue_01: f32, center_deg: f32, half_width_deg: f32) -> f32 {
    var dist = abs(hue_01 * 360.0 - center_deg);
    if dist > 180.0 {
        dist = 360.0 - dist;
    }
    if dist >= half_width_deg {
        return 0.0;
    }
    let c = cos((dist / half_width_deg) * 1.5707963);
    return c * c;
}

fn rgb_to_hsl_vec(rgb_in: vec3<f32>) -> vec3<f32> {
    let rgb = clamp(rgb_in, vec3<f32>(0.0), vec3<f32>(1.0));
    let max_c = max(rgb.r, max(rgb.g, rgb.b));
    let min_c = min(rgb.r, min(rgb.g, rgb.b));
    let l = 0.5 * (max_c + min_c);
    let d = max_c - min_c;
    if d < 1e-6 {
        return vec3<f32>(0.0, 0.0, l);
    }
    var s = 0.0;
    if l > 0.5 {
        s = d / max(2.0 - max_c - min_c, 1e-6);
    } else {
        s = d / max(max_c + min_c, 1e-6);
    }
    var h = 0.0;
    if abs(max_c - rgb.r) < 1e-6 {
        h = (rgb.g - rgb.b) / d;
        if rgb.g < rgb.b {
            h += 6.0;
        }
    } else if abs(max_c - rgb.g) < 1e-6 {
        h = (rgb.b - rgb.r) / d + 2.0;
    } else {
        h = (rgb.r - rgb.g) / d + 4.0;
    }
    h = fract(h / 6.0);
    return vec3<f32>(h, clamp(s, 0.0, 1.0), clamp(l, 0.0, 1.0));
}

fn hue_to_rgb_chan(p: f32, q: f32, t_in: f32) -> f32 {
    var t = t_in;
    if t < 0.0 { t += 1.0; }
    if t > 1.0 { t -= 1.0; }
    if t < 1.0 / 6.0 { return p + (q - p) * 6.0 * t; }
    if t < 0.5 { return q; }
    if t < 2.0 / 3.0 { return p + (q - p) * (2.0 / 3.0 - t) * 6.0; }
    return p;
}

fn hsl_to_rgb_vec(hsl: vec3<f32>) -> vec3<f32> {
    let s = clamp(hsl.y, 0.0, 1.0);
    let l = clamp(hsl.z, 0.0, 1.0);
    if s < 1e-6 {
        return vec3<f32>(l);
    }
    var q = 0.0;
    if l < 0.5 {
        q = l * (1.0 + s);
    } else {
        q = l + s - l * s;
    }
    let p = 2.0 * l - q;
    let h = fract(hsl.x);
    return vec3<f32>(
        hue_to_rgb_chan(p, q, h + 1.0 / 3.0),
        hue_to_rgb_chan(p, q, h),
        hue_to_rgb_chan(p, q, h - 1.0 / 3.0),
    );
}

fn apply_vibrance_gpu(rgb: vec3<f32>, protect_shadows: bool) -> vec3<f32> {
    var hsl = rgb_to_hsl_vec(rgb);
    if hsl.y < 1e-4 {
        return rgb;
    }
    let lum = 0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b;
    var guard = 1.0;
    if protect_shadows {
        guard = smoothstep(0.08, 0.30, lum);
    }
    let neutral_guard = smoothstep(0.02, 0.12, hsl.y);
    let cool_w = hue_bell(hsl.x, 220.0, 55.0);
    let warm_w = hue_bell(hsl.x, 18.0, 48.0);
    let selective = u.finishing_vib.z * cool_w + u.finishing_vib.w * warm_w;
    var s = clamp(
        hsl.y + (u.finishing_vib.x + selective) * (1.0 - hsl.y) * neutral_guard * guard,
        0.0,
        1.0,
    );
    s = clamp(s * (1.0 + u.finishing_vib.y), 0.0, 1.0);
    hsl.y = s;
    return hsl_to_rgb_vec(hsl);
}

fn clamp_scnr_chan(rgb: vec3<f32>, chan: i32, a: f32, b: f32, method: i32, amount: f32) -> vec3<f32> {
    var mask = 0.5 * (a + b);
    if method == 1 {
        mask = max(a, b);
    } else if method == 2 {
        mask = min(a, b);
    }
    var target_val = rgb.g;
    if chan == 0 {
        target_val = rgb.r;
    } else if chan == 2 {
        target_val = rgb.b;
    }
    if target_val <= mask {
        return rgb;
    }
    let next_val = target_val + amount * (min(target_val, mask) - target_val);
    var out = rgb;
    if chan == 0 {
        out.r = next_val;
    } else if chan == 1 {
        out.g = next_val;
    } else {
        out.b = next_val;
    }
    return out;
}

fn apply_scnr_gpu(rgb: vec3<f32>, preserve_lightness: bool) -> vec3<f32> {
    let base_amount = clamp(u.finishing_scnr.x, 0.0, 1.0);
    if base_amount <= 1e-5 {
        return rgb;
    }
    let lum0 = 0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b;
    let shadow_only = clamp(u.overlay_meta.w, 0.0, 1.0);
    let shadow_weight = 1.0 - shadow_only * smoothstep(0.18, 0.58, lum0);
    let amount = clamp(base_amount * shadow_weight, 0.0, 1.0);
    if amount <= 1e-5 {
        return rgb;
    }

    let chan = i32(round(u.finishing_scnr.y));
    let method = i32(round(u.finishing_scnr.z));

    var out = rgb;
    if chan == 0 {
        out = clamp_scnr_chan(rgb, 0, rgb.g, rgb.b, method, amount);
    } else if chan == 1 {
        out = clamp_scnr_chan(rgb, 1, rgb.r, rgb.b, method, amount);
    } else if chan == 2 {
        out = clamp_scnr_chan(rgb, 2, rgb.r, rgb.g, method, amount);
    } else {
        let inv = vec3<f32>(1.0) - rgb;
        let clamped_inv = clamp_scnr_chan(inv, 1, inv.r, inv.b, method, amount);
        out = clamp(vec3<f32>(1.0) - clamped_inv, vec3<f32>(0.0), vec3<f32>(1.0));
    }

    if preserve_lightness {
        let l1 = 0.2126 * out.r + 0.7152 * out.g + 0.0722 * out.b;
        if l1 > 1e-6 && lum0 > l1 {
            out = clamp(out * min(lum0 / l1, 2.2), vec3<f32>(0.0), vec3<f32>(1.0));
        } else if lum0 > 1e-6 && l1 > lum0 && chan == 3 {
            out = clamp(out * max(lum0 / l1, 0.45), vec3<f32>(0.0), vec3<f32>(1.0));
        }
    }
    return out;
}

fn sample_curve_lut(x: f32, chan: i32) -> f32 {
    let t = clamp(x, 0.0, 1.0) * 255.0;
    let i0 = i32(floor(t));
    let i1 = min(i0 + 1, 255);
    let f = t - f32(i0);
    let a = textureLoad(curve_lut_tex, vec2<i32>(i0, 0), 0);
    let b = textureLoad(curve_lut_tex, vec2<i32>(i1, 0), 0);
    if chan == 0 { return mix(a.r, b.r, f); }
    if chan == 1 { return mix(a.g, b.g, f); }
    if chan == 2 { return mix(a.b, b.b, f); }
    return mix(a.a, b.a, f);
}

fn safe_gamma(v: f32, inv_gamma: f32) -> f32 {
    if v <= 0.0 {
        return 0.0;
    }
    if v >= 1.0 {
        return 1.0;
    }
    return pow(v, inv_gamma);
}

fn apply_final_gpu(rgb: vec3<f32>) -> vec3<f32> {
    let black = clamp(u.finishing_levels.x, 0.0, 0.6);
    let white = clamp(u.finishing_levels.y, black + 0.05, 1.0);
    let inv_span = 1.0 / (white - black);
    let inv_gamma = 1.0 / clamp(u.finishing_levels.z, 0.4, 2.5);

    var r = safe_gamma(clamp((rgb.r - black) * inv_span, 0.0, 1.0), inv_gamma);
    var g = safe_gamma(clamp((rgb.g - black) * inv_span, 0.0, 1.0), inv_gamma);
    var b = safe_gamma(clamp((rgb.b - black) * inv_span, 0.0, 1.0), inv_gamma);

    if u.finishing_levels.w > 0.5 {
        r = sample_curve_lut(sample_curve_lut(r, 0), 3);
        g = sample_curve_lut(sample_curve_lut(g, 1), 3);
        b = sample_curve_lut(sample_curve_lut(b, 2), 3);
    }
    return vec3<f32>(r, g, b);
}

fn sample_tex(tex: texture_2d<f32>, coord: vec2<f32>, dims: vec2<f32>, zoom: f32) -> vec3<f32> {
    let max_coord = vec2<i32>(max(i32(dims.x) - 1, 0), max(i32(dims.y) - 1, 0));
    if zoom >= 1.0 {
        let px = clamp(vec2<i32>(floor(coord)), vec2<i32>(0), max_coord);
        return textureLoad(tex, px, 0).rgb;
    }

    let shifted = coord - vec2<f32>(0.5);
    let p0 = vec2<i32>(floor(shifted));
    let frac = shifted - vec2<f32>(p0);

    let c00 = textureLoad(tex, clamp(p0, vec2<i32>(0), max_coord), 0).rgb;
    let c10 = textureLoad(tex, clamp(p0 + vec2<i32>(1, 0), vec2<i32>(0), max_coord), 0).rgb;
    let c01 = textureLoad(tex, clamp(p0 + vec2<i32>(0, 1), vec2<i32>(0), max_coord), 0).rgb;
    let c11 = textureLoad(tex, clamp(p0 + vec2<i32>(1, 1), vec2<i32>(0), max_coord), 0).rgb;

    let top = mix(c00, c10, frac.x);
    let bot = mix(c01, c11, frac.x);
    return mix(top, bot, frac.y);
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let canvas_size = max(u.viewport_size.xy, vec2<f32>(1.0));
    let img_dims = max(u.viewport_size.zw, vec2<f32>(1.0));
    let before_dims = max(u.overlay_meta.xy, vec2<f32>(1.0));
    let pan = u.view_transform.xy;
    let zoom = max(u.view_transform.z, 0.01);
    let is_srgb = u.stf_shadows.w > 0.5;
    let compare_mode = u.stf_midtones.w;
    let side_by_side = compare_mode > 1.5;
    let wipe_enabled = compare_mode > 0.5 && !side_by_side;
    let wipe_x_uv = u.stf_highlights.w;

    if side_by_side && abs(in.uv.x - 0.5) * canvas_size.x < 1.0 {
        var line = vec3<f32>(0.42, 0.20, 0.12);
        if is_srgb {
            line = srgb_to_linear(line);
        }
        return vec4<f32>(line, 1.0);
    }

    if wipe_enabled && abs(in.uv.x - wipe_x_uv) * canvas_size.x < 1.5 {
        var line = vec3<f32>(0.945, 0.353, 0.141);
        if is_srgb {
            line = srgb_to_linear(line);
        }
        return vec4<f32>(line, 1.0);
    }

    var eff_zoom = zoom;
    var delta_screen = (in.uv - vec2<f32>(0.5)) * canvas_size;
    if side_by_side {
        let is_left_pane = in.uv.x < 0.5;
        let pane_u = select((in.uv.x - 0.5) * 2.0, in.uv.x * 2.0, is_left_pane);
        delta_screen = (vec2<f32>(pane_u, in.uv.y) - vec2<f32>(0.5)) * vec2<f32>(canvas_size.x * 0.5, canvas_size.y);
        eff_zoom = max(zoom * 0.5, 0.01);
    }
    let tex_px = img_dims * 0.5 + pan + delta_screen / eff_zoom;

    if tex_px.x < 0.0 || tex_px.y < 0.0 || tex_px.x >= img_dims.x || tex_px.y >= img_dims.y {
        let border_px = 1.2 / eff_zoom;
        let near_x = tex_px.x >= -border_px && tex_px.x <= img_dims.x + border_px;
        let near_y = tex_px.y >= -border_px && tex_px.y <= img_dims.y + border_px;
        // Strictly neutral obsidian surround (#090909) so chrome never tints color perception.
        var bg = vec3<f32>(0.035, 0.035, 0.035);
        if near_x && near_y {
            bg = vec3<f32>(0.24, 0.13, 0.09);
        }
        if is_srgb {
            bg = srgb_to_linear(bg);
        }
        return vec4<f32>(bg, 1.0);
    }

    let show_before = (u.before_shadows.w > 0.5)
        || (side_by_side && in.uv.x < 0.5)
        || (wipe_enabled && in.uv.x < wipe_x_uv);
    var rgb = vec3<f32>(0.0);

    if show_before {
        let b_coord = (tex_px / img_dims) * before_dims;
        rgb = sample_tex(before_tex, b_coord, before_dims, eff_zoom);
        if u.before_midtones.w > 0.5 {
            rgb = apply_stf(
                rgb,
                u.before_shadows.xyz,
                u.before_midtones.xyz,
                u.before_highlights.xyz,
            );
        }
    } else {
        rgb = sample_tex(img_tex, tex_px, img_dims, eff_zoom);
        if u.view_transform.w > 0.5 {
            rgb = apply_stf(
                rgb,
                u.stf_shadows.xyz,
                u.stf_midtones.xyz,
                u.stf_highlights.xyz,
            );
        }

        let flags = u32(round(u.finishing_scnr.w));
        if (flags & 4u) != 0u {
            rgb = apply_scnr_gpu(rgb, (flags & 8u) != 0u);
        }
        if (flags & 1u) != 0u {
            rgb = apply_vibrance_gpu(rgb, (flags & 2u) != 0u);
        }
        if (flags & 16u) != 0u {
            rgb = apply_final_gpu(rgb);
        }
    }

    let chan_mode = i32(round(u.overlay_meta.z));
    if chan_mode == 1 {
        rgb = vec3<f32>(rgb.r);
    } else if chan_mode == 2 {
        rgb = vec3<f32>(rgb.g);
    } else if chan_mode == 3 {
        rgb = vec3<f32>(rgb.b);
    } else if chan_mode == 4 {
        let luma = 0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b;
        rgb = vec3<f32>(luma);
    }

    if u.before_highlights.w > 0.5 {
        let peak = max(rgb.r, max(rgb.g, rgb.b));
        let floor_val = min(rgb.r, min(rgb.g, rgb.b));
        if peak >= 0.998 {
            rgb = vec3<f32>(1.0, 0.14, 0.14);
        } else if floor_val <= 0.0005 {
            rgb = vec3<f32>(0.14, 0.36, 1.0);
        }
    }

    if is_srgb {
        rgb = srgb_to_linear(rgb);
    }

    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
