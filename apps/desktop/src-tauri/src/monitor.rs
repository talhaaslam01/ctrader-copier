//! Live figures for the account cards: balance, equity, today's P/L and the
//! FTMO loss limits of every account (master included), whether the copier
//! runs or not.
//!
//! Keeps its own connection, independent of the copier: asks cTrader for each
//! account's unrealized P/L every second, takes balance changes from trader
//! updates and deals, reads each account's start-of-day balance and first
//! deposit (the FTMO account size), and reconnects on its own. The connection
//! is shared ([`Hub`]) for other read-only requests such as the trade history.
//! While positions are open it also follows their symbols' prices, to show how
//! many pips or points they are in profit or loss.
//! Only read-only requests.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use copier_core::api::{Unrealized, money};
use copier_core::copy::{PriceMove, from_relative_units};
use copier_core::engine::catalog::SymbolCatalog;
use copier_core::engine::risk::{self, AccountSizeSource, RiskLimits, RiskStatus};
use copier_core::engine::settings::{CopierSettings, FollowerSettings};
use copier_core::{AppCredentials, Client, Environment, EventReceiver, ServerEvent, proto, session};
use serde::Serialize;

use crate::service::Sink;

/// How often equity is refreshed.
pub const POLL: Duration = Duration::from_secs(1);
/// Balances are re-read at least this often (in polls), besides on deals.
const BALANCE_EVERY: u32 = 60;
/// Wait before reconnecting (or retrying while signed out).
const RETRY: Duration = Duration::from_secs(10);

/// One account's live figures.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountLive {
    pub login: i64,
    pub balance: f64,
    pub equity: f64,
    pub open_positions: usize,
    /// FTMO limits and today's start, once the start-of-day balance and the
    /// account size are known.
    pub risk: Option<RiskStatus>,
    /// How far the open positions are in profit, per symbol.
    pub moves: Vec<SymbolMove>,
}

/// Price distance from entry to now, positive in profit.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolMove {
    pub symbol: String,
    /// Volume-weighted over the symbol's positions.
    #[serde(flatten)]
    pub price_move: PriceMove,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct OpenPosition {
    symbol_id: i64,
    buy: bool,
    volume: i64,
    entry: f64,
}

impl OpenPosition {
    fn from_proto(p: &proto::ProtoOaPosition) -> Option<Self> {
        let t = &p.trade_data;
        Some(Self { symbol_id: t.symbol_id, buy: t.trade_side() == proto::ProtoOaTradeSide::Buy, volume: t.volume, entry: p.price? })
    }
}

/// Latest prices; an event only carries the side that changed.
#[derive(Debug, Clone, Copy, Default)]
struct Quote {
    bid: Option<f64>,
    ask: Option<f64>,
}

/// The monitor's connection, for other read-only requests while it is up.
#[derive(Clone)]
pub struct ReadClients {
    /// Client per trading account (ctid account id), already authorized.
    pub clients: HashMap<i64, Client>,
    /// Login → ctid account id.
    pub ids: HashMap<i64, i64>,
}

pub type Hub = Arc<std::sync::RwLock<Option<ReadClients>>>;

/// The FTMO basis of one account.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Basis {
    limits: RiskLimits,
    /// `account_size` from the settings, if set.
    size_override: Option<f64>,
}

/// The connection must be re-established.
#[derive(Debug, PartialEq)]
pub struct Reconnect(pub String);

