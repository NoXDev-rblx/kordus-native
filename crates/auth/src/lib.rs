//! Authentication for Kordus Native.
//!
//! * [`steam`] drives Steam's QR sign-in and Kordus's "Sign in through Steam"
//!   OpenID confirmation, producing a Kordus session cookie.
//! * [`vault`] keeps that cookie in the operating system's credential store.

pub mod steam;
pub mod vault;

pub use steam::{LoginError, PollStatus, QrChallenge, SteamQrLogin};
pub use vault::{CredentialStore, KeyringStore, MemoryStore, VaultError};

/// A secret string that is wiped from memory on drop and never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: String) -> Self {
        Self(s)
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.0.zeroize();
    }
}
