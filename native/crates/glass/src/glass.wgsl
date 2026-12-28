// Appended to `rune::render::CLIP_WGSL`, which brings the corner shapes and clips.

struct Pane {
    rect: vec4<f32>,   // window pixels: x, y, width, height
    radii: vec4<f32>,  // negative is a continuous corner
    clip: vec4<f32>,
    fade: vec4<u32>,
    site: vec4<f32>,   // the target's place in the window, and its size
    lens: vec4<f32>,   // bevel, thickness, clearness at the rim, blur of the middle: pixels
    tone: vec4<f32>,   // darkest, brightest, richness, how solid
    light: vec4<f32>,  // the pressed point, its strength, its reach
    shadow: vec4<f32>, // drop, softness, strength, room around the glass
    grid: vec4<f32>,   // window pixel -> texture, pixels per point, 1 when the target blends in sRGB
    stops: vec4<f32>,  // clip fade stops, opacity, rim light
}
struct Panes { at: array<Pane, 64> }

@group(0) @binding(0) var<uniform> panes: Panes;
@group(0) @binding(1) var near_tex: texture_2d<f32>;
@group(0) @binding(2) var far_tex: texture_2d<f32>;
@group(0) @binding(3) var smooth_: sampler;

struct Varying {
    @builtin(position) at: vec4<f32>,
    @location(0) @interpolate(flat) pane: u32,
    @location(1) uv: vec2<f32>,
}

fn corner(v: u32) -> vec2<f32> {
    return vec2<f32>(f32(v & 1u), f32(v >> 1u));
}

// ---- what is behind, made small and blurred ------------------------------------------------

// `lens.w` is the blur; the three passes each need a little more room than the next one.
fn region(v: u32, i: u32, room: vec2<f32>) -> Varying {
    let pane = panes.at[i];
    let lo = pane.rect.xy - room;
    let hi = pane.rect.xy + pane.rect.zw + room;
    let uv = mix(lo, hi, corner(v)) * pane.grid.xy;
    var out: Varying;
    out.at = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.pane = i;
    out.uv = uv;
    return out;
}

@vertex fn small_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Varying {
    return region(v, i, vec2<f32>(3.0 * panes.at[i].lens.w + 12.0));
}
@vertex fn across_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Varying {
    return region(v, i, vec2<f32>(12.0, 3.0 * panes.at[i].lens.w + 12.0));
}
@vertex fn down_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Varying {
    return region(v, i, vec2<f32>(12.0));
}

// Four soft taps of the window for one texel of the small copy. The square root keeps the dark
// steps apart in ten bits, and the blur adds up light rather than numbers.
@fragment fn small_fs(in: Varying) -> @location(0) vec4<f32> {
    let step = 0.25 * vec2<f32>(dpdx(in.uv.x), dpdy(in.uv.y));
    let a = textureSampleLevel(near_tex, smooth_, in.uv + step, 0.0).rgb;
    let b = textureSampleLevel(near_tex, smooth_, in.uv - step, 0.0).rgb;
    let c = textureSampleLevel(near_tex, smooth_, in.uv + vec2<f32>(step.x, -step.y), 0.0).rgb;
    let d = textureSampleLevel(near_tex, smooth_, in.uv + vec2<f32>(-step.x, step.y), 0.0).rgb;
    return vec4<f32>(sqrt((a * a + b * b + c * c + d * d) * 0.25), 1.0);
}

fn blur(in: Varying, along: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(near_tex));
    let pane = panes.at[in.pane];
    // The blur in texels of the small copy.
    let sigma = max(dot(pane.lens.w * pane.grid.xy * size, along), 0.4);
    let step = along / size;
    let middle = textureSampleLevel(near_tex, smooth_, in.uv, 0.0).rgb;
    var sum = middle * middle;
    var weight = 1.0;
    let fall = -0.5 / (sigma * sigma);
    // Pairs of texels in one tap, as far as the curve is worth anything.
    let reach = min(i32(ceil(sigma * 1.3)), 10);
    for (var k = 0; k < reach; k++) {
        let x = f32(k) * 2.0 + 1.0;
        let wa = exp(fall * x * x);
        let wb = exp(fall * (x + 1.0) * (x + 1.0));
        let w = wa + wb;
        let o = step * (x + wb / w);
        let a = textureSampleLevel(near_tex, smooth_, in.uv + o, 0.0).rgb;
        let b = textureSampleLevel(near_tex, smooth_, in.uv - o, 0.0).rgb;
        sum += (a * a + b * b) * w;
        weight += 2.0 * w;
    }
    return vec4<f32>(sqrt(sum / weight), 1.0);
}
@fragment fn across_fs(in: Varying) -> @location(0) vec4<f32> { return blur(in, vec2<f32>(1.0, 0.0)); }
@fragment fn down_fs(in: Varying) -> @location(0) vec4<f32> { return blur(in, vec2<f32>(0.0, 1.0)); }

