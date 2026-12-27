// SPDX-License-Identifier: AGPL-3.0-or-later
//! Against values Compose produced: `DesktopRsReferenceTest.motion` wrote `tests/data/motion.txt`.

use super::*;

const RECORDED: &str = include_str!("../../tests/data/motion.txt");

fn float(bits: &str) -> f32 {
    f32::from_bits(u32::from_str_radix(bits, 16).unwrap())
}

fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance * b.abs().max(1.0)
}

fn lines(kind: &str) -> Vec<Vec<&'static str>> {
    let lines: Vec<Vec<_>> = RECORDED.lines().map(|l| l.split(' ').collect::<Vec<_>>()).filter(|l| l[0] == kind).map(|l| l[1..].to_vec()).collect();
    assert!(!lines.is_empty());
    lines
}

#[test]
fn springs() {
    const TIMES: [i64; 10] = [0, 1, 16, 33, 50, 100, 150, 280, 450, 900];
    for line in lines("spring") {
        let [damping, stiffness, from, to, velocity] = [0, 1, 2, 3, 4].map(|i| float(line[i]));
        let spec = Spec::Spring { damping, stiffness };
        assert_eq!(spec.duration(from, to, velocity), line[5].parse::<i64>().unwrap(), "duration of {line:?}");
        for (ms, expected) in TIMES.into_iter().zip(&line[6..]) {
            let (value, speed) = expected.split_once(':').unwrap();
            let got = spec.at(ms * NANOS_PER_MS, from, to, velocity);
            assert!(close(got.0, float(value), 1e-6) && close(got.1, float(speed), 1e-5), "{spec:?} {from} to {to} at {ms} ms: {got:?}, not {} {}", float(value), float(speed));
        }
    }
}

#[test]
fn easing_curves() {
    for line in lines("cubic") {
        let [a, b, c, d] = [0, 1, 2, 3].map(|i| float(line[i]));
        for (i, expected) in line[4..].iter().enumerate() {
            let got = Easing::Cubic(a, b, c, d).at(i as f32 / 100.0);
            assert!(close(got, float(expected), 2e-7), "{a} {b} {c} {d} at {i} %: {got}, not {}", float(expected));
        }
    }
}

/// Replays a recorded animation; `check` compares a value with its recorded text.
fn follow<T: Animate + std::fmt::Debug>(line: &[&str], spec: Spec, read: impl Fn(&str) -> T, check: impl Fn(T, &str) -> bool) {
    let targets: Vec<T> = line[0].split(',').map(&read).collect();
    let turns: Vec<usize> = line[1].split(',').map(|i| i.parse().unwrap()).collect();
    let mut animated = Animated::new(targets[0]);
    for (frame, recorded) in line[2..].iter().enumerate() {
        let (ms, expected) = recorded.split_once(':').unwrap();
        animated.frame(ms.parse::<i64>().unwrap() * NANOS_PER_MS);
        assert!(check(animated.value(), expected), "{spec:?} at {ms} ms: {:?}, not {:?}", animated.value(), read(expected));
        // Compose moves its animations first and only then sees the new target.
        if let Some(turn) = turns.iter().position(|t| *t == frame) {
            animated.animate_to(targets[(turn + 1) % targets.len()], spec);
        }
    }
    assert!(!animated.running());
}

#[test]
fn followed_values() {
    for line in lines("follow-spring") {
        follow(&line, BLOSSOM_SPRING, float, |v, e| close(v, float(e), 1e-6));
    }
    for line in lines("follow-tween") {
        follow(&line, Spec::Tween { ms: STANDARD_MS, easing: Easing::FAST_OUT_SLOW_IN }, float, |v, e| close(v, float(e), 1e-6));
    }
}

#[test]
fn followed_colors() {
    let read = |bits: &str| Rgba::argb(u32::from_str_radix(bits, 16).unwrap());
    for line in lines("follow-color") {
        follow(&line, BLOSSOM_SPRING, read, |v, e| v == read(e));
    }
}

#[test]
fn reduce_motion_jumps() {
    let mut fill = Animated::new(Rgba::BLACK);
    fill.animate_to(Rgba::WHITE, BLOSSOM_SPRING.or_snap(true));
    assert!(!fill.frame(5));
    assert_eq!(fill.value(), Rgba::WHITE);
}
