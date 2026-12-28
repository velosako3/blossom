// SPDX-License-Identifier: AGPL-3.0-or-later
//! `preferences.properties` and its like, in the format of `java.util.Properties` that the Kotlin app uses.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const RECENTS: &str = "search.recent";
const MOST_RECENTS: usize = 20;

/// Settings that mean the same in this app as in the Kotlin one. Others belong to one installation, like its device ID.
const TAKEN_OVER: [&str; 9] = ["ui.", "player.", "library.", "search.", "local.", "offline.", "unreleased.", "integrations.", "untitled"];

/// A file of names and values. Values this app doesn't know stay as they are.
pub struct Properties {
    path: PathBuf,
    values: BTreeMap<String, String>,
}

impl Properties {
    /// A file that isn't there is an empty one.
    pub fn open(path: &Path) -> Self {
        // The format is one byte a character; everything above is escaped.
        let text = std::fs::read(path).unwrap_or_default().iter().map(|&b| b as char).collect::<String>();
        Self { path: path.into(), values: parse(&text) }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    pub fn set(&mut self, name: &str, value: impl ToString) {
        self.values.insert(name.into(), value.to_string());
    }

    pub fn remove(&mut self, name: &str) {
        self.values.remove(name);
    }

    /// Takes the settings of the Kotlin app that aren't set here yet.
    pub fn take_over(&mut self, old: &Self) {
        for (name, value) in old.values.iter().filter(|(name, _)| TAKEN_OVER.iter().any(|start| name.starts_with(start))) {
            self.values.entry(name.clone()).or_insert_with(|| value.clone());
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub(crate) fn text(&self) -> String {
        let mut text = String::from("#blossom\n");
        for (name, value) in &self.values {
            text += &format!("{}={}\n", escape(name, true), escape(value, false));
        }
        text
    }

    /// Writes a new file and puts it in place of the old one, which is whole until then.
    pub fn save(&self) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = self.path.with_added_extension("tmp");
        std::fs::write(&new, self.text())?;
        std::fs::rename(new, &self.path)
    }

    pub fn recent_searches(&self) -> Rc<[Rc<str>]> {
        let list: Vec<String> = self.get(RECENTS).and_then(|json| serde_json::from_str(json).ok()).unwrap_or_default();
        list.into_iter().map(Rc::from).collect()
    }

    /// Puts a search first, once, whatever its case.
    pub fn add_recent_search(&mut self, query: &str) {
        let old = self.recent_searches();
        let others = old.iter().map(|q| &**q).filter(|q| q.to_lowercase() != query.to_lowercase());
        let list: Vec<&str> = [query].into_iter().chain(others).take(MOST_RECENTS).collect();
        self.set(RECENTS, serde_json::json!(list));
    }

    pub fn remove_recent_search(&mut self, query: &str) {
        let old = self.recent_searches();
        let list: Vec<&str> = old.iter().map(|q| &**q).filter(|q| *q != query).collect();
        self.set(RECENTS, serde_json::json!(list));
    }
}

fn parse(text: &str) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    let mut lines = text.split(['\n', '\r']);
    while let Some(line) = lines.next() {
        let mut line = line.trim_start_matches([' ', '\t', '\x0c']).to_owned();
        if line.is_empty() || line.starts_with(['#', '!']) {
            continue;
        }
        // An odd number of backslashes at the end joins the next line.
        while line.chars().rev().take_while(|&c| c == '\\').count() % 2 == 1 {
            line.pop();
            let Some(next) = lines.next() else { break };
            line += next.trim_start_matches([' ', '\t', '\x0c']);
        }
        let mut escaped = false;
        let end = line.find(|c: char| {
            let ends = !escaped && matches!(c, '=' | ':' | ' ' | '\t' | '\x0c');
            escaped = c == '\\' && !escaped;
            ends
        });
        let (name, rest) = line.split_at(end.unwrap_or(line.len()));
        let rest = rest.trim_start_matches([' ', '\t', '\x0c']);
        let value = rest.strip_prefix(['=', ':']).unwrap_or(rest).trim_start_matches([' ', '\t', '\x0c']);
        values.insert(unescape(name), unescape(value));
    }
    values
}

fn unescape(text: &str) -> String {
    let mut units = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        let c = match c {
            '\\' => match chars.next() {
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    units.push(u16::from_str_radix(&hex, 16).unwrap_or(0xFFFD));
                    continue;
                }
                Some('n') => '\n',
                Some('t') => '\t',
                Some('r') => '\r',
                Some('f') => '\x0c',
                Some(other) => other,
                None => break,
            },
            c => c,
        };
        units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    String::from_utf16_lossy(&units)
}

fn escape(text: &str, name: bool) -> String {
    let mut out = String::new();
    for (i, unit) in text.encode_utf16().enumerate() {
        match char::from_u32(unit as u32) {
            Some(' ') if name || i == 0 => out += "\\ ",
            Some(c @ ('\\' | '=' | ':' | '#' | '!')) => out.extend(['\\', c]),
            Some('\n') => out += "\\n",
            Some('\t') => out += "\\t",
            Some('\r') => out += "\\r",
            Some('\x0c') => out += "\\f",
            Some(c @ ' '..='~') => out.push(c),
            _ => out += &format!("\\u{unit:04X}"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_java_writes() {
        // From the documentation of java.util.Properties, and a line as its store() writes it.
        let text = "#blossom window state\n#Sat Nov 21 10:00:00 UTC 2026\n  Truth = Beauty\n Truth2:Beauty\nfruits     apple, banana, \\\n    cantaloupe\r\ncheeses\nsearch.recent=[\"\\u0442\\u0435\\u0441\\u0442 \\uD83C\\uDF38\",\"a\\=b\\:c\"]\nwith\\ space\\==x\\\\";
        let values = parse(text);
        let get = |name: &str| values[name].as_str();
        assert_eq!((get("Truth"), get("Truth2"), get("fruits"), get("cheeses")), ("Beauty", "Beauty", "apple, banana, cantaloupe", ""));
        assert_eq!(get("search.recent"), "[\"тест 🌸\",\"a=b:c\"]");
        assert_eq!(get("with space="), "x\\");
    }

    #[test]
    fn a_saved_file_reads_back_with_everything_it_had() {
        let folder = std::env::temp_dir().join(format!("blossom-properties-{}", std::process::id()));
        let path = folder.join("preferences.properties");
        let mut file = Properties::open(&path);
        file.set("other key", "  kept: ünïcode 🌸\t#!=\\");
        for query in ["One", "two", "one"] {
            file.add_recent_search(query);
        }
        file.save().unwrap();
        let mut file = Properties::open(&path);
        assert_eq!(file.get("other key"), Some("  kept: ünïcode 🌸\t#!=\\"));
        assert_eq!(*file.recent_searches(), ["one".into(), "two".into()]);
        file.remove_recent_search("one");
        assert_eq!(*file.recent_searches(), ["two".into()]);
        (0..30).for_each(|i| file.add_recent_search(&i.to_string()));
        assert_eq!(file.recent_searches().len(), 20);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
