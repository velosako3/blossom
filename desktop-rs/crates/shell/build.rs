// SPDX-License-Identifier: AGPL-3.0-or-later
//! Turns the app's `strings.xml` files into constants, one Rust module per feature, so both apps show the same words.

use std::fmt::Write;
use std::path::{Path, PathBuf};

const FILES: [&str; 13] = [
    "composeApp", "feature/album", "feature/artist", "feature/home", "feature/importer", "feature/library", "feature/lyrics",
    "feature/nowplaying", "feature/search", "feature/settings", "feature/stats", "feature/sync", "feature/unreleased",
];

fn main() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut code = String::new();
    for module in FILES {
        let path = repository.join(module).join("src/commonMain/composeResources/values/strings.xml");
        println!("cargo:rerun-if-changed={}", path.display());
        let xml = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        writeln!(code, "pub mod {} {{", module.trim_start_matches("feature/").replace("composeApp", "app")).expect("string");
        for (name, value) in parse(&xml) {
            writeln!(code, "    pub const {}: &str = {value:?};", name.to_uppercase()).expect("string");
        }
        code.push_str("}\n");
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(out.join("strings.rs"), code).expect("strings.rs");
}

fn parse(xml: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut plurals = xml;
    // `<item quantity="one">` of the plural `lib_songs` becomes LIB_SONGS_ONE.
    while let Some(start) = plurals.find("<plurals name=\"") {
        let (name, after) = plurals[start + "<plurals name=\"".len()..].split_once("\">").expect("a name");
        let (mut items, after) = after.split_once("</plurals>").expect("an end");
        while let Some(start) = items.find("quantity=\"") {
            let (quantity, value) = items[start + "quantity=\"".len()..].split_once("\">").expect("a quantity");
            let (value, after) = value.split_once("</item>").expect("an end");
            found.push((format!("{name}_{quantity}"), unescape(value)));
            items = after;
        }
        plurals = after;
    }
    let mut rest = xml;
    while let Some(start) = rest.find("<string name=\"") {
        rest = &rest[start + "<string name=\"".len()..];
        let (name, after) = rest.split_once("\">").expect("a name");
        let (value, after) = after.split_once("</string>").expect("an end");
        found.push((name.into(), unescape(value)));
        rest = after;
    }
    found
}

fn unescape(value: &str) -> String {
    let value = value.replace("\\n", "\n").replace("\\'", "'").replace("\\\"", "\"").replace("\\u0020", " ");
    value.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}
