use thiserror::Error;

#[derive(Debug, Error)]
pub enum ApiError {
    #[error("network error: {0}")]
    Network(String),
    #[error("websocket error: {0}")]
    WebSocket(String),
    #[error("the Kordus session is no longer valid, please sign in again")]
    SessionExpired,
    #[error("unexpected response from the server: {0}")]
    Protocol(String),
    #[error("server returned HTTP {0}")]
    Http(u16),
}

impl From<reqwest::Error> for ApiError {
    fn from(e: reqwest::Error) -> Self {
        // reqwest errors carry the URL; strip query strings to avoid logging secrets.
        ApiError::Network(e.without_url().to_string())
    }
}

impl From<tokio_tungstenite::tungstenite::Error> for ApiError {
    fn from(e: tokio_tungstenite::tungstenite::Error) -> Self {
        use tokio_tungstenite::tungstenite::Error as E;
        match e {
            E::Http(resp) if matches!(resp.status().as_u16(), 401 | 403) => ApiError::SessionExpired,
            E::Http(resp) => ApiError::Http(resp.status().as_u16()),
            other => ApiError::WebSocket(other.to_string()),
        }
    }
}

pub type Result<T> = std::result::Result<T, ApiError>;
