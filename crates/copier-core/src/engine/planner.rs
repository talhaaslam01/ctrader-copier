//! Pure decision logic: master change + follower state → follower actions.

use super::classify::{CloseCause, MasterChange, MissedTrade, OrderChange};
use super::model::{BreakEven, OrderSnapshot, PendingKind, PositionSnapshot, Protection, copy_label};
use super::settings::FollowerSettings;
use crate::copy::protection::{self, Levels, RelativeLevels, TpLevel};
use crate::copy::volume::{self, PartialClose, VolumeCap, VolumeDecision, VolumeSkip};
use crate::copy::{Side, SlTpMode, SymbolSpec};

/// What the planner knows about one follower for one master change.
#[derive(Debug, Clone)]
pub struct FollowerView<'a> {
    pub account_id: i64,
    pub settings: &'a FollowerSettings,
    /// Master's spec for the traded symbol.
    pub master_spec: Option<&'a SymbolSpec>,
    /// Symbol name, for the follower's allow-list.
    pub symbol_name: Option<&'a str>,
    /// Follower's spec for the same symbol (matched by name), if it has it.
    pub spec: Option<&'a SymbolSpec>,
    /// Follower positions copying the master position.
    pub linked: Vec<&'a PositionSnapshot>,
    /// Follower pending orders copying the master position's pending order.
    pub pending: Vec<&'a OrderSnapshot>,
    /// Why new copies to this follower are blocked (loss guard, panic), if they are.
    pub blocked: Option<&'a str>,
    /// Open copies (positions + pending orders) on this follower, for `max_open_positions`.
    pub open_positions: usize,
}

/// New exposure (new copies, added volume, new pending orders) is refused when
/// a guard is active or the position cap is reached. Closes and SL/TP updates
/// always go through.
fn new_exposure_blocked(plan: &mut Plan, f: &FollowerView<'_>, mid: i64) -> bool {
    if let Some(reason) = f.blocked {
        plan.missed(f, mid, reason.to_owned());
        return true;
    }
    if let Some(max) = f.settings.max_open_positions
        && f.open_positions >= max as usize
    {
        plan.missed(f, mid, format!("max open positions ({max}) reached"));
        return true;
    }
    false
}

/// Open a follower position (market-range order).
#[derive(Debug, Clone, PartialEq)]
pub struct OpenOrder {
    pub account_id: i64,
    pub master_position_id: i64,
    /// Follower's symbol id.
    pub symbol_id: i64,
    pub side: Side,
    pub volume: i64,
    /// Master fill price: centre of the slippage range and anchor of relative SL/TP.
    pub base_price: f64,
    /// `None` sends a plain market order (no slippage limit).
    pub slippage_points: Option<i32>,
    /// SL/TP as distances from the fill (market orders reject absolute prices).
    pub relative: RelativeLevels,
    /// Advanced TP levels with prices relative to `base_price`; sent as distances.
    pub tp_levels: Vec<TpLevel>,
    pub break_even: Option<BreakEven>,
    pub trailing: bool,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CloseOrder {
    pub account_id: i64,
    pub position_id: i64,
    pub master_position_id: i64,
    pub volume: i64,
    pub full: bool,
}

/// Replace a follower position's protection (SL, TP, levels, BE, trailing).
#[derive(Debug, Clone, PartialEq)]
pub struct AmendOrder {
    pub account_id: i64,
    pub position_id: i64,
    pub master_position_id: i64,
    pub protection: Protection,
}

/// Place (or, with `order_id`, modify) a follower pending order.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingOrder {
    pub account_id: i64,
    pub master_position_id: i64,
    /// The follower order to modify; `None` places a new one.
    pub order_id: Option<i64>,
    pub symbol_id: i64,
    pub side: Side,
    pub kind: PendingKind,
    pub volume: i64,
    /// Limit price (limit) or stop price (stop / stop-limit).
    pub price: f64,
    /// Stop-limit range in points.
    pub slippage_points: Option<i64>,
    /// How SL/TP are sent: exact prices, or distances anchored to the fill.
    pub mode: SlTpMode,
    /// Absolute SL/TP (sent as distances from `price` in relative mode).
    pub levels: Levels,
    pub tp_levels: Vec<TpLevel>,
    pub break_even: Option<BreakEven>,
    pub trailing: bool,
    pub expires_at_ms: Option<i64>,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CancelPending {
    pub account_id: i64,
    pub order_id: i64,
    pub master_position_id: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Open(OpenOrder),
    Close(CloseOrder),
    Amend(AmendOrder),
    PlacePending(PendingOrder),
    ModifyPending(PendingOrder),
    CancelPending(CancelPending),
}

impl Action {
    pub fn account_id(&self) -> i64 {
        match self {
            Action::Open(o) => o.account_id,
            Action::Close(c) => c.account_id,
            Action::Amend(a) => a.account_id,
            Action::PlacePending(p) | Action::ModifyPending(p) => p.account_id,
            Action::CancelPending(c) => c.account_id,
        }
    }

