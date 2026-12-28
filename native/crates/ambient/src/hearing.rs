//! Hears where a listener would nod along.
//!
//! A small network that was taught with some nine hundred songs. It takes in the spectrum step by step and
//! says for each step how likely a beat falls there, one that a head nods on, and one that a bar starts with. It knows a snare on two and four from a beat, and fast hats
//! from a fast song, which no rule about loud moments does. What it says still wavers: the steady
//! time is kept in [`crate::beat`].

/// One step of the network, in milliseconds.
pub(crate) const STEP_MS: f64 = 20.0;
/// It says this much later that there was one, so that it has heard the start of the sound.
pub(crate) const LATE_MS: f64 = 60.0;

pub(crate) const BANDS: usize = 48;
const SEEN: usize = 2 * BANDS;
const INNER: usize = 48;
const HELD: usize = 96;
const LAYERS: usize = 2;
pub(crate) const SAID: usize = 3;
/// How fast the loudest of late is forgotten, in dB a step. Everything is judged from there, so volume does
/// not matter.
const FORGET_DB: f32 = 0.024;
const QUIETEST_DB: f32 = -78.0;

/// For each table its scale, and then its numbers as 16 bits.
static WEIGHTS: &[u8] = include_bytes!("hearing.bin");

#[derive(Debug)]
struct Table {
    rows: Vec<f32>,
    wide: usize,
}

impl Table {
    fn read(from: &mut &[u8], high: usize, wide: usize) -> Self {
        let (scale, rest) = from.split_at(4);
        let (numbers, rest) = rest.split_at(high * wide * 2);
        *from = rest;
        let scale = f32::from_le_bytes([scale[0], scale[1], scale[2], scale[3]]);
        let rows = numbers.as_chunks::<2>().0.iter().map(|two| f32::from(i16::from_le_bytes(*two)) * scale).collect();
        Self { rows, wide }
    }

    /// Add what this makes of `by` to `to`.
    fn add(&self, by: &[f32], to: &mut [f32]) {
        for (row, to) in self.rows.chunks_exact(self.wide).zip(to) {
            // In lanes, which the compiler can do at once.
            let mut sums = [0.0_f32; 8];
            for (a, b) in row.as_chunks::<8>().0.iter().zip(by.as_chunks::<8>().0) {
                for lane in 0..8 {
                    sums[lane] += a[lane] * b[lane];
                }
            }
            *to += sums.iter().sum::<f32>();
        }
    }
}

/// A gated recurrent layer.
#[derive(Debug)]
struct Layer {
    seen: Table,
    held: Table,
    seen_bias: Table,
    held_bias: Table,
}

#[derive(Debug)]
struct Net {
    inner: Table,
    inner_bias: Table,
    layers: [Layer; LAYERS],
    out: Table,
    out_bias: Table,
}

impl Net {
    fn read() -> Self {
        let from = &mut &*WEIGHTS;
        let inner = Table::read(from, INNER, SEEN);
        let inner_bias = Table::read(from, INNER, 1);
        let layers = std::array::from_fn(|layer| Layer {
            seen: Table::read(from, 3 * HELD, if layer == 0 { INNER } else { HELD }),
            held: Table::read(from, 3 * HELD, HELD),
            seen_bias: Table::read(from, 3 * HELD, 1),
            held_bias: Table::read(from, 3 * HELD, 1),
        });
        Self { inner, inner_bias, layers, out: Table::read(from, SAID, HELD), out_bias: Table::read(from, SAID, 1) }
    }
}

fn squash(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

#[derive(Debug)]
pub(crate) struct Hearing {
    net: &'static Net,
    held: [[f32; HELD]; LAYERS],
    before: Option<[f32; BANDS]>,
    loudest: f32,
}

impl Default for Hearing {
    fn default() -> Self {
        static NET: std::sync::LazyLock<Net> = std::sync::LazyLock::new(Net::read);
        Self { net: &NET, held: [[0.0; HELD]; LAYERS], before: None, loudest: QUIETEST_DB }
    }
}

impl Hearing {
    /// Take in the bands of the next step, in dB, and say how likely a nod, a beat and the start of a bar
    /// fell [`LATE_MS`] before it, as the logarithm of the odds.
    pub(crate) fn hear(&mut self, bands: &[f32; BANDS]) -> [f32; SAID] {
        let loud = bands.iter().copied().fold(-100.0, f32::max);
        self.loudest = loud.max(self.loudest - FORGET_DB).max(QUIETEST_DB);
        let now = bands.map(|band| ((band - self.loudest) / 20.0 + 1.5).clamp(-1.5, 1.5));
        let before = self.before.replace(now).unwrap_or(now);
        let mut seen = [0.0; SEEN];
        for band in 0..BANDS {
            seen[band] = now[band];
            seen[BANDS + band] = (4.0 * (now[band] - before[band])).clamp(-3.0, 3.0);
        }
        let mut inner = [0.0; INNER];
        inner.copy_from_slice(&self.net.inner_bias.rows);
        self.net.inner.add(&seen, &mut inner);
        let inner = inner.map(f32::tanh);
        self.held[0] = step(&self.net.layers[0], &inner, &self.held[0]);
        for layer in 1..LAYERS {
            self.held[layer] = step(&self.net.layers[layer], &self.held[layer - 1], &self.held[layer]);
        }
        let mut out = [0.0; SAID];
        out.copy_from_slice(&self.net.out_bias.rows);
        self.net.out.add(&self.held[LAYERS - 1], &mut out);
        out
    }
}

fn step(layer: &Layer, seen: &[f32], held: &[f32; HELD]) -> [f32; HELD] {
    let (mut new, mut old) = ([0.0; 3 * HELD], [0.0; 3 * HELD]);
    new.copy_from_slice(&layer.seen_bias.rows);
    old.copy_from_slice(&layer.held_bias.rows);
    layer.seen.add(seen, &mut new);
    layer.held.add(held, &mut old);
    std::array::from_fn(|i| {
        let reset = squash(new[i] + old[i]);
        let keep = squash(new[HELD + i] + old[HELD + i]);
        let fresh = (new[2 * HELD + i] + reset * old[2 * HELD + i]).tanh();
        (1.0 - keep) * fresh + keep * held[i]
    })
}
