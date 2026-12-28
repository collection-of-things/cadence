fn to_lab(c: vec3<f32>) -> vec3<f32> {
    let lms = vec3<f32>(
        dot(c, vec3<f32>(0.41222147, 0.53633254, 0.0514460)),
        dot(c, vec3<f32>(0.21190350, 0.68069950, 0.1073970)),
        dot(c, vec3<f32>(0.08830246, 0.28171884, 0.6299787)),
    );
    let r = pow(max(lms, vec3<f32>(0.0)), vec3<f32>(1.0 / 3.0));
    return vec3<f32>(
        dot(r, vec3<f32>(0.21045426, 0.79361779, -0.00407205)),
        dot(r, vec3<f32>(1.97799850, -2.42859220, 0.45059371)),
        dot(r, vec3<f32>(0.02590404, 0.78277177, -0.80867577)),
    );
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

fn noise(p: vec2<f32>) -> f32 {
    let q = fract(vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    let s = q + dot(q, q.yzx + 33.33);
    return fract((s.x + s.y) * s.z);
}

// How soft each edge is. One in focus and the next out of it is what makes them stand apart.
fn softness(i: u32) -> f32 {
    var soft = array<f32, 8>(0.10, 0.03, 0.012, 0.05, 0.016, 0.07, 0.02, 0.05);
    return soft[i % 8u];
}

@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let ground = u_rune.params[0].rgb;
    let lamp = u_rune.params[4];
    let cloth = u_rune.params[5];
    let fall_of = u_rune.params[6];
    let mirrored = u_rune.params[7].x > 0.5;
    let count = u32(u_rune.params[7].y);

    var p = in.uv * u_rune.size;
    var source = lamp.xy;
    if (mirrored) {
        p.x = u_rune.size.x - p.x;
        source.x = u_rune.size.x - source.x;
    }
    let away = length((p - source) / lamp.zw);
    if (away >= 1.0) {
        return vec4<f32>(0.0);
    }
    // Measured from the lit side, so that a wider place shows more folds and not wider ones.
    let q = vec2<f32>(p.x - u_rune.size.x, p.y - source.y) / cloth.x;

    var light = 0.0;
    for (var i = 0u; i < count; i++) {
        let n = f32(i);
        let strength = 0.5 + 0.85 * n / f32(max(count, 2u) - 1u);
        let lean = cloth.w + fall_of.x * n;
        let bend = fall_of.y * (sin(1.5 * q.y + fall_of.z + 0.42 * n + 0.5 * q.x) + 0.3 * sin(3.1 * q.y - 0.8 * n + fall_of.z));
        let d = (q.x - cloth.y - cloth.z * n - bend) * cos(lean) + (q.y - 0.5) * sin(lean);
        let soft = softness(i) * (1.7 + 0.7 * sin(2.4 * q.y + 1.7 * n));
        let on = smoothstep(-soft, soft, d);
        let deep = max(d, 0.0);
        let reach = 0.40 - 0.015 * n;
        // Bright at its edge, thinning out, and gathering a little where the light has passed through.
        let gather = (deep - reach * 2.1) / (reach * 0.5);
        let body = strength * (0.72 * exp(-deep / reach) + 0.28 * exp(-deep / (reach * 3.0)) + 0.16 * exp(-gather * gather));
        let rim = d / (soft * 0.9 + 0.006);
        let glint = strength * 0.5 * exp(-rim * rim);
        // It covers what lies behind it, and casts a shade on it.
        let behind = light * (1.0 - 0.8 * exp(min(d, 0.0) / (reach * 0.5)));
        light = mix(behind, body + 0.18 * light, on) + glint * on;
    }
    let left = 1.0 - smoothstep(0.0, 1.0, away);
    let bright = 1.0 - exp(-light * left * fall_of.w * 1.25);

    let far = to_lab(u_rune.params[1].rgb);
    let near = to_lab(u_rune.params[2].rgb);
    let paper = to_lab(u_rune.params[3].rgb);
    var hue = mix(far, near, smoothstep(0.40, 0.80, bright));
    hue = mix(hue, paper, smoothstep(0.74, 1.02, bright));
    // Less light of the same colour, not the colour mixed with black: that is what keeps the dark
    // folds deep where a fade would go brown or grey.
    // The weaker channels go first, so that orange ends in a deep red and not in brown.
    let full = max(from_lab(hue), vec3<f32>(0.0));
    let most = max(full.r, max(full.g, max(full.b, 0.0001)));
    let lit = full * pow(vec3<f32>(clamp(bright * 2.0, 0.001, 1.0)), 1.9 + 0.5 * (1.0 - full / most));

    // The grain hides the steps between two colours.
    let grain = noise(in.pos.xy) + noise(in.pos.xy + 71.7) - 1.0;
    let srgb = rune_linear_to_srgb(ground + lit) + grain / 255.0;
    // Clear where the light is too weak to be told from the ground. It gets there pixel by pixel:
    // a half clear pixel is rounded twice, and the faint end would show as rings.
    if (noise(in.pos.xy + 23.3) >= smoothstep(0.0, 0.05, bright)) {
        return vec4<f32>(0.0);
    }
    return rune_from_srgb(vec4<f32>(max(srgb, vec3<f32>(0.0)), 1.0));
}
