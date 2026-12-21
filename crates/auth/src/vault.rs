//! Session storage in the OS credential store (Windows Credential Manager,
//! macOS Keychain, Secret Service on Linux). Nothing secret touches disk otherwise.

use std::collections::HashMap;
use std::sync::Mutex;

use kordus_api::UserId;
use thiserror::Error;

use crate::Secret;

pub const SERVICE: &str = "kordus-native";

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("the system credential store is unavailable: {0}")]
    Unavailable(String),
    #[error("no saved session for this account")]
    NotFound,
}

/// Where per-account session credentials live. Kept as a trait so other
/// backends (tests, a future team directory) can be plugged in.
pub trait CredentialStore: Send + Sync {
    fn save(&self, account: UserId, cookie: &Secret) -> Result<(), VaultError>;
    fn load(&self, account: UserId) -> Result<Secret, VaultError>;
    fn delete(&self, account: UserId) -> Result<(), VaultError>;
}

/// Sessions on a custom server are kept apart from kordusclient.com ones.
fn key(account: UserId) -> String {
    let s = kordus_api::server();
    if s.is_official() {
        format!("account:{account}")
    } else {
        format!("account:{}:{account}", s.host)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct KeyringStore;

impl KeyringStore {
    fn entry(account: UserId) -> Result<keyring::Entry, VaultError> {
        keyring::Entry::new(SERVICE, &key(account)).map_err(|e| VaultError::Unavailable(e.to_string()))
    }
}

impl CredentialStore for KeyringStore {
    fn save(&self, account: UserId, cookie: &Secret) -> Result<(), VaultError> {
        Self::entry(account)?
            .set_password(cookie.expose())
            .map_err(|e| VaultError::Unavailable(e.to_string()))
    }

    fn load(&self, account: UserId) -> Result<Secret, VaultError> {
        match Self::entry(account)?.get_password() {
            Ok(p) => Ok(Secret::new(p)),
            Err(keyring::Error::NoEntry) => Err(VaultError::NotFound),
            Err(e) => Err(VaultError::Unavailable(e.to_string())),
        }
    }

    fn delete(&self, account: UserId) -> Result<(), VaultError> {
        match Self::entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(VaultError::Unavailable(e.to_string())),
        }
    }
}

/// In-memory store for tests and for platforms without a credential store
/// (sessions then last only until the app closes).
#[derive(Debug, Default)]
pub struct MemoryStore(Mutex<HashMap<UserId, String>>);

impl CredentialStore for MemoryStore {
    fn save(&self, account: UserId, cookie: &Secret) -> Result<(), VaultError> {
        self.0.lock().unwrap().insert(account, cookie.expose().to_owned());
        Ok(())
    }
    fn load(&self, account: UserId) -> Result<Secret, VaultError> {
        self.0.lock().unwrap().get(&account).cloned().map(Secret::new).ok_or(VaultError::NotFound)
    }
    fn delete(&self, account: UserId) -> Result<(), VaultError> {
        self.0.lock().unwrap().remove(&account);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_roundtrip() {
        let s = MemoryStore::default();
        s.save(1, &Secret::new("session=x".into())).unwrap();
        assert_eq!(s.load(1).unwrap().expose(), "session=x");
        s.delete(1).unwrap();
        assert!(matches!(s.load(1), Err(VaultError::NotFound)));
    }

    #[test]
    fn secrets_are_not_printed() {
        assert_eq!(format!("{:?}", Secret::new("session=abc".into())), "Secret(<redacted>)");
    }
}