/// What the monitor knows between polls (no I/O, so it can be unit-tested).
#[derive(Debug, Default)]
pub struct Tracker {
    /// ctid account id → login.
    logins: HashMap<i64, i64>,
    balances: HashMap<i64, f64>,
    stale: HashSet<i64>,
    /// Start-of-day balance and the day (Prague midnight, ms) it is for.
    day_start: HashMap<i64, (i64, f64)>,
    /// Account size found on cTrader (first deposit, or the balance as a fallback).
    size: HashMap<i64, (f64, AccountSizeSource)>,
    /// Limits per login from the settings (FTMO defaults for other accounts).
    basis: HashMap<i64, Basis>,
    positions: HashMap<i64, Vec<OpenPosition>>,
    /// Accounts whose positions may have changed since they were read.
    positions_due: HashSet<i64>,
    /// Symbols with live prices, per account.
    subscribed: HashMap<i64, HashSet<i64>>,
    quotes: HashMap<(i64, i64), Quote>,
    symbols: SymbolCatalog,
}

impl Tracker {
    pub fn new(accounts: impl IntoIterator<Item = (i64, i64)>) -> Self {
        let logins: HashMap<i64, i64> = accounts.into_iter().collect();
        let stale = logins.keys().copied().collect();
        Self { logins, stale, ..Self::default() }
    }

    /// Takes the followers' limits and account sizes from the settings; the
    /// master and other accounts use the FTMO defaults.
    pub fn set_settings(&mut self, settings: Option<&CopierSettings>) {
        self.basis = self
            .logins
            .values()
            .map(|&login| {
                let f = settings.and_then(|s| s.follower(login)).cloned().unwrap_or_else(|| FollowerSettings::new(login));
                (login, Basis { limits: f.risk_limits(), size_override: f.account_size })
            })
            .collect();
    }

    /// Funded accounts without a start-of-day balance for `day_ms` yet (an
    /// empty one is read once its first deposit arrives).
    pub fn needs_day_start(&self, day_ms: i64) -> Vec<i64> {
        let mut ids: Vec<i64> = self.funded().filter(|id| self.day_start.get(id).is_none_or(|(d, _)| *d != day_ms)).collect();
        ids.sort_unstable();
        ids
    }

    pub fn set_day_start(&mut self, account_id: i64, day_ms: i64, balance: f64) {
        self.day_start.insert(account_id, (day_ms, balance));
    }

