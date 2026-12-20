//! Opening authorized connections for a set of accounts. Shared by the CLI
//! and the desktop app.

use std::collections::HashMap;
use std::path::Path;

use tokio::sync::mpsc;

use crate::api::AccountInfo;
use crate::auth::{self, TokenSet, TokenStore};
use crate::client::{Client, ClientConfig, EventReceiver};
use crate::config::{AppCredentials, Environment};
use crate::error::{Error, Result};
use crate::messages::ServerEvent;

/// Connects to an environment and authorizes the application on it.
pub async fn connect_app(env: Environment, creds: &AppCredentials) -> Result<(Client, EventReceiver)> {
    let (client, events) = Client::connect(env, ClientConfig::default()).await?;
    client.authorize_application(creds).await?;
    Ok((client, events))
}

/// The access token is renewed when it expires within this many seconds.
pub const RENEW_BEFORE_EXPIRY_SECS: i64 = 7 * 86_400;

/// Loads the stored token, refreshing it if it expires within
/// [`RENEW_BEFORE_EXPIRY_SECS`] (or already has; the refresh token itself
/// does not expire).
pub async fn valid_token(data_dir: &Path, creds: &AppCredentials) -> Result<TokenSet> {
    let store = TokenStore::new(data_dir);
    let token = store.load()?.ok_or_else(|| Error::Auth("not signed in".into()))?;
    if token.expires_within(RENEW_BEFORE_EXPIRY_SECS, auth::unix_now()) {
        let fresh = auth::refresh(&auth::http_client(), creds, &token.refresh_token).await?;
        store.save(&fresh)?;
        return Ok(fresh);
    }
    Ok(token)
}

/// Gets a new access token with the refresh token, even if the current one
/// has not expired (e.g. cTrader invalidated it). Fails with [`Error::Auth`]
/// when the refresh is refused and the user must sign in again.
pub async fn force_refresh(data_dir: &Path, creds: &AppCredentials) -> Result<TokenSet> {
    let store = TokenStore::new(data_dir);
    let token = store.load()?.ok_or_else(|| Error::Auth("not signed in".into()))?;
    let fresh = auth::refresh(&auth::http_client(), creds, &token.refresh_token)
        .await
        .map_err(|e| Error::Auth(format!("could not renew the access token ({e}); sign in again")))?;
    store.save(&fresh)?;
    Ok(fresh)
}

/// Lists the accounts the token grants access to.
pub async fn list_accounts(creds: &AppCredentials, token: &TokenSet) -> Result<Vec<AccountInfo>> {
    let (client, _events) = connect_app(Environment::Demo, creds).await?;
    let accounts = client.accounts(&token.access_token).await;
    client.close();
    accounts
}

/// Authorized connections for a set of accounts with one merged event stream.
pub struct Session {
    /// Connection serving each account id.
    pub clients: HashMap<i64, Client>,
    pub events: mpsc::UnboundedReceiver<ServerEvent>,
    /// Non-fatal problems (e.g. extended execution events unavailable).
    pub warnings: Vec<String>,
}

impl Session {
    /// Opens one connection per environment, authorizes every account on it
    /// and subscribes to all execution event types.
    pub async fn open(creds: &AppCredentials, token: &TokenSet, accounts: &[AccountInfo]) -> Result<Session> {
        let (tx, events) = mpsc::unbounded_channel();
        let mut by_env: HashMap<Environment, Client> = HashMap::new();
        let mut clients = HashMap::new();
        let mut warnings = Vec::new();

        for acc in accounts {
            let env = acc.environment();
            let client = match by_env.get(&env) {
                Some(c) => c.clone(),
                None => {
                    let (client, mut env_events) = connect_app(env, creds).await?;
                    let tx = tx.clone();
                    tokio::spawn(async move {
                        while let Some(ev) = env_events.recv().await {
                            if tx.send(ev).is_err() {
                                break;
                            }
                        }
                    });
                    by_env.insert(env, client.clone());
                    client
                }
            };
            client.authorize_account(acc.ctid_trader_account_id, &token.access_token).await?;
            if let Err(e) = client.subscribe_all_execution_events(acc.ctid_trader_account_id).await {
                warnings.push(format!("{}: extended execution events unavailable ({e})", acc.label()));
            }
            clients.insert(acc.ctid_trader_account_id, client);
        }
        Ok(Session { clients, events, warnings })
    }

    pub fn close(&self) {
        for c in self.clients.values() {
            c.close();
        }
    }
}

/// Re-opens sessions for a fixed set of accounts; used by the engine
/// supervisor to reconnect.
pub struct SessionConnector {
    pub data_dir: std::path::PathBuf,
    pub creds: AppCredentials,
    pub accounts: Vec<AccountInfo>,
}

impl crate::engine::runner::Connector for SessionConnector {
    fn connect(&mut self, refresh_token: bool) -> crate::engine::runner::ConnectFuture<'_> {
        Box::pin(async move {
            let token = if refresh_token { force_refresh(&self.data_dir, &self.creds).await? } else { valid_token(&self.data_dir, &self.creds).await? };
            let session = Session::open(&self.creds, &token, &self.accounts).await?;
            Ok((session.clients, session.events))
        })
    }
}
