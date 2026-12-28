// SPDX-License-Identifier: AGPL-3.0-or-later
//! `DesktopSecureStore.kt`: logins and keys, in the system's keyring or, where there is none, in a file only the user
//! can read. The entries are those of the Kotlin app, so a login there is one here.

use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Mutex;

use crate::Properties;
use crate::keyring;

const SERVICE: &str = "blossom";

/// Why the keyring didn't do it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// There is no such entry, or this one can't be kept; the keyring works.
    Entry,
    /// There is no keyring.
    Gone,
}

pub(crate) trait Keyring: Send {
    fn get(&self, service: &str, account: &str) -> Result<String, Refusal>;
    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), Refusal>;
    fn remove(&self, service: &str, account: &str) -> Result<(), Refusal>;
}

/// Asking can take as long as the user takes to unlock the keyring: never from the thread that draws.
pub struct Secrets {
    file: PathBuf,
    keyring: Mutex<Option<Box<dyn Keyring>>>,
}

impl Secrets {
    pub fn new(file: PathBuf) -> Self {
        Self::with(file, keyring::open())
    }

    /// Only the file, for tests.
    pub fn in_file(file: PathBuf) -> Self {
        Self::with(file, None)
    }

    fn with(file: PathBuf, keyring: Option<Box<dyn Keyring>>) -> Self {
        Self { file, keyring: Mutex::new(keyring) }
    }

    fn ask<T>(&self, question: impl FnOnce(&dyn Keyring) -> Result<T, Refusal>) -> Option<T> {
        let mut keyring = self.keyring.lock().unwrap();
        match question(keyring.as_deref()?) {
            Ok(answer) => Some(answer),
            Err(Refusal::Entry) => None,
            Err(Refusal::Gone) => {
                *keyring = None;
                None
            }
        }
    }

    pub fn get(&self, name: &str) -> Option<String> {
        self.ask(|keyring| keyring.get(SERVICE, name)).or_else(|| Properties::open(&self.file).get(name).map(str::to_owned))
    }

    pub fn put(&self, name: &str, value: &str) -> io::Result<()> {
        if self.ask(|keyring| keyring.set(SERVICE, name, value)).is_some() {
            return self.change_file(|file| file.remove(name));
        }
        self.change_file(|file| file.set(name, value))
    }

    pub fn remove(&self, name: &str) -> io::Result<()> {
        self.ask(|keyring| keyring.remove(SERVICE, name));
        self.change_file(|file| file.remove(name))
    }

    fn change_file(&self, change: impl FnOnce(&mut Properties)) -> io::Result<()> {
        // The lock keeps two changes from overwriting each other.
        let _one_at_a_time = self.keyring.lock().unwrap();
        let mut file = Properties::open(&self.file);
        change(&mut file);
        if file.is_empty() && !self.file.exists() {
            return Ok(());
        }
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = self.file.with_added_extension("tmp");
        let _ = std::fs::remove_file(&new);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&new)?.write_all(file.text().as_bytes())?;
        std::fs::rename(new, &self.file)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use super::*;

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder(name: &str) -> Folder {
        Folder(std::env::temp_dir().join(format!("blossom-secrets-{name}-{}", std::process::id())))
    }

    #[test]
    fn without_a_keyring_a_private_file_does() {
        let folder = folder("file");
        let file = folder.0.join("secrets.properties");
        let store = Secrets::in_file(file.clone());
        assert_eq!(store.get("token"), None);
        store.remove("token").unwrap();
        assert!(!file.exists(), "nothing to keep");
        store.put("token", "s3cret=ü").unwrap();
        assert_eq!(store.get("token").as_deref(), Some("s3cret=ü"));
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&file.metadata().unwrap().permissions()) & 0o777, 0o600);
        store.remove("token").unwrap();
        assert_eq!(store.get("token"), None);
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<(HashMap<String, String>, bool)>>);

    impl Keyring for Fake {
        fn get(&self, _: &str, account: &str) -> Result<String, Refusal> {
            let state = self.0.lock().unwrap();
            if state.1 { Err(Refusal::Gone) } else { state.0.get(account).cloned().ok_or(Refusal::Entry) }
        }

        fn set(&self, _: &str, account: &str, value: &str) -> Result<(), Refusal> {
            if value.len() > 100 {
                return Err(Refusal::Entry);
            }
            self.0.lock().unwrap().0.insert(account.into(), value.into());
            Ok(())
        }

        fn remove(&self, _: &str, account: &str) -> Result<(), Refusal> {
            self.0.lock().unwrap().0.remove(account).map(drop).ok_or(Refusal::Entry)
        }
    }

    #[test]
    fn the_keyring_comes_first_and_the_file_takes_what_it_refuses() {
        let folder = folder("keyring");
        let (file, keyring) = (folder.0.join("secrets.properties"), Fake::default());
        let store = Secrets::with(file.clone(), Some(Box::new(keyring.clone())));
        let long = "x".repeat(200);
        store.put("a", &long).unwrap();
        assert_eq!((store.get("a"), Properties::open(&file).get("a").map(str::len)), (Some(long), Some(200)));
        store.put("a", "short").unwrap();
        assert_eq!((store.get("a").as_deref(), Properties::open(&file).get("a")), (Some("short"), None));
        keyring.0.lock().unwrap().1 = true;
        assert_eq!(store.get("a"), None);
        store.put("a", "now in the file").unwrap();
        assert_eq!(store.get("a").as_deref(), Some("now in the file"));
    }
}