    fn funded(&self) -> impl Iterator<Item = i64> + '_ {
        self.balances.iter().filter(|(_, b)| **b > 0.0).map(|(id, _)| *id)
    }

    /// Accounts whose size must still be looked up on cTrader.
    pub fn needs_size(&self) -> Vec<i64> {
        let mut ids: Vec<i64> = self
            .funded()
            .filter(|id| !self.size.contains_key(id) && self.override_for(*id).is_none())
            .collect();
        ids.sort_unstable();
        ids
    }

    pub fn set_size(&mut self, account_id: i64, size: f64, source: AccountSizeSource) {
        self.size.insert(account_id, (size, source));
    }

    pub fn balance(&self, account_id: i64) -> Option<f64> {
        self.balances.get(&account_id).copied()
    }

    fn override_for(&self, account_id: i64) -> Option<f64> {
        self.basis.get(self.logins.get(&account_id)?)?.size_override
    }

    fn risk(&self, account_id: i64, balance: f64, equity: f64) -> Option<RiskStatus> {
        let login = self.logins.get(&account_id)?;
        let basis = self.basis.get(login).copied().unwrap_or(Basis { limits: FollowerSettings::new(*login).risk_limits(), size_override: None });
        let (_, day_start_balance) = *self.day_start.get(&account_id)?;
        let (account_size, source) = match basis.size_override {
            Some(size) => (size, AccountSizeSource::Settings),
            None => *self.size.get(&account_id)?,
        };
        let mut status = risk::evaluate(risk::RiskInputs { balance, equity, day_start_balance, account_size }, basis.limits);
        status.account_size_source = source;
        Some(status)
    }

    /// Applies a pushed event: balance updates, deals (balance re-read on the
    /// next poll), or a reason to reconnect.
    pub fn on_event(&mut self, ev: &ServerEvent) -> Result<(), Reconnect> {
        match ev {
            ServerEvent::TraderUpdated(u) if self.logins.contains_key(&u.ctid_trader_account_id) => {
                self.balances.insert(u.ctid_trader_account_id, money(u.trader.balance, u.trader.money_digits));
                self.stale.remove(&u.ctid_trader_account_id);
            }
            ServerEvent::Execution(e) if e.deal.is_some() && self.logins.contains_key(&e.ctid_trader_account_id) => {
                self.stale.insert(e.ctid_trader_account_id);
                self.positions_due.insert(e.ctid_trader_account_id);
            }
            ServerEvent::Spot(e) => {
                let q = self.quotes.entry((e.ctid_trader_account_id, e.symbol_id)).or_default();
                q.bid = e.bid.map(|v| from_relative_units(v as i64)).or(q.bid);
                q.ask = e.ask.map(|v| from_relative_units(v as i64)).or(q.ask);
            }
            ServerEvent::ConnectionLost { reason } => return Err(Reconnect(format!("connection lost: {reason}"))),
            ServerEvent::ClientDisconnected(_) => return Err(Reconnect("disconnected by the server".into())),
            ServerEvent::AccountsTokenInvalidated(_) => return Err(Reconnect("access token invalidated".into())),
            ServerEvent::AccountDisconnected(_) => return Err(Reconnect("account disconnected".into())),
            _ => {}
        }
        Ok(())
    }

    /// Accounts whose balance must be (re-)read.
    pub fn stale(&self) -> Vec<i64> {
        let mut ids: Vec<i64> = self.stale.iter().copied().collect();
        ids.sort_unstable();
        ids
    }

    pub fn mark_all_stale(&mut self) {
        self.stale.extend(self.logins.keys().copied());
        self.positions_due.extend(self.logins.keys().copied());
    }

    /// Whether an account's positions must be read again, given how many are open.
    fn needs_positions(&self, account_id: i64, open: usize) -> bool {
        let known = self.positions.get(&account_id).map_or(0, Vec::len);
        known != open || (open > 0 && self.positions_due.contains(&account_id))
    }

    fn set_positions(&mut self, account_id: i64, positions: Vec<OpenPosition>) {
        self.positions.insert(account_id, positions);
        self.positions_due.remove(&account_id);
    }

    /// The symbols of an account's open positions.
    fn open_symbols(&self, account_id: i64) -> HashSet<i64> {
        self.positions.get(&account_id).into_iter().flatten().map(|p| p.symbol_id).collect()
    }

    /// Symbols without a name, spec or price yet are left out.
    fn moves(&self, account_id: i64) -> Vec<SymbolMove> {
        let mut out: Vec<SymbolMove> = self
            .open_symbols(account_id)
            .into_iter()
            .filter_map(|symbol_id| {
                let symbol = self.symbols.name(account_id, symbol_id)?.to_owned();
                let spec = self.symbols.spec(account_id, symbol_id)?;
                let quote = self.quotes.get(&(account_id, symbol_id))?;
                let (mut sum, mut volume) = (0.0, 0.0);
                for p in self.positions[&account_id].iter().filter(|p| p.symbol_id == symbol_id) {
                    // A buy closes at the bid, a sell at the ask.
                    let distance = if p.buy { quote.bid? - p.entry } else { p.entry - quote.ask? };
                    sum += distance * p.volume as f64;
                    volume += p.volume as f64;
                }
                Some(SymbolMove { symbol, price_move: spec.price_move(sum / volume)? })
            })
            .collect();
        out.sort_by(|a, b| a.symbol.cmp(&b.symbol));
        out
    }

    pub fn set_balance(&mut self, account_id: i64, balance: f64) {
        self.balances.insert(account_id, balance);
        self.stale.remove(&account_id);
    }

    /// Figures for the accounts whose balance is known, sorted by login.
    pub fn live(&self, unrealized: &HashMap<i64, Unrealized>) -> Vec<AccountLive> {
        let mut out: Vec<AccountLive> = self
            .balances
            .iter()
            .filter_map(|(id, &balance)| {
                let login = *self.logins.get(id)?;
                let u = unrealized.get(id).copied().unwrap_or_default();
                let equity = balance + u.pnl;
                Some(AccountLive { login, balance, equity, open_positions: u.positions, risk: self.risk(*id, balance, equity), moves: self.moves(*id) })
            })
            .collect();
        out.sort_by_key(|a| a.login);
        out
    }
}

