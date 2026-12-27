// SPDX-License-Identifier: AGPL-3.0-or-later
// Ported from androidx.compose.animation.core 1.12 (Copyright The Android Open Source Project, Apache-2.0).
// Modified for blossom, 2026: rewritten in Rust, only what blossom uses.
//! Compose's animations: springs, tweens, easing curves, and values that follow a target from frame to frame.

use crate::color::{Rgba, from_oklab, oklab};

pub const FAST_MS: u32 = 150;
pub const STANDARD_MS: u32 = 280;
pub const EMPHASIZED_MS: u32 = 450;

/// The spring behind nearly everything in blossom: `blossomSpring()`.
pub const BLOSSOM_SPRING: Spec = Spec::Spring { damping: 0.8, stiffness: 380.0 };

/// How far from its target a spring may be when it is called finished.
const THRESHOLD: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spec {
    /// `damping` above 0 and at most 1.
    Spring { damping: f32, stiffness: f32 },
    Tween { ms: u32, easing: Easing },
    /// A tween that starts after a while.
    Late { wait: u32, ms: u32, easing: Easing },
    Snap,
}

impl Spec {
    /// `motionSpec`: the animation itself, or a jump under Reduce motion.
    pub fn or_snap(self, reduce_motion: bool) -> Spec {
        if reduce_motion { Spec::Snap } else { self }
    }

    /// Milliseconds until the value rests.
    fn duration(self, from: f32, to: f32, velocity: f32) -> i64 {
        match self {
            Spec::Spring { damping, stiffness } => {
                // Compose keeps the square root of the stiffness and squares it again.
                let stiffness = ((stiffness as f64).sqrt() * (stiffness as f64).sqrt()) as f32;
                spring_duration(stiffness as f64, damping as f64, (velocity / THRESHOLD) as f64, ((from - to) / THRESHOLD) as f64)
            }
            Spec::Tween { ms, .. } => ms as i64,
            Spec::Late { wait, ms, .. } => (wait + ms) as i64,
            Spec::Snap => 0,
        }
    }

    /// Value and velocity per second after `nanos`.
    fn at(self, nanos: i64, from: f32, to: f32, velocity: f32) -> (f32, f32) {
        match self {
            Spec::Spring { damping, stiffness } => spring(damping, stiffness, from, to, velocity, nanos / NANOS_PER_MS),
            Spec::Tween { ms, easing } => {
                let duration = ms as i64 * NANOS_PER_MS;
                let value = |nanos: i64| {
                    let fraction = if ms == 0 { 1.0 } else { nanos.clamp(0, duration) as f32 / duration as f32 };
                    let fraction = easing.at(fraction);
                    (1.0 - fraction) * from + fraction * to
                };
                let time = nanos.clamp(0, duration);
                let speed = if time == 0 { velocity } else { (value(time) - value(time - NANOS_PER_MS)) * 1000.0 };
                (value(nanos), speed)
            }
            Spec::Late { wait, ms, easing } => Spec::Tween { ms, easing }.at((nanos - wait as i64 * NANOS_PER_MS).max(0), from, to, velocity),
            Spec::Snap => (to, 0.0),
        }
    }
}

pub const NANOS_PER_MS: i64 = 1_000_000;

/// `SpringSimulation.updateValues`.
fn spring(damping: f32, stiffness: f32, from: f32, to: f32, velocity: f32, ms: i64) -> (f32, f32) {
    let frequency = (stiffness as f64).sqrt();
    let offset = (from - to) as f64;
    let (velocity, t) = (velocity as f64, ms as f64 / 1000.0);
    let (displacement, speed) = if damping == 1.0 {
        let (a, b) = (offset, velocity + frequency * offset);
        let decay = (-frequency * t).exp();
        ((a + b * t) * decay, (a + b * t) * decay * -frequency + b * decay)
    } else {
        let r = -damping as f64 * frequency;
        let damped = frequency * (1.0 - damping as f64 * damping as f64).sqrt();
        let (cos, sin) = (offset, 1.0 / damped * (-r * offset + velocity));
        let angle = damped * t;
        let displacement = (r * t).exp() * (cos * angle.cos() + sin * angle.sin());
        (displacement, displacement * r + (r * t).exp() * (-damped * cos * angle.sin() + damped * sin * angle.cos()))
    };
    ((displacement + to as f64) as f32, speed as f32)
}

/// `estimateAnimationDurationMillis` with a delta of 1.
fn spring_duration(stiffness: f64, damping: f64, velocity: f64, displacement: f64) -> i64 {
    if displacement == 0.0 && velocity == 0.0 {
        return 0;
    }
    let coefficient = 2.0 * damping * stiffness.sqrt();
    let partial = coefficient * coefficient - 4.0 * stiffness;
    let r = (-coefficient + partial.max(0.0).sqrt()) * 0.5;
    let v = if displacement < 0.0 { -velocity } else { velocity };
    let p = displacement.abs();
    let seconds = if damping < 1.0 {
        let imaginary = if partial < 0.0 { partial.abs().sqrt() * 0.5 } else { 0.0 };
        let c2 = (v - r * p) / imaginary;
        (1.0 / (p * p + c2 * c2).sqrt()).ln() / r
    } else {
        critically_damped_duration(r, p, v)
    };
    (seconds * 1000.0) as i64
}

