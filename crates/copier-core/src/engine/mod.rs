//! The copy engine: watches the master account, plans what each follower
//! should do, and either **simulates** it (dry-run, the default) or **sends**
//! it (live).
//!
//! Safety: [`Mode::DryRun`] is the default and the only path that can send a
//! trading request is the `Mode::Live` branch of [`Engine::execute`].

pub mod catalog;
pub mod classify;
pub mod executor;
pub mod model;
pub mod planner;
pub mod risk;
pub mod runner;
pub mod settings;

use std::collections::HashMap;
use std::fmt::Write;

use futures_util::future::join_all;
use tokio::sync::mpsc;

use crate::client::{Client, EventReceiver};
use crate::copy::{Side, from_relative_units};
use crate::error::{Error, Result};
use crate::messages::ServerEvent;
use crate::proto;
use catalog::SymbolCatalog;
use classify::{CloseCause, MasterBook, MasterChange, MasterOrders, MissedTrade, OrderChange, OrderEnd, ProtectionCause};
use executor::{FollowerBook, FollowerUpdate};
use model::{OrderSnapshot, PositionSnapshot, Protection};
use risk::RiskStatus;

/// Shown as the block reason after the panic button.
const PAUSED_REASON: &str = "copying is paused (panic button); restart the copier to resume";

/// Per-follower values the loss limits are measured against.
#[derive(Debug, Clone, Copy)]
struct RiskBase {
    day_start_ms: i64,
    day_start_balance: f64,
    /// The size the FTMO limits are a percentage of: `account_size` from the
    /// settings, else the account's first deposit, else the balance at start.
    account_size: f64,
    account_size_source: risk::AccountSizeSource,
}
use planner::{Action, FollowerView, NoticeKind, Plan};
use settings::FollowerSettings;

/// Whether follower actions are simulated or sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// Log what would be done; never send a trading request.
    #[default]
    DryRun,
    /// Send orders to follower accounts.
    Live,
}

#[derive(Debug, Clone)]
pub struct FollowerAccount {
    pub account_id: i64,
    pub login: i64,
    pub settings: FollowerSettings,
}

/// Everything needed to start an engine. Accounts must already be authorized
/// on their connections.
pub struct EngineSetup {
    pub mode: Mode,
    pub master_account_id: i64,
    pub master_login: i64,
    pub followers: Vec<FollowerAccount>,
    /// Connection serving each account id (master and followers).
    pub clients: HashMap<i64, Client>,
}

/// What the engine reports to the CLI/GUI.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum EngineEvent {
    Started { mode: Mode, master_login: i64, followers: Vec<i64>, master_positions: usize, linked_positions: usize },
    MasterChange { description: String },
    /// Sent (live) or would be sent (dry-run).
    Action { mode: Mode, login: i64, description: String },
    ActionFailed { login: i64, description: String, error: String },
    Notice { login: i64, kind: NoticeKind, message: String },
    FollowerFilled { login: i64, master_position_id: i64, position_id: i64, latency_ms: Option<i64> },
    /// The connection dropped; retrying after `delay_secs`.
    Reconnecting { attempt: u32, delay_secs: u64, reason: String },
    /// Reconnected and re-synced.
    Reconnected { attempts: u32 },
    Warning { message: String },
    /// A record for the trade history (stored, not shown in the activity log).
    History { record: HistoryEvent },
}

/// Copy lifecycle records for the trade history database.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum HistoryEvent {
    /// A follower copy filled (live) or was simulated (dry run).
    CopyOpened {
        mode: Mode,
        follower_login: i64,
        follower_position_id: i64,
        master_position_id: i64,
        symbol: String,
        side: Side,
        lots: f64,
        /// The master position's fill price, if known.
        master_price: Option<f64>,
        fill_price: Option<f64>,
        /// How much worse than the master the copy filled (negative = better). Live only.
        slippage_pips: Option<f64>,
        /// Master fill → follower fill. Live only.
        latency_ms: Option<i64>,
        time_ms: i64,
    },
    /// (Part of) a copy closed.
    CopyClosed {
        mode: Mode,
        follower_login: i64,
        follower_position_id: i64,
        master_position_id: i64,
        lots: f64,
        close_price: Option<f64>,
        /// Realized net P/L in the deposit currency (gross + swap + commission); live only.
        pnl: Option<f64>,
        /// The whole position is now closed.
        full: bool,
        time_ms: i64,
    },
    /// A master trade or pending order was not copied to a follower (a missed copy).
    CopySkipped {
        mode: Mode,
        follower_login: i64,
        master_position_id: i64,
        symbol: Option<String>,
        reason: String,
        time_ms: i64,
    },
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// A position as shown in the UI.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionView {
    pub login: i64,
    pub position_id: i64,
    /// Dry-run copy that only exists in the simulation.
    pub simulated: bool,
    pub symbol: String,
    pub side: Side,
    pub lots: f64,
    pub entry: Option<f64>,
    pub stop_loss: Option<f64>,
    pub take_profit: Option<f64>,
    pub tp_levels: Vec<TpLevelView>,
    pub break_even: Option<model::BreakEven>,
    pub trailing: bool,
    /// For follower positions: the master position they copy.
    pub copied_from: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TpLevelView {
    pub price: f64,
    pub lots: f64,
}

/// A working pending order as shown in the UI.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderView {
    pub login: i64,
    pub order_id: i64,
    pub simulated: bool,
    pub symbol: String,
    pub side: Side,
    pub kind: model::PendingKind,
    pub lots: f64,
    pub price: f64,
    pub stop_loss: Option<f64>,
    pub take_profit: Option<f64>,
    pub expires_at_ms: Option<i64>,
    /// Master: the position the order fills into. Follower: the master position it copies.
    pub position_id: Option<i64>,
}

/// A follower's loss-limit status for the dashboard.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskView {
    pub login: i64,
    #[serde(flatten)]
    pub status: RiskStatus,
}