/// Runs until aborted: connects, polls, reconnects after errors. While signed
/// out it just waits and retries.
pub async fn run(data_dir: &Path, sink: Arc<dyn Sink>, hub: Hub) {
    loop {
        // Errors are expected while signed out or offline; just try again shortly.
        let _ = watch(data_dir, &sink, &hub).await;
        *hub.write().unwrap() = None;
        tokio::time::sleep(RETRY).await;
    }
}

struct Connection {
    client: Client,
    events: EventReceiver,
    accounts: Vec<i64>,
}

async fn watch(data_dir: &Path, sink: &Arc<dyn Sink>, hub: &Hub) -> Result<(), String> {
    let creds = AppCredentials::load(data_dir).map_err(|e| e.to_string())?;
    let token = session::valid_token(data_dir, &creds).await.map_err(|e| e.to_string())?;
    let accounts = session::list_accounts(&creds, &token).await.map_err(|e| e.to_string())?;

    let mut by_env: HashMap<Environment, Vec<(i64, i64)>> = HashMap::new();
    for a in &accounts {
        if let Some(login) = a.trader_login {
            by_env.entry(a.environment()).or_default().push((a.ctid_trader_account_id, login));
        }
    }
    let mut conns = Vec::new();
    let mut known = Vec::new();
    for (env, list) in by_env {
        let (client, events) = session::connect_app(env, &creds).await.map_err(|e| e.to_string())?;
        let mut authorized = Vec::new();
        for (id, login) in list {
            // An account that can't be authorized is left out; the others still update.
            if client.authorize_account(id, &token.access_token).await.is_ok() {
                authorized.push(id);
                known.push((id, login));
            }
        }
        conns.push(Connection { client, events, accounts: authorized });
    }
    *hub.write().unwrap() = Some(ReadClients {
        clients: conns.iter().flat_map(|c| c.accounts.iter().map(|&id| (id, c.client.clone()))).collect(),
        ids: known.iter().map(|&(id, login)| (login, id)).collect(),
    });
    let result = poll(data_dir, &mut conns, Tracker::new(known), sink).await;
    for c in &conns {
        c.client.close();
    }
    result.map_err(|r| r.0)
}

async fn poll(data_dir: &Path, conns: &mut [Connection], mut tracker: Tracker, sink: &Arc<dyn Sink>) -> Result<(), Reconnect> {
    let mut ticks: u32 = 0;
    let mut last: Vec<AccountLive> = Vec::new();
    loop {
        for c in conns.iter_mut() {
            while let Ok(ev) = c.events.try_recv() {
                tracker.on_event(&ev)?;
            }
        }
        if ticks.is_multiple_of(BALANCE_EVERY) {
            tracker.mark_all_stale();
            // Picks up changed limits or account sizes within a minute.
            tracker.set_settings(CopierSettings::load_optional(data_dir).ok().flatten().as_ref());
        }
        let stale = tracker.stale();
        let mut unrealized = HashMap::new();
        for c in conns.iter() {
            for &id in &c.accounts {
                if stale.contains(&id) {
                    let t = c.client.trader(id).await.map_err(|e| Reconnect(e.to_string()))?;
                    tracker.set_balance(id, money(t.balance, t.money_digits));
                }
                unrealized.insert(id, c.client.unrealized(id).await.map_err(|e| Reconnect(e.to_string()))?);
            }
        }
        update_basis(conns, &mut tracker).await;
        for c in conns.iter() {
            for &id in &c.accounts {
                // Only the pips are missing if this fails; retried on the next poll.
                let _ = update_positions(&c.client, id, unrealized[&id].positions, &mut tracker).await;
            }
        }
        let live = tracker.live(&unrealized);
        if live != last {
            sink.accounts(&live);
            last = live;
        }
        ticks = ticks.wrapping_add(1);
        tokio::time::sleep(POLL).await;
    }
}

