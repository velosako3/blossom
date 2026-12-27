// SPDX-License-Identifier: AGPL-3.0-or-later
//! `FractionalIndex`: order keys for playlist entries, base-62 strings compared byte by byte. A key never ends in the
//! smallest digit, so there is always room between two keys. Every device must make the same choices as the Kotlin apps.

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const BASE: usize = 62;

fn digit(c: u8) -> usize {
    DIGITS.iter().position(|&d| d == c).unwrap_or(0)
}

fn character(digit: usize) -> char {
    DIGITS[digit] as char
}

/// A key between two others, where nothing and "" mean there is none on that side. The first must sort before the second.
pub fn between(before: Option<&str>, after: Option<&str>) -> String {
    match (before.filter(|k| !k.is_empty()), after.filter(|k| !k.is_empty())) {
        (None, None) => character(BASE / 2).into(),
        (None, Some(after)) => prepend(after),
        (Some(before), None) => append(before),
        (Some(before), Some(after)) => {
            debug_assert!(before < after, "keys out of order: {before} !< {after}");
            midpoint(before, after)
        }
    }
}

/// `n` ascending keys, spread evenly so that adding many at once keeps them short.
pub fn n_between(before: Option<&str>, after: Option<&str>, n: usize) -> Vec<String> {
    if n == 0 {
        return Vec::new();
    }
    if after.is_none() {
        let mut keys: Vec<String> = Vec::with_capacity(n);
        for _ in 0..n {
            keys.push(between(keys.last().map(String::as_str).or(before), None));
        }
        return keys;
    }
    let middle = between(before, after);
    let left = (n - 1) / 2;
    let mut keys = n_between(before, Some(&middle), left);
    let right = n_between(Some(&middle), after, n - 1 - left);
    keys.push(middle);
    keys.extend(right);
    keys
}

/// The smallest step after `a`.
fn append(a: &str) -> String {
    let first = digit(a.as_bytes()[0]);
    if first < BASE - 1 {
        return character(first + 1).into();
    }
    let rest = if a.len() > 1 { append(&a[1..]) } else { character(BASE / 2).into() };
    a[..1].to_owned() + &rest
}

/// The smallest step before `b`.
fn prepend(b: &str) -> String {
    let first = digit(b.as_bytes()[0]);
    match first {
        // The first digit alone sorts before the rest and doesn't end in the smallest one.
        1.. if b.len() > 1 => b[..1].into(),
        2.. => character(first - 1).into(),
        1 => format!("{}{}", character(0), character(BASE / 2)),
        _ => format!("{}{}", character(0), if b.len() > 1 { prepend(&b[1..]) } else { character(BASE / 2).into() }),
    }
}

fn midpoint(a: &str, b: &str) -> String {
    let same = b.bytes().enumerate().take_while(|(i, c)| a.as_bytes().get(*i).unwrap_or(&b'0') == c).count();
    b[..same].to_owned() + &middle_of_tails(a.get(same..).unwrap_or(""), Some(&b[same..]))
}

/// Both differ in their first digit, where "" counts as all zeros and nothing as above all.
fn middle_of_tails(a: &str, b: Option<&str>) -> String {
    let low = a.bytes().next().map_or(0, digit);
    let high = b.and_then(|b| b.bytes().next()).map_or(BASE, digit);
    if high - low > 1 {
        return character((low + high) / 2).into();
    }
    match b {
        Some(b) if b.len() > 1 => b[..1].into(),
        _ => format!("{}{}", character(low), middle_of_tails(a.get(1..).unwrap_or(""), None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Dice;

    #[test]
    fn random_pairs_stay_between() {
        let mut dice = Dice(7);
        let mut keys = vec![between(None, None)];
        for _ in 0..300 {
            let i = dice.below(keys.len() + 1);
            keys.insert(i, between(i.checked_sub(1).map(|i| keys[i].as_str()), keys.get(i).map(String::as_str)));
        }
        for _ in 0..1000 {
            let i = dice.below(keys.len() - 1);
            let middle = between(Some(&keys[i]), Some(&keys[i + 1]));
            assert!(keys[i] < middle && middle < keys[i + 1], "{} {middle} {}", keys[i], keys[i + 1]);
        }
    }

    #[test]
    fn keys_at_the_ends_stay_short() {
        let mut keys = vec![between(None, None)];
        for _ in 0..500 {
            keys.insert(0, between(None, Some(&keys[0])));
        }
        assert!(keys.is_sorted() && keys.iter().all(|k| k.len() < 100));
        let after = n_between(None, None, 500);
        assert!(after.is_sorted_by(|a, b| a < b) && after[499].len() < 20);
    }

    #[test]
    fn many_at_once_are_in_order_and_short() {
        let keys = n_between(Some("A"), Some("B"), 5000);
        assert_eq!(keys.len(), 5000);
        assert!(keys.is_sorted_by(|a, b| a < b) && "A" < keys[0].as_str() && keys[4999].as_str() < "B");
        assert!(keys.iter().all(|k| k.len() < 20));
    }

    #[test]
    fn the_choices_are_kotlins() {
        // Worked out by hand from FractionalIndex.kt.
        let cases = [(None, None, "V"), (Some("V"), None, "W"), (Some("z"), None, "zV"), (None, Some("1"), "0V"), (None, Some("V5"), "V"), (None, Some("V"), "U")];
        for (before, after, key) in cases {
            assert_eq!(between(before, after), key);
        }
        assert_eq!((between(Some("A"), Some("B")), between(Some("A"), Some("BV")), between(Some("AV"), Some("AX"))), ("AV".into(), "B".into(), "AW".into()));
    }
}
