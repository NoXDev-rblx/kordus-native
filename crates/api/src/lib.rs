//! Kordus Client protocol layer.
//!
//! Everything here mirrors what was observed in the official web client
//! (see `docs/API_DISCOVERY.md`). Nothing is invented: if the web client
//! does not send an event, this crate does not either.

pub mod engineio;
pub mod error;
pub mod http;
pub mod models;
pub mod socket;

pub use error::{ApiError, Result};
pub use models::*;

/// Origin of the Kordus service.
pub const BASE_URL: &str = "https://kordusclient.com";
/// Host used for cookies and the WebSocket.
pub const HOST: &str = "kordusclient.com";
/// User agent sent on every request so the operator can identify the client.
pub const USER_AGENT: &str = concat!("KordusNative/", env!("CARGO_PKG_VERSION"), " (+native desktop client)");
