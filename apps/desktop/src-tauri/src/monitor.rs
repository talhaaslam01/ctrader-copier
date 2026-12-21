//! Live balance and equity for the account cards.
//!
//! Keeps its own connection, independent of the copier: asks cTrader for each
//! account's unrealized P/L every second, takes balance changes from trader
//! updates and deals, and reconnects on its own. Only read-only requests.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use copier_core::api::{Unrealized, money};
use copier_core::{AppCredentials, Client, Environment, EventReceiver, ServerEvent, session};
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
}

impl Tracker {
    pub fn new(accounts: impl IntoIterator<Item = (i64, i64)>) -> Self {
        let logins: HashMap<i64, i64> = accounts.into_iter().collect();
        let stale = logins.keys().copied().collect();
        Self { logins, balances: HashMap::new(), stale }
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
                Some(AccountLive { login, balance, equity: balance + u.pnl, open_positions: u.positions })
            })
            .collect();
        out.sort_by_key(|a| a.login);
        out
    }
}

/// Runs until aborted: connects, polls, reconnects after errors. While signed
/// out it just waits and retries.
pub async fn run(data_dir: &Path, sink: Arc<dyn Sink>) {
    loop {
        // Errors are expected while signed out or offline; just try again shortly.
        let _ = watch(data_dir, &sink).await;
        tokio::time::sleep(RETRY).await;
    }
}

struct Connection {
    client: Client,
    events: EventReceiver,
    accounts: Vec<i64>,
}

async fn watch(data_dir: &Path, sink: &Arc<dyn Sink>) -> Result<(), String> {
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
    let result = poll(&mut conns, Tracker::new(known), sink).await;
    for c in &conns {
        c.client.close();
    }
    result.map_err(|r| r.0)
}

async fn poll(conns: &mut [Connection], mut tracker: Tracker, sink: &Arc<dyn Sink>) -> Result<(), Reconnect> {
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
        let live = tracker.live(&unrealized);
        if live != last {
            sink.accounts(&live);
            last = live;
        }
        ticks = ticks.wrapping_add(1);
        tokio::time::sleep(POLL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use copier_core::proto;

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
                AccountLive { login: 5_100_001, balance: 10_000.0, equity: 9_987.5, open_positions: 2 },
                AccountLive { login: 5_100_002, balance: 100_000.0, equity: 100_000.0, open_positions: 1 },
            ]
        );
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
