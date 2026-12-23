//! Core of the cTrader trade copier: Open API client, OAuth, and the pure
//! copy calculations. The GUI (Tauri) and CLI are thin layers on top.

pub mod api;
pub mod auth;
pub mod client;
pub mod codec;
pub mod config;
pub mod copy;
pub mod engine;
pub mod error;
pub mod history;
pub mod messages;
pub mod proto;
pub mod secrets;
pub mod self_update;
pub mod session;
pub mod trades;
pub mod update;

pub use api::AccountInfo;
pub use client::{Client, ClientConfig, EventReceiver};
pub use config::{AppCredentials, Environment};
pub use error::{Error, Result};
pub use messages::ServerEvent;

/// Installs `aws-lc-rs` as the process-wide rustls crypto provider (used by the
/// HTTPS token requests). Call once at startup; repeated calls are harmless.
pub fn init_crypto() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}