/// Positions and pending orders known to the engine.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineSnapshot {
    pub mode: Mode,
    pub master: Vec<PositionView>,
    pub followers: Vec<PositionView>,
    pub master_orders: Vec<OrderView>,
    pub follower_orders: Vec<OrderView>,
    pub risk: Vec<RiskView>,
    /// The panic button was used; no new copies until restart.
    pub paused: bool,
}

pub struct Engine {
    mode: Mode,
    master_id: i64,
    master_login: i64,
    followers: Vec<FollowerAccount>,
    clients: HashMap<i64, Client>,
    master: MasterBook,
    orders: MasterOrders,
    book: FollowerBook,
    catalog: SymbolCatalog,
    risk: HashMap<i64, RiskStatus>,
    risk_base: HashMap<i64, RiskBase>,
    paused: bool,
    /// Master fill time per position, for latency stats.
    master_fill_ms: HashMap<i64, i64>,
    out: mpsc::UnboundedSender<EngineEvent>,
}

impl Engine {
    /// Loads symbols and current positions, then returns a ready engine.
    /// Master positions that are already open are tracked (so their closes and
    /// SL/TP changes reach existing copies) but not copied anew.
    pub async fn start(setup: EngineSetup, out: mpsc::UnboundedSender<EngineEvent>) -> Result<Self> {
        let mut engine = Engine {
            mode: setup.mode,
            master_id: setup.master_account_id,
            master_login: setup.master_login,
            followers: setup.followers,
            clients: setup.clients,
            master: MasterBook::default(),
            orders: MasterOrders::default(),
            book: FollowerBook::default(),
            catalog: SymbolCatalog::default(),
            risk: HashMap::new(),
            risk_base: HashMap::new(),
            paused: false,
            master_fill_ms: HashMap::new(),
            out,
        };

        let mut accounts = vec![engine.master_id];
        accounts.extend(engine.followers.iter().map(|f| f.account_id));
        for &account in &accounts {
            let client = engine.client(account)?.clone();
            engine.catalog.load_names(&client, account).await?;
        }

        let master_client = engine.client(engine.master_id)?.clone();
        let rec = master_client.reconcile(engine.master_id).await?;
        let snaps: Vec<_> = rec.position.iter().filter_map(|p| PositionSnapshot::from_proto(engine.master_id, p)).collect();
        let orders: Vec<_> = rec.order.iter().filter_map(|o| OrderSnapshot::from_proto(engine.master_id, o)).collect();
        let symbols: Vec<i64> = snaps.iter().map(|p| p.symbol_id).chain(orders.iter().map(|o| o.symbol_id)).collect();
        engine.catalog.ensure_specs(&master_client, engine.master_id, &symbols).await?;
        engine.master.seed(snaps);
        engine.orders.seed(orders);

        let mut linked = 0;
        for f in engine.followers.clone() {
            let client = engine.client(f.account_id)?.clone();
            let rec = client.reconcile(f.account_id).await?;
            let mut symbols = Vec::new();
            for snap in rec.position.iter().filter_map(|p| PositionSnapshot::from_proto(f.account_id, p)) {
                let Some(mid) = snap.copied_from() else { continue };
                symbols.push(snap.symbol_id);
                if engine.master.get(mid).is_some() {
                    linked += 1;
                }
                engine.book.upsert(snap);
            }
            for order in rec.order.iter().filter_map(|o| OrderSnapshot::from_proto(f.account_id, o)) {
                if order.copied_from().is_some() {
                    symbols.push(order.symbol_id);
                    engine.book.upsert_order(order);
                }
            }
            engine.catalog.ensure_specs(&client, f.account_id, &symbols).await?;
        }

        engine.refresh_risk().await;
        engine.emit(EngineEvent::Started {
            mode: engine.mode,
            master_login: engine.master_login,
            followers: engine.followers.iter().map(|f| f.login).collect(),
            master_positions: engine.master.len(),
            linked_positions: linked,
        });
        engine.close_orphans(&Default::default()).await;
        engine.copy_missed_at_start().await;
        Ok(engine)
    }

