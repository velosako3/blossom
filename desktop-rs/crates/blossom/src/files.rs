// SPDX-License-Identifier: AGPL-3.0-or-later
//! The folder the app keeps its things in, and `window.properties`.

use std::path::{Path, PathBuf};

use blossom_store::Properties;

use crate::log;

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

/// Where the window was and the settings, before anything is drawn. The first time they are the Kotlin app's.
pub fn open_settings(data: Option<&Path>, old: Option<&Path>) -> (Properties, SavedWindow, Properties) {
    let file = |folder: Option<&Path>, name: &str| Properties::open(&folder.unwrap_or(Path::new("")).join(name));
    let window_file = file(data, "window.properties");
    let window = match old {
        Some(_) if window_file.get("width").is_none() => SavedWindow::load(&file(old, "window.properties")),
        _ => SavedWindow::load(&window_file),
    };
    let mut preferences = file(data, "preferences.properties");
    let comes_first = |data: &Path| !data.join("blossom.db").exists();
    if let Some(data) = data.filter(|data| comes_first(data))
        && let Some(old) = old.filter(|old| old.join("blossom.db").exists())
    {
        preferences.take_over(&file(Some(old), "preferences.properties"));
        // Where the system has no keyring, the logins are in a file. The copy is as private as the file.
        let (from, to) = (old.join("secrets.properties"), data.join("secrets.properties"));
        if from.exists()
            && !to.exists()
            && let Err(e) = std::fs::create_dir_all(data).and_then(|()| std::fs::copy(from, to))
        {
            log::line(&format!("could not copy the logins of the installed blossom: {e}"));
        }
    }
    (window_file, window, preferences)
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
    fn the_first_start_goes_on_where_the_kotlin_app_was() {
        let folder = std::env::temp_dir().join(format!("blossom-settings-{}", std::process::id()));
        let (old, new) = (folder.join("old"), folder.join("new"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        let write = |folder: &Path, name: &str, text: &str| std::fs::write(folder.join(name), text).unwrap();
        write(&old, "preferences.properties", "ui.onboarded=true\ndevice.id=other\n");
        write(&old, "window.properties", "width=1100\nheight=720\n");
        let open = || open_settings(Some(&new), Some(&old));
        // Without its library the old folder is no installed app.
        assert_eq!(open().2.get("ui.onboarded"), None);
        write(&old, "blossom.db", "");
        write(&old, "secrets.properties", "a=b\n");
        let (_, window, preferences) = open();
        assert_eq!((window.size, preferences.get("ui.onboarded"), preferences.get("device.id")), ((1100, 720), Some("true"), None));
        assert_eq!(std::fs::read_to_string(new.join("secrets.properties")).unwrap(), "a=b\n");
        write(&new, "blossom.db", "");
        write(&new, "window.properties", "width=1000\nheight=700\n");
        let (_, window, preferences) = open();
        assert_eq!((window.size, preferences.get("ui.onboarded")), ((1000, 700), None));
        std::fs::remove_dir_all(&folder).unwrap();
    }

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
