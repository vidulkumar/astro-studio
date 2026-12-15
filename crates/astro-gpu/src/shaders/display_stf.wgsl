struct DisplayUniforms {
    // (canvas_w, canvas_h, img_w, img_h) in pixels
    viewport_size: vec4<f32>,
    // (pan_x, pan_y, zoom, stf_enabled)
    view_transform: vec4<f32>,
    // (s_r, s_g, s_b, is_srgb_target)
    stf_shadows: vec4<f32>,
    // (m_r, m_g, m_b, 0.0)
    stf_midtones: vec4<f32>,
    // (h_r, h_g, h_b, 0.0)
    stf_highlights: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: DisplayUniforms;
@group(0) @binding(1) var img_tex: texture_2d<f32>;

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

fn sample_image(coord: vec2<f32>, img_dims: vec2<f32>, zoom: f32) -> vec3<f32> {
    let max_coord = vec2<i32>(i32(img_dims.x) - 1, i32(img_dims.y) - 1);
    if zoom >= 1.0 {
        let px = clamp(vec2<i32>(floor(coord)), vec2<i32>(0), max_coord);
        return textureLoad(img_tex, px, 0).rgb;
    }

    // Manual 4-tap bilinear sampling for unfilterable Rgba32Float textures when zoomed out.
    let shifted = coord - vec2<f32>(0.5);
    let p0 = vec2<i32>(floor(shifted));
    let frac = shifted - vec2<f32>(p0);

    let c00 = textureLoad(img_tex, clamp(p0, vec2<i32>(0), max_coord), 0).rgb;
    let c10 = textureLoad(img_tex, clamp(p0 + vec2<i32>(1, 0), vec2<i32>(0), max_coord), 0).rgb;
    let c01 = textureLoad(img_tex, clamp(p0 + vec2<i32>(0, 1), vec2<i32>(0), max_coord), 0).rgb;
    let c11 = textureLoad(img_tex, clamp(p0 + vec2<i32>(1, 1), vec2<i32>(0), max_coord), 0).rgb;

    let top = mix(c00, c10, frac.x);
    let bot = mix(c01, c11, frac.x);
    return mix(top, bot, frac.y);
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let canvas_size = max(u.viewport_size.xy, vec2<f32>(1.0));
    let img_dims = max(u.viewport_size.zw, vec2<f32>(1.0));
    let pan = u.view_transform.xy;
    let zoom = max(u.view_transform.z, 0.01);

    let delta_screen = (in.uv - vec2<f32>(0.5)) * canvas_size;
    let tex_px = img_dims * 0.5 + pan + delta_screen / zoom;

    // Subtle dark canvas background + 1px frame outside image bounds.
    if tex_px.x < 0.0 || tex_px.y < 0.0 || tex_px.x >= img_dims.x || tex_px.y >= img_dims.y {
        let border_px = 1.2 / zoom;
        let near_x = tex_px.x >= -border_px && tex_px.x <= img_dims.x + border_px;
        let near_y = tex_px.y >= -border_px && tex_px.y <= img_dims.y + border_px;
        var bg = vec3<f32>(0.043, 0.051, 0.071);
        if near_x && near_y {
            bg = vec3<f32>(0.16, 0.21, 0.30);
        }
        if u.stf_shadows.w > 0.5 {
            bg = srgb_to_linear(bg);
        }
        return vec4<f32>(bg, 1.0);
    }

    var rgb = sample_image(tex_px, img_dims, zoom);

    if u.view_transform.w > 0.5 {
        let s = u.stf_shadows.xyz;
        let m = u.stf_midtones.xyz;
        let h = u.stf_highlights.xyz;
        let span = max(h - s, vec3<f32>(1e-6));
        let norm = clamp((rgb - s) / span, vec3<f32>(0.0), vec3<f32>(1.0));
        rgb = vec3<f32>(
            mtf(m.r, norm.r),
            mtf(m.g, norm.g),
            mtf(m.b, norm.b),
        );
    }

    if u.stf_shadows.w > 0.5 {
        rgb = srgb_to_linear(rgb);
    }

    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
