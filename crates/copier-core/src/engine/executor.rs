//! Follower position tracking, dry-run simulation, and turning planned
//! actions into Open API requests (live mode only).

use std::collections::HashMap;

use super::model::{OrderSnapshot, PendingKind, PositionSnapshot, Protection};
use super::planner::{Action, AmendOrder, CancelPending, CloseOrder, OpenOrder, PendingOrder};
use crate::client::Client;
use crate::copy::{SlTpMode, from_relative_units, protection};
use crate::error::Result;
use crate::proto::{self, ProtoOaExecutionType as Exec, ProtoOaOrderType, ProtoOaPositionStatus};

/// Follower positions that copy master positions (real ones in live mode,
/// simulated ones — negative ids — in dry-run).
#[derive(Debug, Default)]
pub struct FollowerBook {
    positions: HashMap<i64, HashMap<i64, PositionSnapshot>>,
    orders: HashMap<i64, HashMap<i64, OrderSnapshot>>,
    simulated: i64,
}

/// What a follower execution event did to a copied position.
#[derive(Debug, Clone, PartialEq)]
pub enum FollowerUpdate {
    /// Not a copied position, or nothing changed.
    None,
    /// A copy order filled (new position or added volume).
    Filled { position: PositionSnapshot, previous_volume: i64, deal_time_ms: Option<i64> },
    /// Protection or volume changed without a fill.
    Changed(PositionSnapshot),
    Closed(PositionSnapshot),
}

impl FollowerBook {
    /// Follower positions on `account_id` that copy `master_position_id`.
    pub fn linked(&self, account_id: i64, master_position_id: i64) -> Vec<&PositionSnapshot> {
        let mut out: Vec<_> = self
            .positions
            .get(&account_id)
            .into_iter()
            .flat_map(|m| m.values())
            .filter(|p| p.copied_from() == Some(master_position_id))
            .collect();
        out.sort_by_key(|p| p.position_id);
        out
    }

    pub fn get(&self, account_id: i64, position_id: i64) -> Option<&PositionSnapshot> {
        self.positions.get(&account_id)?.get(&position_id)
    }

    pub fn all(&self) -> impl Iterator<Item = &PositionSnapshot> {
        self.positions.values().flat_map(|m| m.values())
    }

    /// Tracks a position if it carries a copy label. Returns the previous snapshot.
    pub fn upsert(&mut self, snap: PositionSnapshot) -> Option<PositionSnapshot> {
        snap.copied_from()?;
        self.positions.entry(snap.account_id).or_default().insert(snap.position_id, snap)
    }

    pub fn remove(&mut self, account_id: i64, position_id: i64) -> Option<PositionSnapshot> {
        self.positions.get_mut(&account_id)?.remove(&position_id)
    }

    /// Replaces the real (non-simulated) copies on an account with fresh state.
    pub fn replace_real(&mut self, account_id: i64, positions: Vec<PositionSnapshot>, orders: Vec<OrderSnapshot>) {
        if let Some(m) = self.positions.get_mut(&account_id) {
            m.retain(|id, _| *id < 0);
        }
        if let Some(m) = self.orders.get_mut(&account_id) {
            m.retain(|id, _| *id < 0);
        }
        for p in positions {
            self.upsert(p);
        }
        for o in orders {
            self.upsert_order(o);
        }
    }

    /// Follower pending orders on `account_id` that copy `master_position_id`'s order.
    pub fn pending_for(&self, account_id: i64, master_position_id: i64) -> Vec<&OrderSnapshot> {
        let mut out: Vec<_> = self
            .orders
            .get(&account_id)
            .into_iter()
            .flat_map(|m| m.values())
            .filter(|o| o.copied_from() == Some(master_position_id))
            .collect();
        out.sort_by_key(|o| o.order_id);
        out
    }

    pub fn all_orders(&self) -> impl Iterator<Item = &OrderSnapshot> {
        self.orders.values().flat_map(|m| m.values())
    }

    /// Tracks a pending order if it carries a copy label.
    pub fn upsert_order(&mut self, order: OrderSnapshot) {
        if order.copied_from().is_some() {
            self.orders.entry(order.account_id).or_default().insert(order.order_id, order);
        }
    }