/// Re-reads an account's positions after they changed and follows the prices of
/// exactly the symbols they are in.
async fn update_positions(client: &Client, id: i64, open: usize, tracker: &mut Tracker) -> copier_core::Result<()> {
    if tracker.needs_positions(id, open) {
        let positions = if open == 0 { Vec::new() } else { client.reconcile(id).await?.position.iter().filter_map(OpenPosition::from_proto).collect() };
        tracker.set_positions(id, positions);
    }
    let wanted = tracker.open_symbols(id);
    let current = tracker.subscribed.get(&id).cloned().unwrap_or_default();
    if wanted == current {
        return Ok(());
    }
    let added: Vec<i64> = wanted.difference(&current).copied().collect();
    if !added.is_empty() {
        if tracker.symbols.name(id, added[0]).is_none() {
            tracker.symbols.load_names(client, id).await?;
        }
        tracker.symbols.ensure_specs(client, id, &added).await?;
        client.subscribe_spots(id, added.clone()).await?;
        tracker.subscribed.entry(id).or_default().extend(added);
    }
    let removed: Vec<i64> = current.difference(&wanted).copied().collect();
    if !removed.is_empty() {
        client.unsubscribe_spots(id, removed.clone()).await?;
        for symbol_id in removed {
            tracker.subscribed.entry(id).or_default().remove(&symbol_id);
            // An old price must not be used when the symbol is traded again.
            tracker.quotes.remove(&(id, symbol_id));
        }
    }
    Ok(())
}

