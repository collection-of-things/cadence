//! WGSL for the low-resolution field and its window-sized textured quad.

pub(crate) const FIELD_WGSL: &str = r#"
struct Field {
    res_t: vec4<f32>,
    gain_move_weights: vec4<f32>,
    weights_pad: vec4<f32>,
    /// Opacity of the veil, then the slot's width and height in points.
    veil: vec4<f32>,
    p0: array<vec4<f32>, 4>,
    p1: array<vec4<f32>, 4>,
}

@group(0) @binding(0) var<uniform> u: Field;

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(fma(p.y, 311.7, p.x * 127.1)) * 43758.5453);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    var f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash(i), hash(i + vec2<f32>(1.0, 0.0)), f.x),
        mix(hash(i + vec2<f32>(0.0, 1.0)), hash(i + vec2<f32>(1.0, 1.0)), f.x),
        f.y,
    );
}

fn fbm(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var a = 0.5;
    var q = p;
    for (var n = 0; n < 3; n = n + 1) {
        v = v + a * noise(q);
        q = q * 2.03 + vec2<f32>(11.7, 11.7);
        a = a * 0.5;
    }
    return v;
}

fn piecewise4(x: f32, x0: f32, a0: f32, x1: f32, a1: f32, x2: f32, a2: f32, x3: f32, a3: f32) -> f32 {
    if x <= x0 {
        return a0;
    }
    if x < x1 {
        return mix(a0, a1, (x - x0) / (x1 - x0));
    }
    if x < x2 {
        return mix(a1, a2, (x - x1) / (x2 - x1));
    }
    if x < x3 {
        return mix(a2, a3, (x - x2) / (x3 - x2));
    }
    return a3;
}

// The veil is one composited element in CSS. With the same neutral colour in each of its three
// gradients, its group alpha is one minus the product of the surviving alphas. It is smooth, so
// the small pass carries it and the window-sized quad does not have to.
fn veil_alpha(at: vec2<f32>, size: vec2<f32>) -> f32 {
    let vertical = piecewise4(at.y, 0.0, 0.34, 88.0, 0.24, size.y * 0.46, 0.2, size.y, 0.5);
    let centre = vec2<f32>(size.x * 0.8, size.y * 0.04);
    let radii = vec2<f32>(size.x * 1.1, size.y * 0.85);
    let radial = 0.36 * clamp(length((at - centre) / radii) / 0.8, 0.0, 1.0);
    let horizontal = piecewise4(at.x, 0.0, 0.3, size.x * 0.36, 0.08, size.x * 0.7, 0.08, size.x, 0.28);
    return 1.0 - (1.0 - vertical) * (1.0 - radial) * (1.0 - horizontal);
}

