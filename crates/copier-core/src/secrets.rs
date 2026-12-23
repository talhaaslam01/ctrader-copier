//! Where the sign-in token and the Open API credentials are kept.
//!
//! On Windows they go into the Windows Credential Manager (encrypted for the
//! user's Windows account). Owner-only files in the data directory are used
//! everywhere else, and also on Windows when the data directory is not the
//! normal per-user one: portable mode promises that everything stays in its
//! `data` folder, so it can move to another computer.
//!
//! A file, when there is one, is always newer than the stored secret: it was
//! left by an older version, or written because the Credential Manager
//! failed. It is moved into the Credential Manager the next time it is read.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;

use crate::error::Result;

/// An OS store for small secrets.
pub trait Vault: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<String>>;
    fn set(&self, name: &str, value: &str) -> Result<()>;
    fn delete(&self, name: &str) -> Result<()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SecretStorage {
    /// Windows Credential Manager.
    Keychain,
    /// Owner-only files in the data directory.
    Files,
}

/// Where the secrets of `data_dir` are kept.
pub fn storage_for(data_dir: &Path) -> SecretStorage {
    if vault_for(data_dir).is_some() { SecretStorage::Keychain } else { SecretStorage::Files }
}

#[cfg(windows)]
fn vault_for(data_dir: &Path) -> Option<Arc<dyn Vault>> {
    (crate::config::user_data_dir().as_deref() == Some(data_dir)).then(|| Arc::new(windows::CredentialManager) as Arc<dyn Vault>)
}

#[cfg(not(windows))]
fn vault_for(_data_dir: &Path) -> Option<Arc<dyn Vault>> {
    None
}

/// One secret (a JSON document), in the vault or in a file.
#[derive(Clone)]
pub struct Secret {
    name: String,
    file: PathBuf,
    vault: Option<Arc<dyn Vault>>,
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secret").field("name", &self.name).field("in_vault", &self.vault.is_some()).finish_non_exhaustive()
    }
}

impl Secret {
    /// The secret `file_name` of `data_dir`, stored where [`storage_for`] says.
    pub fn new(data_dir: &Path, file_name: &str) -> Self {
        Self::with_vault(data_dir, file_name, vault_for(data_dir))
    }

    fn with_vault(data_dir: &Path, file_name: &str, vault: Option<Arc<dyn Vault>>) -> Self {
        Self { name: file_name.trim_end_matches(".json").to_owned(), file: data_dir.join(file_name), vault }
    }

    /// Where the secret is, for messages.
    pub fn location(&self) -> String {
        if self.vault.is_some() { "Windows Credential Manager".into() } else { self.file.display().to_string() }
    }

    pub fn load(&self) -> Result<Option<String>> {
        let file = self.read_file()?;
        let Some(vault) = &self.vault else { return Ok(file) };
        let Some(text) = file else { return vault.get(&self.name) };
        // Delete the file only once the vault is known to hold the same value.
        match vault.set(&self.name, &text).and_then(|()| vault.get(&self.name)) {
            Ok(Some(stored)) if stored == text => self.remove_file()?,
            Ok(_) => tracing::warn!("{} was not stored correctly in the Credential Manager; keeping the file", self.name),
            Err(e) => tracing::warn!("could not move {} to the Credential Manager: {e}", self.name),
        }
        Ok(Some(text))
    }

    /// Stores the secret. If the vault fails it is written to the file
    /// instead: losing a renewed token would sign the user out.
    pub fn save(&self, text: &str) -> Result<()> {
        if let Some(vault) = &self.vault {
            match vault.set(&self.name, text) {
                Ok(()) => return self.remove_file(),
                Err(e) => tracing::warn!("could not store {} in the Credential Manager ({e}); saving it to a file", self.name),
            }
        }
        crate::config::write_private_file(&self.file, text.as_bytes())
    }

    pub fn clear(&self) -> Result<()> {
        self.remove_file()?;
        self.vault.as_ref().map_or(Ok(()), |v| v.delete(&self.name))
    }