    /// Applies the order part of a follower execution event (pending copies).
    pub fn apply_order(&mut self, account_id: i64, ev: &proto::ProtoOaExecutionEvent) {
        let Some(o) = &ev.order else { return };
        if PendingKind::from_proto(o.order_type()).is_none() || o.closing_order == Some(true) {
            return;
        }
        match ev.execution_type() {
            Exec::OrderAccepted | Exec::OrderReplaced => {
                if let Some(snap) = OrderSnapshot::from_proto(account_id, o) {
                    self.upsert_order(snap);
                }
            }
            Exec::OrderCancelled | Exec::OrderExpired | Exec::OrderRejected | Exec::OrderFilled => {
                if let Some(m) = self.orders.get_mut(&account_id) {
                    m.remove(&o.order_id);
                }
            }
            _ => {}
        }
    }

    /// Dry-run: a master TP level filled, so the simulated copies' own levels
    /// that the master no longer has (within `tolerance` of a price) fill too.
    /// Returns each copy after its level filled, with that level.
    pub fn fill_simulated_tp_levels(
        &mut self,
        account_id: i64,
        master_position_id: i64,
        master_levels: &[protection::TpLevel],
        tolerance: f64,
    ) -> Vec<(PositionSnapshot, protection::TpLevel)> {
        let mut filled = Vec::new();
        let Some(positions) = self.positions.get_mut(&account_id) else { return filled };
        for p in positions.values_mut().filter(|p| p.position_id < 0 && p.copied_from() == Some(master_position_id)) {
            let still_open = |l: &protection::TpLevel| master_levels.iter().any(|m| (m.price - l.price).abs() <= tolerance);
            let (kept, hit): (Vec<_>, Vec<_>) = std::mem::take(&mut p.protection.tp_levels).into_iter().partition(still_open);
            p.protection.tp_levels = kept;
            for level in hit {
                p.volume -= level.volume.min(p.volume);
                filled.push((p.clone(), level));
            }
        }
        positions.retain(|_, p| p.volume > 0);
        filled
    }

    /// Dry-run: the master's pending order filled, so simulated follower
    /// copies fill too. Returns the resulting simulated positions.
    pub fn fill_simulated_pending(&mut self, account_id: i64, master_position_id: i64) -> Vec<PositionSnapshot> {
        let ids: Vec<i64> = self.pending_for(account_id, master_position_id).iter().filter(|o| o.order_id < 0).map(|o| o.order_id).collect();
        let mut filled = Vec::new();
        for id in ids {
            let Some(o) = self.orders.get_mut(&account_id).and_then(|m| m.remove(&id)) else { continue };
            self.simulated += 1;
            let snap = PositionSnapshot {
                account_id,
                position_id: -self.simulated,
                symbol_id: o.symbol_id,
                side: o.side,
                volume: o.volume,
                entry: Some(o.price),
                protection: o.protection.clone(),
                label: o.label.clone(),
            };
            self.upsert(snap.clone());
            filled.push(snap);
        }
        filled
    }

    /// Applies an execution event from a follower account.
    pub fn apply(&mut self, account_id: i64, ev: &proto::ProtoOaExecutionEvent) -> FollowerUpdate {
        let Some(pos) = &ev.position else { return FollowerUpdate::None };
        // Volume 0 means closed, whatever the status (CREATED when the
        // position had SL/TP; see MasterBook::apply).
        if pos.position_status() == ProtoOaPositionStatus::PositionStatusClosed || pos.trade_data.volume <= 0 {
            return self.remove(account_id, pos.position_id).map_or(FollowerUpdate::None, FollowerUpdate::Closed);
        }
        let Some(mut snap) = PositionSnapshot::from_proto(account_id, pos) else { return FollowerUpdate::None };
        if snap.label.is_none() {
            // Fall back to the order's label if the position doesn't echo it.
            snap.label = ev.order.as_ref().and_then(|o| o.trade_data.label.clone()).filter(|l| !l.is_empty());
        }
        if snap.copied_from().is_none() {
            return FollowerUpdate::None; // a manual trade on the follower: not ours
        }
        let is_fill = matches!(ev.execution_type(), Exec::OrderFilled | Exec::OrderPartialFill);
        let closing = ev.order.as_ref().is_some_and(|o| o.closing_order == Some(true));
        let prev = self.upsert(snap.clone());
        let previous_volume = prev.as_ref().map_or(0, |p| p.volume);
        // Only an opening fill that adds volume is a copy fill; partial closes are changes.
        if is_fill && !closing && snap.volume > previous_volume {
            let deal_time_ms = ev.deal.as_ref().map(|d| d.execution_timestamp);
            return FollowerUpdate::Filled { position: snap, previous_volume, deal_time_ms };
        }
        match prev {
            Some(p) if p == snap => FollowerUpdate::None,
            _ => FollowerUpdate::Changed(snap),
        }
    }

