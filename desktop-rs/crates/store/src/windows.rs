// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Credential Manager, with entries as java-keyring writes them: a generic credential named `service|account`
//! whose secret is UTF-16.

use windows_sys::Win32::Foundation::{ERROR_NO_SUCH_LOGON_SESSION, GetLastError};
use windows_sys::Win32::Security::Credentials::{CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW};

use crate::secrets::{Keyring, Refusal};

struct CredentialManager;

pub fn open() -> Option<Box<dyn Keyring>> {
    Some(Box::new(CredentialManager))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn name(service: &str, account: &str) -> Vec<u16> {
    wide(&format!("{service}|{account}"))
}

fn refusal() -> Refusal {
    // SAFETY: reads a number of this thread.
    if unsafe { GetLastError() } == ERROR_NO_SUCH_LOGON_SESSION { Refusal::Gone } else { Refusal::Entry }
}

impl Keyring for CredentialManager {
    fn get(&self, service: &str, account: &str) -> Result<String, Refusal> {
        let name = name(service, account);
        let mut found = std::ptr::null_mut();
        // SAFETY: `name` ends in a zero, and `found` is written only on success.
        if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
            return Err(refusal());
        }
        // SAFETY: `found` is one credential whose blob is as long as it says, until CredFree.
        let bytes = unsafe {
            let CREDENTIALW { CredentialBlob: blob, CredentialBlobSize: size, .. } = *found;
            let bytes = if blob.is_null() { Vec::new() } else { std::slice::from_raw_parts(blob, size as usize).to_vec() };
            CredFree(found.cast());
            bytes
        };
        let units: Vec<u16> = bytes.as_chunks().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        String::from_utf16(&units).map_err(|_| Refusal::Entry)
    }

    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), Refusal> {
        let (mut name, mut user) = (name(service, account), wide(account));
        let mut secret: Vec<u8> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
        // SAFETY: a credential of zeros is one without anything.
        let mut credential: CREDENTIALW = unsafe { std::mem::zeroed() };
        credential.Type = CRED_TYPE_GENERIC;
        credential.TargetName = name.as_mut_ptr();
        credential.UserName = user.as_mut_ptr();
        credential.CredentialBlob = secret.as_mut_ptr();
        credential.CredentialBlobSize = secret.len() as u32;
        credential.Persist = CRED_PERSIST_LOCAL_MACHINE;
        // SAFETY: everything it points to outlives the call.
        if unsafe { CredWriteW(&credential, 0) } == 0 { Err(refusal()) } else { Ok(()) }
    }

    fn remove(&self, service: &str, account: &str) -> Result<(), Refusal> {
        let name = name(service, account);
        // SAFETY: `name` ends in a zero.
        if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 { Err(refusal()) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_kept_read_and_removed() {
        let (store, account) = (CredentialManager, format!("test.{}", std::process::id()));
        assert_eq!(store.get("blossom-test", &account), Err(Refusal::Entry));
        store.set("blossom-test", &account, "s3cret ü 🌸").unwrap();
        assert_eq!(store.get("blossom-test", &account).as_deref(), Ok("s3cret ü 🌸"));
        assert_eq!(store.set("blossom-test", &account, &"x".repeat(5_000)), Err(Refusal::Entry), "2,560 bytes are the limit");
        store.remove("blossom-test", &account).unwrap();
        assert_eq!(store.get("blossom-test", &account), Err(Refusal::Entry));
    }
}
