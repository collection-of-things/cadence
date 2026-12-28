//! CPU evaluation of the field shader, used by the GPU parity tests.

use crate::state::{FieldColors, WEIGHTS};

fn fract(x: f32) -> f32 {
    x - x.floor()
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn hash(p: [f32; 2]) -> f32 {
    fract(p[1].mul_add(311.7, p[0] * 127.1).sin() * 43_758.547)
}

fn noise(p: [f32; 2]) -> f32 {
    let i = [p[0].floor(), p[1].floor()];
    let mut f = [fract(p[0]), fract(p[1])];
    f = [f[0] * f[0] * (3.0 - 2.0 * f[0]), f[1] * f[1] * (3.0 - 2.0 * f[1])];
    let x00 = hash(i);
    let x10 = hash([i[0] + 1.0, i[1]]);
    let x01 = hash([i[0], i[1] + 1.0]);
    let x11 = hash([i[0] + 1.0, i[1] + 1.0]);
    mix(mix(x00, x10, f[0]), mix(x01, x11, f[0]), f[1])
}

fn fbm(p: [f32; 2]) -> f32 {
    let mut v = 0.0;
    let mut a = 0.5;
    let mut q = p;
    for _ in 0..3 {
        v += a * noise(q);
        q = [q[0] * 2.03 + 11.7, q[1] * 2.03 + 11.7];
        a *= 0.5;
    }
    v
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)]
}

/// Evaluate one output texel of the low-resolution field pass. `x` and `y` are integer texel
/// coordinates in the texture's top-down row order.
#[allow(clippy::too_many_arguments)]
pub(crate) fn field_texel(
    x: u32,
    y: u32,
    size: [u32; 2],
    time: f32,
    mix_t: f32,
    gain: f32,
    motion: f32,
    from: &FieldColors,
    to: &FieldColors,
) -> [f32; 3] {
    let res = [size[0] as f32, size[1] as f32];
    let uv = [(x as f32 + 0.5) / res[0], (res[1] - (y as f32 + 0.5)) / res[1]];
    let p = [(uv[0] - 0.5) * (res[0] / res[1]) * 1.15, (uv[1] - 0.5) * 1.15];
    let wa = fbm([p[0] * 1.35 + time * 0.045, p[1] * 1.35 + time * 0.045]);
    let wb = fbm([p[0] * 1.35 - time * 0.037 + 9.2, p[1] * 1.35 - time * 0.037 + 9.2]);
    let warp = [wa - 0.5, wb - 0.5];
    let q = [p[0] + warp[0] * (0.85 * motion), p[1] + warp[1] * (0.85 * motion)];
    let mixed = [lerp3(from[0], to[0], mix_t), lerp3(from[1], to[1], mix_t), lerp3(from[2], to[2], mix_t), lerp3(from[3], to[3], mix_t)];
    let centers = [
        [(time * 0.093).sin() * 0.62 * motion + warp[0] * 0.35, (time * 0.071 + 1.3).cos() * 0.42 * motion + warp[1] * 0.35],
        [(time * 0.067 + 2.4).sin() * 0.66 * motion - warp[0] * 0.3, (time * 0.088 + 4.1).cos() * 0.46 * motion - warp[1] * 0.3],
        [(time * 0.119 + 4.3).sin() * 0.5 * motion + warp[0] * 0.5, (time * 0.097 + 2.6).cos() * 0.5 * motion + warp[1] * 0.5],
        [(time * 0.052 + 5.6).sin() * 0.6 * motion, (time * 0.061 + 0.7).cos() * 0.44 * motion],
    ];
    let falloff = [3.4, 3.0, 6.5, 4.2];
    let mut col = [0.014, 0.014, 0.016];
    for i in 0..4 {
        let d = [q[0] - centers[i][0], q[1] - centers[i][1]];
        let w = (-falloff[i] * (d[0] * d[0] + d[1] * d[1])).exp() * WEIGHTS[i];
        col[0] += mixed[i][0] * w;
        col[1] += mixed[i][1] * w;
        col[2] += mixed[i][2] * w;
    }
    let bright = 0.9 + 0.22 * fbm([uv[0] * 2.4 - time * 0.02, uv[1] * 2.4 - time * 0.02]);
    let centered = [uv[0] - 0.5, uv[1] - 0.5];
    let vignette = 1.0 - 0.8 * (centered[0] * centered[0] + centered[1] * centered[1]);
    [col[0] * bright * vignette * gain, col[1] * bright * vignette * gain, col[2] * bright * vignette * gain]
}