    /// Dry-run: applies an action to simulated positions, as if it filled
    /// instantly at the master's price. Returns the resulting position for opens.
    pub fn simulate(&mut self, action: &Action) -> Option<PositionSnapshot> {
        match action {
            Action::Open(o) => {
                self.simulated += 1;
                let s = o.side.sign();
                let entry = o.base_price;
                let snap = PositionSnapshot {
                    account_id: o.account_id,
                    position_id: -self.simulated,
                    symbol_id: o.symbol_id,
                    side: o.side,
                    volume: o.volume,
                    entry: Some(entry),
                    protection: Protection {
                        stop_loss: o.relative.stop_loss.map(|d| entry - s * from_relative_units(d)),
                        take_profit: o.relative.take_profit.map(|d| entry + s * from_relative_units(d)),
                        tp_levels: o.tp_levels.clone(),
                        break_even: o.break_even,
                        trailing: o.trailing,
                    },
                    label: Some(o.label.clone()),
                };
                self.upsert(snap.clone());
                Some(snap)
            }
            Action::Close(c) => {
                if let Some(p) = self.positions.get_mut(&c.account_id).and_then(|m| m.get_mut(&c.position_id)) {
                    p.volume -= c.volume;
                    if c.full || p.volume <= 0 {
                        self.remove(c.account_id, c.position_id);
                    }
                }
                None
            }
            Action::Amend(a) => {
                if let Some(p) = self.positions.get_mut(&a.account_id).and_then(|m| m.get_mut(&a.position_id)) {
                    p.protection = a.protection.clone();
                }
                None
            }
            Action::PlacePending(p) => {
                self.simulated += 1;
                let id = -self.simulated;
                self.upsert_order(pending_snapshot(p, id));
                None
            }
            Action::ModifyPending(p) => {
                if let Some(id) = p.order_id {
                    self.upsert_order(pending_snapshot(p, id));
                }
                None
            }
            Action::CancelPending(c) => {
                if let Some(m) = self.orders.get_mut(&c.account_id) {
                    m.remove(&c.order_id);
                }
                None
            }
        }
    }
}

