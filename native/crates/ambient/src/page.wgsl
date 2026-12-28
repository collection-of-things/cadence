struct Page {
    /// Texels, the time, and the most light that words stand on.
    frame: vec4<f32>,
    /// Where the light comes from, and how far it goes across and down at its full strength. All lengths are
    /// shares of the height.
    light: vec4<f32>,
    /// Which side it is on, the size of a fold, the first one's distance from the light, and from one to the next.
    cloth: vec4<f32>,
    /// Where the cloth hangs, and how much its folds show. The last one is free.
    hang: vec4<f32>,
    /// Where the head of the page begins to end and where it has ended, and how much of the light far from its
    /// place there is beside the head and under the rows.
    head: vec4<f32>,
    /// Level, how far the brighter spot goes, how much of it there is, and the most light in it.
    look: vec4<f32>,
    /// The deep edge, the lit edge and the paper in Oklab, and how far each is lit.
    light_of: array<vec4<f32>, 3>,
}

@group(0) @binding(0) var<uniform> u: Page;

const FOLDS = 10u;
/// How many of them lie beyond the ones beside the cover.
const BEYOND = 3.0;
/// How lit the cloth is where the light's own reach ends, and how much of that is left in the last corner.
const FAR = 0.275;
const LAST = 0.7;
/// What the folds let through on average.
const MEAN = 0.55;
/// The most light there is far away in the head, as a share of the most beside the cover, and how much a strong colour
/// counts there that is itself dark, as blue is.
const CALM = 0.4;
const STRONG = 0.35;

@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

fn encode(linear: vec3<f32>) -> vec3<f32> {
    let c = clamp(linear, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, 12.92 * c, c <= vec3<f32>(0.0031308));
}

fn from_lab(c: vec3<f32>) -> vec3<f32> {
    let r = vec3<f32>(
        c.x + 0.39633778 * c.y + 0.21580376 * c.z,
        c.x - 0.10556135 * c.y - 0.06385417 * c.z,
        c.x - 0.08948418 * c.y - 1.29148550 * c.z,
    );
    let lms = r * r * r;
    return vec3<f32>(
        dot(lms, vec3<f32>(4.0767417, -3.3077116, 0.2309699)),
        dot(lms, vec3<f32>(-1.2684380, 2.6097574, -0.3413194)),
        dot(lms, vec3<f32>(-0.0041961, -0.7034186, 1.7076147)),
    );
}

// `strong` is how much the strongest channel counts as light.
fn cap(col: vec3<f32>, most: f32, strong: f32) -> vec3<f32> {
    let y = max(dot(col, vec3<f32>(0.2126, 0.7152, 0.0722)), strong * max(col.r, max(col.g, col.b)));
    let knee = most * 0.7;
    let held = select(y, knee + (most - knee) * (1.0 - exp(-(y - knee) / (most - knee))), y > knee);
    return col * held / max(y, 0.00001);
}

// How soft each edge is. One in focus and the next out of it is what makes them stand apart.
fn softness(i: u32) -> f32 {
    var soft = array<f32, 10>(0.09, 0.05, 0.12, 0.10, 0.03, 0.014, 0.05, 0.018, 0.07, 0.04);
    return soft[i];
}

fn strength_of(i: u32) -> f32 {
    var strength = array<f32, 10>(0.85, 0.55, 0.8, 0.5, 0.67, 0.84, 1.01, 1.18, 1.35, 0.95);
    return strength[i];
}

