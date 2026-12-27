// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/innertube/InnertubeParser.kt (GPL-3.0).
// Modified for blossom, 2026: returns blossom models; library, podcast and account parsing removed; in Rust.

use regex_lite::Regex;
use serde_json::Value;
use std::sync::LazyLock;

/// Reads through objects and lists that may not be there.
pub trait Json<'a> {
    fn o(self, key: &str) -> Option<&'a Value>;
    fn a(self, key: &str) -> &'a [Value];
    fn s(self, key: &str) -> Option<&'a str>;
    /// The text of all `runs`.
    fn runs(self) -> String;
}

impl<'a> Json<'a> for Option<&'a Value> {
    fn o(self, key: &str) -> Option<&'a Value> {
        self?.get(key).filter(|v| v.is_object())
    }

    fn a(self, key: &str) -> &'a [Value] {
        self.and_then(|v| v.get(key)).and_then(Value::as_array).map_or(&[], Vec::as_slice)
    }

    fn s(self, key: &str) -> Option<&'a str> {
        self?.get(key)?.as_str()
    }

    fn runs(self) -> String {
        self.a("runs").iter().filter_map(|r| Some(r).s("text")).collect()
    }
}

/// The first string called `key`, depth first.
pub fn find_string<'a>(root: &'a Value, key: &str) -> Option<&'a str> {
    match root {
        Value::Object(map) => map.get(key).and_then(Value::as_str).or_else(|| map.values().find_map(|v| find_string(v, key))),
        Value::Array(list) => list.iter().find_map(|v| find_string(v, key)),
        _ => None,
    }
}

/// All objects called `name` anywhere under `root`, depth first.
pub fn collect<'a>(root: &'a Value, name: &str) -> Vec<&'a Value> {
    fn walk<'a>(node: &'a Value, name: &str, out: &mut Vec<&'a Value>) {
        match node {
            Value::Object(map) => {
                out.extend(map.get(name).filter(|v| v.is_object()));
                map.values().for_each(|v| walk(v, name, out));
            }
            Value::Array(list) => list.iter().for_each(|v| walk(v, name, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(root, name, &mut out);
    out
}

/// The largest thumbnail, upgraded to 544 px where the address holds a size.
pub fn best(thumbnails: &[Value]) -> Option<String> {
    static BOTH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"=w\d+-h\d+").unwrap());
    static ONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"=s\d+").unwrap());
    let url = thumbnails.last().s("url")?;
    Some(ONE.replace_all(&BOTH.replace_all(url, "=w544-h544"), "=s544").into_owned())
}

/// Music videos have wide pictures, songs square ones.
pub fn is_not_square(thumbnails: &[Value]) -> bool {
    let side = |key| thumbnails.last().and_then(|t| t.get(key)).and_then(Value::as_f64).filter(|v| *v > 0.0);
    match (side("width"), side("height")) {
        (Some(w), Some(h)) => !(0.85..=1.15).contains(&(w / h)),
        _ => false,
    }
}

/// "3:45" or "1:02:03".
pub fn is_duration(text: &str) -> bool {
    static DURATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+(:\d{2}){1,2}$").unwrap());
    DURATION.is_match(text)
}

pub fn parse_duration_ms(text: &str) -> Option<i64> {
    if !is_duration(text) {
        return None;
    }
    text.split(':').try_fold(0i64, |acc, part| acc.checked_mul(60)?.checked_add(part.parse().ok()?))?.checked_mul(1000)
}
