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
use classify::{CloseCause, MasterBook, MasterChange, ProtectionCause};
use executor::{FollowerBook, FollowerUpdate};
use model::{PositionSnapshot, Protection};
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
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum EngineEvent {
    Started { mode: Mode, master_login: i64, followers: Vec<i64>, master_positions: usize, linked_positions: usize },
    MasterChange { description: String },
    /// Sent (live) or would be sent (dry-run).
    Action { mode: Mode, login: i64, description: String },
    ActionFailed { login: i64, description: String, error: String },
    Notice { login: i64, kind: NoticeKind, message: String },
    FollowerFilled { login: i64, master_position_id: i64, position_id: i64, latency_ms: Option<i64> },
    Warning { message: String },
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

/// Positions known to the engine.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineSnapshot {
    pub mode: Mode,
    pub master: Vec<PositionView>,
    pub followers: Vec<PositionView>,
}

pub struct Engine {
    mode: Mode,
    master_id: i64,
    master_login: i64,
    followers: Vec<FollowerAccount>,
    clients: HashMap<i64, Client>,
    master: MasterBook,
    book: FollowerBook,
    catalog: SymbolCatalog,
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
            book: FollowerBook::default(),
            catalog: SymbolCatalog::default(),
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
        let symbols: Vec<i64> = snaps.iter().map(|p| p.symbol_id).collect();
        engine.catalog.ensure_specs(&master_client, engine.master_id, &symbols).await?;
        engine.master.seed(snaps);

        let mut linked = 0;
        for f in engine.followers.clone() {
            let client = engine.client(f.account_id)?.clone();
            let rec = client.reconcile(f.account_id).await?;
            let mut symbols = Vec::new();
            for snap in rec.position.iter().filter_map(|p| PositionSnapshot::from_proto(f.account_id, p)) {
                let Some(mid) = snap.copied_from() else { continue };
                if engine.master.get(mid).is_some() {
                    symbols.push(snap.symbol_id);
                    engine.book.upsert(snap);
                    linked += 1;
                } else {
                    engine.warn(format!(
                        "follower {} position #{} copies master #{mid}, which is no longer open (left untouched)",
                        f.login, snap.position_id
                    ));
                }
            }
            engine.catalog.ensure_specs(&client, f.account_id, &symbols).await?;
        }

        let uncopied = engine.master_positions_without_copies();
        engine.emit(EngineEvent::Started {
            mode: engine.mode,
            master_login: engine.master_login,
            followers: engine.followers.iter().map(|f| f.login).collect(),
            master_positions: engine.master.len(),
            linked_positions: linked,
        });
        if uncopied > 0 {
            engine.warn(format!(
                "{uncopied} master position(s) were already open without copies; they are tracked but not copied"
            ));
        }
        Ok(engine)
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Current master positions and their follower copies, for display.
    pub fn snapshot(&self) -> EngineSnapshot {
        let mut master: Vec<PositionView> = self.master.positions().map(|p| self.position_view(p)).collect();
        master.sort_by_key(|p| p.position_id);
        let mut followers: Vec<PositionView> = self.book.all().map(|p| self.position_view(p)).collect();
        followers.sort_by_key(|p| (p.login, p.position_id));
        EngineSnapshot { mode: self.mode, master, followers }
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

        let name = self.catalog.name(self.master_id, pos.symbol_id).map(str::to_owned);
        if let Some(name) = &name {
            for account in self.followers.iter().map(|f| f.account_id).collect::<Vec<_>>() {
                if let Some(symbol) = self.catalog.id_by_name(account, name) {
                    self.ensure_spec(account, symbol).await;
                }
            }
        }

        let plan = {
            let views: Vec<FollowerView<'_>> = self
                .followers
                .iter()
                .map(|f| FollowerView {
                    account_id: f.account_id,
                    settings: &f.settings,
                    master_spec: self.catalog.spec(self.master_id, pos.symbol_id),
                    symbol_name: name.as_deref(),
                    spec: name
                        .as_deref()
                        .and_then(|n| self.catalog.id_by_name(f.account_id, n))
                        .and_then(|id| self.catalog.spec(f.account_id, id)),
                    linked: self.book.linked(f.account_id, pos.position_id),
                })
                .collect();
            planner::plan(&change, &views)
        };
        self.execute(plan).await;

        if let MasterChange::Closed { .. } = change {
            self.master_fill_ms.remove(&pos.position_id);
        }
    }

    async fn on_follower(&mut self, e: &proto::ProtoOaExecutionEvent) -> Result<()> {
        let account = e.ctid_trader_account_id;
        match self.book.apply(account, e) {
            FollowerUpdate::Filled { position, deal_time_ms, .. } => {
                let mid = position.copied_from().unwrap_or_default();
                let latency_ms = deal_time_ms.zip(self.master_fill_ms.get(&mid).copied()).map(|(f, m)| f - m);
                self.emit(EngineEvent::FollowerFilled {
                    login: self.login(account),
                    master_position_id: mid,
                    position_id: position.position_id,
                    latency_ms,
                });
                self.ensure_spec(account, position.symbol_id).await;
                if let Some(action) = self.post_fill_amend(&position) {
                    self.execute(Plan { actions: vec![action], notices: Vec::new() }).await;
                }
            }
            FollowerUpdate::Closed(p) => {
                let login = self.login(account);
                self.emit(EngineEvent::Notice {
                    login,
                    kind: NoticeKind::Info,
                    message: format!("position #{} (copy of master #{}) closed", p.position_id, p.copied_from().unwrap_or_default()),
                });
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
                    if let Some(simulated) = self.book.simulate(&action)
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

    fn warn(&self, message: String) {
        self.emit(EngineEvent::Warning { message });
    }

    fn emit(&self, event: EngineEvent) {
        let _ = self.out.send(event);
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

    fn master_positions_without_copies(&self) -> usize {
        let copied: std::collections::HashSet<i64> = self.book.all().filter_map(|p| p.copied_from()).collect();
        self.master.positions().filter(|p| !copied.contains(&p.position_id)).count()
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
