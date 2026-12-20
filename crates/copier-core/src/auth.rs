//! OAuth 2 authorization-code flow for cTrader ID, plus token storage.
//!
//! Flow: open [`authorize_url`] in a browser → user grants access to their
//! accounts → cTrader redirects to the app's redirect URI with `?code=…` →
//! [`exchange_code`] turns the code into an access + refresh token.
//!
//! If the redirect URI points to `localhost`/`127.0.0.1`, [`receive_code_on_loopback`]
//! captures the redirect automatically; otherwise the user pastes the URL they
//! were redirected to and [`extract_code`] pulls the code out of it.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

use crate::config::AppCredentials;
use crate::error::{Error, Result};

pub const AUTHORIZE_URL: &str = "https://id.ctrader.com/my/settings/openapi/grantingaccess/";
pub const TOKEN_URL: &str = "https://openapi.ctrader.com/apps/token";

/// Requested permission level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Read-only access to account data.
    Accounts,
    /// Account data plus trading. Required for followers.
    Trading,
}

impl Scope {
    fn as_str(self) -> &'static str {
        match self {
            Scope::Accounts => "accounts",
            Scope::Trading => "trading",
        }
    }
}

/// The cTrader ID consent page URL to open in a browser.
pub fn authorize_url(creds: &AppCredentials, scope: Scope) -> Url {
    let mut url = Url::parse(AUTHORIZE_URL).expect("valid constant URL");
    url.query_pairs_mut()
        .append_pair("client_id", &creds.client_id)
        .append_pair("redirect_uri", &creds.redirect_uri)
        .append_pair("scope", scope.as_str())
        .append_pair("product", "web");
    url
}

/// Access and refresh token for a cTrader ID.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: String,
    /// Unix seconds when the access token expires.
    pub expires_at: i64,
}

impl std::fmt::Debug for TokenSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenSet").field("expires_at", &self.expires_at).finish_non_exhaustive()
    }
}

impl TokenSet {
    /// True if the access token expires within `secs` seconds of `now`.
    pub fn expires_within(&self, secs: i64, now: i64) -> bool {
        self.expires_at - now <= secs
    }
}

/// Current Unix time in seconds.
pub fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
    error_code: Option<String>,
    description: Option<String>,
}

/// Parses the JSON body returned by the token endpoint.
pub fn parse_token_response(body: &str, now: i64) -> Result<TokenSet> {
    let res: TokenResponse = serde_json::from_str(body)
        .map_err(|e| Error::Auth(format!("unexpected token response ({e}): {}", truncate(body, 200))))?;
    if let Some(code) = res.error_code {
        return Err(Error::Auth(format!("{code}: {}", res.description.unwrap_or_default())));
    }
    match (res.access_token, res.refresh_token) {
        (Some(access_token), Some(refresh_token)) if !access_token.is_empty() => Ok(TokenSet {
            access_token,
            refresh_token,
            expires_at: now + res.expires_in.unwrap_or(2_628_000),
        }),
        _ => Err(Error::Auth(format!("token response missing tokens: {}", truncate(body, 200)))),
    }
}

/// HTTP client for the token endpoint.
pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent(concat!("ctrader-copier/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("static HTTP client configuration is valid")
}

/// Exchanges an authorization code for tokens.
pub async fn exchange_code(http: &reqwest::Client, creds: &AppCredentials, code: &str) -> Result<TokenSet> {
    token_request(
        http,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &creds.redirect_uri),
            ("client_id", &creds.client_id),
            ("client_secret", &creds.client_secret),
        ],
    )
    .await
}

/// Gets a new access token with the refresh token. The old access token stops
/// working, so every account session must be re-authorized afterwards.
pub async fn refresh(http: &reqwest::Client, creds: &AppCredentials, refresh_token: &str) -> Result<TokenSet> {
    token_request(
        http,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", &creds.client_id),
            ("client_secret", &creds.client_secret),
        ],
    )
    .await
}

async fn token_request(http: &reqwest::Client, params: &[(&str, &str)]) -> Result<TokenSet> {
    let mut url = Url::parse(TOKEN_URL).expect("valid constant URL");
    url.query_pairs_mut().extend_pairs(params);
    let body = http
        .get(url)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await?
        .text()
        .await?;
    parse_token_response(&body, unix_now())
}

