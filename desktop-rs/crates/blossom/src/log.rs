// SPDX-License-Identifier: AGPL-3.0-or-later
//! What went wrong since the app was started, in `blossom.log` in the data folder: a Windows program has no console.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

use blossom_window::process;

static FILE: OnceLock<File> = OnceLock::new();

/// Starts a new file, and has a crash written to it as well.
pub fn open(folder: &Path) {
    let file = std::fs::create_dir_all(folder).and_then(|()| File::create(folder.join("blossom.log")));
    match file {
        Ok(file) => _ = FILE.set(file),
        Err(e) => eprintln!("no log file: {e}"),
    }
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        line(&info.to_string());
        print(info);
    }));
}

pub fn line(text: &str) {
    eprintln!("{text}");
    if let Some(mut file) = FILE.get() {
        let _ = writeln!(file, "{:9.3} {text}", process::age().unwrap_or_default().as_secs_f64());
    }
}