    /// Master positions and pending orders that an enabled follower has no
    /// copy of (opened or placed while the copier was off). Positions are
    /// copied only if the price is still close to the master's entry, as after
    /// a reconnect; pending orders are copied as they are.
    async fn copy_missed_at_start(&mut self) {
        let uncopied = |engine: &Self, mid: i64| {
            engine
                .followers
                .iter()
                .filter(|f| f.settings.enabled)
                .any(|f| engine.book.linked(f.account_id, mid).is_empty() && engine.book.pending_for(f.account_id, mid).is_empty())
        };
        let positions: Vec<PositionSnapshot> = self.master.positions().filter(|p| uncopied(self, p.position_id)).cloned().collect();
        let orders: Vec<OrderSnapshot> = self.orders.all().filter(|o| o.position_id.is_some_and(|mid| uncopied(self, mid))).cloned().collect();
        let Ok(client) = self.client(self.master_id).cloned() else { return };
        for position in positions {
            let current_price = client.latest_price(self.master_id, position.symbol_id, position.side == Side::Buy).await.ok().flatten();
            let missed = Some(MissedTrade { current_price });
            self.on_master_change(MasterChange::Opened { position, fill_price: None, fill_time_ms: None, missed }).await;
        }
        for order in orders {
            self.on_order_change(OrderChange::Placed(order)).await;
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Swaps in new connections (after a reconnect) and re-syncs.
    pub async fn reconnect(&mut self, clients: HashMap<i64, Client>) -> Result<()> {
        self.clients = clients;
        self.resync().await
    }

    /// Re-reads every account and acts on what changed while offline:
    /// copies of positions closed meanwhile are closed, offline SL/TP changes
    /// and partial closes are applied (by target size), and trades opened
    /// meanwhile are copied only if the price is still close to the entry.
    pub async fn resync(&mut self) -> Result<()> {
        // Followers first, so plans see their real current state.
        for f in self.followers.clone() {
            let client = self.client(f.account_id)?.clone();
            let rec = client.reconcile(f.account_id).await?;
            let positions: Vec<_> = rec
                .position
                .iter()
                .filter_map(|p| PositionSnapshot::from_proto(f.account_id, p))
                .filter(|p| p.copied_from().is_some())
                .collect();
            let orders: Vec<_> = rec.order.iter().filter_map(|o| OrderSnapshot::from_proto(f.account_id, o)).filter(|o| o.copied_from().is_some()).collect();
            let symbols: Vec<i64> = positions.iter().map(|p| p.symbol_id).chain(orders.iter().map(|o| o.symbol_id)).collect();
            self.catalog.ensure_specs(&client, f.account_id, &symbols).await?;
            // Copies that closed while disconnected (P/L not seen).
            let gone: Vec<PositionSnapshot> = self
                .book
                .all()
                .filter(|p| p.account_id == f.account_id && p.position_id > 0 && !positions.iter().any(|n| n.position_id == p.position_id))
                .cloned()
                .collect();
            for p in &gone {
                self.record_close(Mode::Live, p, p.volume, None, true);
            }
            self.book.replace_real(f.account_id, positions, orders);
        }

        let master_client = self.client(self.master_id)?.clone();
        let rec = master_client.reconcile(self.master_id).await?;
        let positions: Vec<_> = rec.position.iter().filter_map(|p| PositionSnapshot::from_proto(self.master_id, p)).collect();
        let orders: Vec<_> = rec.order.iter().filter_map(|o| OrderSnapshot::from_proto(self.master_id, o)).collect();
        let symbols: Vec<i64> = positions.iter().map(|p| p.symbol_id).chain(orders.iter().map(|o| o.symbol_id)).collect();
        self.catalog.ensure_specs(&master_client, self.master_id, &symbols).await?;

        // Master ids whose copies the diff already deals with (not orphans).
        let mut handled = std::collections::HashSet::new();
        for change in self.orders.resync(orders) {
            if let OrderChange::Ended { order, .. } = &change {
                handled.extend(order.position_id);
            }
            self.on_order_change(change).await;
        }
        for mut change in self.master.resync(positions) {
            match &mut change {
                MasterChange::Opened { position, missed: Some(m), .. } => {
                    let (symbol, buy) = (position.symbol_id, position.side == Side::Buy);
                    m.current_price = master_client.latest_price(self.master_id, symbol, buy).await.ok().flatten();
                }
                MasterChange::Closed { position, .. } => {
                    handled.insert(position.position_id);
                }
                _ => {}
            }
            self.on_master_change(change).await;
        }
        self.close_orphans(&handled).await;
        Ok(())
    }

    /// Follower copies whose master position (or pending order) no longer
    /// exists are closed (or cancelled): closes always reconcile.
    async fn close_orphans(&mut self, handled: &std::collections::HashSet<i64>) {
        let mut plan = Plan::default();
        for p in self.book.all() {
            let Some(mid) = p.copied_from() else { continue };
            if self.master.get(mid).is_none() && !handled.contains(&mid) {
                plan.actions.push(Action::Close(planner::CloseOrder {
                    account_id: p.account_id,
                    position_id: p.position_id,
                    master_position_id: mid,
                    volume: p.volume,
                    full: true,
                }));
            }
        }
        for o in self.book.all_orders() {
            let Some(mid) = o.copied_from() else { continue };
            if !self.orders.all().any(|m| m.position_id == Some(mid)) && !handled.contains(&mid) {
                plan.actions.push(Action::CancelPending(planner::CancelPending { account_id: o.account_id, order_id: o.order_id, master_position_id: mid }));
            }
        }
        if !plan.actions.is_empty() {
            self.warn(format!("{} follower copies belong to master positions/orders that no longer exist; closing them", plan.actions.len()));
            self.execute(plan).await;
        }
    }

    /// Current master positions and their follower copies, for display.
    pub fn snapshot(&self) -> EngineSnapshot {
        let mut master: Vec<PositionView> = self.master.positions().map(|p| self.position_view(p)).collect();
        master.sort_by_key(|p| p.position_id);
        let mut followers: Vec<PositionView> = self.book.all().map(|p| self.position_view(p)).collect();
        followers.sort_by_key(|p| (p.login, p.position_id));
        let mut master_orders: Vec<OrderView> = self.orders.all().map(|o| self.order_view(o, o.position_id)).collect();
        master_orders.sort_by_key(|o| o.order_id);
        let mut follower_orders: Vec<OrderView> = self.book.all_orders().map(|o| self.order_view(o, o.copied_from())).collect();
        follower_orders.sort_by_key(|o| (o.login, o.order_id));
        let mut risk: Vec<RiskView> = self.risk.iter().map(|(acc, status)| RiskView { login: self.login(*acc), status: status.clone() }).collect();
        risk.sort_by_key(|r| r.login);
        EngineSnapshot { mode: self.mode, master, followers, master_orders, follower_orders, risk, paused: self.paused }
    }

    /// Re-reads every follower's balance, equity and start-of-day balance and
    /// re-evaluates the loss guards. Logs when a guard trips or clears.
    pub async fn refresh_risk(&mut self) {
        let now = crate::auth::unix_now() * 1000;
        let day_start_ms = risk::prague_day_start_ms(now);
        for f in self.followers.clone() {
            let Some(client) = self.clients.get(&f.account_id).cloned() else { continue };
            let measured = async {
                let t = client.trader(f.account_id).await?;
                let balance = crate::api::money(t.balance, t.money_digits);
                let equity = balance + client.unrealized_pnl(f.account_id).await?;
                let day_start_balance = match self.risk_base.get(&f.account_id) {
                    Some(b) if b.day_start_ms == day_start_ms && b.day_start_balance > 0.0 => b.day_start_balance,
                    _ => client.balance_since(f.account_id, day_start_ms, balance).await?,
                };
                // Looked up once per run; FTMO's limits never move with the current balance.
                let size = match (self.risk_base.get(&f.account_id), f.settings.account_size) {
                    (Some(b), _) => (b.account_size, b.account_size_source),
                    (None, Some(size)) => (size, risk::AccountSizeSource::Settings),
                    (None, None) => match client.initial_balance(f.account_id).await? {
                        Some(initial) if initial > 0.0 => (initial, risk::AccountSizeSource::InitialDeposit),
                        _ => (balance, risk::AccountSizeSource::StartingBalance),
                    },
                };
                Ok::<_, Error>((balance, equity, day_start_balance, size))
            }
            .await;
            let (balance, equity, day_start_balance, (account_size, account_size_source)) = match measured {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!("risk refresh for {} failed: {e}", f.login);
                    continue;
                }
            };
            if !self.risk_base.contains_key(&f.account_id) && account_size_source == risk::AccountSizeSource::StartingBalance {
                self.warn(format!(
                    "follower {}: cTrader didn't report the account's first deposit, so its loss limits use the balance at start ({account_size:.2}). Set the account size in Copy settings.",
                    f.login
                ));
            }
            let base = self.risk_base.entry(f.account_id).or_insert(RiskBase { day_start_ms, day_start_balance, account_size, account_size_source });
            base.day_start_ms = day_start_ms;
            base.day_start_balance = day_start_balance;
            let inputs = risk::RiskInputs { balance, equity, day_start_balance, account_size };
            let mut status = risk::evaluate(inputs, f.settings.risk_limits());
            status.account_size_source = account_size_source;
            let was = self.risk.get(&f.account_id).and_then(|r| r.blocked.clone());
            match (&was, &status.blocked) {
                (None, Some(reason)) => self.warn(format!("follower {}: {reason}. New trades are not copied to it.", f.login)),
                (Some(_), None) => self.warn(format!("follower {}: back within its loss limits; copying new trades again", f.login)),
                _ => {}
            }
            self.risk.insert(f.account_id, status);
        }
    }

    /// Panic button: closes every copy on every follower, cancels every
    /// pending copy, and pauses copying until the copier is restarted.
    /// Only copier-managed (`cpy:`-labelled) positions and orders are touched.
    pub async fn panic(&mut self) {
        self.paused = true;
        let mut plan = Plan::default();
        for p in self.book.all() {
            plan.actions.push(Action::Close(planner::CloseOrder {
                account_id: p.account_id,
                position_id: p.position_id,
                master_position_id: p.copied_from().unwrap_or_default(),
                volume: p.volume,
                full: true,
            }));
        }
        for o in self.book.all_orders() {
            plan.actions.push(Action::CancelPending(planner::CancelPending {
                account_id: o.account_id,
                order_id: o.order_id,
                master_position_id: o.copied_from().unwrap_or_default(),
            }));
        }
        self.warn(format!("PANIC: closing {} copied position(s)/order(s) and pausing copying until restart", plan.actions.len()));
        self.execute(plan).await;
    }

    fn order_view(&self, o: &OrderSnapshot, position_id: Option<i64>) -> OrderView {
        let lots = self.catalog.spec(o.account_id, o.symbol_id).map_or(o.volume as f64 / 100.0, |s| s.volume_to_lots(o.volume));
        OrderView {
            login: self.login(o.account_id),
            order_id: o.order_id,
            simulated: o.order_id < 0,
            symbol: self.symbol_label(o.account_id, o.symbol_id),
            side: o.side,
            kind: o.kind,
            lots,
            price: o.price,
            stop_loss: o.protection.stop_loss,
            take_profit: o.protection.take_profit,
            expires_at_ms: o.expires_at_ms,
            position_id,
        }
    }

    fn position_view(&self, p: &PositionSnapshot) -> PositionView {
        let spec = self.catalog.spec(p.account_id, p.symbol_id);
        let lots = |v: i64| spec.map_or(v as f64 / 100.0, |s| s.volume_to_lots(v));
        PositionView {
            login: self.login(p.account_id),
            position_id: p.position_id,
            simulated: p.position_id < 0,
            symbol: self.symbol_label(p.account_id, p.symbol_id),
            side: p.side,
            lots: lots(p.volume),
            entry: p.entry,
            stop_loss: p.protection.stop_loss,
            take_profit: p.protection.take_profit,
            tp_levels: p.protection.tp_levels.iter().map(|l| TpLevelView { price: l.price, lots: lots(l.volume) }).collect(),
            break_even: p.protection.break_even,
            trailing: p.protection.trailing,
            copied_from: p.copied_from(),
        }
    }

    /// Processes events until the connection drops or the stream ends.
    pub async fn run(mut self, mut events: EventReceiver) -> Result<()> {
        while let Some(event) = events.recv().await {
            self.handle(event).await?;
        }
        Err(Error::ConnectionClosed)
    }

    /// Processes one server event. Returns an error when the engine must stop
    /// (connection or authorization lost).
    pub async fn handle(&mut self, event: ServerEvent) -> Result<()> {
        match event {
            ServerEvent::Execution(e) if e.ctid_trader_account_id == self.master_id => self.on_master(&e).await,
            ServerEvent::Execution(e) if self.is_follower(e.ctid_trader_account_id) => self.on_follower(&e).await,
            ServerEvent::OrderError(e) if self.is_follower(e.ctid_trader_account_id) => {
                let login = self.login(e.ctid_trader_account_id);
                self.warn(format!(
                    "follower {login}: order error {}: {}",
                    e.error_code,
                    e.description.unwrap_or_default()
                ));
                Ok(())
            }
            ServerEvent::ConnectionLost { reason } => {
                self.warn(format!("connection lost: {reason}"));
                Err(Error::ConnectionClosed)
            }
            ServerEvent::ClientDisconnected(e) => {
                self.warn(format!("disconnected by cTrader: {}", e.reason.unwrap_or_default()));
                Err(Error::ConnectionClosed)
            }
            ServerEvent::AccountsTokenInvalidated(e)
                if e.ctid_trader_account_ids.iter().any(|a| *a == self.master_id || self.is_follower(*a)) =>
            {
                Err(Error::Auth(format!("access token invalidated: {}", e.reason.unwrap_or_default())))
            }
            ServerEvent::AccountDisconnected(e) if e.ctid_trader_account_id == self.master_id || self.is_follower(e.ctid_trader_account_id) => {
                self.warn(format!("account {} session ended", self.login(e.ctid_trader_account_id)));
                Err(Error::ConnectionClosed)
            }
            _ => Ok(()),
        }
    }

    async fn on_master(&mut self, e: &proto::ProtoOaExecutionEvent) -> Result<()> {
        if let Some(pos) = &e.position {
            self.ensure_spec(self.master_id, pos.trade_data.symbol_id).await;
        }
        if let Some(order) = &e.order {
            self.ensure_spec(self.master_id, order.trade_data.symbol_id).await;
        }
        // Pending-order changes first, so a fill sees the follower copies before they are gone.
        for change in self.orders.apply(self.master_id, e) {
            self.on_order_change(change).await;
        }
        for change in self.master.apply(self.master_id, e) {
            self.on_master_change(change).await;
        }
        Ok(())
    }

    async fn on_master_change(&mut self, change: MasterChange) {
        let pos = change.position().clone();
        let description = self.describe_change(&change);
        self.emit(EngineEvent::MasterChange { description });
        if let MasterChange::Opened { fill_time_ms: Some(t), .. } = &change {
            self.master_fill_ms.insert(pos.position_id, *t);
        }

        self.ensure_follower_specs(pos.symbol_id).await;
        let plan = {
            let views = self.follower_views(pos.symbol_id, pos.position_id);
            planner::plan(&change, &views)
        };
        self.execute(plan).await;

        // Dry-run: a filled master pending order fills the simulated follower copies too.
        if self.mode == Mode::DryRun
            && let MasterChange::Opened { .. } = change
        {
            for account in self.followers.iter().map(|f| f.account_id).collect::<Vec<_>>() {
                for filled in self.book.fill_simulated_pending(account, pos.position_id) {
                    self.record_open(Mode::DryRun, &filled, filled.volume, filled.entry, None, None);
                    let lots = self.lots(account, filled.symbol_id, filled.volume);
                    self.emit(EngineEvent::Action {
                        mode: Mode::DryRun,
                        login: self.login(account),
                        description: format!(
                            "FILL pending copy as position {} ({lots}, copy of master #{})",
                            position_label(filled.position_id),
                            pos.position_id
                        ),
                    });
                }
            }
        }

        // Dry-run: a master TP level filled; the simulated copies' own matching levels fill too.
        if self.mode == Mode::DryRun
            && let MasterChange::Reduced { cause: CloseCause::Protection, .. } = change
        {
            let tolerances: Vec<(i64, f64)> =
                self.follower_views(pos.symbol_id, pos.position_id).iter().filter_map(|v| v.spec.map(|s| (v.account_id, s.point_size() / 2.0))).collect();
            for (account, tolerance) in tolerances {
                for (copy, level) in self.book.fill_simulated_tp_levels(account, pos.position_id, &pos.protection.tp_levels, tolerance) {
                    self.record_close(Mode::DryRun, &copy, level.volume, None, copy.volume <= 0);
                    let lots = self.lots(account, copy.symbol_id, level.volume);
                    let left = if copy.volume > 0 { format!("{} left", self.lots(account, copy.symbol_id, copy.volume)) } else { "now closed".into() };
                    self.emit(EngineEvent::Action {
                        mode: Mode::DryRun,
                        login: self.login(account),
                        description: format!(
                            "FILL {lots} of position {} at its own TP level {} ({left}; copy of master #{})",
                            position_label(copy.position_id),
                            level.price,
                            pos.position_id
                        ),
                    });
                }
            }
        }

        if let MasterChange::Closed { .. } = change {
            self.master_fill_ms.remove(&pos.position_id);
        }
    }

    async fn on_order_change(&mut self, change: OrderChange) {
        let order = change.order().clone();
        let description = self.describe_order_change(&change);
        self.emit(EngineEvent::MasterChange { description });
        let Some(mid) = order.position_id else {
            let plan = planner::plan_order(&change, &self.follower_views(order.symbol_id, -1));
            self.execute(plan).await;
            return;
        };
        self.ensure_follower_specs(order.symbol_id).await;
        let plan = {
            let views = self.follower_views(order.symbol_id, mid);
            planner::plan_order(&change, &views)
        };
        self.execute(plan).await;
    }

    /// Loads each follower's spec for the master's symbol (matched by name).
    async fn ensure_follower_specs(&mut self, master_symbol_id: i64) {
        let Some(name) = self.catalog.name(self.master_id, master_symbol_id).map(str::to_owned) else { return };
        for account in self.followers.iter().map(|f| f.account_id).collect::<Vec<_>>() {
            if let Some(symbol) = self.catalog.id_by_name(account, &name) {
                self.ensure_spec(account, symbol).await;
            }
        }
    }

    /// What the planner needs to know about every follower for one master position/order.
    fn follower_views(&self, master_symbol_id: i64, master_position_id: i64) -> Vec<FollowerView<'_>> {
        let name = self.catalog.name(self.master_id, master_symbol_id);
        self.followers
            .iter()
            .map(|f| FollowerView {
                account_id: f.account_id,
                settings: &f.settings,
                master_spec: self.catalog.spec(self.master_id, master_symbol_id),
                symbol_name: name,
                spec: name.and_then(|n| self.catalog.id_by_name(f.account_id, n)).and_then(|id| self.catalog.spec(f.account_id, id)),
                linked: self.book.linked(f.account_id, master_position_id),
                pending: self.book.pending_for(f.account_id, master_position_id),
                blocked: if self.paused { Some(PAUSED_REASON) } else { self.risk.get(&f.account_id).and_then(|r| r.blocked.as_deref()) },
                open_positions: self.book.all().filter(|p| p.account_id == f.account_id).count()
                    + self.book.all_orders().filter(|o| o.account_id == f.account_id).count(),
            })
            .collect()
    }

