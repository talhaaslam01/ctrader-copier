//! Application logic behind the Tauri commands, kept free of Tauri types so it
//! can be unit-tested. Events for the UI go through a [`Sink`].

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use copier_core::auth::{self, TokenStore};
use copier_core::config::{AppCredentials, ENV_CLIENT_ID, ENV_CLIENT_SECRET, ENV_REDIRECT_URI, Environment};
use copier_core::engine::settings::{CopierSettings, CopySet};
use copier_core::engine::{Engine, EngineEvent, EngineSetup, EngineSnapshot, FollowerAccount, Mode, runner};
use copier_core::copy::SymbolSpec;
use copier_core::history::{History, HistoryQuery};
use copier_core::trades::{self, AccountTrades, ClosedTrade, Period, TradeHistory, TradeHistoryQuery};
use copier_core::secrets::{self, SecretStorage};
use copier_core::session::{self, Session};
use copier_core::update::{ReleaseInfo, UpdateCheck};
use copier_core::{self_update, AccountInfo, Client, api};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, watch};

/// GitHub repository that publishes releases (checked for updates).
pub const UPDATE_REPO: &str = "talhaaslam01/ctrader-copier";

/// The app version (single source of truth: the workspace Cargo.toml).
pub fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// How many activity entries are kept for the UI.
pub const ACTIVITY_LIMIT: usize = 2000;
/// Activity log on disk (one JSON object per line) in the data directory.
pub const ACTIVITY_FILE: &str = "activity.jsonl";
/// When the log file grows past this, it is trimmed to the last `ACTIVITY_LIMIT` entries on startup.
const ACTIVITY_FILE_MAX_BYTES: u64 = 10 * 1024 * 1024;
/// How long a sign-in waits for the browser before giving up.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(600);

/// Receives state changes for the UI.
pub trait Sink: Send + Sync + 'static {
    fn activity(&self, entry: &ActivityEntry);
    /// Positions of one copy set (by its master's login).
    fn snapshot(&self, snapshot: &SetSnapshot);
    fn status(&self, status: &CopierStatus);
    /// Live balance and equity from the account monitor.
    fn accounts(&self, _live: &[crate::monitor::AccountLive]) {}
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityEntry {
    pub id: u64,
    pub time_ms: i64,
    #[serde(flatten)]
    pub event: EngineEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RunState {
    Stopped,
    Starting,
    Running,
    /// Stop was pressed; the copier finishes the event it is handling.
    Stopping,
}

/// The run state of one copy set.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopierStatus {
    /// The set: its master's login.
    pub master: i64,
    pub state: RunState,
    pub mode: Option<Mode>,
    /// Why the copier last stopped or failed to start.
    pub error: Option<String>,
    pub started_at_ms: Option<i64>,
    /// Increases with every change. A command's reply can reach the UI after
    /// newer status events, so the UI ignores a status older than its own.
    pub seq: u64,
}

impl CopierStatus {
    fn stopped(master: i64, error: Option<String>) -> Self {
        Self { master, state: RunState::Stopped, mode: None, error, started_at_ms: None, seq: 0 }
    }
}

/// The positions one copy set's engine tracks.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetSnapshot {
    pub master: i64,
    pub snapshot: EngineSnapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CredentialsSource {
    /// Environment variables / `.env` (read-only in the UI).
    Env,
    /// Saved from the app.
    File,
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialsInfo {
    pub source: CredentialsSource,
    pub client_id: String,
    pub redirect_uri: String,
    /// The secret itself is never sent to the UI.
    pub has_secret: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialsInput {
    pub client_id: String,
    /// `None` keeps the saved secret.
    pub client_secret: Option<String>,
    pub redirect_uri: String,
}

/// When the stored access token expires (the token itself never reaches the UI).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenStatus {
    pub expires_at_ms: i64,
    /// The app renews the token once fewer than this many days remain.
    pub renew_within_days: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub data_dir: String,
    /// Where the sign-in and the client secret are kept.
    pub secret_storage: SecretStorage,
    pub credentials: CredentialsInfo,
    pub signed_in: bool,
    pub token: Option<TokenStatus>,
    pub settings: Option<CopierSettings>,
    /// One per copy set (stopped ones included).
    pub statuses: Vec<CopierStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSummary {
    pub login: Option<i64>,
    pub ctid_trader_account_id: i64,
    pub environment: Environment,
    pub broker: Option<String>,
    pub account_type: String,
    pub balance: Option<f64>,
    /// Balance plus open positions' unrealized P/L.
    pub equity: Option<f64>,
    pub open_positions: Option<usize>,
    /// Deposit currency, e.g. "USD".
    pub currency: Option<String>,
    pub leverage: Option<u32>,
    pub error: Option<String>,
}

/// An update check, and how far installing it has got.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    #[serde(flatten)]
    pub check: UpdateCheck,
    /// The app can install this release itself (else: download page).
    pub installable: bool,
    /// Installed; used from the next start.
    pub ready: bool,
}

/// The app's own file. Read once at start-up: an update renames the running
/// file, after which Linux reports the renamed path.
fn app_file() -> Option<&'static Path> {
    static FILE: OnceLock<Option<PathBuf>> = OnceLock::new();
    FILE.get_or_init(|| std::env::current_exe().ok()).as_deref()
}

/// Removes the previous version left by an update. Call first at start-up.
pub fn clean_up_after_update() {
    // Development builds never update themselves.
    if let Some(exe) = app_file()
        && !cfg!(debug_assertions)
    {
        self_update::clean_up(exe);
    }
}

/// One copy set's run.
struct Run {
    status: CopierStatus,
    snapshot: EngineSnapshot,
    stop: Option<oneshot::Sender<()>>,
    /// Stop was pressed while starting: stop as soon as the engine runs.
    stop_requested: bool,
    commands: Option<runner::CommandSender>,
}