/// Reads what the FTMO limits need and isn't known yet: today's starting
/// balance (again after midnight Prague time) and each account's first
/// deposit. History requests are slow and rate-limited, so a failure is just
/// retried on the next poll.
async fn update_basis(conns: &[Connection], tracker: &mut Tracker) {
    let day_ms = risk::prague_day_start_ms(copier_core::auth::unix_now() * 1000);
    let client_for = |id: i64| conns.iter().find(|c| c.accounts.contains(&id)).map(|c| c.client.clone());
    for id in tracker.needs_day_start(day_ms) {
        let (Some(client), Some(balance)) = (client_for(id), tracker.balance(id)) else { continue };
        if let Ok(start) = client.balance_since(id, day_ms, balance).await {
            tracker.set_day_start(id, day_ms, start);
        }
    }
    for id in tracker.needs_size() {
        let (Some(client), Some(balance)) = (client_for(id), tracker.balance(id)) else { continue };
        match client.initial_balance(id).await {
            Ok(Some(initial)) if initial > 0.0 => tracker.set_size(id, initial, AccountSizeSource::InitialDeposit),
            Ok(_) => tracker.set_size(id, balance, AccountSizeSource::StartingBalance),
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use copier_core::copy::{MoveUnit, SymbolSpec};

    fn spot(symbol_id: i64, bid: Option<u64>, ask: Option<u64>) -> ServerEvent {
        ServerEvent::Spot(proto::ProtoOaSpotEvent { ctid_trader_account_id: 10, symbol_id, bid, ask, ..Default::default() })
    }

    #[test]
    fn open_positions_show_pips_or_points() {
        let mut t = Tracker::new([(10, 5_100_001)]);
        t.set_balance(10, 10_000.0);
        for (id, name, digits, pip_position) in [(1, "EURUSD", 5, 4), (2, "US100.cash", 2, 0)] {
            t.symbols.insert_name(10, id, name);
            t.symbols.insert_spec(10, SymbolSpec { symbol_id: id, digits, pip_position, lot_size: 100, min_volume: 1, max_volume: 1000, step_volume: 1 });
        }
        let moves = |t: &Tracker| t.live(&HashMap::new())[0].moves.iter().map(|m| (m.symbol.clone(), m.price_move.distance, m.price_move.unit)).collect::<Vec<_>>();
        assert!(!t.needs_positions(10, 0));
        assert!(t.needs_positions(10, 2));
        t.set_positions(
            10,
            vec![
                OpenPosition { symbol_id: 1, buy: true, volume: 300, entry: 1.1000 },
                OpenPosition { symbol_id: 1, buy: true, volume: 100, entry: 1.1020 },
                OpenPosition { symbol_id: 2, buy: false, volume: 100, entry: 28_060.0 },
            ],
        );
        assert!(!t.needs_positions(10, 3));
        assert!(moves(&t).is_empty(), "no prices yet");

        // Buys use the bid: (10 × 3 − 10 × 1) / 4 = 5 pips. The sell needs an ask.
        t.on_event(&spot(1, Some(110_100), Some(110_120))).unwrap();
        t.on_event(&spot(2, Some(2_807_000_000), None)).unwrap();
        assert_eq!(moves(&t), vec![("EURUSD".into(), 5.0, MoveUnit::Pips)]);
        t.on_event(&spot(2, None, Some(2_807_250_000))).unwrap();
        assert_eq!(moves(&t)[1], ("US100.cash".into(), -12.5, MoveUnit::Points));
        // A later event with only the ask keeps the known bid.
        t.on_event(&spot(1, None, Some(110_130))).unwrap();
        assert_eq!(moves(&t)[0].1, 5.0);

        // A deal (e.g. a partial close) means the positions are read again.
        let deal = proto::ProtoOaExecutionEvent { ctid_trader_account_id: 10, deal: Some(Default::default()), ..Default::default() };
        t.on_event(&ServerEvent::Execution(Box::new(deal))).unwrap();
        assert!(t.needs_positions(10, 3));
        t.set_positions(10, vec![]);
        assert!(moves(&t).is_empty() && t.open_symbols(10).is_empty());
    }

    #[test]
    fn tracks_balances_and_equity() {
        let mut t = Tracker::new([(10, 5_100_001), (20, 5_100_002)]);
        assert_eq!(t.stale(), vec![10, 20], "balances are read first");
        t.set_balance(10, 10_000.0);
        t.set_balance(20, 100_000.0);
        assert!(t.stale().is_empty());

        let pnl = HashMap::from([(10, Unrealized { pnl: -12.5, positions: 2 }), (20, Unrealized { pnl: 0.0, positions: 1 })]);
        assert_eq!(
            t.live(&pnl),
            vec![
                AccountLive { login: 5_100_001, balance: 10_000.0, equity: 9_987.5, open_positions: 2, risk: None, moves: vec![] },
                AccountLive { login: 5_100_002, balance: 100_000.0, equity: 100_000.0, open_positions: 1, risk: None, moves: vec![] },
            ]
        );
    }

    #[test]
    fn ftmo_limits_for_every_account_once_the_basis_is_known() {
        // Master 10k (no settings: FTMO defaults), follower 100k with a 3% daily limit.
        let mut t = Tracker::new([(10, 5_100_001), (20, 5_100_002)]);
        let mut follower = FollowerSettings::new(5_100_002);
        follower.daily_loss_limit_pct = Some(3.0);
        t.set_settings(Some(&CopierSettings::single(5_100_001, vec![follower])));
        t.set_balance(10, 10_052.41);
        t.set_balance(20, 96_401.0);
        assert!(t.live(&HashMap::new()).iter().all(|a| a.risk.is_none()), "not before the basis is read");

        let day = 1_000;
        assert_eq!(t.needs_day_start(day), vec![10, 20]);
        assert_eq!(t.needs_size(), vec![10, 20]);
        t.set_day_start(10, day, 10_391.5);
        t.set_day_start(20, day, 100_000.0);
        t.set_size(10, 10_000.0, AccountSizeSource::InitialDeposit);
        t.set_size(20, 100_000.0, AccountSizeSource::InitialDeposit);
        assert!(t.needs_day_start(day).is_empty() && t.needs_size().is_empty());
        assert_eq!(t.needs_day_start(day + 86_400_000), vec![10, 20], "read again after midnight");

        let live = t.live(&HashMap::from([(10, Unrealized { pnl: 17.12, positions: 1 })]));
        let master = live[0].risk.as_ref().unwrap();
        assert_eq!((master.day_start_balance, master.daily_floor, master.max_floor), (10_391.5, Some(9_891.5), Some(9_000.0)));
        assert!((master.equity - 10_069.53).abs() < 1e-9);
        let f = live[1].risk.as_ref().unwrap();
        assert_eq!((f.daily_floor, f.max_floor, f.account_size_source), (Some(97_000.0), Some(90_000.0), AccountSizeSource::InitialDeposit));
        assert!(f.blocked.is_some(), "96,401 is below the 3% daily floor (97,000)");

        // An account size set in the settings wins and needs no lookup.
        let mut sized = FollowerSettings::new(5_100_002);
        sized.account_size = Some(200_000.0);
        t.set_settings(Some(&CopierSettings::single(5_100_001, vec![sized])));
        let f = t.live(&HashMap::new())[1].risk.clone().unwrap();
        assert_eq!((f.account_size, f.account_size_source, f.max_floor), (200_000.0, AccountSizeSource::Settings, Some(180_000.0)));
    }

    #[test]
    fn an_empty_account_is_read_once_it_is_funded() {
        let mut t = Tracker::new([(10, 5_100_001)]);
        t.set_balance(10, 0.0);
        assert!(t.needs_day_start(1_000).is_empty() && t.needs_size().is_empty());
        t.set_balance(10, 10_000.0);
        assert_eq!((t.needs_day_start(1_000), t.needs_size()), (vec![10], vec![10]));
    }

    #[test]
    fn deals_and_trader_updates_refresh_balances() {
        let mut t = Tracker::new([(10, 5_100_001)]);
        t.set_balance(10, 10_000.0);

        let deal = proto::ProtoOaExecutionEvent { ctid_trader_account_id: 10, deal: Some(Default::default()), ..Default::default() };
        t.on_event(&ServerEvent::Execution(Box::new(deal))).unwrap();
        assert_eq!(t.stale(), vec![10], "a deal changes the balance: re-read it");

        let update = proto::ProtoOaTraderUpdatedEvent {
            ctid_trader_account_id: 10,
            trader: proto::ProtoOaTrader { balance: 1_002_500, money_digits: Some(2), ..Default::default() },
            ..Default::default()
        };
        t.on_event(&ServerEvent::TraderUpdated(update)).unwrap();
        assert!(t.stale().is_empty());
        assert_eq!(t.live(&HashMap::new())[0].balance, 10_025.0);

        // Events for accounts we don't watch are ignored.
        let other = proto::ProtoOaExecutionEvent { ctid_trader_account_id: 99, deal: Some(Default::default()), ..Default::default() };
        t.on_event(&ServerEvent::Execution(Box::new(other))).unwrap();
        assert!(t.stale().is_empty());
    }

    #[test]
    fn connection_problems_ask_for_a_reconnect() {
        let mut t = Tracker::new([(10, 5_100_001)]);
        assert!(t.on_event(&ServerEvent::ConnectionLost { reason: "eof".into() }).is_err());
        assert!(t.on_event(&ServerEvent::AccountsTokenInvalidated(Default::default())).is_err());
        assert!(t.on_event(&ServerEvent::Spot(Default::default())).is_ok());
    }
}
