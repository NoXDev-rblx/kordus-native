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
/// A Kordus server: the official one, or a self-hosted copy of the same software.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    /// `https://example.com` (no trailing slash).
    pub base_url: String,
    /// `example.com` or `localhost:5000`.
    pub host: String,
    pub secure: bool,
}

impl Server {
    /// Accepts `example.com`, `https://example.com/` or, for testing on this
    /// computer only, `http://localhost:5000`.
    pub fn parse(input: &str) -> std::result::Result<Server, String> {
        let t = input.trim().trim_end_matches('/');
        if t.is_empty() {
            return Err("enter a server address".into());
        }
        let with_scheme = if t.contains("://") { t.to_owned() } else { format!("https://{t}") };
        let u = url::Url::parse(&with_scheme).map_err(|_| format!("\"{t}\" is not a web address"))?;
        let host = u.host_str().ok_or("the address has no host")?.to_ascii_lowercase();
        let local = host == "localhost" || host == "127.0.0.1" || host == "[::1]";
        let secure = match u.scheme() {
            "https" => true,
            "http" if local => false,
            "http" => return Err("only https:// servers are allowed (http:// only for localhost)".into()),
            s => return Err(format!("unsupported scheme {s}://")),
        };
        if u.path() != "/" && !u.path().is_empty() || u.query().is_some() || !u.username().is_empty() {
            return Err("use only the server address, without a path".into());
        }
        let host = match u.port() {
            Some(p) => format!("{host}:{p}"),
            None => host,
        };
        let base_url = format!("{}://{host}", if secure { "https" } else { "http" });
        Ok(Server { base_url, host, secure })
    }

    pub fn official() -> Server {
        Server { base_url: BASE_URL.to_owned(), host: HOST.to_owned(), secure: true }
    }

    pub fn is_official(&self) -> bool {
        self.host == HOST
    }
}

static SERVER: std::sync::OnceLock<Server> = std::sync::OnceLock::new();

/// Chooses the server for this run. Only the first call has an effect, and it
/// must come before anything talks to the network.
pub fn set_server(s: Server) {
    let _ = SERVER.set(s);
}

/// The server this run talks to (the official one unless [`set_server`] chose another).
pub fn server() -> &'static Server {
    SERVER.get_or_init(Server::official)
}

/// `https://kordusclient.com`, or the custom server's address.
pub fn base_url() -> &'static str {
    &server().base_url
}

/// User agent sent on every request so the operator can identify the client.
pub const USER_AGENT: &str = concat!("KordusNative/", env!("CARGO_PKG_VERSION"), " (+native desktop client)");

#[cfg(test)]
mod server_tests {
    use super::Server;

    #[test]
    fn parses_server_addresses() {
        let s = Server::parse("my-kordus.example/").unwrap();
        assert_eq!((s.base_url.as_str(), s.host.as_str(), s.secure), ("https://my-kordus.example", "my-kordus.example", true));
        assert!(Server::parse("https://KordusClient.com").unwrap().is_official());
        let l = Server::parse("http://localhost:5000").unwrap();
        assert_eq!((l.base_url.as_str(), l.host.as_str(), l.secure), ("http://localhost:5000", "localhost:5000", false));
        assert!(Server::parse("http://evil.example").is_err());
        assert!(Server::parse("https://x.example/path").is_err());
        assert!(Server::parse("ftp://x.example").is_err());
        assert!(Server::parse("").is_err());
    }
}