// ---- the glass -----------------------------------------------------------------------------

@vertex fn glass_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Varying {
    let pane = panes.at[i];
    let lo = pane.rect.xy - vec2<f32>(pane.shadow.w);
    let hi = pane.rect.xy + pane.rect.zw + vec2<f32>(pane.shadow.w);
    let uv = (mix(lo, hi, corner(v)) - pane.site.xy) / pane.site.zw;
    var out: Varying;
    out.at = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.pane = i;
    out.uv = uv;
    return out;
}

fn luma(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)); }

// A four-tap curve through the small copy, so that its texels never show as a grid.
fn soft(at: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(far_tex));
    let p = at * size - 0.5;
    let f = fract(p);
    let i = floor(p);
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let g0 = w0 + w1;
    let g1 = 1.0 - g0;
    let a = (i - 0.5 + w1 / g0) / size;
    let b = (i + 1.5 + w3 / g1) / size;
    return g0.y * (g0.x * textureSampleLevel(far_tex, smooth_, vec2<f32>(a.x, a.y), 0.0).rgb + g1.x * textureSampleLevel(far_tex, smooth_, vec2<f32>(b.x, a.y), 0.0).rgb)
        + g1.y * (g0.x * textureSampleLevel(far_tex, smooth_, vec2<f32>(a.x, b.y), 0.0).rgb + g1.x * textureSampleLevel(far_tex, smooth_, vec2<f32>(b.x, b.y), 0.0).rgb);
}

// Dark things keep their contrast and bright ones are held back, so that white words can lie on
// anything; colours come out richer than they went in.
fn tone(c: vec3<f32>, pane: Pane) -> vec3<f32> {
    let y = luma(c);
    let lifted = (pane.tone.y - pane.tone.x) * y * 1.42 / (y + 0.42);
    let rich = max(mix(vec3<f32>(y), c, pane.tone.z), vec3<f32>(0.0));
    let out = rich * (lifted / max(y, 0.004));
    // What is too bright in one channel turns lighter instead of clipping.
    let top = max(out.r, max(out.g, out.b));
    let most = pane.tone.y * 1.35;
    let held = select(out, mix(vec3<f32>(luma(out)), out, clamp((most - luma(out)) / max(top - luma(out), 0.001), 0.0, 1.0)), top > most);
    return held + vec3<f32>(0.98, 0.98, 1.03) * pane.tone.x;
}

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(0.1031, 0.1030));
    q += dot(q, q.yx + 33.33);
    return fract((q.x + q.y) * q.x);
}