    async fn on_follower(&mut self, e: &proto::ProtoOaExecutionEvent) -> Result<()> {
        let account = e.ctid_trader_account_id;
        self.book.apply_order(account, e);
        match self.book.apply(account, e) {
            FollowerUpdate::Filled { position, previous_volume, deal_time_ms } => {
                let mid = position.copied_from().unwrap_or_default();
                let latency_ms = deal_time_ms.zip(self.master_fill_ms.get(&mid).copied()).map(|(f, m)| f - m);
                self.emit(EngineEvent::FollowerFilled {
                    login: self.login(account),
                    master_position_id: mid,
                    position_id: position.position_id,
                    latency_ms,
                });
                self.ensure_spec(account, position.symbol_id).await;
                let fill_price = e.deal.as_ref().and_then(|d| d.execution_price).or(position.entry);
                self.record_open(Mode::Live, &position, position.volume - previous_volume, fill_price, deal_time_ms, latency_ms);
                if let Some(action) = self.post_fill_amend(&position) {
                    self.execute(Plan { actions: vec![action], notices: Vec::new() }).await;
                }
            }
            FollowerUpdate::Closed(p) => {
                self.record_close(Mode::Live, &p, p.volume, e.deal.as_ref(), true);
                let login = self.login(account);
                self.emit(EngineEvent::Notice {
                    login,
                    kind: NoticeKind::Info,
                    message: format!("position #{} (copy of master #{}) closed", p.position_id, p.copied_from().unwrap_or_default()),
                });
            }
            // A partial close realizes part of the P/L.
            FollowerUpdate::Changed(p) if e.deal.as_ref().is_some_and(|d| d.close_position_detail.is_some()) => {
                self.record_close(Mode::Live, &p, 0, e.deal.as_ref(), false);
            }
            FollowerUpdate::Changed(_) | FollowerUpdate::None => {}
        }
        Ok(())
    }