    pub fn master_position_id(&self) -> i64 {
        match self {
            Action::Open(o) => o.master_position_id,
            Action::Close(c) => c.master_position_id,
            Action::Amend(a) => a.master_position_id,
            Action::PlacePending(p) | Action::ModifyPending(p) => p.master_position_id,
            Action::CancelPending(c) => c.master_position_id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeKind {
    /// The follower will not get this copy/change.
    Skipped,
    /// Copied, but changed (capped volume, dropped TP levels, …).
    Adjusted,
    /// Intentionally nothing to do.
    Info,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub account_id: i64,
    pub master_position_id: i64,
    pub kind: NoticeKind,
    pub message: String,
    /// The master trade is not copied to this follower (counts as a missed copy).
    pub missed_copy: bool,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Plan {
    pub actions: Vec<Action>,
    pub notices: Vec<Notice>,
}

impl Plan {
    fn notice(&mut self, f: &FollowerView<'_>, master_position_id: i64, kind: NoticeKind, message: impl Into<String>) {
        self.notices.push(Notice { account_id: f.account_id, master_position_id, kind, message: message.into(), missed_copy: false });
    }

    /// A skipped copy: the master trade (or pending order) is not copied to this follower.
    fn missed(&mut self, f: &FollowerView<'_>, master_position_id: i64, message: impl Into<String>) {
        self.notices.push(Notice { account_id: f.account_id, master_position_id, kind: NoticeKind::Skipped, message: message.into(), missed_copy: true });
    }
}

/// Decides what every enabled follower should do about `change`.
pub fn plan(change: &MasterChange, followers: &[FollowerView<'_>]) -> Plan {
    let mut plan = Plan::default();
    for f in followers.iter().filter(|f| f.settings.enabled) {
        match change {
            MasterChange::Opened { position, fill_price, missed, .. } => {
                if !f.pending.is_empty() || !f.linked.is_empty() {
                    // A filled master pending order: the follower's own pending copy
                    // fills (or already filled) by itself, so no market copy. A missed
                    // trade (start-up, re-sync) with a copy is simply already copied.
                    if missed.is_none() {
                        plan.notice(f, position.position_id, NoticeKind::Info, "master pending order filled; the follower's pending copy fills on its own");
                    }
                    continue;
                }
                if let Some(m) = missed
                    && !missed_trade_allowed(&mut plan, f, position, m)
                {
                    continue;
                }
                if new_exposure_blocked(&mut plan, f, position.position_id) {
                    continue;
                }
                plan_open(&mut plan, f, position, position.volume, *fill_price);
            }
            // Added volume is copied as a separate follower position linked to
            // the same master position; closes and amendments cover all of them.
            MasterChange::Increased { position, added, fill_price } => {
                if new_exposure_blocked(&mut plan, f, position.position_id) {
                    continue;
                }
                plan_open(&mut plan, f, position, *added, *fill_price);
            }
            MasterChange::Reduced { position, cause: CloseCause::Offline, .. } => {
                plan_offline_reduce(&mut plan, f, position);
            }
            MasterChange::Reduced { position, closed, before, cause } => {
                plan_reduce(&mut plan, f, position.position_id, *closed, *before, *cause);
            }
            MasterChange::Closed { position, .. } => {
                for l in &f.linked {
                    plan.actions.push(Action::Close(CloseOrder {
                        account_id: f.account_id,
                        position_id: l.position_id,
                        master_position_id: position.position_id,
                        volume: l.volume,
                        full: true,
                    }));
                }
            }
            // Manual changes and a fired break-even alike: the copy follows.
            MasterChange::ProtectionChanged { position, .. } => {
                plan_protection(&mut plan, f, position);
            }
        }
    }
    plan
}

/// Decides what every enabled follower should do about a master pending-order change.
pub fn plan_order(change: &OrderChange, followers: &[FollowerView<'_>]) -> Plan {
    let mut plan = Plan::default();
    let master = change.order();
    for f in followers.iter().filter(|f| f.settings.enabled) {
        let Some(mid) = master.position_id else {
            if matches!(change, OrderChange::Placed(_)) {
                plan.missed(f, master.order_id, "master order has no position id to link a copy to");
            }
            continue;
        };
        match change {
            OrderChange::Placed(o) => {
                if !f.pending.is_empty() {
                    continue; // already copied (e.g. found at start-up)
                }
                if new_exposure_blocked(&mut plan, f, mid) {
                    continue;
                }
                if let Some(order) = pending_order(&mut plan, f, o, mid, None) {
                    plan.actions.push(Action::PlacePending(order));
                }
            }
            OrderChange::Amended { order, .. } => {
                for copy in &f.pending {
                    if let Some(desired) = pending_order(&mut plan, f, order, mid, Some(copy.order_id))
                        && !matches_copy(&desired, copy, f.spec)
                    {
                        plan.actions.push(Action::ModifyPending(desired));
                    }
                }
            }
            OrderChange::Ended { .. } => {
                for copy in &f.pending {
                    plan.actions.push(Action::CancelPending(CancelPending { account_id: f.account_id, order_id: copy.order_id, master_position_id: mid }));
                }
            }
            // The follower's copy fills by itself; the position is handled as MasterChange::Opened.
            OrderChange::Filled(_) => {}
        }
    }
    plan
}

/// The follower order mirroring `master`, or `None` (with a notice) if it can't be copied.
fn pending_order(plan: &mut Plan, f: &FollowerView<'_>, master: &OrderSnapshot, mid: i64, order_id: Option<i64>) -> Option<PendingOrder> {
    let symbol = f.symbol_name.unwrap_or("symbol");
    if !f.settings.copies_symbol(f.symbol_name) {
        plan.missed(f, mid, format!("{symbol} is not in this follower's symbol list"));
        return None;
    }
    let (Some(mspec), Some(spec)) = (f.master_spec, f.spec) else {
        plan.missed(f, mid, format!("{symbol} is not available on this follower"));
        return None;
    };
    let volume = match volume::follower_volume(master.volume, mspec, spec, &f.settings.volume_rules()) {
        VolumeDecision::Copy { volume, capped } => {
            if let Some(VolumeCap::MaxLots { requested } | VolumeCap::SymbolMax { requested }) = capped {
                plan.notice(f, mid, NoticeKind::Adjusted, format!("pending order capped at {} lots instead of {}", lots(volume, spec), lots(requested, spec)));
            }
            volume
        }
        VolumeDecision::Skip(VolumeSkip::BelowMinimum { computed, min }) => {
            plan.missed(f, mid, format!("{} lots after multiplier is below the minimum {} lots", lots(computed, spec), lots(min, spec)));
            return None;
        }
        VolumeDecision::Skip(VolumeSkip::InvalidMultiplier) => {
            plan.missed(f, mid, "invalid multiplier");
            return None;
        }
    };
    let price = spec.round_price(master.price);
    let p = &master.protection;
    let round = |v: Option<f64>| v.map(|x| spec.round_price(x));
    let scaled = protection::scale_tp_levels(&p.tp_levels, master.volume, volume, spec, SlTpMode::Absolute, price, price);
    Some(PendingOrder {
        account_id: f.account_id,
        master_position_id: mid,
        order_id,
        symbol_id: spec.symbol_id,
        side: master.side,
        kind: master.kind,
        volume,
        price,
        slippage_points: master.slippage_points,
        mode: f.settings.sl_tp_mode,
        levels: Levels { stop_loss: round(p.stop_loss), take_profit: round(p.take_profit) },
        tp_levels: scaled.levels,
        break_even: p.break_even,
        trailing: p.trailing && p.stop_loss.is_some(),
        expires_at_ms: master.expires_at_ms,
        label: copy_label(mid),
    })
}

/// True if the follower's pending copy already matches the desired order.
fn matches_copy(desired: &PendingOrder, copy: &OrderSnapshot, spec: Option<&SymbolSpec>) -> bool {
    let tol = spec.map_or(1e-9, |s| s.point_size() / 2.0);
    let eq = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => (a - b).abs() < tol,
        _ => false,
    };
    (desired.price - copy.price).abs() < tol
        && desired.volume == copy.volume
        && desired.expires_at_ms == copy.expires_at_ms
        && eq(desired.levels.stop_loss, copy.protection.stop_loss)
        && eq(desired.levels.take_profit, copy.protection.take_profit)
        && desired.tp_levels.len() == copy.protection.tp_levels.len()
        && desired.tp_levels.iter().zip(&copy.protection.tp_levels).all(|(a, b)| a.volume == b.volume && (a.price - b.price).abs() < tol)
        && desired.break_even == copy.protection.break_even
        && desired.trailing == copy.protection.trailing
}

fn lots(v: i64, spec: &SymbolSpec) -> String {
    format!("{:.2}", spec.volume_to_lots(v))
}

fn plan_open(plan: &mut Plan, f: &FollowerView<'_>, master: &PositionSnapshot, master_volume: i64, fill_price: Option<f64>) {
    let mid = master.position_id;
    if !f.settings.copies_symbol(f.symbol_name) {
        return plan.missed(f, mid, format!("{} is not in this follower's symbol list", f.symbol_name.unwrap_or("symbol")));
    }
    let (Some(mspec), Some(spec)) = (f.master_spec, f.spec) else {
        return plan.missed(f, mid, format!("{} is not available on this follower", f.symbol_name.unwrap_or("symbol")));
    };
    let Some(base_price) = fill_price.or(master.entry) else {
        return plan.missed(f, mid, "master fill price unknown");
    };

    let volume = match volume::follower_volume(master_volume, mspec, spec, &f.settings.volume_rules()) {
        VolumeDecision::Copy { volume, capped } => {
            match capped {
                Some(VolumeCap::MaxLots { requested }) => plan.notice(
                    f,
                    mid,
                    NoticeKind::Adjusted,
                    format!("capped at max_lots: {} lots instead of {}", lots(volume, spec), lots(requested, spec)),
                ),
                Some(VolumeCap::SymbolMax { requested }) => plan.notice(
                    f,
                    mid,
                    NoticeKind::Adjusted,
                    format!("capped at symbol maximum: {} lots instead of {}", lots(volume, spec), lots(requested, spec)),
                ),
                None => {}
            }
            volume
        }
        VolumeDecision::Skip(VolumeSkip::BelowMinimum { computed, min }) => {
            return plan.missed(f, mid, format!("{} lots after multiplier is below the minimum {} lots", lots(computed, spec), lots(min, spec)));
        }
        VolumeDecision::Skip(VolumeSkip::InvalidMultiplier) => {
            return plan.missed(f, mid, "invalid multiplier");
        }
    };

    let p = &master.protection;
    let relative = protection::relative_levels(master.side, base_price, Levels { stop_loss: p.stop_loss, take_profit: p.take_profit });
    if (p.stop_loss.is_some() && relative.stop_loss.is_none()) || (p.take_profit.is_some() && relative.take_profit.is_none()) {
        plan.notice(f, mid, NoticeKind::Info, "SL/TP beyond entry; it will be set right after the fill");
    }
    let scaled = protection::scale_tp_levels(&p.tp_levels, master.volume, volume, spec, SlTpMode::Absolute, base_price, base_price);
    if scaled.dropped > 0 {
        plan.notice(f, mid, NoticeKind::Adjusted, format!("{} TP level(s) too small for this follower's size were dropped", scaled.dropped));
    }

    plan.actions.push(Action::Open(OpenOrder {
        account_id: f.account_id,
        master_position_id: mid,
        symbol_id: spec.symbol_id,
        side: master.side,
        volume,
        base_price,
        slippage_points: f.settings.max_slippage_pips.map(|pips| protection::pips_to_points(pips, spec)),
        relative,
        tp_levels: scaled.levels,
        break_even: p.break_even,
        trailing: p.trailing && relative.stop_loss.is_some(),
        label: copy_label(mid),
    }));
}

/// A trade the master opened while the copier was offline is copied only if
/// the price is still within the follower's `missed_trade_max_pips`.
fn missed_trade_allowed(plan: &mut Plan, f: &FollowerView<'_>, master: &PositionSnapshot, missed: &MissedTrade) -> bool {
    let mid = master.position_id;
    let Some(limit) = f.settings.missed_trade_max_pips else { return true };
    let (Some(spec), Some(entry)) = (f.master_spec, master.entry) else {
        plan.missed(f, mid, "opened while the copier was offline; entry price unknown");
        return false;
    };
    match missed.current_price {
        Some(price) if protection::within_pips(price, entry, limit, spec) => true,
        Some(price) => {
            plan.missed(
                f,
                mid,
                format!(
                    "opened while the copier was offline; the price moved {:.1} pips from the master's entry (limit {limit})",
                    spec.to_pips((price - entry).abs())
                ),
            );
            false
        }
        None => {
            plan.missed(f, mid, "opened while the copier was offline; current price unavailable (market closed?)");
            false
        }
    }
}

/// After a reconnect: bring follower copies down to the master's current
/// size (× multiplier). Targets, not percentages, so a follower whose own TP
/// level already fired offline is not closed twice.
fn plan_offline_reduce(plan: &mut Plan, f: &FollowerView<'_>, master: &PositionSnapshot) {
    let mid = master.position_id;
    let (Some(mspec), Some(spec)) = (f.master_spec, f.spec) else { return };
    if f.linked.is_empty() {
        return;
    }
    let target = match volume::follower_volume(master.volume, mspec, spec, &f.settings.volume_rules()) {
        VolumeDecision::Copy { volume, .. } => volume,
        VolumeDecision::Skip(_) => 0,
    };
    let held: i64 = f.linked.iter().map(|l| l.volume).sum();
    let mut excess = held - target;
    if excess < spec.min_volume {
        return;
    }
    for l in f.linked.iter().rev() {
        if excess <= 0 {
            break;
        }
        let close = spec.floor_to_step(excess.min(l.volume) as f64);
        let full = close >= l.volume || l.volume - close < spec.min_volume;
        let volume = if full { l.volume } else { close };
        if volume < spec.min_volume && !full {
            continue;
        }
        plan.actions.push(Action::Close(CloseOrder { account_id: f.account_id, position_id: l.position_id, master_position_id: mid, volume, full }));
        excess -= volume;
    }
}

fn plan_reduce(plan: &mut Plan, f: &FollowerView<'_>, mid: i64, closed: i64, before: i64, cause: CloseCause) {
    let Some(spec) = f.spec else {
        if !f.linked.is_empty() {
            plan.notice(f, mid, NoticeKind::Skipped, "symbol spec unavailable; partial close not mirrored");
        }
        return;
    };
    for l in &f.linked {
        if cause == CloseCause::Protection && !l.protection.tp_levels.is_empty() {
            plan.notice(f, mid, NoticeKind::Info, "master TP level hit; the follower's own TP level handles it");
            continue;
        }
        match volume::partial_close_volume(closed, before, l.volume, spec) {
            PartialClose::Full => plan.actions.push(Action::Close(CloseOrder {
                account_id: f.account_id,
                position_id: l.position_id,
                master_position_id: mid,
                volume: l.volume,
                full: true,
            })),
            PartialClose::Partial(volume) => plan.actions.push(Action::Close(CloseOrder {
                account_id: f.account_id,
                position_id: l.position_id,
                master_position_id: mid,
                volume,
                full: false,
            })),
            PartialClose::Skip { .. } => plan.notice(
                f,
                mid,
                NoticeKind::Skipped,
                format!("proportional partial close of a {} lot position is below the volume step", lots(l.volume, spec)),
            ),
        }
    }
}

fn plan_protection(plan: &mut Plan, f: &FollowerView<'_>, master: &PositionSnapshot) {
    let mid = master.position_id;
    for l in &f.linked {
        let Some(spec) = f.spec else {
            plan.notice(f, mid, NoticeKind::Skipped, "symbol spec unavailable; SL/TP change not mirrored");
            continue;
        };
        if let Some(action) = amend_if_needed(master, l, f.settings, spec) {
            plan.actions.push(action);
        }
    }
}

/// The protection a follower position should have, given the master's.
pub fn target_protection(master: &PositionSnapshot, follower: &PositionSnapshot, settings: &FollowerSettings, spec: &SymbolSpec) -> Protection {
    let mode = settings.sl_tp_mode;
    let master_entry = master.entry.or(follower.entry).unwrap_or(0.0);
    let follower_entry = follower.entry.unwrap_or(master_entry);
    let p = &master.protection;
    let levels = protection::follower_levels(
        mode,
        master_entry,
        follower_entry,
        Levels { stop_loss: p.stop_loss, take_profit: p.take_profit },
        spec,
    );
    let tp_levels = protection::scale_tp_levels(&p.tp_levels, master.volume, follower.volume, spec, mode, master_entry, follower_entry).levels;
    let mut target = Protection {
        stop_loss: levels.stop_loss,
        take_profit: levels.take_profit,
        tp_levels,
        break_even: p.break_even,
        trailing: p.trailing,
    };
    // A trailing follower stop moves on its own; never drag it back to the master's.
    if target.trailing && follower.protection.trailing {
        target.stop_loss = follower.protection.stop_loss;
    }
    target
}

/// An amendment bringing `follower` in line with `master`, if it differs.
/// Used after master SL/TP changes and right after a follower fill.
pub fn amend_if_needed(master: &PositionSnapshot, follower: &PositionSnapshot, settings: &FollowerSettings, spec: &SymbolSpec) -> Option<Action> {
    let target = target_protection(master, follower, settings, spec);
    (!target.approx_eq(&follower.protection, spec)).then_some(Action::Amend(AmendOrder {
        account_id: follower.account_id,
        position_id: follower.position_id,
        master_position_id: master.position_id,
        protection: target,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::classify::ProtectionCause;
    use crate::copy::test_support::eurusd;

    const LOT: i64 = 10_000_000;
    const F: i64 = 2;

    fn master() -> PositionSnapshot {
        PositionSnapshot {
            account_id: 1,
            position_id: 100,
            symbol_id: 1,
            side: Side::Buy,
            volume: LOT,
            entry: Some(1.10000),
            protection: Protection { stop_loss: Some(1.09800), take_profit: Some(1.10500), ..Default::default() },
            label: None,
        }
    }

    fn follower_pos(volume: i64, entry: f64, protection: Protection) -> PositionSnapshot {
        PositionSnapshot {
            account_id: F,
            position_id: 555,
            symbol_id: 1,
            side: Side::Buy,
            volume,
            entry: Some(entry),
            protection,
            label: Some(copy_label(100)),
        }
    }

    fn view<'a>(settings: &'a FollowerSettings, spec: &'a SymbolSpec, linked: Vec<&'a PositionSnapshot>) -> FollowerView<'a> {
        FollowerView { account_id: F, settings, master_spec: Some(spec), symbol_name: Some("EURUSD"), spec: Some(spec), linked, pending: vec![], blocked: None, open_positions: 0 }
    }

    fn opened(position: PositionSnapshot, fill: f64) -> MasterChange {
        MasterChange::Opened { position, fill_price: Some(fill), fill_time_ms: Some(1), missed: None }
    }

    fn only_open(plan: &Plan) -> &OpenOrder {
        match plan.actions.as_slice() {
            [Action::Open(o)] => o,
            other => panic!("expected one open, got {other:?} / {:?}", plan.notices),
        }
    }

    #[test]
    fn open_copies_with_multiplier_relative_levels_and_slippage() {
        let spec = eurusd();
        let mut s = FollowerSettings::new(7);
        s.multiplier = 0.5;
        let p = plan(&opened(master(), 1.10000), &[view(&s, &spec, vec![])]);
        let o = only_open(&p);
        assert_eq!(o.account_id, F);
        assert_eq!(o.volume, LOT / 2);
        assert_eq!(o.side, Side::Buy);
        assert_eq!(o.base_price, 1.10000);
        assert_eq!(o.slippage_points, Some(30), "3 pips on 5-digit FX");
        assert_eq!(o.relative, RelativeLevels { stop_loss: Some(200), take_profit: Some(500) });
        assert_eq!(o.label, "cpy:100");
        assert!(p.notices.is_empty());
    }

    #[test]
    fn open_without_slippage_limit_and_with_tp_levels_and_break_even() {
        let spec = eurusd();
        let mut s = FollowerSettings::new(7);
        s.max_slippage_pips = None;
        s.multiplier = 2.0;
        let mut m = master();
        m.protection.tp_levels = vec![TpLevel { price: 1.102, volume: LOT / 2 }];
        m.protection.break_even = Some(BreakEven { trigger_pips: 10, extra_pips: 1 });
        m.protection.trailing = true;
        let p = plan(&opened(m, 1.1), &[view(&s, &spec, vec![])]);
        let o = only_open(&p);
        assert_eq!(o.slippage_points, None);
        assert_eq!(o.tp_levels, vec![TpLevel { price: 1.102, volume: LOT }]);
        assert_eq!(o.break_even, Some(BreakEven { trigger_pips: 10, extra_pips: 1 }));
        assert!(o.trailing);
    }

    #[test]
    fn open_skips_and_adjusts_with_reasons() {
        let spec = eurusd();

        let mut tiny = FollowerSettings::new(7);
        tiny.multiplier = 0.001;
        let p = plan(&opened(master(), 1.1), &[view(&tiny, &spec, vec![])]);
        assert!(p.actions.is_empty());
        assert_eq!(p.notices[0].kind, NoticeKind::Skipped);
        assert!(p.notices[0].message.contains("below the minimum"), "{:?}", p.notices);

        let mut capped = FollowerSettings::new(7);
        capped.multiplier = 5.0;
        capped.max_lots = Some(2.0);
        let p = plan(&opened(master(), 1.1), &[view(&capped, &spec, vec![])]);
        assert_eq!(only_open(&p).volume, 2 * LOT);
        assert_eq!(p.notices[0].kind, NoticeKind::Adjusted);
        assert!(p.notices[0].message.contains("2.00 lots instead of 5.00"));

        let mut filtered = FollowerSettings::new(7);
        filtered.symbols = Some(vec!["XAUUSD".into()]);
        let p = plan(&opened(master(), 1.1), &[view(&filtered, &spec, vec![])]);
        assert!(p.actions.is_empty());
        assert!(p.notices[0].message.contains("symbol list"));

        let s = FollowerSettings::new(7);
        let mut missing = view(&s, &spec, vec![]);
        missing.spec = None;
        let p = plan(&opened(master(), 1.1), &[missing]);
        assert!(p.notices[0].message.contains("not available"));
    }

    #[test]
    fn disabled_followers_are_ignored_silently() {
        let spec = eurusd();
        let mut s = FollowerSettings::new(7);
        s.enabled = false;
        assert_eq!(plan(&opened(master(), 1.1), &[view(&s, &spec, vec![])]), Plan::default());
    }

    #[test]
    fn open_with_sl_beyond_entry_defers_it_to_post_fill_amend() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let mut m = master();
        m.protection.stop_loss = Some(1.1010); // buy with SL above entry (edge case)
        let p = plan(&opened(m, 1.1), &[view(&s, &spec, vec![])]);
        assert_eq!(only_open(&p).relative.stop_loss, None);
        assert!(!only_open(&p).trailing);
        assert_eq!(p.notices[0].kind, NoticeKind::Info);
    }

    #[test]
    fn increase_opens_an_additional_linked_copy() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let existing = follower_pos(LOT, 1.1, Protection::default());
        let mut m = master();
        m.volume = 2 * LOT;
        let change = MasterChange::Increased { position: m, added: LOT, fill_price: Some(1.1010) };
        let p = plan(&change, &[view(&s, &spec, vec![&existing])]);
        let o = only_open(&p);
        assert_eq!(o.volume, LOT);
        assert_eq!(o.base_price, 1.1010);
    }

    #[test]
    fn full_close_closes_every_linked_position() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let a = follower_pos(LOT, 1.1, Protection::default());
        let mut b = follower_pos(LOT / 2, 1.1, Protection::default());
        b.position_id = 556;
        let change = MasterChange::Closed { position: master(), cause: CloseCause::Manual };
        let p = plan(&change, &[view(&s, &spec, vec![&a, &b])]);
        assert_eq!(
            p.actions,
            vec![
                Action::Close(CloseOrder { account_id: F, position_id: 555, master_position_id: 100, volume: LOT, full: true }),
                Action::Close(CloseOrder { account_id: F, position_id: 556, master_position_id: 100, volume: LOT / 2, full: true }),
            ]
        );
        // Nothing linked → nothing to do.
        assert_eq!(plan(&change, &[view(&s, &spec, vec![])]), Plan::default());
    }

    #[test]
    fn manual_partial_close_is_proportional() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let f = follower_pos(2 * LOT, 1.1, Protection::default());
        let mut m = master();
        m.volume = LOT / 2;
        let change = MasterChange::Reduced { position: m, closed: LOT / 2, before: LOT, cause: CloseCause::Manual };
        let p = plan(&change, &[view(&s, &spec, vec![&f])]);
        assert_eq!(
            p.actions,
            vec![Action::Close(CloseOrder { account_id: F, position_id: 555, master_position_id: 100, volume: LOT, full: false })]
        );
    }

    #[test]
    fn tp_level_hit_is_left_to_follower_unless_it_has_no_levels() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let mut m = master();
        m.volume = LOT / 2;
        let change = MasterChange::Reduced { position: m, closed: LOT / 2, before: LOT, cause: CloseCause::Protection };

        let with_levels = follower_pos(LOT, 1.1, Protection { tp_levels: vec![TpLevel { price: 1.102, volume: LOT / 2 }], ..Default::default() });
        let p = plan(&change, &[view(&s, &spec, vec![&with_levels])]);
        assert!(p.actions.is_empty());
        assert_eq!(p.notices[0].kind, NoticeKind::Info);

        // Follower's level was dropped (too small) → mirror the close instead.
        let without = follower_pos(LOT, 1.1, Protection::default());
        let p = plan(&change, &[view(&s, &spec, vec![&without])]);
        assert!(matches!(p.actions.as_slice(), [Action::Close(CloseOrder { volume, full: false, .. })] if *volume == LOT / 2));
    }

    #[test]
    fn protection_change_amends_per_mode() {
        let spec = eurusd();
        let mut m = master();
        m.protection.stop_loss = Some(1.09900);
        let change = MasterChange::ProtectionChanged { position: m.clone(), previous: master().protection, cause: ProtectionCause::Manual };
        // Follower filled 1.5 pips worse, currently mirrors the old SL relatively.
        let f = follower_pos(LOT, 1.10015, Protection { stop_loss: Some(1.09815), take_profit: Some(1.10515), ..Default::default() });

        let rel = FollowerSettings::new(7);
        match plan(&change, &[view(&rel, &spec, vec![&f])]).actions.as_slice() {
            [Action::Amend(a)] => {
                assert_eq!(a.protection.stop_loss, Some(1.09915));
                assert_eq!(a.protection.take_profit, Some(1.10515));
            }
            other => panic!("{other:?}"),
        }

        let mut abs = FollowerSettings::new(7);
        abs.sl_tp_mode = SlTpMode::Absolute;
        match plan(&change, &[view(&abs, &spec, vec![&f])]).actions.as_slice() {
            [Action::Amend(a)] => {
                assert_eq!(a.protection.stop_loss, Some(1.09900));
                assert_eq!(a.protection.take_profit, Some(1.10500));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn no_amend_when_already_in_line() {
        let spec = eurusd();
        let s = FollowerSettings::new(7); // relative
        let f = follower_pos(LOT, 1.10015, Protection { stop_loss: Some(1.09815), take_profit: Some(1.10515), ..Default::default() });
        assert_eq!(amend_if_needed(&master(), &f, &s, &spec), None);
    }

    #[test]
    fn post_fill_amend_in_absolute_mode() {
        // Market copy filled with relative SL/TP; absolute mode then snaps to master prices.
        let spec = eurusd();
        let mut s = FollowerSettings::new(7);
        s.sl_tp_mode = SlTpMode::Absolute;
        let f = follower_pos(LOT, 1.10015, Protection { stop_loss: Some(1.09815), take_profit: Some(1.10515), ..Default::default() });
        match amend_if_needed(&master(), &f, &s, &spec) {
            Some(Action::Amend(a)) => {
                assert_eq!(a.protection.stop_loss, Some(1.098));
                assert_eq!(a.protection.take_profit, Some(1.105));
                assert_eq!(a.position_id, 555);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn break_even_trigger_is_mirrored_and_trailing_stop_not_overridden() {
        // The master's break-even fired (SL to entry, break-even consumed): the copy
        // gets its SL at its own entry at the same moment, instead of waiting for
        // its own trigger.
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let mut m = master();
        m.protection.stop_loss = Some(1.1);
        let f = follower_pos(LOT, 1.1002, Protection { break_even: Some(BreakEven { trigger_pips: 10, extra_pips: 0 }), ..Default::default() });
        let change = MasterChange::ProtectionChanged { position: m, previous: master().protection, cause: ProtectionCause::BreakEven };
        let p = plan(&change, &[view(&s, &spec, vec![&f])]);
        match p.actions.as_slice() {
            [Action::Amend(a)] => {
                assert!((a.protection.stop_loss.unwrap() - 1.1002).abs() < 1e-9, "{:?}", a.protection.stop_loss);
                assert_eq!(a.protection.break_even, None);
            }
            other => panic!("{other:?}"),
        }

        // Trailing on both: TP change is mirrored, follower's trailed SL kept.
        let mut m = master();
        m.protection.trailing = true;
        m.protection.take_profit = Some(1.1060);
        let f = follower_pos(LOT, 1.1, Protection { stop_loss: Some(1.0995), take_profit: Some(1.105), trailing: true, ..Default::default() });
        match amend_if_needed(&m, &f, &s, &spec) {
            Some(Action::Amend(a)) => {
                assert_eq!(a.protection.stop_loss, Some(1.0995));
                assert_eq!(a.protection.take_profit, Some(1.106));
            }
            other => panic!("{other:?}"),
        }
    }

    fn master_order(price: f64) -> OrderSnapshot {
        OrderSnapshot {
            account_id: 1,
            order_id: 7,
            position_id: Some(100),
            symbol_id: 1,
            side: Side::Buy,
            kind: PendingKind::Limit,
            volume: LOT,
            price,
            slippage_points: None,
            protection: Protection { stop_loss: Some(1.09300), take_profit: Some(1.10000), ..Default::default() },
            expires_at_ms: Some(1_900_000_000_000),
            label: None,
        }
    }

    fn copy_of(p: &PendingOrder, order_id: i64) -> OrderSnapshot {
        OrderSnapshot {
            account_id: p.account_id,
            order_id,
            position_id: Some(9000),
            symbol_id: p.symbol_id,
            side: p.side,
            kind: p.kind,
            volume: p.volume,
            price: p.price,
            slippage_points: p.slippage_points,
            protection: Protection {
                stop_loss: p.levels.stop_loss,
                take_profit: p.levels.take_profit,
                tp_levels: p.tp_levels.clone(),
                break_even: p.break_even,
                trailing: p.trailing,
            },
            expires_at_ms: p.expires_at_ms,
            label: Some(p.label.clone()),
        }
    }

    #[test]
    fn placed_pending_order_is_copied_with_scaled_volume() {
        let spec = eurusd();
        let mut s = FollowerSettings::new(7);
        s.multiplier = 0.5;
        let p = plan_order(&OrderChange::Placed(master_order(1.09500)), &[view(&s, &spec, vec![])]);
        match p.actions.as_slice() {
            [Action::PlacePending(o)] => {
                assert_eq!((o.kind, o.side, o.volume, o.price), (PendingKind::Limit, Side::Buy, LOT / 2, 1.095));
                assert_eq!(o.order_id, None);
                assert_eq!(o.levels, Levels { stop_loss: Some(1.093), take_profit: Some(1.1) });
                assert_eq!(o.mode, SlTpMode::Relative);
                assert_eq!(o.expires_at_ms, Some(1_900_000_000_000));
                assert_eq!(o.label, "cpy:100");
            }
            other => panic!("{other:?} {:?}", p.notices),
        }
    }

    #[test]
    fn pending_order_skips_follow_the_same_rules() {
        let spec = eurusd();
        let mut tiny = FollowerSettings::new(7);
        tiny.multiplier = 0.001;
        let p = plan_order(&OrderChange::Placed(master_order(1.095)), &[view(&tiny, &spec, vec![])]);
        assert!(p.actions.is_empty());
        assert!(p.notices[0].message.contains("below the minimum"));

        let s = FollowerSettings::new(7);
        let mut no_pos = master_order(1.095);
        no_pos.position_id = None;
        let p = plan_order(&OrderChange::Placed(no_pos), &[view(&s, &spec, vec![])]);
        assert!(p.notices[0].message.contains("no position id"));
    }

    #[test]
    fn amended_master_order_modifies_the_copy_only_when_different() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let placed = match plan_order(&OrderChange::Placed(master_order(1.095)), &[view(&s, &spec, vec![])]).actions.remove(0) {
            Action::PlacePending(o) => o,
            other => panic!("{other:?}"),
        };
        let copy = copy_of(&placed, 555);

        // Price moved on the master → modify the follower's order 555.
        let change = OrderChange::Amended { order: master_order(1.094), previous: Box::new(master_order(1.095)) };
        let mut v = view(&s, &spec, vec![]);
        v.pending = vec![&copy];
        match plan_order(&change, &[v.clone()]).actions.as_slice() {
            [Action::ModifyPending(o)] => assert_eq!((o.order_id, o.price), (Some(555), 1.094)),
            other => panic!("{other:?}"),
        }

        // Already in line → nothing.
        let same = OrderChange::Amended { order: master_order(1.095), previous: Box::new(master_order(1.096)) };
        assert!(plan_order(&same, &[v]).actions.is_empty());
    }

    #[test]
    fn ended_master_order_cancels_copies_and_fill_opens_nothing() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let placed = match plan_order(&OrderChange::Placed(master_order(1.095)), &[view(&s, &spec, vec![])]).actions.remove(0) {
            Action::PlacePending(o) => o,
            other => panic!("{other:?}"),
        };
        let copy = copy_of(&placed, 555);
        let mut v = view(&s, &spec, vec![]);
        v.pending = vec![&copy];

        let ended = OrderChange::Ended { order: master_order(1.095), reason: super::super::classify::OrderEnd::Expired };
        assert_eq!(
            plan_order(&ended, &[v.clone()]).actions,
            vec![Action::CancelPending(CancelPending { account_id: F, order_id: 555, master_position_id: 100 })]
        );
        assert!(plan_order(&OrderChange::Filled(master_order(1.095)), &[v.clone()]).actions.is_empty());

        // The resulting master position does not trigger a market copy.
        let p = plan(&opened(master(), 1.095), &[v]);
        assert!(p.actions.is_empty());
        assert_eq!(p.notices[0].kind, NoticeKind::Info);
    }

    #[test]
    fn opened_position_already_copied_by_a_filled_pending_order_is_not_copied_again() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let filled_copy = follower_pos(LOT, 1.095, Protection::default());
        let p = plan(&opened(master(), 1.095), &[view(&s, &spec, vec![&filled_copy])]);
        assert!(p.actions.is_empty());
    }

    fn missed(price: Option<f64>) -> MasterChange {
        MasterChange::Opened { position: master(), fill_price: None, fill_time_ms: None, missed: Some(MissedTrade { current_price: price }) }
    }

    #[test]
    fn missed_trades_are_copied_only_near_the_master_entry() {
        let spec = eurusd();
        let s = FollowerSettings::new(7); // missed_trade_max_pips = 3
        // 2 pips away → copied at the master's entry as base price.
        let p = plan(&missed(Some(1.10020)), &[view(&s, &spec, vec![])]);
        assert_eq!(only_open(&p).base_price, 1.1);
        // 5 pips away → skipped with the distance.
        let p = plan(&missed(Some(1.10050)), &[view(&s, &spec, vec![])]);
        assert!(p.actions.is_empty());
        assert!(p.notices[0].message.contains("5.0 pips"), "{:?}", p.notices);
        // Market closed → skipped.
        let p = plan(&missed(None), &[view(&s, &spec, vec![])]);
        assert!(p.notices[0].message.contains("unavailable"));
        // No limit configured → always copied.
        let mut any = FollowerSettings::new(7);
        any.missed_trade_max_pips = None;
        assert_eq!(plan(&missed(None), &[view(&any, &spec, vec![])]).actions.len(), 1);
    }

    #[test]
    fn offline_reduction_targets_the_master_size_instead_of_a_percentage() {
        let spec = eurusd();
        let s = FollowerSettings::new(7); // ×1
        let mut m = master();
        m.volume = LOT / 2; // master went 1.00 → 0.50 while offline
        let change = MasterChange::Reduced { position: m.clone(), closed: LOT / 2, before: LOT, cause: CloseCause::Offline };

        // Follower still holds 1.00 → close 0.50.
        let f = follower_pos(LOT, 1.1, Protection::default());
        assert_eq!(
            plan(&change, &[view(&s, &spec, vec![&f])]).actions,
            vec![Action::Close(CloseOrder { account_id: F, position_id: 555, master_position_id: 100, volume: LOT / 2, full: false })]
        );
        // Follower's own TP level already took it to 0.50 → nothing (no double close).
        let f = follower_pos(LOT / 2, 1.1, Protection::default());
        assert!(plan(&change, &[view(&s, &spec, vec![&f])]).actions.is_empty());
    }

    #[test]
    fn guards_block_new_exposure_but_not_closes() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let mut blocked = view(&s, &spec, vec![]);
        blocked.blocked = Some("daily loss guard: equity 95,900.00 …");
        let p = plan(&opened(master(), 1.1), &[blocked.clone()]);
        assert!(p.actions.is_empty());
        assert!(p.notices[0].message.starts_with("daily loss guard"));
        assert!(plan_order(&OrderChange::Placed(master_order(1.095)), &[blocked]).actions.is_empty());

        // Closing an existing copy still happens while blocked.
        let f = follower_pos(LOT, 1.1, Protection::default());
        let mut v = view(&s, &spec, vec![&f]);
        v.blocked = Some("max loss guard");
        let p = plan(&MasterChange::Closed { position: master(), cause: CloseCause::Manual }, &[v]);
        assert!(matches!(p.actions.as_slice(), [Action::Close(_)]));
    }

    #[test]
    fn max_open_positions_cap() {
        let spec = eurusd();
        let mut s = FollowerSettings::new(7);
        s.max_open_positions = Some(2);
        let mut v = view(&s, &spec, vec![]);
        v.open_positions = 2;
        let p = plan(&opened(master(), 1.1), &[v.clone()]);
        assert!(p.notices[0].message.contains("max open positions (2)"));
        v.open_positions = 1;
        assert_eq!(plan(&opened(master(), 1.1), &[v]).actions.len(), 1);
    }

    #[test]
    fn plans_for_each_follower_independently() {
        let spec = eurusd();
        let a = FollowerSettings::new(7);
        let mut b = FollowerSettings::new(8);
        b.multiplier = 3.0;
        let mut vb = view(&b, &spec, vec![]);
        vb.account_id = 3;
        let p = plan(&opened(master(), 1.1), &[view(&a, &spec, vec![]), vb]);
        let vols: Vec<(i64, i64)> = p.actions.iter().map(|a| match a {
            Action::Open(o) => (o.account_id, o.volume),
            _ => unreachable!(),
        }).collect();
        assert_eq!(vols, vec![(F, LOT), (3, 3 * LOT)]);
    }
}
