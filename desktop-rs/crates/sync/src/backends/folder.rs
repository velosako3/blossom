// SPDX-License-Identifier: AGPL-3.0-or-later
//! `LocalFolderBackend`: any folder that something like Syncthing keeps in step. Every file is written next to its place
//! and then moved there, so that nobody sees half of one.

use std::fs;
use std::path::{Path, PathBuf};

use super::Backend;
use crate::{Error, Result, other};

const UNFINISHED: &str = ".blossom-tmp-";

pub struct Folder {
    root: PathBuf,
}

impl Folder {
    pub fn new(root: &str) -> Self {
        Self { root: root.into() }
    }

    fn walk(&self, folder: &Path, prefix: &str, files: &mut Vec<String>) -> std::io::Result<()> {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                self.walk(&path, prefix, files)?;
            } else if !entry.file_name().to_string_lossy().starts_with(UNFINISHED)
                && let Ok(inside) = path.strip_prefix(&self.root)
            {
                let inside = inside.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
                if inside.starts_with(prefix) {
                    files.push(inside);
                }
            }
        }
        Ok(())
    }
}

impl Backend for Folder {
    fn list(&self, prefix: &str) -> Result<Vec<String>> {
        let start = self.root.join(prefix);
        let start = if start.is_dir() { &start } else { start.parent().unwrap_or(&self.root) };
        let mut files = Vec::new();
        if start.is_dir() {
            self.walk(start, prefix, &mut files)?;
        }
        Ok(files)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>> {
        fs::read(self.root.join(path)).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { Error::Missing(path.into()) } else { other(e) })
    }

    fn write(&self, path: &str, bytes: &[u8]) -> Result<()> {
        let target = self.root.join(path);
        let (folder, name) = (target.parent().unwrap_or(&self.root), target.file_name().unwrap_or_default().to_string_lossy());
        fs::create_dir_all(folder)?;
        let unfinished = folder.join(format!("{UNFINISHED}{}-{name}", blossom_library::new_id()));
        let written = fs::write(&unfinished, bytes).and_then(|()| fs::rename(&unfinished, &target));
        if written.is_err() {
            _ = fs::remove_file(&unfinished);
        }
        Ok(written?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_listed_below_a_folder_and_replaced_whole() {
        let folder = crate::testing::Folder::new();
        let shared = Folder::new(folder.0.to_str().unwrap());
        assert!(shared.list("blossom/v1/devices").unwrap().is_empty());
        for (path, text) in [("blossom/v1/devices/A/manifest.json", "{}"), ("blossom/v1/devices/A/ops-0.jsonl", "x\n"), ("blossom/v1/devices/A/ops-0.jsonl", "x\ny\n"), ("notes/a.txt", "n")] {
            shared.write(path, text.as_bytes()).unwrap();
        }
        fs::write(folder.0.join("blossom/v1/devices/A/.blossom-tmp-1-ops-0.jsonl"), "half").unwrap();
        let mut files = shared.list("blossom/v1/devices").unwrap();
        files.sort();
        assert_eq!(files, ["blossom/v1/devices/A/manifest.json", "blossom/v1/devices/A/ops-0.jsonl"]);
        assert_eq!(shared.read(&files[1]).unwrap(), b"x\ny\n");
        assert_eq!(shared.read("blossom/v1/devices/B/manifest.json"), Err(Error::Missing("blossom/v1/devices/B/manifest.json".into())));
        // No folder fits where a file is.
        assert!(Folder::new(folder.0.join("notes/a.txt").to_str().unwrap()).write("a/b", b"").is_err());
    }
}