    /// Amendment that brings a freshly filled follower position in line with
    /// the master (exact prices in absolute mode, SL/TP the master added while
    /// the copy was in flight, …).
    fn post_fill_amend(&self, position: &PositionSnapshot) -> Option<Action> {
        let master = self.master.get(position.copied_from()?)?;
        let follower = self.followers.iter().find(|f| f.account_id == position.account_id)?;
        let spec = self.catalog.spec(position.account_id, position.symbol_id)?;
        planner::amend_if_needed(master, position, &follower.settings, spec)
    }

    async fn execute(&mut self, plan: Plan) {
        for n in plan.notices {
            if n.missed_copy {
                self.record_skip(n.account_id, n.master_position_id, &n.message);
            }
            let login = self.login(n.account_id);
            self.emit(EngineEvent::Notice { login, kind: n.kind, message: format!("master #{}: {}", n.master_position_id, n.message) });
        }
        if plan.actions.is_empty() {
            return;
        }
        match self.mode {
            Mode::DryRun => {
                for action in plan.actions {
                    self.emit_action(Mode::DryRun, &action);
                    let before = match &action {
                        Action::Close(c) => self.book.get(c.account_id, c.position_id).cloned(),
                        _ => None,
                    };
                    let simulated = self.book.simulate(&action);
                    match (&action, &simulated, before) {
                        (Action::Open(o), Some(sim), _) => self.record_open(Mode::DryRun, sim, o.volume, Some(o.base_price), None, None),
                        (Action::Close(c), _, Some(prev)) => self.record_close(Mode::DryRun, &prev, c.volume, None, c.full || c.volume >= prev.volume),
                        _ => {}
                    }
                    if let Some(simulated) = simulated
                        && let Some(amend) = self.post_fill_amend(&simulated)
                    {
                        self.emit_action(Mode::DryRun, &amend);
                        self.book.simulate(&amend);
                    }
                }
            }
            Mode::Live => {
                // Accounts in parallel, actions for one account in order.
                let mut by_account: Vec<(i64, Vec<Action>)> = Vec::new();
                for action in plan.actions {
                    match by_account.iter_mut().find(|(a, _)| *a == action.account_id()) {
                        Some((_, list)) => list.push(action),
                        None => by_account.push((action.account_id(), vec![action])),
                    }
                }
                let clients = &self.clients;
                let results = join_all(by_account.into_iter().map(|(account, actions)| async move {
                    let mut out = Vec::new();
                    for action in actions {
                        let result = match clients.get(&account) {
                            Some(client) => executor::send(client, &action).await.map_err(|e| e.to_string()),
                            None => Err(format!("no connection for account {account}")),
                        };
                        out.push((action, result));
                    }
                    out
                }))
                .await;
                for (action, result) in results.into_iter().flatten() {
                    match result {
                        Ok(()) => self.emit_action(Mode::Live, &action),
                        Err(error) => {
                            if let Action::Open(_) | Action::PlacePending(_) = &action {
                                self.record_skip(action.account_id(), action.master_position_id(), &format!("order rejected: {error}"));
                            }
                            let login = self.login(action.account_id());
                            let description = self.describe(&action);
                            self.emit(EngineEvent::ActionFailed { login, description, error });
                        }
                    }
                }
            }
        }
    }

