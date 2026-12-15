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
}

@group(0) @binding(0) var<uniform> u: DisplayUniforms;
@group(0) @binding(1) var img_tex: texture_2d<f32>;
@group(0) @binding(2) var before_tex: texture_2d<f32>;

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
    let wipe_enabled = u.stf_midtones.w > 0.5;
    let wipe_x_uv = u.stf_highlights.w;

    if wipe_enabled && abs(in.uv.x - wipe_x_uv) * canvas_size.x < 1.5 {
        var line = vec3<f32>(0.22, 0.74, 0.97);
        if is_srgb {
            line = srgb_to_linear(line);
        }
        return vec4<f32>(line, 1.0);
    }

    let delta_screen = (in.uv - vec2<f32>(0.5)) * canvas_size;
    let tex_px = img_dims * 0.5 + pan + delta_screen / zoom;

    if tex_px.x < 0.0 || tex_px.y < 0.0 || tex_px.x >= img_dims.x || tex_px.y >= img_dims.y {
        let border_px = 1.2 / zoom;
        let near_x = tex_px.x >= -border_px && tex_px.x <= img_dims.x + border_px;
        let near_y = tex_px.y >= -border_px && tex_px.y <= img_dims.y + border_px;
        var bg = vec3<f32>(0.043, 0.051, 0.071);
        if near_x && near_y {
            bg = vec3<f32>(0.16, 0.21, 0.30);
        }
        if is_srgb {
            bg = srgb_to_linear(bg);
        }
        return vec4<f32>(bg, 1.0);
    }

    let show_before = (u.before_shadows.w > 0.5) || (wipe_enabled && in.uv.x < wipe_x_uv);
    var rgb = vec3<f32>(0.0);

    if show_before {
        let b_coord = (tex_px / img_dims) * before_dims;
        rgb = sample_tex(before_tex, b_coord, before_dims, zoom);
        if u.before_midtones.w > 0.5 {
            rgb = apply_stf(
                rgb,
                u.before_shadows.xyz,
                u.before_midtones.xyz,
                u.before_highlights.xyz,
            );
        }
    } else {
        rgb = sample_tex(img_tex, tex_px, img_dims, zoom);
        if u.view_transform.w > 0.5 {
            rgb = apply_stf(
                rgb,
                u.stf_shadows.xyz,
                u.stf_midtones.xyz,
                u.stf_highlights.xyz,
            );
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