/// Accepts either a bare authorization code or the full URL the browser was
/// redirected to, and returns the code.
pub fn extract_code(input: &str) -> Result<String> {
    let input = input.trim();
    if input.is_empty() {
        return Err(Error::Auth("no authorization code given".into()));
    }
    match Url::parse(input) {
        Ok(url) => code_from_query(&url),
        Err(_) if !input.contains(['?', '&', ' ', '/']) => Ok(input.to_owned()),
        Err(e) => Err(Error::Auth(format!("could not read the pasted URL: {e}"))),
    }
}

fn code_from_query(url: &Url) -> Result<String> {
    let mut code = None;
    let mut error = None;
    for (k, v) in url.query_pairs() {
        match &*k {
            "code" => code = Some(v.into_owned()),
            "error" | "error_description" => error = Some(v.into_owned()),
            _ => {}
        }
    }
    match (code, error) {
        (Some(code), _) if !code.is_empty() => Ok(code),
        (_, Some(err)) => Err(Error::Auth(format!("cTrader ID returned an error: {err}"))),
        _ => Err(Error::Auth("redirect URL has no `code` parameter".into())),
    }
}

/// Redirect URI suggested by the app and docs (it must also be registered on
/// the Open API application).
pub const DEFAULT_REDIRECT_URI: &str = "http://localhost:8765/callback";

/// If the redirect URI is a plain-HTTP loopback address, returns the
/// addresses to listen on and the expected callback path. `localhost` listens
/// on both IPv4 and IPv6 loopback, since browsers may resolve it to either.
pub fn loopback_target(redirect_uri: &str) -> Option<(Vec<String>, String)> {
    let url = Url::parse(redirect_uri).ok()?;
    if url.scheme() != "http" {
        return None;
    }
    let port = url.port_or_known_default()?;
    let addrs = match url.host_str()? {
        "localhost" => vec![format!("127.0.0.1:{port}"), format!("[::1]:{port}")],
        "127.0.0.1" => vec![format!("127.0.0.1:{port}")],
        "[::1]" => vec![format!("[::1]:{port}")],
        _ => return None,
    };
    Some((addrs, url.path().to_owned()))
}

const SUCCESS_PAGE: &str = "<!doctype html><meta charset=utf-8><title>cTrader Copier</title>\
<body style=\"font-family:system-ui;background:#0f1115;color:#e6e6e6;display:grid;place-items:center;height:100vh;margin:0\">\
<div style=\"text-align:center\"><h2>Signed in to cTrader</h2><p>You can close this tab and return to the copier.</p></div>";