    fn emit_action(&self, mode: Mode, action: &Action) {
        self.emit(EngineEvent::Action { mode, login: self.login(action.account_id()), description: self.describe(action) });
    }

    /// Reports an event (used by the supervisor).
    pub fn notify(&self, event: EngineEvent) {
        self.emit(event);
    }

    fn warn(&self, message: String) {
        self.emit(EngineEvent::Warning { message });
    }

    fn emit(&self, event: EngineEvent) {
        let _ = self.out.send(event);
    }

    /// History: a copy opened, or added `volume`.
    fn record_open(&self, mode: Mode, position: &PositionSnapshot, volume: i64, fill_price: Option<f64>, time_ms: Option<i64>, latency_ms: Option<i64>) {
        let Some(mid) = position.copied_from() else { return };
        let spec = self.catalog.spec(position.account_id, position.symbol_id);
        let master_price = self.master.get(mid).and_then(|m| m.entry);
        let slippage_pips = match (mode, master_price, fill_price, spec) {
            (Mode::Live, Some(m), Some(f), Some(spec)) => Some(spec.to_pips((f - m) * position.side.sign())),
            _ => None,
        };
        self.emit(EngineEvent::History {
            record: HistoryEvent::CopyOpened {
                mode,
                follower_login: self.login(position.account_id),
                follower_position_id: position.position_id,
                master_position_id: mid,
                symbol: self.symbol_label(position.account_id, position.symbol_id),
                side: position.side,
                lots: spec.map_or(0.0, |s| s.volume_to_lots(volume)),
                master_price,
                fill_price,
                slippage_pips,
                latency_ms,
                time_ms: time_ms.unwrap_or_else(now_ms),
            },
        });
    }