impl Run {
    fn new(master: i64) -> Self {
        Self { status: CopierStatus::stopped(master, None), snapshot: EngineSnapshot::default(), stop: None, stop_requested: false, commands: None }
    }
}

struct State {
    /// Runs by set (master login).
    runs: BTreeMap<i64, Run>,
    /// Status numbers increase across all sets.
    seq: u64,
    activity: VecDeque<ActivityEntry>,
    next_id: u64,
    sign_in: Option<mpsc::Sender<String>>,
}

impl State {
    fn run(&mut self, master: i64) -> &mut Run {
        self.runs.entry(master).or_insert_with(|| Run::new(master))
    }

    /// Replaces a set's status, numbered after every earlier one.
    fn set_status(&mut self, mut status: CopierStatus) -> CopierStatus {
        self.seq += 1;
        status.seq = self.seq;
        self.run(status.master).status = status.clone();
        status
    }

    fn status(&self, master: i64) -> CopierStatus {
        self.runs.get(&master).map_or_else(|| CopierStatus::stopped(master, None), |r| r.status.clone())
    }
}

#[derive(Clone)]
pub struct CopierService {
    data_dir: PathBuf,
    sink: Arc<dyn Sink>,
    state: Arc<Mutex<State>>,
    /// Background task pushing live balances (see `monitor`).
    monitor: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>>,
    /// Trade history database, opened on first use.
    history: Arc<Mutex<Option<History>>>,
    /// The account monitor's connection, shared for read-only requests.
    hub: crate::monitor::Hub,
    /// Symbol name and spec per (account, symbol), for the trade history.
    symbols: Arc<Mutex<SymbolCache>>,
    updates: Arc<tokio::sync::Mutex<Updates>>,
}

#[derive(Default)]
struct Updates {
    /// The release found by the last check.
    latest: Option<ReleaseInfo>,
    /// Version already put in place, waiting for a restart.
    installed: Option<String>,
}

type SymbolCache = HashMap<(i64, i64), (String, Option<SymbolSpec>)>;

type Res<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}