/// Waits for the browser redirect on any of the loopback listeners and
/// returns the code. Requests to other paths (e.g. `/favicon.ico`) are
/// answered with 404 and ignored.
pub async fn receive_code_on_loopback(listeners: Vec<TcpListener>, expected_path: &str) -> Result<String> {
    if listeners.is_empty() {
        return Err(Error::Auth("no local address to listen on".into()));
    }
    loop {
        let (accepted, _, _) = futures_util::future::select_all(listeners.iter().map(|l| Box::pin(l.accept()))).await;
        let (mut stream, _) = accepted?;
        let mut buf = vec![0u8; 8192];
        let mut len = 0;
        // Read until the end of the request head (or the buffer fills).
        while len < buf.len() {
            let n = stream.read(&mut buf[len..]).await?;
            if n == 0 {
                break;
            }
            len += n;
            if buf[..len].windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        let head = String::from_utf8_lossy(&buf[..len]);
        let target = head
            .lines()
            .next()
            .and_then(|line| {
                let mut parts = line.split_whitespace();
                (parts.next() == Some("GET")).then(|| parts.next()).flatten()
            })
            .unwrap_or("/");
        let url = Url::parse(&format!("http://localhost{target}"))
            .map_err(|e| Error::Auth(format!("bad callback request: {e}")))?;

        if url.path() != expected_path {
            let _ = stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            continue;
        }

        let result = code_from_query(&url);
        let (status, body) = match &result {
            Ok(_) => ("200 OK", SUCCESS_PAGE.to_owned()),
            Err(e) => ("400 Bad Request", format!("<!doctype html><meta charset=utf-8><p>Sign-in failed: {e}</p>")),
        };
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
        return result;
    }
}

/// A sign-in started with [`begin_login`]: open [`url`](Self::url) in a
/// browser, then either [`wait_for_code`](Self::wait_for_code) (local redirect
/// URI) or let the user paste the redirected URL into [`extract_code`].
pub struct PendingLogin {
    pub url: Url,
    listener: Option<(Vec<TcpListener>, String)>,
    /// Why the local listener could not be started, if it couldn't.
    pub listener_error: Option<String>,
}

impl PendingLogin {
    /// True if the redirect will be captured automatically.
    pub fn captures_redirect(&self) -> bool {
        self.listener.is_some()
    }

    /// Waits for the browser redirect. Never completes if there is no local listener.
    pub async fn wait_for_code(self) -> Result<String> {
        match self.listener {
            Some((listeners, path)) => receive_code_on_loopback(listeners, &path).await,
            None => std::future::pending().await,
        }
    }
}

/// Prepares a sign-in: builds the consent URL and, for a local redirect URI,
/// starts listening *before* the browser opens so the redirect can't be missed.
pub async fn begin_login(creds: &AppCredentials) -> PendingLogin {
    let url = authorize_url(creds, Scope::Trading);
    let (listener, listener_error) = match loopback_target(&creds.redirect_uri) {
        Some((addrs, path)) => {
            let mut listeners = Vec::new();
            let mut errors = Vec::new();
            for addr in &addrs {
                match TcpListener::bind(addr).await {
                    Ok(l) => listeners.push(l),
                    Err(e) => errors.push(format!("could not listen on {addr}: {e}")),
                }
            }
            // One address is enough (e.g. IPv6 may be unavailable).
            if listeners.is_empty() { (None, Some(errors.join("; "))) } else { (Some((listeners, path)), None) }
        }
        None => (None, None),
    };
    PendingLogin { url, listener, listener_error }
}

/// Stores the token set as JSON in the data directory.
#[derive(Debug, Clone)]
pub struct TokenStore {
    path: PathBuf,
}

impl TokenStore {
    pub fn new(data_dir: &Path) -> Self {
        Self { path: data_dir.join("token.json") }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<Option<TokenSet>> {
        match std::fs::read_to_string(&self.path) {
            Ok(s) => Ok(Some(serde_json::from_str(&s)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Writes atomically (temp file + rename) and, on Unix, with 0600 permissions.
    pub fn save(&self, token: &TokenSet) -> Result<()> {
        crate::config::write_private_file(&self.path, &serde_json::to_vec_pretty(token)?)
    }

    /// Deletes the stored token (sign out).
    pub fn clear(&self) -> Result<()> {
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

fn truncate(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creds(redirect: &str) -> AppCredentials {
        AppCredentials { client_id: "123_abc".into(), client_secret: "s3cret".into(), redirect_uri: redirect.into() }
    }

    #[test]
    fn builds_authorize_url() {
        let url = authorize_url(&creds(DEFAULT_REDIRECT_URI), Scope::Trading);
        assert_eq!(url.host_str(), Some("id.ctrader.com"));
        assert_eq!(url.path(), "/my/settings/openapi/grantingaccess/");
        let q: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        assert!(q.contains(&("client_id".into(), "123_abc".into())));
        assert!(q.contains(&("redirect_uri".into(), "http://localhost:8765/callback".into())));
        assert!(q.contains(&("scope".into(), "trading".into())));
        assert!(!url.as_str().contains("s3cret"), "secret must never be in the browser URL");
    }

    #[test]
    fn parses_token_responses() {
        let ok = r#"{"accessToken":"AT","tokenType":"bearer","expiresIn":2628000,"refreshToken":"RT","errorCode":null,"description":null}"#;
        let t = parse_token_response(ok, 1_000).unwrap();
        assert_eq!(t.access_token, "AT");
        assert_eq!(t.refresh_token, "RT");
        assert_eq!(t.expires_at, 1_000 + 2_628_000);
        assert!(!t.expires_within(86_400, 1_000));
        assert!(t.expires_within(86_400, 1_000 + 2_628_000 - 3_600));

        let err = r#"{"errorCode":"ACCESS_DENIED","description":"Invalid code"}"#;
        assert!(parse_token_response(err, 0).unwrap_err().to_string().contains("ACCESS_DENIED"));
        assert!(parse_token_response("<html>", 0).is_err());
        assert!(parse_token_response(r#"{"accessToken":""}"#, 0).is_err());
    }

    #[test]
    fn extracts_code_from_url_or_bare_code() {
        assert_eq!(extract_code("https://example.com/cb?code=abc_123-XYZ").unwrap(), "abc_123-XYZ");
        assert_eq!(extract_code("  abc_123-XYZ \n").unwrap(), "abc_123-XYZ");
        assert_eq!(extract_code("http://localhost:8765/callback?state=x&code=a%2Bb").unwrap(), "a+b");
        assert!(extract_code("https://example.com/cb?error=access_denied").unwrap_err().to_string().contains("access_denied"));
        assert!(extract_code("https://example.com/cb").is_err());
        assert!(extract_code("").is_err());
    }

    #[test]
    fn detects_loopback_redirects() {
        assert_eq!(
            loopback_target("http://localhost:8765/callback"),
            Some((vec!["127.0.0.1:8765".into(), "[::1]:8765".into()], "/callback".into())),
            "localhost listens on IPv4 and IPv6 loopback"
        );
        assert_eq!(loopback_target("http://127.0.0.1:8765/callback"), Some((vec!["127.0.0.1:8765".into()], "/callback".into())));
        assert_eq!(loopback_target("http://[::1]:8765/cb"), Some((vec!["[::1]:8765".into()], "/cb".into())));
        assert_eq!(loopback_target("https://example.com/callback"), None);
        assert_eq!(loopback_target("https://localhost:8765/callback"), None);
    }

    #[tokio::test]
    async fn loopback_receiver_captures_code_and_ignores_other_paths() {
        // IPv4 always; IPv6 too where the machine supports it.
        let v4 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let v4_addr = v4.local_addr().unwrap();
        let v6 = TcpListener::bind("[::1]:0").await.ok();
        let v6_addr = v6.as_ref().map(|l| l.local_addr().unwrap());
        let server = tokio::spawn(receive_code_on_loopback(std::iter::once(v4).chain(v6).collect(), "/callback"));

        async fn get(addr: std::net::SocketAddr, target: &str) -> String {
            let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
            s.write_all(format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes()).await.unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            out
        }

        assert!(get(v4_addr, "/favicon.ico").await.starts_with("HTTP/1.1 404"));
        // The redirect may arrive on either address.
        let page = get(v6_addr.unwrap_or(v4_addr), "/callback?code=XYZ789").await;
        assert!(page.starts_with("HTTP/1.1 200"));
        assert!(page.contains("Signed in"));
        assert_eq!(server.await.unwrap().unwrap(), "XYZ789");
    }

    #[tokio::test]
    async fn receiver_without_listeners_fails() {
        assert!(receive_code_on_loopback(Vec::new(), "/callback").await.is_err());
    }

    #[tokio::test]
    async fn begin_login_listens_only_for_local_redirects() {
        let remote = begin_login(&creds("https://example.com/cb")).await;
        assert!(!remote.captures_redirect());
        assert!(remote.listener_error.is_none());
        assert_eq!(remote.url.host_str(), Some("id.ctrader.com"));

        // Port 0 = any free port, so the test never collides with a real listener.
        let local = begin_login(&creds("http://127.0.0.1:0/callback")).await;
        assert!(local.captures_redirect(), "{:?}", local.listener_error);
    }

    #[tokio::test]
    async fn localhost_redirect_is_captured_over_ipv4_and_ipv6() {
        // Find a port that is free on both loopbacks.
        let port = loop {
            let v4 = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = v4.local_addr().unwrap().port();
            if TcpListener::bind(("::1", port)).await.is_ok() || TcpListener::bind("[::1]:0").await.is_err() {
                break port;
            }
        };
        let login = begin_login(&creds(&format!("http://localhost:{port}/callback"))).await;
        assert!(login.captures_redirect(), "{:?}", login.listener_error);
        let ipv6 = login.listener.as_ref().unwrap().0.len() == 2;

        let target = if ipv6 { format!("[::1]:{port}") } else { format!("127.0.0.1:{port}") };
        let browser = tokio::spawn(async move {
            let mut s = tokio::net::TcpStream::connect(target).await.unwrap();
            s.write_all(b"GET /callback?code=V6CODE HTTP/1.1\r\nHost: localhost\r\n\r\n").await.unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            out
        });
        assert_eq!(login.wait_for_code().await.unwrap(), "V6CODE");
        assert!(browser.await.unwrap().starts_with("HTTP/1.1 200"));
    }

    #[test]
    fn token_store_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let store = TokenStore::new(dir.path());
        assert!(store.load().unwrap().is_none());
        let t = TokenSet { access_token: "a".into(), refresh_token: "r".into(), expires_at: 5 };
        store.save(&t).unwrap();
        assert_eq!(store.load().unwrap(), Some(t));
        store.clear().unwrap();
        assert!(store.load().unwrap().is_none());
        store.clear().unwrap(); // clearing twice is fine
        store.save(&TokenSet { access_token: "a".into(), refresh_token: "r".into(), expires_at: 5 }).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(store.path()).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
