// SPDX-License-Identifier: AGPL-3.0-or-later
//! The folder the app keeps its things in, and `window.properties`.

use std::path::PathBuf;

use blossom_store::Properties;

/// Until this app can take over from the Kotlin one it keeps to a folder of its own.
const FOLDER: &str = "blossom-preview";

pub fn data_folder() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    if let Some(folder) = set("BLOSSOM_DATA_DIR") {
        return Some(folder);
    }
    let base = if cfg!(windows) { set("APPDATA") } else { set("XDG_DATA_HOME").or_else(|| Some(set("HOME")?.join(".local/share"))) };
    Some(base?.join(FOLDER))
}

/// The folder of the Kotlin app, unless the folder in use was chosen by hand.
pub fn kotlin_folder() -> Option<PathBuf> {
    if std::env::var_os("BLOSSOM_DATA_DIR").is_some() {
        return std::env::var_os("BLOSSOM_IMPORT_DIR").map(PathBuf::from);
    }
    Some(data_folder()?.with_file_name("blossom"))
}

pub const MIN_SIZE: (i32, i32) = (960, 600);

/// Where the window was, in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SavedWindow {
    pub size: (i32, i32),
    pub at: Option<(i32, i32)>,
    pub maximized: bool,
    pub system_title_bar: bool,
}

impl SavedWindow {
    pub fn load(file: &Properties) -> Self {
        let int = |name: &str| file.get(name)?.parse::<i32>().ok();
        Self {
            size: (int("width").map_or(1280, |w| w.max(MIN_SIZE.0)), int("height").map_or(800, |h| h.max(MIN_SIZE.1))),
            at: int("x").zip(int("y")),
            maximized: file.get("maximized") == Some("true"),
            system_title_bar: file.get("systemTitleBar") == Some("true"),
        }
    }

    pub fn store(&self, file: &mut Properties) {
        file.set("width", self.size.0);
        file.set("height", self.size.1);
        if let Some((x, y)) = self.at {
            file.set("x", x);
            file.set("y", y);
        }
        file.set("maximized", self.maximized);
        file.set("systemTitleBar", self.system_title_bar);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_comes_back_where_it_was() {
        let mut file = Properties::open(&std::env::temp_dir().join("not-there/window.properties"));
        let window = SavedWindow { size: (1000, 700), at: Some((-5, 9)), maximized: true, system_title_bar: false };
        window.store(&mut file);
        assert_eq!(SavedWindow::load(&file), window);
        file.set("width", 3);
        assert_eq!(SavedWindow::load(&file).size.0, 960);
    }
}
