//! Endpoints, credentials and on-disk locations.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

/// cTrader Open API environment. FTMO accounts report which one they belong
/// to via `ProtoOACtidTraderAccount.isLive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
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
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
/// A folder with this name next to the executable switches to portable mode:
/// all data is stored there instead of the per-user app data directory.
pub const PORTABLE_DIR: &str = "data";
/// Credentials saved by the desktop app, in the data directory.
pub const CREDENTIALS_FILE: &str = "credentials.json";

impl AppCredentials {
    /// Reads credentials from `CTRADER_CLIENT_ID`, `CTRADER_CLIENT_SECRET` and
    /// `CTRADER_REDIRECT_URI` (defaults to [`DEFAULT_REDIRECT_URI`](crate::auth::DEFAULT_REDIRECT_URI)).
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Environment variables (CLI / `.env`) if they are all set, otherwise
    /// `credentials.json` in the data directory (saved by the desktop app).
    pub fn load(data_dir: &Path) -> Result<Self> {
        let any_env = [ENV_CLIENT_ID, ENV_CLIENT_SECRET, ENV_REDIRECT_URI].iter().any(|k| std::env::var_os(k).is_some());
        if any_env {
            return Self::from_env();
        }
        Self::load_file(data_dir)?.ok_or_else(|| {
            Error::Config("Open API credentials are not configured (enter them in Settings, or set them in .env)".into())
        })
    }

    pub fn load_file(data_dir: &Path) -> Result<Option<Self>> {
        match std::fs::read_to_string(data_dir.join(CREDENTIALS_FILE)) {
            Ok(text) => {
                let creds: Self = serde_json::from_str(&text)?;
                creds.validate()?;
                Ok(Some(creds))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Saves to `credentials.json` (owner-only permissions on Unix).
    pub fn save(&self, data_dir: &Path) -> Result<()> {
        self.validate()?;
        write_private_file(&data_dir.join(CREDENTIALS_FILE), &serde_json::to_vec_pretty(self)?)
    }

    pub fn validate(&self) -> Result<()> {
        let field = |name: &str, v: &str| {
            if v.trim().is_empty() { Err(Error::Config(format!("{name} is empty"))) } else { Ok(()) }
        };
        field("client ID", &self.client_id)?;
        field("client secret", &self.client_secret)?;
        field("redirect URI", &self.redirect_uri)?;
        url::Url::parse(&self.redirect_uri).map_err(|e| Error::Config(format!("redirect URI is not a valid URL: {e}")))?;
        Ok(())
    }

    fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let opt = |k: &str| get(k).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        let req = |k: &str| opt(k).ok_or_else(|| Error::Config(format!("{k} is not set (add it to .env)")));
        let creds = Self {
            client_id: req(ENV_CLIENT_ID)?,
            client_secret: req(ENV_CLIENT_SECRET)?,
            redirect_uri: opt(ENV_REDIRECT_URI).unwrap_or_else(|| crate::auth::DEFAULT_REDIRECT_URI.to_owned()),
        };
        url::Url::parse(&creds.redirect_uri)
            .map_err(|e| Error::Config(format!("{ENV_REDIRECT_URI} is not a valid URL: {e}")))?;
        Ok(creds)
    }
}

/// Writes a file atomically (temp file + rename) with owner-only permissions on Unix.
pub(crate) fn write_private_file(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Directory for tokens, logs and the local database.
///
/// In order: `CTRADER_COPIER_DATA_DIR`; a `data` folder next to the
/// executable (portable mode); otherwise the per-user app data directory
/// (Windows: `%APPDATA%\ctrader-copier\data`, Linux: `~/.local/share/ctrader-copier`).
pub fn data_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os(ENV_DATA_DIR) {
        return Ok(PathBuf::from(dir));
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|exe| portable_dir_beside(&exe)) {
        return Ok(dir);
    }
    directories::ProjectDirs::from("", "", "ctrader-copier")
        .map(|d| d.data_dir().to_path_buf())
        .ok_or_else(|| Error::Config("could not determine a home directory".into()))
}

/// The portable data folder next to `exe`, if it exists.
pub fn portable_dir_beside(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?.join(PORTABLE_DIR);
    dir.is_dir().then_some(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn portable_mode_uses_a_data_folder_next_to_the_exe() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("cTrader Copier.exe");
        assert_eq!(portable_dir_beside(&exe), None, "no data folder: normal mode");
        std::fs::write(dir.path().join(PORTABLE_DIR), "").unwrap();
        assert_eq!(portable_dir_beside(&exe), None, "a file named data is not a folder");
        std::fs::remove_file(dir.path().join(PORTABLE_DIR)).unwrap();
        std::fs::create_dir(dir.path().join(PORTABLE_DIR)).unwrap();
        assert_eq!(portable_dir_beside(&exe), Some(dir.path().join(PORTABLE_DIR)));
    }

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn credentials_from_lookup() {
        let creds = AppCredentials::from_lookup(lookup(&[
            (ENV_CLIENT_ID, " id "),
            (ENV_CLIENT_SECRET, "secret"),
            (ENV_REDIRECT_URI, "http://localhost:8765/callback"),
        ]))
        .unwrap();
        assert_eq!(creds.client_id, "id");
        assert!(!format!("{creds:?}").contains("secret\""), "secret must be redacted in Debug");

        let defaulted = AppCredentials::from_lookup(lookup(&[(ENV_CLIENT_ID, "id"), (ENV_CLIENT_SECRET, "s"), (ENV_REDIRECT_URI, " ")])).unwrap();
        assert_eq!(defaulted.redirect_uri, "http://localhost:8765/callback", "unset or empty redirect URI uses the default");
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
    fn credentials_file_roundtrip_and_validation() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(AppCredentials::load_file(dir.path()).unwrap(), None);
        let creds = AppCredentials {
            client_id: "id".into(),
            client_secret: "secret".into(),
            redirect_uri: "http://localhost:8765/callback".into(),
        };
        creds.save(dir.path()).unwrap();
        assert_eq!(AppCredentials::load_file(dir.path()).unwrap(), Some(creds.clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(CREDENTIALS_FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let bad = AppCredentials { redirect_uri: "nope".into(), ..creds.clone() };
        assert!(bad.save(dir.path()).is_err());
        let empty = AppCredentials { client_secret: " ".into(), ..creds };
        assert!(empty.validate().unwrap_err().to_string().contains("client secret"));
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