/// Solves `(c1 + c2 t) e^(r t) = 1` for the last crossing with Newton's method.
fn critically_damped_duration(r: f64, c1: f64, velocity: f64) -> f64 {
    let c2 = velocity - r * c1;
    let t1 = (1.0 / c1).abs().ln() / r;
    let t2 = {
        let guess = (1.0 / c2).abs().ln();
        (0..=5).fold(guess, |t, _| guess - (t / r).abs().ln()) / r
    };
    let mut t = if !t1.is_finite() {
        t2
    } else if !t2.is_finite() {
        t1
    } else {
        t1.max(t2)
    };
    let inflection = -(r * c1 + c2) / (r * c2);
    let at_inflection = c1 * (r * inflection).exp() + c2 * inflection * (r * inflection).exp();
    let delta = if inflection.is_nan() || inflection <= 0.0 {
        -1.0
    } else if -at_inflection < 1.0 {
        if c2 < 0.0 && c1 > 0.0 {
            t = 0.0;
        }
        -1.0
    } else {
        t = -(2.0 / r) - c1 / c2;
        1.0
    };
    for _ in 0..100 {
        let last = t;
        t -= ((c1 + c2 * t) * (r * t).exp() + delta) / ((c2 * (r * t + 1.0) + c1 * r) * (r * t).exp());
        if (last - t).abs() <= 0.001 {
            break;
        }
    }
    t
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Easing {
    Linear,
    /// Control points as in CSS. The curve must stay within 0..1, which all of blossom's do.
    Cubic(f32, f32, f32, f32),
}

impl Easing {
    pub const FAST_OUT_SLOW_IN: Easing = Easing::Cubic(0.4, 0.0, 0.2, 1.0);

    pub fn at(self, fraction: f32) -> f32 {
        match self {
            Easing::Cubic(a, b, c, d) if fraction > 0.0 && fraction < 1.0 => {
                let f = fraction.max(f32::EPSILON);
                let t = cubic_root(-f, a - f, c - f, 1.0 - f);
                let (a, b2, c2) = (1.0 / 3.0 + (b - d), d - 2.0 * b, b);
                (3.0 * ((a * t + b2) * t + c2) * t).clamp(0.0, 1.0)
            }
            _ => fraction,
        }
    }
}

/// `findFirstCubicRoot`: where the curve with these four coordinates first crosses zero, NaN if it doesn't.
fn cubic_root(p0: f32, p1: f32, p2: f32, p3: f32) -> f32 {
    use std::f64::consts::TAU;
    let (p0d, p1d, p2d) = (p0 as f64, p1 as f64, p2 as f64);
    let mut a = 3.0 * (p0d - 2.0 * p1d + p2d);
    let mut b = 3.0 * (p1 - p0) as f64;
    let mut c = p0d;
    let d = -p0d + 3.0 * (p1 - p2) as f64 + p3 as f64;
    if d.abs() < 1e-7 {
        if a.abs() < 1e-7 {
            return if b.abs() < 1e-7 { f32::NAN } else { in_unit(-c / b) };
        }
        let q = (b * b - 4.0 * a * c).sqrt();
        return first([(q - b) / (2.0 * a), (-b - q) / (2.0 * a)]);
    }
    a /= d;
    b /= d;
    c /= d;
    let o3 = (3.0 * b - a * a) / 9.0;
    let q2 = (2.0 * a * a * a - 9.0 * a * b + 27.0 * c) / 54.0;
    let discriminant = q2 * q2 + o3 * o3 * o3;
    let a3 = a / 3.0;
    let cbrt = |v: f64| fast_cbrt(v as f32) as f64;
    if discriminant < 0.0 {
        let r = (-(o3 * o3 * o3)).sqrt();
        let phi = (-q2 / r).clamp(-1.0, 1.0).acos();
        let t1 = 2.0 * cbrt(r);
        first([0.0, TAU, 2.0 * TAU].map(|turn| t1 * ((phi + turn) / 3.0).cos() - a3))
    } else if discriminant == 0.0 {
        let u1 = -cbrt(q2);
        first([2.0 * u1 - a3, -u1 - a3])
    } else {
        let sd = discriminant.sqrt();
        in_unit(cbrt(-q2 + sd) - cbrt(q2 + sd) - a3)
    }
}

/// Compose's quick cube root, reproduced because the curve is solved with it.
fn fast_cbrt(x: f32) -> f32 {
    let bits = x.to_bits() as i32 as i64 & 0x1_FFFF_FFFF;
    let mut estimate = f32::from_bits((0x2A51_0554 + (bits / 3) as i32) as u32);
    for _ in 0..2 {
        estimate -= (estimate - x / (estimate * estimate)) * (1.0 / 3.0);
    }
    estimate
}

fn first<const N: usize>(roots: [f64; N]) -> f32 {
    roots.into_iter().map(in_unit).find(|r| !r.is_nan()).unwrap_or(f32::NAN)
}

/// The root if it lies in 0..1, give or take what rounding costs.
fn in_unit(root: f64) -> f32 {
    let root = root as f32;
    let clamped = root.clamp(0.0, 1.0);
    if (clamped - root).abs() > 1.05e-6 { f32::NAN } else { clamped }
}

/// Something an animation can move: up to four numbers.
pub trait Animate: Copy + PartialEq {
    fn to_vector(self) -> [f32; 4];
    fn from_vector(v: [f32; 4]) -> Self;
}

impl Animate for f32 {
    fn to_vector(self) -> [f32; 4] {
        [self, 0.0, 0.0, 0.0]
    }
    fn from_vector(v: [f32; 4]) -> Self {
        v[0]
    }
}

/// Colours move through Oklab. Compose holds such a colour in half floats and ten bits of alpha.
impl Animate for Rgba {
    fn to_vector(self) -> [f32; 4] {
        let [l, a, b] = oklab(self).map(half);
        [ten_bits(self.alpha()), l, a, b]
    }
    fn from_vector([alpha, l, a, b]: [f32; 4]) -> Self {
        from_oklab([half(l.clamp(0.0, 1.0)), half(a.clamp(-0.5, 0.5)), half(b.clamp(-0.5, 0.5))], ten_bits(alpha))
    }
}

fn ten_bits(alpha: f32) -> f32 {
    (alpha.clamp(0.0, 1.0) * 1023.0 + 0.5).floor() / 1023.0
}

/// Rounds to what a 16-bit float can hold, for values within -1..1.
fn half(v: f32) -> f32 {
    const SMALLEST_NORMAL: f32 = 6.103_515_6e-5;
    if v.abs() < SMALLEST_NORMAL {
        const STEP: f32 = 5.960_464_5e-8;
        return (v / STEP).round() * STEP;
    }
    let bits = v.to_bits();
    f32::from_bits((bits & !0x1FFF) + if bits & 0x1000 != 0 { 0x2000 } else { 0 })
}

/// A value that follows its target: `animate*AsState`. Times are nanoseconds of the frame clock.
#[derive(Clone, Copy, Debug)]
pub struct Animated<T> {
    value: T,
    target: T,
    velocity: [f32; 4],
    run: Option<Run>,
}

#[derive(Clone, Copy, Debug)]
struct Run {
    from: [f32; 4],
    to: [f32; 4],
    velocity: [f32; 4],
    spec: Spec,
    duration: i64,
    /// The first frame, or the last one of the animation this one took over from.
    started: Option<i64>,
    last_frame: Option<i64>,
}

impl<T: Animate> Animated<T> {
    pub fn new(value: T) -> Self {
        Self { value, target: value, velocity: [0.0; 4], run: None }
    }

    pub fn value(&self) -> T {
        self.value
    }

    pub fn target(&self) -> T {
        self.target
    }

    pub fn running(&self) -> bool {
        self.run.is_some()
    }

    /// Starts towards `target` with the speed the value has now. The same target again changes nothing.
    pub fn animate_to(&mut self, target: T, spec: Spec) {
        if self.target == target {
            return;
        }
        self.target = target;
        // Compose hands the speed over as a value of the animated type, so that of a colour is cut to what a colour holds.
        let velocity = T::from_vector(self.velocity).to_vector();
        let (from, to) = (self.value.to_vector(), target.to_vector());
        let duration = (0..4).map(|i| spec.duration(from[i], to[i], velocity[i])).max().unwrap_or(0) * NANOS_PER_MS;
        let started = self.run.and_then(|run| run.last_frame);
        self.run = Some(Run { from, to, velocity, spec, duration, started, last_frame: started });
    }

    /// Counts from another value, keeping the speed: `AnimationState.copy(value)`.
    pub fn count_from(&mut self, value: T) {
        (self.value, self.target) = (value, value);
    }

    /// Moves on to the frame at `now`. True while there is more to come.
    pub fn frame(&mut self, now: i64) -> bool {
        let Some(run) = &mut self.run else { return false };
        let time = now - *run.started.get_or_insert(now);
        run.last_frame = Some(now);
        if time >= run.duration {
            self.value = self.target;
            self.velocity = [0.0; 4];
            self.run = None;
            return false;
        }
        let (mut value, mut velocity) = ([0.0; 4], [0.0; 4]);
        for i in 0..4 {
            (value[i], velocity[i]) = run.spec.at(time, run.from[i], run.to[i], run.velocity[i]);
        }
        self.value = T::from_vector(value);
        self.velocity = velocity;
        true
    }
}

#[cfg(test)]
mod tests;