@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let res = u.res_t.xy;
    // WebGL's fragment coordinate origin is the lower left; the texture rows here are
    // top-down, so the final quad can sample them without another flip.
    let uv = vec2<f32>(position.x, res.y - position.y) / res;
    let time = u.res_t.z;
    let mix_t = u.res_t.w;
    let gain = u.gain_move_weights.x;
    let motion = u.gain_move_weights.y;
    let weights = vec4<f32>(u.gain_move_weights.z, u.gain_move_weights.w, u.weights_pad.x, u.weights_pad.y);

    let p = (uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(res.x / res.y, 1.0) * 1.15;
    let warp = vec2<f32>(fbm(p * 1.35 + vec2<f32>(time * 0.045, time * 0.045)), fbm(p * 1.35 - vec2<f32>(time * 0.037, time * 0.037) + vec2<f32>(9.2, 9.2))) - vec2<f32>(0.5, 0.5);
    let q = p + warp * (0.85 * motion);
    let c0 = mix(u.p0[0].xyz, u.p1[0].xyz, mix_t);
    let c1 = mix(u.p0[1].xyz, u.p1[1].xyz, mix_t);
    let c2 = mix(u.p0[2].xyz, u.p1[2].xyz, mix_t);
    let c3 = mix(u.p0[3].xyz, u.p1[3].xyz, mix_t);
    let m0 = vec2<f32>(sin(time * 0.093), cos(time * 0.071 + 1.3)) * vec2<f32>(0.62, 0.42) * motion + warp * 0.35;
    let m1 = vec2<f32>(sin(time * 0.067 + 2.4), cos(time * 0.088 + 4.1)) * vec2<f32>(0.66, 0.46) * motion - warp * 0.3;
    let m2 = vec2<f32>(sin(time * 0.119 + 4.3), cos(time * 0.097 + 2.6)) * vec2<f32>(0.5, 0.5) * motion + warp * 0.5;
    let m3 = vec2<f32>(sin(time * 0.052 + 5.6), cos(time * 0.061 + 0.7)) * vec2<f32>(0.6, 0.44) * motion;
    let d0 = q - m0;
    let d1 = q - m1;
    let d2 = q - m2;
    let d3 = q - m3;
    let w0 = exp(-3.4 * dot(d0, d0)) * weights.x;
    let w1 = exp(-3.0 * dot(d1, d1)) * weights.y;
    let w2 = exp(-6.5 * dot(d2, d2)) * weights.z;
    let w3 = exp(-4.2 * dot(d3, d3)) * weights.w;
    var col = vec3<f32>(0.014, 0.014, 0.016);
    col = col + c0 * w0 + c1 * w1 + c2 * w2 + c3 * w3;
    col = col * (0.9 + 0.22 * fbm(uv * 2.4 - vec2<f32>(time * 0.02, time * 0.02)));
    let centered = uv - vec2<f32>(0.5, 0.5);
    col = col * (1.0 - 0.8 * dot(centered, centered));
    let at = position.xy / res * u.veil.yz;
    col = mix(clamp(col * gain, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(0.01292), veil_alpha(at, u.veil.yz) * u.veil.x);
    return vec4<f32>(col, 1.0);
}
"#;

/// Cells along one side of the grain tile. A power of two, so a mask wraps it.
pub(crate) const GRAIN_SIDE: u32 = 128;

pub(crate) const QUAD_WGSL: &str = r#"
const GRAIN_MASK: i32 = 127;

struct Quad {
    rect: vec4<f32>,
    viewport: vec4<f32>,
    element: vec4<f32>,
    clip: vec4<f32>,
    fade: vec4<u32>,
    stops: vec4<f32>,
}

@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;
@group(0) @binding(2) var<uniform> q: Quad;
@group(0) @binding(3) var grain_tile: texture_2d<f32>;

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) screen: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) index: u32) -> Out {
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u));
    let at = q.rect.xy + corner * q.rect.zw;
    let position = vec4<f32>(
        at.x / q.viewport.x * 2.0 - 1.0,
        1.0 - at.y / q.viewport.y * 2.0,
        0.0,
        1.0,
    );
    return Out(position, corner, at);
}

fn srgb_decode(c: f32) -> f32 {
    if c <= 0.04045 {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

// Every window pixel runs this, so it holds nothing that a texture can carry: one filtered read
// of the field and one read of the grain tile.
@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    var col = textureSample(image, filtering, in.uv).rgb;

    // The app's film grain is overlay-blended noise, one cell a point; `stops.z` is its opacity. The tile's
    // alpha is triangular dither whose peak-to-peak amplitude stays below one 8-bit step.
    let cell = vec2<i32>(in.screen / max(q.element.w, 0.0001)) & vec2<i32>(GRAIN_MASK);
    let grain = textureLoad(grain_tile, cell, 0);
    let overlay = select(1.0 - 2.0 * (1.0 - col) * (1.0 - grain.rgb), 2.0 * col * grain.rgb, col <= vec3<f32>(0.5));
    col = clamp(mix(col, overlay, q.stops.z) + (grain.a - 0.5) * (0.96 / 255.0), vec3<f32>(0.0), vec3<f32>(1.0));

    if q.viewport.z < 0.5 {
        col = vec3<f32>(srgb_decode(col.r), srgb_decode(col.g), srgb_decode(col.b));
    }
    // Rune scissored the rectangular reach already; this adds its rounded corners and soft
    // edge fades exactly, and carries the element and ancestor opacity in a premultiplied output.
    // Away from the edges of a plain clip there is nothing to work out.
    var alpha = q.viewport.w;
    let reach = 64.0 * q.element.w;
    let inside = all(in.screen > q.clip.xy + reach) && all(in.screen < q.clip.zw - reach);
    if !inside || (q.fade.x | q.fade.y | q.fade.z) != 0u {
        alpha *= clip_alpha_stops(in.screen, q.clip, q.fade, q.stops.xy);
    }
    return vec4<f32>(col * alpha, alpha);
}
"#;