@fragment
fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let ground = vec3<f32>(0.0013, 0.0013, 0.0016);
    let t = u.frame.z;
    let at = position.xy / u.frame.y;
    let from_light = at - u.light.xy;
    // 1 in the head of the page, 0 where the rows are. What is near the light is near it only up there.
    let lit_here = 1.0 - smoothstep(u.head.x, u.head.y, at.y);
    let near = lit_here * (1.0 - smoothstep(0.0, 1.0, length(from_light / u.light.zw)));
    let rest = mix(u.head.w, u.head.z, lit_here);
    // 0 at the light, 1 in the corner of the window that is furthest from it.
    let last = max(abs(u.light.xy), abs(vec2<f32>(u.frame.x / u.frame.y, 1.0) - u.light.xy));
    let away = min(length(from_light) / length(last), 1.0);

    // The folds widen with the distance, so that one cloth reaches every corner of any window.
    var q = (at - u.hang.xy) * vec2<f32>(u.cloth.x, 1.0) / u.cloth.y;
    let far = max(length(q) / 1.5, 1.0);
    q *= (1.0 + log(far)) / far;

    // Sheets that hang from the lit side and sway: each edge waves, and wanders a little by itself.
    // Behind them all is more of the same cloth, for the corners that none of them reaches.
    var light = MEAN;
    for (var i = 0u; i < FOLDS; i++) {
        let n = f32(i) - BEYOND;
        let strength = strength_of(i);
        let lean = 0.5 + 0.045 * n + 0.05 * sin(0.11 * t + 0.9 * n);
        let wave = sin(1.5 * q.y + 0.5 + 0.42 * n + 0.5 * q.x + 0.21 * t) + 0.3 * sin(3.1 * q.y - 0.8 * n + 0.5 - 0.17 * t);
        let bend = 0.14 * wave + 0.07 * sin(0.13 * t + 2.1 * n);
        let d = (q.x + u.cloth.z - u.cloth.w * n - bend) * cos(lean) + (q.y - 0.5) * sin(lean);
        let soft = softness(i) * (1.7 + 0.7 * sin(2.4 * q.y + 1.7 * n + 0.15 * t)) * (1.0 + 1.0 * away);
        let on = smoothstep(-soft, soft, d);
        let deep = max(d, 0.0);
        let reach = 0.40 - 0.015 * max(n, 0.0);
        // Bright at its edge, thinning out, and gathering a little where the light has passed through.
        let gather = (deep - reach * 2.1) / (reach * 0.5);
        let body = strength * (0.72 * exp(-deep / reach) + 0.28 * exp(-deep / (reach * 3.0)) + 0.16 * exp(-gather * gather));
        let rim = d / (soft * 0.9 + 0.006);
        let glint = strength * 0.5 * exp(-rim * rim);
        // It covers what lies behind it, and casts a shade on it.
        let behind = light * (1.0 - 0.8 * exp(min(d, 0.0) / (reach * 0.5)));
        light = mix(behind, body + 0.18 * light, on) + glint * on;
    }
    // Far away they are a little shallower, so that no valley there is black.
    light = mix(MEAN, light, u.hang.z * (1.0 - 0.15 * away));
    let spread = FAR * mix(1.0, LAST, away) * rest;
    let amount = mix(spread, max(u.look.x, spread), near);
    let bright = 1.0 - exp(-light * amount * 1.25);

    var hue = mix(u.light_of[0], u.light_of[1], smoothstep(0.40, 0.80, bright));
    hue = mix(hue, u.light_of[2], smoothstep(0.74, 1.02, bright));
    // Less light of the same colour, not the colour mixed with black: that is what keeps the dark
    // folds deep where a fade would go brown or grey. The weaker channels go first, so that orange
    // ends in a deep red and not in brown.
    let full = max(from_lab(hue.xyz), vec3<f32>(0.0));
    let most = max(full.r, max(full.g, max(full.b, 0.0001)));
    let lit = full * pow(vec3<f32>(clamp(bright * 2.0, 0.001, 1.0)), 1.9 + 0.5 * (1.0 - full / most)) * hue.w;

    // Below its place it ends sooner than beside it, before the rows begin.
    let spot = from_light / u.look.y / vec2<f32>(1.0, select(1.0, 0.58, from_light.y > 0.0));
    let head = u.look.z * exp(-dot(spot, spot));
    // Under the rows it stays calmer than beside the cover, however bright or vivid the cover is.
    let most_here = mix(u.frame.w * mix(CALM * rest, 1.0, near), u.look.w, head);
    return vec4<f32>(encode(cap(lit, most_here, STRONG * (1.0 - near)) + ground), 1.0);
}
