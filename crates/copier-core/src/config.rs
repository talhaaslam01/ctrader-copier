//! Endpoints, credentials and on-disk locations.

use std::fmt;
use std::path::PathBuf;

use crate::error::{Error, Result};

/// cTrader Open API environment. FTMO accounts report which one they belong
/// to via `ProtoOACtidTraderAccount.isLive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Environment {
    Live,
    Demo,
}

impl Environment {
    pub const PORT: u16 = 5035;

    pub fn host(self) -> &'static str {
        match self {
            Environment::Live => "live.ctraderapi.com",
            Environment::Demo => "demo.ctraderapi.com",
        }
    }

    pub fn for_account(is_live: bool) -> Self {
        if is_live { Environment::Live } else { Environment::Demo }
    }
}

impl fmt::Display for Environment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `pad` (not `write_str`) so width/alignment like `{:<6}` work.
        f.pad(match self {
            Environment::Live => "live",
            Environment::Demo => "demo",
        })
    }
}

/// Open API application credentials from <https://openapi.ctrader.com/apps>.
#[derive(Clone)]
pub struct AppCredentials {
    pub client_id: String,
    pub client_secret: String,
    /// Must exactly match one of the redirect URIs registered on the app.
    pub redirect_uri: String,
}

impl fmt::Debug for AppCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppCredentials")
            .field("client_id", &self.client_id)
            .field("client_secret", &"<redacted>")
            .field("redirect_uri", &self.redirect_uri)
            .finish()
    }
}

/// Environment variable names used for credentials.
pub const ENV_CLIENT_ID: &str = "CTRADER_CLIENT_ID";
pub const ENV_CLIENT_SECRET: &str = "CTRADER_CLIENT_SECRET";
pub const ENV_REDIRECT_URI: &str = "CTRADER_REDIRECT_URI";
/// Overrides the data directory (tokens, logs, database).
pub const ENV_DATA_DIR: &str = "CTRADER_COPIER_DATA_DIR";

impl AppCredentials {
    /// Reads credentials from `CTRADER_CLIENT_ID`, `CTRADER_CLIENT_SECRET` and
    /// `CTRADER_REDIRECT_URI`.
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let req = |k: &str| {
            get(k)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .ok_or_else(|| Error::Config(format!("{k} is not set (add it to .env)")))
        };
        let creds = Self {
            client_id: req(ENV_CLIENT_ID)?,
            client_secret: req(ENV_CLIENT_SECRET)?,
            redirect_uri: req(ENV_REDIRECT_URI)?,
        };
        url::Url::parse(&creds.redirect_uri)
            .map_err(|e| Error::Config(format!("{ENV_REDIRECT_URI} is not a valid URL: {e}")))?;
        Ok(creds)
    }
}

/// Directory for tokens, logs and the local database.
///
/// Windows: `%APPDATA%\ctrader-copier\data`, Linux: `~/.local/share/ctrader-copier`.
pub fn data_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os(ENV_DATA_DIR) {
        return Ok(PathBuf::from(dir));
    }
    directories::ProjectDirs::from("", "", "ctrader-copier")
        .map(|d| d.data_dir().to_path_buf())
        .ok_or_else(|| Error::Config("could not determine a home directory".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn credentials_from_lookup() {
        let creds = AppCredentials::from_lookup(lookup(&[
            (ENV_CLIENT_ID, " id "),
            (ENV_CLIENT_SECRET, "secret"),
            (ENV_REDIRECT_URI, "http://127.0.0.1:5899/callback"),
        ]))
        .unwrap();
        assert_eq!(creds.client_id, "id");
        assert!(!format!("{creds:?}").contains("secret\""), "secret must be redacted in Debug");
    }

    #[test]
    fn missing_or_invalid_credentials_are_reported() {
        let err = AppCredentials::from_lookup(lookup(&[(ENV_CLIENT_ID, "id")])).unwrap_err();
        assert!(err.to_string().contains(ENV_CLIENT_SECRET));

        let err = AppCredentials::from_lookup(lookup(&[
            (ENV_CLIENT_ID, "id"),
            (ENV_CLIENT_SECRET, "s"),
            (ENV_REDIRECT_URI, "not a url"),
        ]))
        .unwrap_err();
        assert!(err.to_string().contains(ENV_REDIRECT_URI));
    }

    #[test]
    fn environment_display_respects_width() {
        assert_eq!(format!("[{:<6}]", Environment::Demo), "[demo  ]");
    }

    #[test]
    fn environment_hosts() {
        assert_eq!(Environment::for_account(true).host(), "live.ctraderapi.com");
        assert_eq!(Environment::for_account(false).host(), "demo.ctraderapi.com");
    }
}
