//! Glass that flows from one shape to the next.

use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// For each piece that opens out of something, the key of that element. Views and compositors
    /// run on the same thread.
    static ORIGINS: RefCell<HashMap<u32, String>> = RefCell::default();
}

pub(crate) fn remember_origin(id: f32, key: &str) {
    ORIGINS.with_borrow_mut(|origins| {
        let held = origins.entry(id as u32).or_default();
        if held != key {
            key.clone_into(held);
        }
    });
}

pub(crate) fn origin(id: u32) -> Option<String> {
    ORIGINS.with_borrow(|origins| origins.get(&id).cloned())
}

/// How fast a shape follows, in turns of the spring a second, and how soon it stops swinging.
const PACE: f32 = 3.9;
const CALM: f32 = 0.84;
const STEP: f32 = 1.0 / 240.0;

/// Where a piece of glass is: its four edges and its corners, each on a spring. In pixels.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shape {
    now: [f32; 5],
    speed: [f32; 5],
    to: [f32; 5],
}

impl Shape {
    pub(crate) fn at(rect: [f32; 4], radius: f32) -> Self {
        let to = edges(rect, radius);
        Self { now: to, speed: [0.0; 5], to }
    }

    /// Flow to another place from here on.
    pub(crate) fn go(&mut self, rect: [f32; 4], radius: f32) {
        self.to = edges(rect, radius);
    }

    /// Be there already.
    pub(crate) fn jump(&mut self, rect: [f32; 4], radius: f32) {
        *self = Self::at(rect, radius);
    }

    pub(crate) fn step(&mut self, dt: f32, pixel: f32) {
        let stiffness = (std::f32::consts::TAU * PACE).powi(2);
        let drag = 2.0 * CALM * std::f32::consts::TAU * PACE;
        let mut left = dt;
        while left > 0.0 {
            let h = left.min(STEP);
            for k in 0..5 {
                self.speed[k] += ((self.to[k] - self.now[k]) * stiffness - self.speed[k] * drag) * h;
                self.now[k] += self.speed[k] * h;
            }
            left -= h;
        }
        let still = (0..5).all(|k| (self.to[k] - self.now[k]).abs() < 0.2 * pixel && self.speed[k].abs() < 4.0 * pixel);
        if still {
            self.now = self.to;
            self.speed = [0.0; 5];
        }
    }

    pub(crate) fn settled(&self) -> bool {
        self.now == self.to
    }

    pub(crate) fn rect(&self) -> [f32; 4] {
        let [x0, y0, x1, y1, _] = self.now;
        [x0, y0, (x1 - x0).max(2.0), (y1 - y0).max(2.0)]
    }

    pub(crate) fn radius(&self) -> f32 {
        self.now[4].max(0.0)
    }
}

fn edges([x, y, w, h]: [f32; 4], radius: f32) -> [f32; 5] {
    [x, y, x + w, y + h, radius.min(w / 2.0).min(h / 2.0)]
}