    /// History: a master trade or pending order not copied to a follower.
    fn record_skip(&self, account_id: i64, master_position_id: i64, reason: &str) {
        let symbol_id = self
            .master
            .get(master_position_id)
            .map(|p| p.symbol_id)
            .or_else(|| self.orders.all().find(|o| o.position_id == Some(master_position_id) || o.order_id == master_position_id).map(|o| o.symbol_id));
        self.emit(EngineEvent::History {
            record: HistoryEvent::CopySkipped {
                mode: self.mode,
                follower_login: self.login(account_id),
                master_position_id,
                symbol: symbol_id.map(|s| self.symbol_label(self.master_id, s)),
                reason: reason.to_owned(),
                time_ms: now_ms(),
            },
        });
    }

    /// History: `volume` of a copy closed; P/L comes from the closing deal (live).
    fn record_close(&self, mode: Mode, position: &PositionSnapshot, volume: i64, deal: Option<&proto::ProtoOaDeal>, full: bool) {
        let Some(mid) = position.copied_from() else { return };
        let detail = deal.and_then(|d| d.close_position_detail.as_ref());
        let pnl = detail.map(|c| crate::api::money(c.gross_profit + c.swap + c.commission + c.pnl_conversion_fee.unwrap_or(0), c.money_digits));
        let volume = detail.and_then(|c| c.closed_volume).unwrap_or(volume);
        let spec = self.catalog.spec(position.account_id, position.symbol_id);
        self.emit(EngineEvent::History {
            record: HistoryEvent::CopyClosed {
                mode,
                follower_login: self.login(position.account_id),
                follower_position_id: position.position_id,
                master_position_id: mid,
                lots: spec.map_or(0.0, |s| s.volume_to_lots(volume)),
                close_price: deal.and_then(|d| d.execution_price),
                pnl,
                full,
                time_ms: deal.map_or_else(now_ms, |d| d.execution_timestamp),
            },
        });
    }

    fn client(&self, account_id: i64) -> Result<&Client> {
        self.clients
            .get(&account_id)
            .ok_or_else(|| Error::Config(format!("no connection for account {account_id}")))
    }

    async fn ensure_spec(&mut self, account_id: i64, symbol_id: i64) {
        let Some(client) = self.clients.get(&account_id).cloned() else { return };
        if let Err(e) = self.catalog.ensure_specs(&client, account_id, &[symbol_id]).await {
            self.warn(format!("could not load symbol {symbol_id} for account {account_id}: {e}"));
        }
    }

    fn is_follower(&self, account_id: i64) -> bool {
        self.followers.iter().any(|f| f.account_id == account_id)
    }

    fn login(&self, account_id: i64) -> i64 {
        if account_id == self.master_id {
            return self.master_login;
        }
        self.followers.iter().find(|f| f.account_id == account_id).map_or(account_id, |f| f.login)
    }


    fn symbol_label(&self, account_id: i64, symbol_id: i64) -> String {
        self.catalog.name(account_id, symbol_id).map_or_else(|| format!("symbol #{symbol_id}"), str::to_owned)
    }

    fn lots(&self, account_id: i64, symbol_id: i64, volume: i64) -> String {
        match self.catalog.spec(account_id, symbol_id) {
            Some(s) => format!("{:.2} lots", s.volume_to_lots(volume)),
            None => format!("{:.2} units", volume as f64 / 100.0),
        }
    }

    fn describe_change(&self, change: &MasterChange) -> String {
        let p = change.position();
        let sym = self.symbol_label(p.account_id, p.symbol_id);
        let id = p.position_id;
        match change {
            MasterChange::Opened { fill_price, .. } => format!(
                "master opened {} {} {sym} #{id} @ {}{}",
                side(p.side),
                self.lots(p.account_id, p.symbol_id, p.volume),
                fill_price.or(p.entry).map_or_else(|| "?".into(), |v| v.to_string()),
                protection_summary(&p.protection),
            ),
            MasterChange::Increased { added, .. } => {
                format!("master added {} to #{id} {sym}", self.lots(p.account_id, p.symbol_id, *added))
            }
            MasterChange::Reduced { closed, before, cause, .. } => format!(
                "master closed {} of {} of #{id} {sym} ({})",
                self.lots(p.account_id, p.symbol_id, *closed),
                self.lots(p.account_id, p.symbol_id, *before),
                cause_text(*cause),
            ),
            MasterChange::Closed { cause, .. } => format!("master closed #{id} {sym} ({})", cause_text(*cause)),
            MasterChange::ProtectionChanged { previous, cause, .. } => format!(
                "master changed #{id} {sym}{}: was{} → now{}",
                if *cause == ProtectionCause::BreakEven { " (break-even triggered)" } else { "" },
                protection_summary(previous),
                protection_summary(&p.protection),
            ),
        }
    }

