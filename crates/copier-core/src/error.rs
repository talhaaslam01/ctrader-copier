//! Error type shared across the crate.

use std::time::Duration;

/// Convenience alias for results produced by this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong while talking to cTrader or running the copier.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("history database: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("TLS error: {0}")]
    Tls(String),

    #[error("failed to decode protobuf message: {0}")]
    Decode(#[from] prost::DecodeError),

    /// `ProtoOAErrorRes` / `ProtoErrorRes` returned by the Open API proxy.
    #[error("cTrader error {code}: {description}")]
    Server {
        code: String,
        description: String,
        account_id: Option<i64>,
        /// Seconds until a rate-limited payload type is unlocked (`BLOCKED_PAYLOAD_TYPE`).
        retry_after: Option<u64>,
    },

    /// `ProtoOAOrderErrorEvent`: a trading request was rejected.
    #[error("order rejected ({code}): {description}")]
    Order {
        code: String,
        description: String,
        account_id: i64,
        order_id: Option<i64>,
        position_id: Option<i64>,
    },

    #[error("unexpected response: expected payload type {expected}, got {got}")]
    UnexpectedResponse { expected: u32, got: u32 },

    #[error("request timed out after {0:?}")]
    Timeout(Duration),

    #[error("connection to cTrader closed")]
    ConnectionClosed,

    #[error("authorization failed: {0}")]
    Auth(String),

    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("configuration error: {0}")]
    Config(String),

    #[error("update: {0}")]
    Update(String),
}

impl Error {
    /// True when the error means the connection is gone and must be re-established.
    pub fn is_connection_lost(&self) -> bool {
        matches!(self, Error::ConnectionClosed | Error::Io(_) | Error::Tls(_))
    }
}