    fn read_file(&self) -> Result<Option<String>> {
        match std::fs::read_to_string(&self.file) {
            Ok(s) => Ok(Some(s)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn remove_file(&self) -> Result<()> {
        match std::fs::remove_file(&self.file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::Vault;
    use crate::error::{Error, Result};

    /// Service name shown in the Credential Manager.
    const SERVICE: &str = "cTrader Copier";

    /// Generic credentials in the Windows Credential Manager.
    pub struct CredentialManager;

    fn entry(name: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, name).map_err(failed)
    }

    fn failed(e: keyring::Error) -> Error {
        Error::Config(format!("Windows Credential Manager: {e}"))
    }

    impl Vault for CredentialManager {
        fn get(&self, name: &str) -> Result<Option<String>> {
            // Stored as bytes: Windows limits a credential to 2560 bytes, and
            // passwords would take two bytes per character.
            match entry(name)?.get_secret() {
                Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|_| Error::Config(format!("the stored {name} is not readable text"))),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(failed(e)),
            }
        }

        fn set(&self, name: &str, value: &str) -> Result<()> {
            entry(name)?.set_secret(value.as_bytes()).map_err(failed)
        }

        fn delete(&self, name: &str) -> Result<()> {
            match entry(name)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(failed(e)),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn credential_manager_roundtrip() {
            let name = format!("test-{}", std::process::id());
            let vault = CredentialManager;
            assert_eq!(vault.get(&name).unwrap(), None);
            // Longer than any real token; non-ASCII survives.
            let value = format!("{}é", "x".repeat(2000));
            vault.set(&name, &value).unwrap();
            assert_eq!(vault.get(&name).unwrap(), Some(value));
            vault.delete(&name).unwrap();
            assert_eq!(vault.get(&name).unwrap(), None);
            vault.delete(&name).unwrap(); // deleting twice is fine
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct FakeVault {
        items: Mutex<HashMap<String, String>>,
        broken: AtomicBool,
    }

    impl FakeVault {
        fn check(&self) -> Result<()> {
            if self.broken.load(Ordering::Relaxed) { Err(Error::Config("vault down".into())) } else { Ok(()) }
        }
    }

    impl Vault for FakeVault {
        fn get(&self, name: &str) -> Result<Option<String>> {
            self.check()?;
            Ok(self.items.lock().unwrap().get(name).cloned())
        }
        fn set(&self, name: &str, value: &str) -> Result<()> {
            self.check()?;
            self.items.lock().unwrap().insert(name.into(), value.into());
            Ok(())
        }
        fn delete(&self, name: &str) -> Result<()> {
            self.check()?;
            self.items.lock().unwrap().remove(name);
            Ok(())
        }
    }

    fn setup() -> (tempfile::TempDir, Arc<FakeVault>, Secret, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(FakeVault::default());
        let secret = Secret::with_vault(dir.path(), "token.json", Some(vault.clone()));
        let file = dir.path().join("token.json");
        (dir, vault, secret, file)
    }

    #[test]
    fn other_data_folders_keep_files() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(storage_for(dir.path()), SecretStorage::Files, "portable and test folders never touch the keychain");
        let secret = Secret::new(dir.path(), "token.json");
        secret.save("a").unwrap();
        assert!(dir.path().join("token.json").exists());
        assert_eq!(secret.load().unwrap().as_deref(), Some("a"));
        secret.clear().unwrap();
        assert_eq!(secret.load().unwrap(), None);
    }

    #[test]
    fn saves_to_the_vault_and_leaves_no_file() {
        let (_dir, vault, secret, file) = setup();
        assert_eq!(secret.load().unwrap(), None);
        secret.save("one").unwrap();
        assert!(!file.exists());
        assert_eq!(vault.items.lock().unwrap().get("token").map(String::as_str), Some("one"));
        assert_eq!(secret.load().unwrap().as_deref(), Some("one"));
        secret.clear().unwrap();
        assert_eq!(secret.load().unwrap(), None);
    }

    #[test]
    fn moves_an_older_versions_file_into_the_vault() {
        let (_dir, vault, secret, file) = setup();
        std::fs::write(&file, "from 0.4").unwrap();
        assert_eq!(secret.load().unwrap().as_deref(), Some("from 0.4"));
        assert!(!file.exists(), "no plain-text copy is left behind");
        assert_eq!(vault.items.lock().unwrap().get("token").map(String::as_str), Some("from 0.4"));
        assert_eq!(secret.load().unwrap().as_deref(), Some("from 0.4"));
    }

    #[test]
    fn a_failing_vault_falls_back_to_the_file_which_then_wins() {
        let (_dir, vault, secret, file) = setup();
        secret.save("old").unwrap();
        vault.broken.store(true, Ordering::Relaxed);
        secret.save("renewed").unwrap();
        assert!(file.exists());
        assert_eq!(secret.load().unwrap().as_deref(), Some("renewed"));
        // Working again: the newer file replaces the stale vault entry.
        vault.broken.store(false, Ordering::Relaxed);
        assert_eq!(secret.load().unwrap().as_deref(), Some("renewed"));
        assert!(!file.exists());
        assert_eq!(secret.load().unwrap().as_deref(), Some("renewed"));
    }
}