    fn describe(&self, action: &Action) -> String {
        match action {
            Action::Open(o) => {
                let mut s = format!(
                    "OPEN {} {} {} (copy of master #{})",
                    side(o.side),
                    self.lots(o.account_id, o.symbol_id, o.volume),
                    self.symbol_label(o.account_id, o.symbol_id),
                    o.master_position_id,
                );
                let spec = self.catalog.spec(o.account_id, o.symbol_id);
                match (o.slippage_points, spec) {
                    (Some(points), Some(spec)) => {
                        let pips = points as f64 * spec.point_size() / spec.pip_size();
                        let _ = write!(s, ", only within {pips:.1} pips of {}", o.base_price);
                    }
                    (Some(points), None) => {
                        let _ = write!(s, ", only within {points} points of {}", o.base_price);
                    }
                    (None, _) => s.push_str(", at market"),
                }
                if let Some(spec) = spec {
                    if let Some(d) = o.relative.stop_loss {
                        let _ = write!(s, ", SL {:.1} pips", spec.to_pips(from_relative_units(d)));
                    }
                    if let Some(d) = o.relative.take_profit {
                        let _ = write!(s, ", TP {:.1} pips", spec.to_pips(from_relative_units(d)));
                    }
                }
                if !o.tp_levels.is_empty() {
                    let _ = write!(s, ", {} TP level(s)", o.tp_levels.len());
                }
                if let Some(be) = o.break_even {
                    let _ = write!(s, ", break-even {}p+{}p", be.trigger_pips, be.extra_pips);
                }
                if o.trailing {
                    s.push_str(", trailing");
                }
                s
            }
            Action::Close(c) => {
                let symbol = self.book.get(c.account_id, c.position_id).map(|p| p.symbol_id);
                format!(
                    "CLOSE {}{} of position {} (copy of master #{})",
                    symbol.map_or_else(|| format!("{} units", c.volume as f64 / 100.0), |sym| self.lots(c.account_id, sym, c.volume)),
                    if c.full { "" } else { " (partial)" },
                    position_label(c.position_id),
                    c.master_position_id,
                )
            }
            Action::Amend(a) => format!(
                "SET{} on position {} (copy of master #{})",
                protection_summary(&a.protection),
                position_label(a.position_id),
                a.master_position_id,
            ),
            Action::PlacePending(p) | Action::ModifyPending(p) => {
                let verb = if p.order_id.is_some() { "MODIFY" } else { "PLACE" };
                let target = p.order_id.map(|id| format!(" order {}", position_label(id))).unwrap_or_default();
                format!(
                    "{verb}{target} {} {} {} {} @ {}{}{} (copy of master #{})",
                    p.kind.label(),
                    side(p.side),
                    self.lots(p.account_id, p.symbol_id, p.volume),
                    self.symbol_label(p.account_id, p.symbol_id),
                    p.price,
                    protection_summary(&Protection {
                        stop_loss: p.levels.stop_loss,
                        take_profit: p.levels.take_profit,
                        tp_levels: p.tp_levels.clone(),
                        break_even: p.break_even,
                        trailing: p.trailing,
                    }),
                    if p.mode == crate::copy::SlTpMode::Relative { " (relative)" } else { "" },
                    p.master_position_id,
                )
            }
            Action::CancelPending(c) => {
                format!("CANCEL pending order {} (copy of master #{})", position_label(c.order_id), c.master_position_id)
            }
        }
    }

    fn describe_order_change(&self, change: &OrderChange) -> String {
        let o = change.order();
        let sym = self.symbol_label(o.account_id, o.symbol_id);
        let what = format!("{} {} {} {sym} @ {}", o.kind.label(), side(o.side), self.lots(o.account_id, o.symbol_id, o.volume), o.price);
        match change {
            OrderChange::Placed(_) => format!("master placed {what} (order #{}){}", o.order_id, protection_summary(&o.protection)),
            OrderChange::Amended { previous, .. } => format!(
                "master modified order #{}: was {} @ {}{} → now {what}{}",
                o.order_id,
                self.lots(o.account_id, o.symbol_id, previous.volume),
                previous.price,
                protection_summary(&previous.protection),
                protection_summary(&o.protection),
            ),
            OrderChange::Ended { reason, .. } => format!(
                "master order #{} {} ({what})",
                o.order_id,
                match reason {
                    OrderEnd::Cancelled => "cancelled",
                    OrderEnd::Expired => "expired",
                    OrderEnd::Rejected => "rejected",
                }
            ),
            OrderChange::Filled(_) => format!("master order #{} filled ({what})", o.order_id),
        }
    }
}

fn side(s: Side) -> &'static str {
    match s {
        Side::Buy => "BUY",
        Side::Sell => "SELL",
    }
}

fn cause_text(c: CloseCause) -> &'static str {
    match c {
        CloseCause::Manual => "manual",
        CloseCause::Protection => "SL/TP",
        CloseCause::StopOut => "stop-out",
        CloseCause::Offline => "while the copier was offline",
    }
}

fn position_label(id: i64) -> String {
    if id < 0 { format!("sim#{}", -id) } else { format!("#{id}") }
}

fn protection_summary(p: &Protection) -> String {
    let mut s = String::new();
    match p.stop_loss {
        Some(sl) => {
            let _ = write!(s, " SL {sl}");
        }
        None => s.push_str(" no SL"),
    }
    match p.take_profit {
        Some(tp) => {
            let _ = write!(s, " TP {tp}");
        }
        None => s.push_str(" no TP"),
    }
    if !p.tp_levels.is_empty() {
        let levels: Vec<String> = p.tp_levels.iter().map(|l| l.price.to_string()).collect();
        let _ = write!(s, " levels[{}]", levels.join(", "));
    }
    if let Some(be) = p.break_even {
        let _ = write!(s, " BE {}p+{}p", be.trigger_pips, be.extra_pips);
    }
    if p.trailing {
        s.push_str(" trailing");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_serialize_with_a_type_tag_and_camel_case() {
        let ev = EngineEvent::Action { mode: Mode::DryRun, login: 7, description: "OPEN".into() };
        assert_eq!(
            serde_json::to_value(&ev).unwrap(),
            serde_json::json!({"type": "action", "mode": "dryRun", "login": 7, "description": "OPEN"})
        );
        let ev = EngineEvent::FollowerFilled { login: 7, master_position_id: 1, position_id: 2, latency_ms: Some(180) };
        assert_eq!(serde_json::to_value(&ev).unwrap()["latencyMs"], 180);
        let ev = EngineEvent::Notice { login: 7, kind: NoticeKind::Skipped, message: "x".into() };
        assert_eq!(serde_json::to_value(&ev).unwrap()["kind"], "skipped");
        assert_eq!(serde_json::to_value(EngineEvent::Warning { message: "w".into() }).unwrap()["type"], "warning");
    }
}