@fragment fn glass_fs(in: Varying) -> @location(0) vec4<f32> {
    let pane = panes.at[in.pane];
    let p = in.at.xy + pane.site.xy;
    let half = pane.rect.zw * 0.5;
    let c = p - pane.rect.xy - half;
    let pt = pane.grid.z;
    let sd = sd_rounded(c, half, pane.radii);
    let clip = clip_alpha_stops(p, pane.clip, pane.fade, pane.stops.xy) * pane.stops.z;
    let inside = clamp(0.5 - sd, 0.0, 1.0);

    // Around the glass: a soft shadow, and a dark line where it touches what is under it.
    var out = vec4<f32>(0.0);
    if (inside < 1.0) {
        let below = sd_rounded(c - vec2<f32>(0.0, pane.shadow.x), half - vec2<f32>(pane.shadow.y * 0.25), pane.radii);
        let far = 1.0 - smoothstep(-pane.shadow.y, pane.shadow.y * 1.6, below);
        let contact = 0.42 * (1.0 - smoothstep(0.0, 1.25 * pt, sd));
        out.a = max(far * far * pane.shadow.z, contact) * (1.0 - inside);
    }
    if (inside <= 0.0) {
        return out * clip;
    }

    let depth = max(-sd, 0.0);
    let bevel = pane.lens.x;
    let x = clamp(1.0 - depth / bevel, 0.0, 0.985);
    let e = 0.75;
    let n = normalize(vec2<f32>(
        sd_rounded(c + vec2<f32>(e, 0.0), half, pane.radii) - sd_rounded(c - vec2<f32>(e, 0.0), half, pane.radii),
        sd_rounded(c + vec2<f32>(0.0, e), half, pane.radii) - sd_rounded(c - vec2<f32>(0.0, e), half, pane.radii),
    ) + vec2<f32>(1e-5));

    var glass = vec3<f32>(0.0);
    if (pane.tone.w < 1.0) {
        let uv = p * pane.grid.xy;
        if (x <= 0.0) {
            glass = soft(uv);
        } else {
            // A round edge of glass: the light that reaches the eye comes from further in, by how
            // steeply the surface falls away there.
            let steep = x / sqrt(1.0 - x * x);
            let y = x / 1.5;
            let bent = y / sqrt(1.0 - y * y);
            let slope = (steep - bent) / (1.0 + steep * bent);
            let shift = -n * min(slope * (pane.lens.y + bevel * sqrt(1.0 - x * x)), min(half.x, half.y) * 1.2);
            // The blue end bends a little more than the red one.
            let clear = pane.lens.z * smoothstep(0.35, 1.0, x);
            let ur = uv + shift * 0.975 * pane.grid.xy;
            let ug = uv + shift * pane.grid.xy;
            let ub = uv + shift * 1.025 * pane.grid.xy;
            let blurred = soft(ug);
            let sharp = vec3<f32>(
                textureSampleLevel(near_tex, smooth_, ur, 0.0).r,
                textureSampleLevel(near_tex, smooth_, ug, 0.0).g,
                textureSampleLevel(near_tex, smooth_, ub, 0.0).b,
            );
            glass = mix(blurred, sharp, clear);
        }
        glass = tone(glass, pane);
    }
    // Daylight from above, in the body of the glass. Over a black page it is what there is to see.
    let up = 1.0 - clamp((c.y + half.y) / min(pane.rect.w, 150.0 * pt), 0.0, 1.0);
    glass += vec3<f32>(0.99, 0.99, 1.02) * 0.036 * up * up;
    let solid = vec3<f32>(0.098, 0.098, 0.104) + vec3<f32>(0.018) * (1.0 - (c.y + half.y) / pane.rect.w);
    glass = mix(glass, solid, pane.tone.w);

    // The light stands above and to the left; what goes through comes out opposite. A press pulls
    // it towards the finger.
    let to_press = pane.light.xy - p;
    let away = length(to_press);
    let near = pane.light.z * exp(-away * away / (pane.light.w * pane.light.w));
    let sky = normalize(vec2<f32>(-0.55, -0.84));
    let facing = dot(n, sky);
    let front = pow(max(facing, 0.0), 2.2);
    let back = pow(max(-facing, 0.0), 2.4);
    // The curved edge catches it broadly,
    let round = x * x;
    glass += (vec3<f32>(0.5) + glass) * round * (0.085 * front + 0.03 * back) * pane.stops.w;
    glass *= 1.0 - 0.10 * round * (1.0 - front);
    // and its very rim as a thin line.
    let line = smoothstep(-1.5 * pt, -0.35 * pt, sd);
    let rim = line * (0.10 + 0.52 * front + 0.24 * back + 0.5 * near) * pane.stops.w;
    glass += (vec3<f32>(0.42) + glass * 1.5) * rim;
    glass += vec3<f32>(1.0, 0.99, 0.97) * near * 0.12;

    glass += vec3<f32>((hash21(p) + hash21(p + 17.0) - 1.0) / 255.0);
    out = vec4<f32>(max(glass, vec3<f32>(0.0)) * inside, out.a + inside);
    out *= clip;
    if (pane.grid.w < 0.5) {
        // The target encodes for itself.
        let v = out.rgb / max(out.a, 0.001);
        let linear = select(pow((v + 0.055) / 1.055, vec3<f32>(2.4)), v / 12.92, v <= vec3<f32>(0.04045));
        out = vec4<f32>(linear * out.a, out.a);
    }
    return out;
}