/// The order a placed/modified pending copy results in (for simulation).
fn pending_snapshot(p: &PendingOrder, order_id: i64) -> OrderSnapshot {
    OrderSnapshot {
        account_id: p.account_id,
        order_id,
        position_id: None,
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

/// The Open API request an action translates to.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    NewOrder(Box<proto::ProtoOaNewOrderReq>),
    ClosePosition(proto::ProtoOaClosePositionReq),
    AmendPosition(proto::ProtoOaAmendPositionSltpReq),
    AmendOrder(Box<proto::ProtoOaAmendOrderReq>),
    CancelOrder(proto::ProtoOaCancelOrderReq),
}

pub fn to_request(action: &Action) -> Request {
    match action {
        Action::Open(o) => Request::NewOrder(Box::new(new_order(o))),
        Action::Close(c) => Request::ClosePosition(close_position(c)),
        Action::Amend(a) => Request::AmendPosition(amend_position(a)),
        Action::PlacePending(p) => Request::NewOrder(Box::new(new_pending(p))),
        Action::ModifyPending(p) => Request::AmendOrder(Box::new(amend_pending(p))),
        Action::CancelPending(c) => Request::CancelOrder(cancel_pending(c)),
    }
}

/// SL/TP fields for a pending order: exact prices (absolute mode) or
/// distances from the entry, which anchor to the actual fill (relative mode).
struct PendingProtection {
    stop_loss: Option<f64>,
    take_profit: Option<f64>,
    relative_stop_loss: Option<i64>,
    relative_take_profit: Option<i64>,
    advanced: Vec<proto::ProtoOAv1AdvancedTakeProfit>,
}

fn pending_protection(p: &PendingOrder) -> PendingProtection {
    match p.mode {
        SlTpMode::Absolute => PendingProtection {
            stop_loss: p.levels.stop_loss,
            take_profit: p.levels.take_profit,
            relative_stop_loss: None,
            relative_take_profit: None,
            advanced: protection::tp_levels_to_proto_absolute(&p.tp_levels),
        },
        SlTpMode::Relative => {
            let rel = protection::relative_levels(p.side, p.price, p.levels);
            PendingProtection {
                // Levels on the wrong side of entry can't be relative; send them as prices.
                stop_loss: rel.stop_loss.is_none().then_some(p.levels.stop_loss).flatten(),
                take_profit: rel.take_profit.is_none().then_some(p.levels.take_profit).flatten(),
                relative_stop_loss: rel.stop_loss,
                relative_take_profit: rel.take_profit,
                advanced: protection::tp_levels_to_proto_relative(&p.tp_levels, p.side, p.price),
            }
        }
    }
}

fn new_pending(p: &PendingOrder) -> proto::ProtoOaNewOrderReq {
    let prot = pending_protection(p);
    let (limit_price, stop_price) = match p.kind {
        PendingKind::Limit => (Some(p.price), None),
        PendingKind::Stop | PendingKind::StopLimit => (None, Some(p.price)),
    };
    let time_in_force = match p.expires_at_ms {
        Some(_) => proto::ProtoOaTimeInForce::GoodTillDate,
        None => proto::ProtoOaTimeInForce::GoodTillCancel,
    };
    proto::ProtoOaNewOrderReq {
        ctid_trader_account_id: p.account_id,
        symbol_id: p.symbol_id,
        order_type: p.kind.to_proto() as i32,
        trade_side: p.side.to_proto(),
        volume: p.volume,
        limit_price,
        stop_price,
        slippage_in_points: (p.kind == PendingKind::StopLimit).then_some(p.slippage_points.unwrap_or(0) as i32),
        time_in_force: Some(time_in_force as i32),
        expiration_timestamp: p.expires_at_ms,
        stop_loss: prot.stop_loss,
        take_profit: prot.take_profit,
        relative_stop_loss: prot.relative_stop_loss,
        relative_take_profit: prot.relative_take_profit,
        advanced_take_profit: prot.advanced,
        break_even_protection: p.break_even.map(|b| b.to_proto()),
        trailing_stop_loss: p.trailing.then_some(true),
        label: Some(p.label.clone()),
        ..Default::default()
    }
}

fn amend_pending(p: &PendingOrder) -> proto::ProtoOaAmendOrderReq {
    let prot = pending_protection(p);
    let (limit_price, stop_price) = match p.kind {
        PendingKind::Limit => (Some(p.price), None),
        PendingKind::Stop | PendingKind::StopLimit => (None, Some(p.price)),
    };
    proto::ProtoOaAmendOrderReq {
        ctid_trader_account_id: p.account_id,
        order_id: p.order_id.unwrap_or_default(),
        volume: Some(p.volume),
        limit_price,
        stop_price,
        expiration_timestamp: p.expires_at_ms,
        slippage_in_points: (p.kind == PendingKind::StopLimit).then_some(p.slippage_points.unwrap_or(0) as i32),
        stop_loss: prot.stop_loss,
        take_profit: prot.take_profit,
        relative_stop_loss: prot.relative_stop_loss,
        relative_take_profit: prot.relative_take_profit,
        advanced_take_profit: prot.advanced,
        break_even_protection: p.break_even.map(|b| b.to_proto()),
        trailing_stop_loss: Some(p.trailing),
        ..Default::default()
    }
}

fn cancel_pending(c: &CancelPending) -> proto::ProtoOaCancelOrderReq {
    proto::ProtoOaCancelOrderReq { ctid_trader_account_id: c.account_id, order_id: c.order_id, ..Default::default() }
}

fn new_order(o: &OpenOrder) -> proto::ProtoOaNewOrderReq {
    let (order_type, base_slippage_price, slippage_in_points) = match o.slippage_points {
        Some(points) => (ProtoOaOrderType::MarketRange, Some(o.base_price), Some(points)),
        None => (ProtoOaOrderType::Market, None, None),
    };
    proto::ProtoOaNewOrderReq {
        ctid_trader_account_id: o.account_id,
        symbol_id: o.symbol_id,
        order_type: order_type as i32,
        trade_side: o.side.to_proto(),
        volume: o.volume,
        base_slippage_price,
        slippage_in_points,
        relative_stop_loss: o.relative.stop_loss,
        relative_take_profit: o.relative.take_profit,
        trailing_stop_loss: o.trailing.then_some(true),
        advanced_take_profit: protection::tp_levels_to_proto_relative(&o.tp_levels, o.side, o.base_price),
        break_even_protection: o.break_even.map(|b| b.to_proto()),
        label: Some(o.label.clone()),
        ..Default::default()
    }
}

fn close_position(c: &CloseOrder) -> proto::ProtoOaClosePositionReq {
    proto::ProtoOaClosePositionReq {
        ctid_trader_account_id: c.account_id,
        position_id: c.position_id,
        volume: c.volume,
        ..Default::default()
    }
}

fn amend_position(a: &AmendOrder) -> proto::ProtoOaAmendPositionSltpReq {
    let p = &a.protection;
    proto::ProtoOaAmendPositionSltpReq {
        ctid_trader_account_id: a.account_id,
        position_id: a.position_id,
        stop_loss: p.stop_loss,
        take_profit: p.take_profit,
        trailing_stop_loss: Some(p.trailing),
        advanced_take_profit: protection::tp_levels_to_proto_absolute(&p.tp_levels),
        break_even_protection: p.break_even.map(|b| b.to_proto()),
        ..Default::default()
    }
}

/// LIVE MODE ONLY: sends the action to cTrader and waits for acceptance.
/// The resulting fill arrives later on the event stream.
pub async fn send(client: &Client, action: &Action) -> Result<()> {
    match to_request(action) {
        Request::NewOrder(r) => client.request::<_, proto::ProtoOaExecutionEvent>(*r).await.map(drop),
        Request::ClosePosition(r) => client.request::<_, proto::ProtoOaExecutionEvent>(r).await.map(drop),
        Request::AmendPosition(r) => client.request::<_, proto::ProtoOaExecutionEvent>(r).await.map(drop),
        Request::AmendOrder(r) => client.request::<_, proto::ProtoOaExecutionEvent>(*r).await.map(drop),
        Request::CancelOrder(r) => client.request::<_, proto::ProtoOaExecutionEvent>(r).await.map(drop),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copy::Side;
    use crate::copy::protection::{RelativeLevels, TpLevel};
    use crate::engine::model::{BreakEven, copy_label};
    use crate::engine::model::test_support::proto_position;

    fn open_order(slippage: Option<i32>) -> OpenOrder {
        OpenOrder {
            account_id: 2,
            master_position_id: 100,
            symbol_id: 1,
            side: Side::Buy,
            volume: 5_000_000,
            base_price: 1.1,
            slippage_points: slippage,
            relative: RelativeLevels { stop_loss: Some(200), take_profit: Some(500) },
            tp_levels: vec![TpLevel { price: 1.102, volume: 2_500_000 }],
            break_even: Some(BreakEven { trigger_pips: 10, extra_pips: 1 }),
            trailing: false,
            label: copy_label(100),
        }
    }

    #[test]
    fn open_becomes_market_range_order() {
        let Request::NewOrder(r) = to_request(&Action::Open(open_order(Some(30)))) else { panic!() };
        assert_eq!(r.order_type(), ProtoOaOrderType::MarketRange);
        assert_eq!(r.base_slippage_price, Some(1.1));
        assert_eq!(r.slippage_in_points, Some(30));
        assert_eq!(r.volume, 5_000_000);
        assert_eq!(r.trade_side, Side::Buy.to_proto());
        assert_eq!((r.relative_stop_loss, r.relative_take_profit), (Some(200), Some(500)));
        assert_eq!(r.stop_loss, None, "absolute SL/TP are rejected on market orders");
        assert_eq!(r.advanced_take_profit[0].relative_take_profit, Some(200));
        assert_eq!(r.advanced_take_profit[0].volume, 2_500_000);
        assert_eq!(r.break_even_protection.unwrap().trigger_price_pips, 10);
        assert_eq!(r.label.as_deref(), Some("cpy:100"));
        assert_eq!(r.trailing_stop_loss, None);

        let Request::NewOrder(r) = to_request(&Action::Open(open_order(None))) else { panic!() };
        assert_eq!(r.order_type(), ProtoOaOrderType::Market);
        assert_eq!(r.slippage_in_points, None);
    }

    #[test]
    fn close_and_amend_requests() {
        let close = Action::Close(CloseOrder { account_id: 2, position_id: 9, master_position_id: 100, volume: 300, full: false });
        assert_eq!(
            to_request(&close),
            Request::ClosePosition(proto::ProtoOaClosePositionReq { ctid_trader_account_id: 2, position_id: 9, volume: 300, ..Default::default() })
        );

        let amend = Action::Amend(AmendOrder {
            account_id: 2,
            position_id: 9,
            master_position_id: 100,
            protection: Protection {
                stop_loss: Some(1.098),
                take_profit: Some(1.105),
                tp_levels: vec![TpLevel { price: 1.102, volume: 100 }],
                break_even: None,
                trailing: true,
            },
        });
        let Request::AmendPosition(r) = to_request(&amend) else { panic!() };
        assert_eq!((r.stop_loss, r.take_profit), (Some(1.098), Some(1.105)));
        assert_eq!(r.advanced_take_profit[0].take_profit, Some(1.102));
        assert_eq!(r.trailing_stop_loss, Some(true));
        assert_eq!(r.break_even_protection, None);
    }

    #[test]
    fn simulation_tracks_open_partial_close_amend_and_close() {
        let mut book = FollowerBook::default();
        let snap = book.simulate(&Action::Open(open_order(Some(30)))).unwrap();
        assert!(snap.position_id < 0, "simulated ids are negative");
        assert!((snap.protection.stop_loss.unwrap() - 1.098).abs() < 1e-9);
        assert!((snap.protection.take_profit.unwrap() - 1.105).abs() < 1e-9);
        assert_eq!(book.linked(2, 100).len(), 1);

        let id = snap.position_id;
        book.simulate(&Action::Close(CloseOrder { account_id: 2, position_id: id, master_position_id: 100, volume: 2_000_000, full: false }));
        assert_eq!(book.get(2, id).unwrap().volume, 3_000_000);

        let protection = Protection { stop_loss: Some(1.099), ..Default::default() };
        book.simulate(&Action::Amend(AmendOrder { account_id: 2, position_id: id, master_position_id: 100, protection: protection.clone() }));
        assert_eq!(book.get(2, id).unwrap().protection, protection);

        book.simulate(&Action::Close(CloseOrder { account_id: 2, position_id: id, master_position_id: 100, volume: 3_000_000, full: true }));
        assert!(book.linked(2, 100).is_empty());
    }

    fn pending(kind: PendingKind, mode: SlTpMode) -> PendingOrder {
        PendingOrder {
            account_id: 2,
            master_position_id: 100,
            order_id: None,
            symbol_id: 1,
            side: Side::Buy,
            kind,
            volume: 5_000_000,
            price: 1.095,
            slippage_points: Some(20),
            mode,
            levels: protection::Levels { stop_loss: Some(1.093), take_profit: Some(1.1) },
            tp_levels: vec![TpLevel { price: 1.097, volume: 2_500_000 }],
            break_even: None,
            trailing: false,
            expires_at_ms: Some(1_900_000_000_000),
            label: copy_label(100),
        }
    }

    #[test]
    fn pending_orders_become_limit_stop_and_stop_limit_requests() {
        let Request::NewOrder(r) = to_request(&Action::PlacePending(pending(PendingKind::Limit, SlTpMode::Absolute))) else { panic!() };
        assert_eq!(r.order_type(), ProtoOaOrderType::Limit);
        assert_eq!((r.limit_price, r.stop_price, r.slippage_in_points), (Some(1.095), None, None));
        assert_eq!((r.stop_loss, r.take_profit), (Some(1.093), Some(1.1)));
        assert_eq!(r.advanced_take_profit[0].take_profit, Some(1.097));
        assert_eq!(r.time_in_force(), proto::ProtoOaTimeInForce::GoodTillDate);
        assert_eq!(r.expiration_timestamp, Some(1_900_000_000_000));
        assert_eq!(r.label.as_deref(), Some("cpy:100"));

        // Relative mode: distances from the entry, anchored to the actual fill.
        let Request::NewOrder(r) = to_request(&Action::PlacePending(pending(PendingKind::Stop, SlTpMode::Relative))) else { panic!() };
        assert_eq!(r.order_type(), ProtoOaOrderType::Stop);
        assert_eq!((r.limit_price, r.stop_price), (None, Some(1.095)));
        assert_eq!((r.stop_loss, r.take_profit), (None, None));
        assert_eq!((r.relative_stop_loss, r.relative_take_profit), (Some(200), Some(500)));
        assert_eq!(r.advanced_take_profit[0].relative_take_profit, Some(200));

        let mut gtc = pending(PendingKind::StopLimit, SlTpMode::Absolute);
        gtc.expires_at_ms = None;
        let Request::NewOrder(r) = to_request(&Action::PlacePending(gtc)) else { panic!() };
        assert_eq!(r.order_type(), ProtoOaOrderType::StopLimit);
        assert_eq!(r.slippage_in_points, Some(20));
        assert_eq!(r.time_in_force(), proto::ProtoOaTimeInForce::GoodTillCancel);
    }

    #[test]
    fn modify_and_cancel_pending_requests() {
        let mut m = pending(PendingKind::Limit, SlTpMode::Absolute);
        m.order_id = Some(555);
        m.price = 1.094;
        let Request::AmendOrder(r) = to_request(&Action::ModifyPending(m)) else { panic!() };
        assert_eq!((r.order_id, r.limit_price, r.volume), (555, Some(1.094), Some(5_000_000)));
        assert_eq!(
            to_request(&Action::CancelPending(CancelPending { account_id: 2, order_id: 555, master_position_id: 100 })),
            Request::CancelOrder(proto::ProtoOaCancelOrderReq { ctid_trader_account_id: 2, order_id: 555, ..Default::default() })
        );
    }

    #[test]
    fn simulated_pending_copies_fill_with_the_master() {
        let mut book = FollowerBook::default();
        book.simulate(&Action::PlacePending(pending(PendingKind::Limit, SlTpMode::Absolute)));
        let copy = book.pending_for(2, 100)[0].clone();
        assert!(copy.order_id < 0);
        let mut moved = pending(PendingKind::Limit, SlTpMode::Absolute);
        moved.order_id = Some(copy.order_id);
        moved.price = 1.094;
        book.simulate(&Action::ModifyPending(moved));
        assert_eq!(book.pending_for(2, 100)[0].price, 1.094);

        let filled = book.fill_simulated_pending(2, 100);
        assert_eq!(filled.len(), 1);
        assert_eq!((filled[0].entry, filled[0].volume), (Some(1.094), 5_000_000));
        assert!(book.pending_for(2, 100).is_empty());
        assert_eq!(book.linked(2, 100).len(), 1);

        book.simulate(&Action::PlacePending(pending(PendingKind::Limit, SlTpMode::Absolute)));
        let id = book.pending_for(2, 100)[0].order_id;
        book.simulate(&Action::CancelPending(CancelPending { account_id: 2, order_id: id, master_position_id: 100 }));
        assert!(book.pending_for(2, 100).is_empty());
    }

    #[test]
    fn follower_pending_copies_are_tracked_from_events() {
        use crate::engine::model::test_support::proto_limit;
        let mut book = FollowerBook::default();
        let mut o = proto_limit(555, 9000, 1.095);
        o.trade_data.label = Some("cpy:100".into());
        let ev = |exec: Exec, order: proto::ProtoOaOrder| proto::ProtoOaExecutionEvent { ctid_trader_account_id: 2, execution_type: exec as i32, order: Some(order), ..Default::default() };
        book.apply_order(2, &ev(Exec::OrderAccepted, o.clone()));
        assert_eq!(book.pending_for(2, 100).len(), 1);
        let mut manual = proto_limit(556, 9001, 1.09);
        manual.trade_data.label = None;
        book.apply_order(2, &ev(Exec::OrderAccepted, manual));
        assert_eq!(book.all_orders().count(), 1, "manual follower orders are not tracked");
        o.order_status = proto::ProtoOaOrderStatus::OrderStatusFilled as i32;
        book.apply_order(2, &ev(Exec::OrderFilled, o));
        assert!(book.pending_for(2, 100).is_empty());
    }

    #[test]
    fn follower_events_track_only_copied_positions() {
        let mut book = FollowerBook::default();
        let fill = |pos: proto::ProtoOaPosition| proto::ProtoOaExecutionEvent {
            ctid_trader_account_id: 2,
            execution_type: Exec::OrderFilled as i32,
            position: Some(pos),
            deal: Some(proto::ProtoOaDeal { execution_timestamp: 5_000, ..Default::default() }),
            ..Default::default()
        };

        // Manual follower trade: ignored.
        let manual = proto_position(1, Side::Buy, 100_000, 1.1);
        assert_eq!(book.apply(2, &fill(manual)), FollowerUpdate::None);

        // Copied position, label only on the order.
        let pos = proto_position(2, Side::Buy, 100_000, 1.1);
        let mut ev = fill(pos.clone());
        ev.order = Some(proto::ProtoOaOrder {
            trade_data: proto::ProtoOaTradeData { label: Some("cpy:100".into()), ..Default::default() },
            ..Default::default()
        });
        match book.apply(2, &ev) {
            FollowerUpdate::Filled { position, previous_volume, deal_time_ms } => {
                assert_eq!(position.copied_from(), Some(100));
                assert_eq!(previous_volume, 0);
                assert_eq!(deal_time_ms, Some(5_000));
            }
            other => panic!("{other:?}"),
        }

        // SL added later (label echoed on the position this time).
        let mut amended = pos.clone();
        amended.trade_data.label = Some("cpy:100".into());
        amended.stop_loss = Some(1.098);
        let ev = proto::ProtoOaExecutionEvent { ctid_trader_account_id: 2, execution_type: Exec::OrderReplaced as i32, position: Some(amended.clone()), ..Default::default() };
        assert!(matches!(book.apply(2, &ev), FollowerUpdate::Changed(_)));
        assert_eq!(book.apply(2, &ev), FollowerUpdate::None, "repeat is a no-op");

        // A partial close fill on the follower is a change, not a copy fill.
        let mut reduced = amended.clone();
        reduced.trade_data.volume = 50_000;
        let mut ev = fill(reduced);
        ev.order = Some(proto::ProtoOaOrder { closing_order: Some(true), ..Default::default() });
        assert!(matches!(book.apply(2, &ev), FollowerUpdate::Changed(p) if p.volume == 50_000));

        let mut closed = amended.clone();
        closed.position_status = ProtoOaPositionStatus::PositionStatusClosed as i32;
        assert!(matches!(book.apply(2, &fill(closed.clone())), FollowerUpdate::Closed(_)));
        assert!(book.linked(2, 100).is_empty());

        // Closing a copy that has SL/TP: volume 0 with status CREATED closes it;
        // the CLOSED event that follows is a no-op.
        let mut ev = fill(amended.clone());
        ev.execution_type = Exec::OrderReplaced as i32;
        book.apply(2, &ev);
        let mut closing = amended;
        closing.trade_data.volume = 0;
        closing.position_status = ProtoOaPositionStatus::PositionStatusCreated as i32;
        assert!(matches!(book.apply(2, &fill(closing)), FollowerUpdate::Closed(_)));
        assert_eq!(book.apply(2, &fill(closed)), FollowerUpdate::None);
    }
}