impl CopierService {
    pub fn new(data_dir: PathBuf, sink: Arc<dyn Sink>) -> Self {
        let activity = load_activity(&data_dir);
        let next_id = activity.back().map_or(1, |e| e.id + 1);
        let state = State { runs: BTreeMap::new(), seq: 0, activity, next_id, sign_in: None };
        Self {
            data_dir,
            sink,
            state: Arc::new(Mutex::new(state)),
            monitor: Arc::default(),
            history: Arc::default(),
            hub: Arc::default(),
            symbols: Arc::default(),
            updates: Arc::default(),
        }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    // ---- credentials & sign-in ------------------------------------------

    pub fn credentials_info(&self) -> CredentialsInfo {
        let env_set = [ENV_CLIENT_ID, ENV_CLIENT_SECRET, ENV_REDIRECT_URI].iter().any(|k| std::env::var_os(k).is_some());
        let (source, creds) = if env_set {
            (CredentialsSource::Env, AppCredentials::from_env().ok())
        } else {
            match AppCredentials::load_saved(&self.data_dir).ok().flatten() {
                Some(c) => (CredentialsSource::File, Some(c)),
                None => (CredentialsSource::None, None),
            }
        };
        CredentialsInfo {
            source,
            client_id: creds.as_ref().map(|c| c.client_id.clone()).unwrap_or_default(),
            redirect_uri: creds.as_ref().map(|c| c.redirect_uri.clone()).unwrap_or_default(),
            has_secret: creds.is_some_and(|c| !c.client_secret.is_empty()),
        }
    }

    pub fn save_credentials(&self, input: CredentialsInput) -> Res<()> {
        if self.credentials_info().source == CredentialsSource::Env {
            return Err("credentials come from environment variables / .env; edit them there".into());
        }
        let client_secret = match input.client_secret.filter(|s| !s.trim().is_empty()) {
            Some(secret) => secret,
            None => AppCredentials::load_saved(&self.data_dir)
                .map_err(err)?
                .map(|c| c.client_secret)
                .ok_or("enter the client secret")?,
        };
        let creds = AppCredentials {
            client_id: input.client_id.trim().to_owned(),
            client_secret: client_secret.trim().to_owned(),
            redirect_uri: input.redirect_uri.trim().to_owned(),
        };
        creds.save(&self.data_dir).map_err(err)
    }

    fn credentials(&self) -> Res<AppCredentials> {
        AppCredentials::load(&self.data_dir).map_err(err)
    }

    pub fn signed_in(&self) -> bool {
        TokenStore::new(&self.data_dir).load().ok().flatten().is_some()
    }

    pub fn token_status(&self) -> Option<TokenStatus> {
        TokenStore::new(&self.data_dir).load().ok().flatten().map(|t| TokenStatus {
            expires_at_ms: t.expires_at.saturating_mul(1000),
            renew_within_days: session::RENEW_BEFORE_EXPIRY_SECS / 86_400,
        })
    }

    /// Opens the cTrader ID consent page via `open_url` and waits for the
    /// redirect (or a URL pasted through [`submit_sign_in_url`](Self::submit_sign_in_url)).
    /// Returns how many accounts were granted.
    pub async fn sign_in(&self, open_url: impl FnOnce(&str) -> Res<()>) -> Res<usize> {
        let creds = self.credentials()?;
        let pending = auth::begin_login(&creds).await;
        let (tx, mut rx) = mpsc::channel::<String>(1);
        self.state.lock().unwrap().sign_in = Some(tx);
        open_url(pending.url.as_str())?;

        let result = tokio::time::timeout(SIGN_IN_TIMEOUT, async {
            tokio::select! {
                code = pending.wait_for_code() => code.map_err(err),
                pasted = rx.recv() => match pasted {
                    Some(url) => auth::extract_code(&url).map_err(err),
                    None => Err("sign-in cancelled".to_owned()),
                },
            }
        })
        .await
        .unwrap_or_else(|_| Err("timed out waiting for the browser sign-in".into()));
        self.state.lock().unwrap().sign_in = None;

        let token = auth::exchange_code(&auth::http_client(), &creds, &result?).await.map_err(err)?;
        TokenStore::new(&self.data_dir).save(&token).map_err(err)?;
        self.stop_account_monitor(); // restarts with the new token on the next accounts load
        Ok(session::list_accounts(&creds, &token).await.map_err(err)?.len())
    }

    /// Completes a pending sign-in with the URL the browser was redirected to.
    pub fn submit_sign_in_url(&self, url: String) -> Res<()> {
        auth::extract_code(&url).map_err(err)?;
        let tx = self.state.lock().unwrap().sign_in.clone().ok_or("no sign-in in progress")?;
        tx.try_send(url).map_err(|_| "sign-in is no longer waiting".to_owned())
    }

    pub fn cancel_sign_in(&self) {
        self.state.lock().unwrap().sign_in = None;
    }

    pub fn sign_out(&self) -> Res<()> {
        if self.any_running() {
            return Err("stop the copier before signing out".into());
        }
        self.stop_account_monitor();
        TokenStore::new(&self.data_dir).clear().map_err(err)
    }

    /// Starts the live balance monitor unless it is already running. Needs a
    /// Tokio runtime (called from async commands).
    pub fn ensure_account_monitor(&self) {
        let mut slot = self.monitor.lock().unwrap();
        if slot.as_ref().is_some_and(|h| !h.is_finished()) {
            return;
        }
        let (data_dir, sink) = (self.data_dir.clone(), self.sink.clone());
        let hub = self.hub.clone();
        *slot = Some(tokio::spawn(async move { crate::monitor::run(&data_dir, sink, hub).await }));
    }

    pub fn stop_account_monitor(&self) {
        if let Some(h) = self.monitor.lock().unwrap().take() {
            h.abort();
        }
    }

    // ---- trade history ----------------------------------------------------

    /// Runs `f` on the history database (opened on first use). Failures are
    /// reported once in the activity log; copying goes on without history.
    fn with_history<T>(&self, f: impl FnOnce(&History) -> copier_core::Result<T>) -> Option<T> {
        let result = {
            let mut slot = self.history.lock().unwrap();
            if slot.is_none() {
                match History::open(&self.data_dir) {
                    Ok(h) => *slot = Some(h),
                    Err(e) => return self.history_failed(e.to_string()),
                }
            }
            f(slot.as_ref().unwrap())
        };
        result.map_err(|e| self.history_failed::<()>(e.to_string())).ok()
    }

    fn history_failed<T>(&self, error: String) -> Option<T> {
        let reported = self
            .state
            .lock()
            .unwrap()
            .activity
            .iter()
            .rev()
            .take(50)
            .any(|e| matches!(&e.event, EngineEvent::Warning { message } if message.starts_with("trade history")));
        if !reported {
            self.push_activity(EngineEvent::Warning { message: format!("trade history unavailable: {error}") });
        }
        None
    }

    /// Copies, missed copies and stats for the History page.
    /// Closed trades and realized P/L from cTrader's deal history for the
    /// master and followers, with the copier's records (copy links, slippage,
    /// latency, missed copies) from history.db.
    pub async fn trade_history(&self, query: TradeHistoryQuery) -> Res<TradeHistory> {
        let settings = self.settings()?.ok_or("set up the master and followers first")?;
        // Every set: its master, then its followers.
        let mut scope: Vec<(i64, bool)> = settings.sets.iter().flat_map(|set| set.logins().map(move |l| (l, l != set.master))).collect();
        if let Some(login) = query.account {
            scope.retain(|(l, _)| *l == login);
        }
        let now = now_ms();
        let since = match query.period {
            Period::Today => copier_core::engine::risk::prague_day_start_ms(now),
            Period::Week => now - 7 * 86_400_000,
        };
        let read = self.read_clients().await?;
        let mut accounts = Vec::new();
        for (login, is_follower) in scope {
            let Some((id, client)) = read.ids.get(&login).and_then(|id| Some((*id, read.clients.get(id)?.clone()))) else { continue };
            let deals = client.deals(id, since, now + 60_000).await.map_err(err)?;
            let closed = trades::closed_trades(id, &deals);
            let trades = self.resolve_symbols(&client, id, closed).await;
            accounts.push(AccountTrades { login, is_follower, trades });
        }
        let records = self.with_history(|h| {
            let live = h.query(&HistoryQuery { mode: Mode::Live, follower: None, since_ms: Some(since) })?;
            let dry = h.query(&HistoryQuery { mode: Mode::DryRun, follower: None, since_ms: Some(since) })?;
            Ok((live.copies, live.skips.into_iter().chain(dry.skips).collect::<Vec<_>>()))
        });
        let (mut copies, mut skips) = records.unwrap_or_default();
        if let Some(login) = query.account
            && settings.follower(login).is_some()
        {
            copies.retain(|c| c.follower_login == login);
            skips.retain(|s| s.follower_login == login);
        }
        Ok(trades::build(since, accounts, &copies, skips))
    }

    /// The monitor's connection; waits for it briefly if it is still connecting.
    async fn read_clients(&self) -> Res<crate::monitor::ReadClients> {
        self.ensure_account_monitor();
        for _ in 0..40 {
            if let Some(r) = self.hub.read().unwrap().clone() {
                return Ok(r);
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        Err("still connecting to cTrader; try again in a moment".into())
    }

    /// Symbol names and lots for closed trades (looked up once per symbol).
    async fn resolve_symbols(&self, client: &Client, account_id: i64, trades: Vec<ClosedTrade>) -> Vec<(ClosedTrade, String, f64)> {
        let missing: Vec<i64> = {
            let cache = self.symbols.lock().unwrap();
            let mut ids: Vec<i64> = trades.iter().map(|t| t.symbol_id).filter(|s| !cache.contains_key(&(account_id, *s))).collect();
            ids.sort_unstable();
            ids.dedup();
            ids
        };
        if !missing.is_empty() {
            let names: HashMap<i64, String> = client
                .symbol_list(account_id)
                .await
                .map(|l| l.into_iter().filter_map(|s| Some((s.symbol_id, s.symbol_name?))).collect())
                .unwrap_or_default();
            let specs: HashMap<i64, SymbolSpec> = client
                .symbols_by_id(account_id, missing.clone())
                .await
                .map(|l| l.iter().filter_map(SymbolSpec::from_proto).map(|s| (s.symbol_id, s)).collect())
                .unwrap_or_default();
            let mut cache = self.symbols.lock().unwrap();
            for id in missing {
                let name = names.get(&id).cloned().unwrap_or_else(|| format!("symbol #{id}"));
                cache.insert((account_id, id), (name, specs.get(&id).cloned()));
            }
        }
        let cache = self.symbols.lock().unwrap();
        trades
            .into_iter()
            .map(|t| {
                let (name, spec) = cache.get(&(account_id, t.symbol_id)).cloned().unwrap_or_else(|| (format!("symbol #{}", t.symbol_id), None));
                let lots = spec.as_ref().map_or(0.0, |s| s.volume_to_lots(t.volume));
                (t, name, lots)
            })
            .collect()
    }

    // ---- accounts & settings --------------------------------------------

    /// Accessible accounts with balance and type.
    pub async fn accounts(&self) -> Res<Vec<AccountSummary>> {
        self.ensure_account_monitor();
        let creds = self.credentials()?;
        let token = session::valid_token(&self.data_dir, &creds).await.map_err(err)?;
        let accounts = session::list_accounts(&creds, &token).await.map_err(err)?;
        let mut by_env: HashMap<Environment, Vec<&AccountInfo>> = HashMap::new();
        for a in &accounts {
            by_env.entry(a.environment()).or_default().push(a);
        }
        let mut out = Vec::new();
        for (env, list) in by_env {
            let (client, _events) = session::connect_app(env, &creds).await.map_err(err)?;
            for a in list {
                let trader = async {
                    client.authorize_account(a.ctid_trader_account_id, &token.access_token).await?;
                    client.trader(a.ctid_trader_account_id).await
                }
                .await;
                let mut summary = AccountSummary {
                    login: a.trader_login,
                    ctid_trader_account_id: a.ctid_trader_account_id,
                    environment: env,
                    broker: a.broker.clone(),
                    account_type: "HEDGED".into(),
                    balance: None,
                    equity: None,
                    open_positions: None,
                    currency: None,
                    leverage: None,
                    error: None,
                };
                match trader {
                    Ok(t) => {
                        summary.currency = client.asset_name(a.ctid_trader_account_id, t.deposit_asset_id).await.ok().flatten();
                        let balance = api::money(t.balance, t.money_digits);
                        summary.balance = Some(balance);
                        if let Ok(u) = client.unrealized(a.ctid_trader_account_id).await {
                            summary.equity = Some(balance + u.pnl);
                            summary.open_positions = Some(u.positions);
                        }
                        summary.leverage = t.leverage_in_cents.map(|l| l / 100);
                        summary.account_type = account_type(t.account_type).into();
                    }
                    Err(e) => summary.error = Some(e.to_string()),
                }
                out.push(summary);
            }
            client.close();
        }
        out.sort_by_key(|a| a.login);
        Ok(out)
    }

    pub fn settings(&self) -> Res<Option<CopierSettings>> {
        CopierSettings::load_optional(&self.data_dir).map_err(err)
    }

    /// Saves settings. They take effect the next time the copier starts.
    pub fn save_settings(&self, settings: CopierSettings) -> Res<()> {
        settings.save(&self.data_dir).map_err(err)
    }

    pub fn overview(&self) -> Overview {
        Overview {
            data_dir: self.data_dir.display().to_string(),
            secret_storage: secrets::storage_for(&self.data_dir),
            credentials: self.credentials_info(),
            signed_in: self.signed_in(),
            token: self.token_status(),
            settings: self.settings().ok().flatten(),
            statuses: self.statuses(),
        }
    }

    // ---- copier lifecycle -----------------------------------------------

    pub fn status(&self, master: i64) -> CopierStatus {
        self.state.lock().unwrap().status(master)
    }

    /// Every configured set's status, plus any set still running that was removed from the settings.
    pub fn statuses(&self) -> Vec<CopierStatus> {
        let masters: Vec<i64> = self.settings().ok().flatten().map(|s| s.sets.iter().map(|s| s.master).collect()).unwrap_or_default();
        let st = self.state.lock().unwrap();
        let mut out: Vec<CopierStatus> = masters.iter().map(|&m| st.status(m)).collect();
        out.extend(st.runs.values().filter(|r| !masters.contains(&r.status.master) && r.status.state != RunState::Stopped).map(|r| r.status.clone()));
        out
    }

    pub fn any_running(&self) -> bool {
        self.state.lock().unwrap().runs.values().any(|r| r.status.state != RunState::Stopped)
    }

    pub fn snapshots(&self) -> Vec<SetSnapshot> {
        self.state.lock().unwrap().runs.values().map(|r| SetSnapshot { master: r.status.master, snapshot: r.snapshot.clone() }).collect()
    }

    pub fn activity(&self) -> Vec<ActivityEntry> {
        self.state.lock().unwrap().activity.iter().cloned().collect()
    }

    fn set_status(&self, status: CopierStatus) {
        let status = self.state.lock().unwrap().set_status(status);
        self.sink.status(&status);
    }

    fn push_activity(&self, event: EngineEvent) {
        let entry = {
            let mut st = self.state.lock().unwrap();
            let entry = ActivityEntry { id: st.next_id, time_ms: now_ms(), event };
            st.next_id += 1;
            st.activity.push_back(entry.clone());
            while st.activity.len() > ACTIVITY_LIMIT {
                st.activity.pop_front();
            }
            entry
        };
        append_activity(&self.data_dir, &entry);
        self.sink.activity(&entry);
    }

    /// Starts one copy set (by its master's login), in dry run unless `live`.
    pub async fn start(&self, master: i64, live: bool) -> Res<CopierStatus> {
        let settings = self.settings()?.ok_or("set up a master and its followers first")?;
        let set = settings.set(master).cloned().ok_or_else(|| format!("there is no copy set with master {master}"))?;
        let mode = if live { Mode::Live } else { Mode::DryRun };
        let starting = {
            let mut st = self.state.lock().unwrap();
            match st.status(master).state {
                RunState::Stopped => {}
                RunState::Stopping => return Err("this set is still stopping".into()),
                RunState::Starting | RunState::Running => return Err("this set is already running".into()),
            }
            st.run(master).stop_requested = false;
            st.set_status(CopierStatus { master, state: RunState::Starting, mode: Some(mode), error: None, started_at_ms: None, seq: 0 })
        };
        self.sink.status(&starting);

        match self.launch(set, mode).await {
            Ok(()) => Ok(self.mark_running(master, mode)),
            Err(e) => {
                self.set_status(CopierStatus::stopped(master, Some(e.clone())));
                Err(e)
            }
        }
    }

    async fn launch(&self, settings: CopySet, mode: Mode) -> Res<()> {
        let creds = self.credentials()?;
        let token = session::valid_token(&self.data_dir, &creds).await.map_err(err)?;
        let accounts = session::list_accounts(&creds, &token).await.map_err(err)?;
        let resolved = settings.resolve(&accounts).map_err(err)?;
        let session = Session::open(&creds, &token, &resolved.all()).await.map_err(err)?;
        for w in &session.warnings {
            self.push_activity(EngineEvent::Warning { message: w.clone() });
        }
        let Session { clients, events, .. } = session;

        let (out_tx, mut out_rx) = mpsc::unbounded_channel();
        let svc = self.clone();
        tokio::spawn(async move {
            while let Some(ev) = out_rx.recv().await {
                // Copy records go to the history database, everything else to the activity log.
                if let EngineEvent::History { record } = &ev {
                    svc.with_history(|h| h.record(record));
                } else {
                    svc.push_activity(ev);
                }
            }
        });

        let setup = EngineSetup {
            mode,
            master_account_id: resolved.master.ctid_trader_account_id,
            master_login: settings.master,
            followers: resolved
                .followers
                .iter()
                .map(|(a, s)| FollowerAccount { account_id: a.ctid_trader_account_id, login: s.login, settings: s.clone() })
                .collect(),
            clients,
        };
        let follower_logins: Vec<i64> = setup.followers.iter().map(|f| f.login).collect();
        let engine = Engine::start(setup, out_tx).await.map_err(err)?;
        let snapshot = engine.snapshot();
        self.with_history(|h| h.reconcile_at_start(&snapshot, &follower_logins, now_ms()));
        let connector = session::SessionConnector { data_dir: self.data_dir.clone(), creds, accounts: resolved.all() };
        self.run_engine(settings.master, engine, events, connector);
        Ok(())
    }

    /// Runs a started engine in the background (reconnecting as needed) and keeps the UI updated.
    pub fn run_engine(&self, master: i64, engine: Engine, events: mpsc::UnboundedReceiver<copier_core::ServerEvent>, connector: impl runner::Connector) {
        let (snap_tx, mut snap_rx) = watch::channel(engine.snapshot());
        let svc = self.clone();
        tokio::spawn(async move {
            loop {
                let snapshot = snap_rx.borrow_and_update().clone();
                svc.state.lock().unwrap().run(master).snapshot = snapshot.clone();
                svc.sink.snapshot(&SetSnapshot { master, snapshot });
                if snap_rx.changed().await.is_err() {
                    break;
                }
            }
            // The engine is gone (stopped or failed): nothing is tracked any more.
            let snapshot = EngineSnapshot::default();
            svc.state.lock().unwrap().run(master).snapshot = snapshot.clone();
            svc.sink.snapshot(&SetSnapshot { master, snapshot });
        });

        let handle = runner::spawn_supervised(engine, events, connector, Some(snap_tx));
        let (stop_tx, stop_rx) = oneshot::channel::<()>();
        self.arm_stop(master, stop_tx, handle.commands());
        let svc = self.clone();
        tokio::spawn(async move {
            let result = handle
                .run_until(async {
                    let _ = stop_rx.await;
                })
                .await;
            {
                let mut st = svc.state.lock().unwrap();
                let run = st.run(master);
                run.stop = None;
                run.commands = None;
            }
            let error = result.err().map(|e| format!("copier stopped (set of master {master}): {e}"));
            if let Some(e) = &error {
                svc.push_activity(EngineEvent::Warning { message: e.clone() });
            }
            svc.set_status(CopierStatus::stopped(master, error));
        });
    }

    /// Asks GitHub whether a newer release exists.
    pub async fn check_for_update(&self) -> Res<UpdateStatus> {
        let check = copier_core::update::check(&auth::http_client(), UPDATE_REPO, app_version()).await.map_err(err)?;
        let mut updates = self.updates.lock().await;
        updates.latest = check.latest;
        Ok(update_status(&updates))
    }

    /// Installs the release found by the last check over the app's own file.
    /// The running app carries on; the new version is used from the next start.
    pub async fn install_update(&self) -> Res<UpdateStatus> {
        // Held throughout, so two installs can't overlap.
        let mut updates = self.updates.lock().await;
        let status = update_status(&updates);
        if status.ready {
            return Ok(status);
        }
        let release = updates.latest.clone().filter(|_| status.installable).ok_or("there is no update this app can install itself")?;
        let exe = app_file().ok_or("could not find the app's own file")?;
        self_update::install(&release, exe).await.map_err(err)?;
        updates.installed = Some(release.version);
        Ok(update_status(&updates))
    }

    /// Panic button: closes every copy, cancels pending copies and pauses
    /// copying (in dry-run this is simulated like everything else).
    pub fn panic(&self, master: i64) -> Res<()> {
        let commands = self.state.lock().unwrap().runs.get(&master).and_then(|r| r.commands.clone()).ok_or("this set is not running")?;
        commands.send(runner::Command::Panic).map_err(|_| "this set is not running".to_owned())
    }

    /// Asks the copier to stop; the status becomes `stopped` once it has.
    /// Stops the copier. Reports "stopping" at once; the run ends (and the
    /// status becomes "stopped") as soon as the current event is handled.
    /// Also works while the copier is still starting.
    pub fn stop(&self, master: i64) -> CopierStatus {
        let status = {
            let mut st = self.state.lock().unwrap();
            let current = st.status(master);
            if matches!(current.state, RunState::Starting | RunState::Running) {
                let run = st.run(master);
                run.stop_requested = true;
                if let Some(tx) = run.stop.take() {
                    let _ = tx.send(());
                }
                st.set_status(CopierStatus { state: RunState::Stopping, ..current });
            }
            st.status(master)
        };
        self.sink.status(&status);
        status
    }

    /// Stops every running set (quitting the app).
    pub fn stop_all(&self) {
        let masters: Vec<i64> = self.state.lock().unwrap().runs.keys().copied().collect();
        for master in masters {
            self.stop(master);
        }
    }

    /// Makes a started engine stoppable; stops it at once if Stop was
    /// pressed while it was starting.
    fn arm_stop(&self, master: i64, stop: oneshot::Sender<()>, commands: runner::CommandSender) {
        let mut st = self.state.lock().unwrap();
        let run = st.run(master);
        if run.stop_requested {
            let _ = stop.send(());
        } else {
            run.stop = Some(stop);
            run.commands = Some(commands);
        }
    }

    /// After a successful launch: running, unless Stop was pressed meanwhile
    /// or the run already ended.
    fn mark_running(&self, master: i64, mode: Mode) -> CopierStatus {
        let status = {
            let mut st = self.state.lock().unwrap();
            if st.status(master).state == RunState::Starting {
                st.set_status(CopierStatus { master, state: RunState::Running, mode: Some(mode), error: None, started_at_ms: Some(now_ms()), seq: 0 });
            }
            st.status(master)
        };
        self.sink.status(&status);
        status
    }
}

fn update_status(updates: &Updates) -> UpdateStatus {
    let check = copier_core::update::compare(app_version(), updates.latest.clone());
    let latest = updates.latest.as_ref();
    UpdateStatus {
        ready: latest.is_some_and(|l| updates.installed.as_ref() == Some(&l.version)),
        // A development build must not replace itself with a release.
        installable: check.update_available && !cfg!(debug_assertions) && latest.is_some_and(self_update::installable),
        check,
    }
}

/// Loads the last `ACTIVITY_LIMIT` entries from the log file (skipping
/// unreadable lines) and trims the file if it has grown too large.
fn load_activity(data_dir: &Path) -> VecDeque<ActivityEntry> {
    let path = data_dir.join(ACTIVITY_FILE);
    let Ok(text) = std::fs::read_to_string(&path) else { return VecDeque::new() };
    let mut entries: VecDeque<ActivityEntry> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    while entries.len() > ACTIVITY_LIMIT {
        entries.pop_front();
    }
    if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > ACTIVITY_FILE_MAX_BYTES {
        let trimmed: String = entries.iter().filter_map(|e| serde_json::to_string(e).ok()).map(|l| l + "\n").collect();
        let _ = std::fs::write(&path, trimmed);
    }
    entries
}

fn append_activity(data_dir: &Path, entry: &ActivityEntry) {
    use std::io::Write;
    let Ok(line) = serde_json::to_string(entry) else { return };
    let _ = std::fs::create_dir_all(data_dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(data_dir.join(ACTIVITY_FILE)) {
        let _ = writeln!(f, "{line}");
    }
}

fn account_type(value: Option<i32>) -> &'static str {
    use copier_core::proto::ProtoOaAccountType as T;
    match value.and_then(|v| T::try_from(v).ok()) {
        Some(T::Hedged) | None => "HEDGED",
        Some(T::Netted) => "NETTED",
        Some(T::SpreadBetting) => "SPREAD BETTING",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use copier_core::engine::settings::FollowerSettings;

    #[derive(Default)]
    struct Recorder {
        activity: Mutex<Vec<ActivityEntry>>,
        statuses: Mutex<Vec<CopierStatus>>,
    }

    impl Sink for Recorder {
        fn activity(&self, entry: &ActivityEntry) {
            self.activity.lock().unwrap().push(entry.clone());
        }
        fn snapshot(&self, _snapshot: &SetSnapshot) {}
        fn status(&self, status: &CopierStatus) {
            self.statuses.lock().unwrap().push(status.clone());
        }
    }

    fn service() -> (CopierService, Arc<Recorder>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let rec = Arc::new(Recorder::default());
        (CopierService::new(dir.path().to_path_buf(), rec.clone()), rec, dir)
    }

    const MASTER: i64 = 5_100_001;

    fn settings() -> CopierSettings {
        CopierSettings::single(MASTER, vec![FollowerSettings::new(5_100_002)])
    }

    fn running(svc: &CopierService, master: i64, state: RunState, seq: u64) {
        let mut st = svc.state.lock().unwrap();
        st.seq = seq;
        st.run(master).status = CopierStatus { master, state, mode: Some(Mode::DryRun), error: None, started_at_ms: Some(1), seq };
    }

    #[test]
    fn history_is_stored_in_the_data_folder() {
        use copier_core::engine::HistoryEvent;
        let (svc, rec, dir) = service();
        let q = HistoryQuery { mode: Mode::Live, follower: None, since_ms: None };
        let skipped = HistoryEvent::CopySkipped {
            mode: Mode::Live,
            follower_login: 5_100_002,
            master_position_id: 7,
            symbol: Some("US100.cash".into()),
            reason: "max open positions (5) reached".into(),
            time_ms: 1_000,
        };
        assert!(svc.with_history(|h| h.record(&skipped)).is_some());
        let report = svc.with_history(|h| h.query(&q)).unwrap();
        assert_eq!((report.skips.len(), report.total.missed), (1, 1));
        assert!(dir.path().join(copier_core::history::FILE).exists());
        assert!(rec.activity.lock().unwrap().is_empty(), "history records stay out of the activity log");
    }

    #[tokio::test]
    async fn start_needs_an_existing_set() {
        let (svc, rec, _dir) = service();
        assert!(svc.start(MASTER, false).await.unwrap_err().contains("master"));
        svc.save_settings(settings()).unwrap();
        assert!(svc.start(42, true).await.unwrap_err().contains("no copy set with master 42"));
        assert!(rec.statuses.lock().unwrap().is_empty(), "never reached the starting state");
    }

    #[test]
    fn every_set_has_a_status() {
        let (svc, _rec, _dir) = service();
        let mut s = settings();
        s.sets.push(CopySet::new(6_100_001, vec![FollowerSettings::new(6_100_002)]));
        svc.save_settings(s).unwrap();
        running(&svc, 6_100_001, RunState::Running, 3);
        let statuses = svc.statuses();
        assert_eq!(statuses.iter().map(|s| (s.master, s.state)).collect::<Vec<_>>(), vec![(MASTER, RunState::Stopped), (6_100_001, RunState::Running)]);
        assert!(svc.any_running());
    }

    #[tokio::test]
    async fn start_without_credentials_reports_and_returns_to_stopped() {
        if std::env::var_os(ENV_CLIENT_ID).is_some() {
            return; // credentials from the environment would make this hit the network
        }
        let (svc, rec, _dir) = service();
        svc.save_settings(settings()).unwrap();
        let e = svc.start(MASTER, false).await.unwrap_err();
        assert!(e.contains("credentials"), "{e}");
        let statuses = rec.statuses.lock().unwrap().clone();
        assert_eq!(statuses.first().map(|s| s.state), Some(RunState::Starting));
        assert_eq!(statuses.first().and_then(|s| s.mode), Some(Mode::DryRun));
        assert_eq!(statuses.last().map(|s| s.state), Some(RunState::Stopped));
        assert!(statuses.windows(2).all(|w| w[0].seq < w[1].seq), "every status is newer than the last: {statuses:?}");
        assert!(statuses.iter().all(|s| s.master == MASTER));
        assert!(svc.status(MASTER).error.unwrap().contains("credentials"));
    }

    #[test]
    fn credentials_saved_without_exposing_the_secret() {
        if std::env::var_os(ENV_CLIENT_ID).is_some() {
            return;
        }
        let (svc, _rec, _dir) = service();
        assert_eq!(svc.credentials_info().source, CredentialsSource::None);
        let input = |secret: Option<&str>| CredentialsInput {
            client_id: " 123_abc ".into(),
            client_secret: secret.map(Into::into),
            redirect_uri: "http://localhost:8765/callback".into(),
        };
        assert!(svc.save_credentials(input(None)).unwrap_err().contains("secret"));
        svc.save_credentials(input(Some("s3cret"))).unwrap();
        let info = svc.credentials_info();
        assert_eq!(info.source, CredentialsSource::File);
        assert_eq!(info.client_id, "123_abc");
        assert!(info.has_secret);
        assert!(!serde_json::to_string(&info).unwrap().contains("s3cret"));
        // Saving again without a secret keeps the stored one.
        svc.save_credentials(CredentialsInput { client_id: "456".into(), ..input(None) }).unwrap();
        assert_eq!(AppCredentials::load_saved(svc.data_dir()).unwrap().unwrap().client_secret, "s3cret");
    }

    #[test]
    fn settings_roundtrip_and_validation() {
        let (svc, _rec, _dir) = service();
        assert_eq!(svc.settings().unwrap(), None);
        svc.save_settings(settings()).unwrap();
        assert_eq!(svc.settings().unwrap(), Some(settings()));
        let bad = CopierSettings::single(1, vec![FollowerSettings::new(1)]);
        assert!(svc.save_settings(bad).is_err());
    }

    #[test]
    fn activity_is_capped_and_numbered() {
        let (svc, rec, _dir) = service();
        for i in 0..ACTIVITY_LIMIT + 5 {
            svc.push_activity(EngineEvent::Warning { message: i.to_string() });
        }
        let all = svc.activity();
        assert_eq!(all.len(), ACTIVITY_LIMIT);
        assert_eq!(all[0].id, 6, "oldest entries dropped");
        assert_eq!(rec.activity.lock().unwrap().len(), ACTIVITY_LIMIT + 5);
        let json = serde_json::to_value(&all[0]).unwrap();
        assert_eq!(json["type"], "warning");
        assert!(json["timeMs"].as_i64().unwrap() > 0);
    }

    #[test]
    fn activity_is_saved_and_reloaded_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let rec = Arc::new(Recorder::default());
        let svc = CopierService::new(dir.path().to_path_buf(), rec.clone());
        svc.push_activity(EngineEvent::Warning { message: "first".into() });
        svc.push_activity(EngineEvent::Notice { login: 7, kind: copier_core::engine::planner::NoticeKind::Skipped, message: "second".into() });
        svc.push_activity(EngineEvent::Reconnecting { attempt: 1, delay_secs: 1, reason: "lost".into() });
        let before = svc.activity();
        drop(svc);

        // A garbage line must not break loading.
        use std::io::Write;
        writeln!(std::fs::OpenOptions::new().append(true).open(dir.path().join(ACTIVITY_FILE)).unwrap(), "not json").unwrap();

        let svc = CopierService::new(dir.path().to_path_buf(), rec);
        assert_eq!(svc.activity(), before);
        svc.push_activity(EngineEvent::Warning { message: "after restart".into() });
        assert_eq!(svc.activity().last().unwrap().id, before.last().unwrap().id + 1, "ids continue");
    }

    #[test]
    fn submit_sign_in_url_validates_and_needs_a_pending_sign_in() {
        let (svc, _rec, _dir) = service();
        assert!(svc.submit_sign_in_url("https://example.com/cb".into()).unwrap_err().contains("code"));
        assert!(svc.submit_sign_in_url("https://example.com/cb?code=abc".into()).unwrap_err().contains("no sign-in"));
    }

    #[test]
    fn overview_reports_token_expiry_without_the_token() {
        let (svc, _rec, dir) = service();
        assert_eq!(svc.overview().token, None);
        TokenStore::new(dir.path())
            .save(&auth::TokenSet { access_token: "secret-access".into(), refresh_token: "secret-refresh".into(), expires_at: 1_800_000_000 })
            .unwrap();
        let overview = svc.overview();
        assert_eq!(overview.token, Some(TokenStatus { expires_at_ms: 1_800_000_000_000, renew_within_days: 7 }));
        let json = serde_json::to_string(&overview).unwrap();
        assert!(json.contains("\"expiresAtMs\":1800000000000"), "{json}");
        assert!(!json.contains("secret-access") && !json.contains("secret-refresh"), "tokens must never be sent to the UI");
    }

    #[tokio::test]
    async fn an_installed_update_waits_for_a_restart() {
        let (svc, _rec, _dir) = service();
        assert!(svc.install_update().await.unwrap_err().contains("no update"), "nothing found yet");
        let release = ReleaseInfo { version: "99.0.0".into(), url: "u".into(), notes: String::new(), published_at: None, assets: Vec::new() };
        *svc.updates.lock().await = Updates { latest: Some(release), installed: None };
        assert!(svc.install_update().await.unwrap_err().contains("no update"), "no files for this platform: download page only");
        svc.updates.lock().await.installed = Some("99.0.0".into());
        let status = svc.install_update().await.unwrap();
        assert!(status.ready && status.check.update_available);
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!((&json["latest"]["version"], &json["ready"], &json["updateAvailable"]), (&"99.0.0".into(), &true.into(), &true.into()));
    }

    #[test]
    fn package_json_version_matches_cargo() {
        let pkg: serde_json::Value = serde_json::from_str(include_str!("../../package.json")).unwrap();
        assert_eq!(pkg["version"], app_version(), "run scripts/bump-version.sh to keep versions in sync");
        copier_core::update::Version::parse(app_version()).expect("app version is X.Y.Z");
    }

    #[test]
    fn stop_reports_stopping_at_once_and_signals_the_run() {
        let (svc, rec, _dir) = service();
        let (tx, mut rx) = oneshot::channel();
        let (cmd_tx, _cmd_rx) = mpsc::unbounded_channel();
        running(&svc, MASTER, RunState::Running, 5);
        svc.arm_stop(MASTER, tx, cmd_tx);
        // Another set keeps running.
        running(&svc, 6_100_001, RunState::Running, 5);

        let status = svc.stop(MASTER);
        assert_eq!((status.master, status.state, status.mode, status.seq), (MASTER, RunState::Stopping, Some(Mode::DryRun), 6), "numbered after the previous status");
        assert_eq!(rec.statuses.lock().unwrap().last().map(|s| s.state), Some(RunState::Stopping), "the UI hears it right away");
        assert!(rx.try_recv().is_ok(), "the run is told to stop");
        assert_eq!(svc.status(6_100_001).state, RunState::Running, "only this set stops");
        // Pressing again changes nothing (and doesn't fail).
        assert_eq!(svc.stop(MASTER).state, RunState::Stopping);
    }

    #[test]
    fn stop_while_starting_stops_the_engine_as_soon_as_it_runs() {
        let (svc, _rec, _dir) = service();
        running(&svc, MASTER, RunState::Starting, 0);
        assert_eq!(svc.stop(MASTER).state, RunState::Stopping);

        // Start-up finishes afterwards: the engine is stopped at once…
        let (tx, mut rx) = oneshot::channel();
        let (cmd_tx, _cmd_rx) = mpsc::unbounded_channel();
        svc.arm_stop(MASTER, tx, cmd_tx);
        assert!(rx.try_recv().is_ok());
        assert!(svc.state.lock().unwrap().run(MASTER).commands.is_none());
        // …and the copier is never reported as running.
        assert_eq!(svc.mark_running(MASTER, Mode::DryRun).state, RunState::Stopping);
    }

    #[tokio::test]
    async fn start_is_refused_while_stopping() {
        let (svc, _rec, _dir) = service();
        svc.save_settings(settings()).unwrap();
        running(&svc, MASTER, RunState::Stopping, 1);
        assert!(svc.start(MASTER, false).await.unwrap_err().contains("still stopping"));
    }

    #[test]
    fn panic_needs_a_running_copier() {
        let (svc, _rec, _dir) = service();
        assert!(svc.panic(MASTER).unwrap_err().contains("not running"));
    }

    #[test]
    fn sign_out_clears_token() {
        let (svc, _rec, dir) = service();
        TokenStore::new(dir.path())
            .save(&auth::TokenSet { access_token: "a".into(), refresh_token: "r".into(), expires_at: i64::MAX })
            .unwrap();
        assert!(svc.signed_in());
        svc.sign_out().unwrap();
        assert!(!svc.signed_in());
    }
}
