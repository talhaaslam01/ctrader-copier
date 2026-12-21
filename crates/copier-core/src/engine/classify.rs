//! Turns the master's execution events into position changes.
//!
//! Instead of trusting a particular sequence of execution types (FTMO's exact
//! sequences are confirmed against real logs separately), the [`MasterBook`]
//! keeps the last snapshot of every open master position and diffs it with
//! the position carried by each event. The event's order/type only decides the
//! *cause* of a change (manual close vs SL/TP vs stop-out, break-even, …).

use std::collections::HashMap;

use super::model::{OrderSnapshot, PositionSnapshot, Protection};
use crate::copy::{Side, from_relative_units, to_relative_units};
use crate::proto::{self, ProtoOaExecutionType as Exec, ProtoOaOrderType, ProtoOaPositionStatus};

/// What closed (part of) a master position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseCause {
    /// The trader closed it (market closing order).
    Manual,
    /// A protection order fired: SL, TP or an advanced TP level.
    Protection,
    /// Broker stop-out.
    StopOut,
    /// Happened while the copier was offline (found when re-syncing).
    Offline,
}

/// Why a master position's protection changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectionCause {
    /// The trader amended SL/TP/levels/break-even/trailing.
    Manual,
    /// The server moved the SL to break-even.
    BreakEven,
}

/// A master position that was opened while the copier was offline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MissedTrade {
    /// Current market price on the side a copy would trade at, if known.
    pub current_price: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MasterChange {
    Opened { position: PositionSnapshot, fill_price: Option<f64>, fill_time_ms: Option<i64>, missed: Option<MissedTrade> },
    Increased { position: PositionSnapshot, added: i64, fill_price: Option<f64> },
    Reduced { position: PositionSnapshot, closed: i64, before: i64, cause: CloseCause },
    /// `position` is the last snapshot before the close.
    Closed { position: PositionSnapshot, cause: CloseCause },
    ProtectionChanged { position: PositionSnapshot, previous: Protection, cause: ProtectionCause },
}

impl MasterChange {
    pub fn position(&self) -> &PositionSnapshot {
        match self {
            MasterChange::Opened { position, .. }
            | MasterChange::Increased { position, .. }
            | MasterChange::Reduced { position, .. }
            | MasterChange::Closed { position, .. }
            | MasterChange::ProtectionChanged { position, .. } => position,
        }
    }
}

/// The master's open positions as last seen.
#[derive(Debug, Default)]
pub struct MasterBook {
    positions: HashMap<i64, PositionSnapshot>,
}

impl MasterBook {
    /// Starts tracking positions that were already open (from reconcile).
    pub fn seed(&mut self, positions: impl IntoIterator<Item = PositionSnapshot>) {
        for p in positions {
            self.positions.insert(p.position_id, p);
        }
    }

    pub fn get(&self, position_id: i64) -> Option<&PositionSnapshot> {
        self.positions.get(&position_id)
    }

    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn positions(&self) -> impl Iterator<Item = &PositionSnapshot> {
        self.positions.values()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// Applies an execution event from the master account and returns what changed.
    pub fn apply(&mut self, account_id: i64, ev: &proto::ProtoOaExecutionEvent) -> Vec<MasterChange> {
        let Some(pos) = &ev.position else { return Vec::new() };
        let id = pos.position_id;
        let status = pos.position_status();

        // A closing fill reports volume 0. For a position that had SL/TP the
        // status is still CREATED; CLOSED only follows with the cancellation
        // of its SL/TP order (seen on FTMO), which must not decide the cause.
        if status == ProtoOaPositionStatus::PositionStatusClosed || pos.trade_data.volume <= 0 {
            return match self.positions.remove(&id) {
                Some(last) => vec![MasterChange::Closed { position: last, cause: close_cause(ev) }],
                None => Vec::new(),
            };
        }
        let Some(mut snap) = PositionSnapshot::from_proto(account_id, pos) else {
            return Vec::new(); // CREATED (pending order placeholder) or ERROR
        };
        let fill_price = ev.deal.as_ref().and_then(|d| d.execution_price);
        let is_fill = matches!(ev.execution_type(), Exec::OrderFilled | Exec::OrderPartialFill);
        if is_fill && !self.positions.contains_key(&id) {
            add_market_order_protection(&mut snap, ev, fill_price);
        }

        let Some(prev) = self.positions.insert(id, snap.clone()) else {
            if !is_fill {
                // An open position we never saw filled; track it but don't copy it.
                return Vec::new();
            }
            let fill_time_ms = ev.deal.as_ref().map(|d| d.execution_timestamp);
            return vec![MasterChange::Opened { position: snap, fill_price, fill_time_ms, missed: None }];
        };

        if snap.volume < prev.volume {
            return vec![MasterChange::Reduced {
                closed: prev.volume - snap.volume,
                before: prev.volume,
                cause: close_cause(ev),
                position: snap,
            }];
        }
        if snap.volume > prev.volume {
            return vec![MasterChange::Increased { added: snap.volume - prev.volume, fill_price, position: snap }];
        }
        if snap.protection == prev.protection {
            return Vec::new();
        }
        // On FTMO the server's SL move (break-even consumed, often trailing off)
        // arrives as ORDER_REPLACED just *before* BREAK_EVEN_TRIGGERED.
        let break_even_fired = ev.is_server_event == Some(true)
            && prev.protection.break_even.is_some()
            && snap.protection.break_even.is_none()
            && snap.protection.stop_loss != prev.protection.stop_loss;
        if ev.execution_type() == Exec::BreakEvenTriggered || break_even_fired {
            return vec![MasterChange::ProtectionChanged { previous: prev.protection, cause: ProtectionCause::BreakEven, position: snap }];
        }
        if is_trailing_move(&prev.protection, &snap.protection) {
            // Server-side trailing moved the SL; followers trail on their own.
            return Vec::new();
        }
        vec![MasterChange::ProtectionChanged { previous: prev.protection, cause: ProtectionCause::Manual, position: snap }]
    }
}

impl MasterBook {
    /// Compares the tracked positions with the account's current positions
    /// (after a reconnect) and returns what changed while offline. New
    /// positions are reported as missed trades.
    pub fn resync(&mut self, current: Vec<PositionSnapshot>) -> Vec<MasterChange> {
        let mut changes = Vec::new();
        let current_ids: std::collections::HashSet<i64> = current.iter().map(|p| p.position_id).collect();
        let gone: Vec<i64> = self.positions.keys().copied().filter(|id| !current_ids.contains(id)).collect();
        for id in gone {
            if let Some(last) = self.positions.remove(&id) {
                changes.push(MasterChange::Closed { position: last, cause: CloseCause::Offline });
            }
        }
        for snap in current {
            match self.positions.insert(snap.position_id, snap.clone()) {
                None => changes.push(MasterChange::Opened {
                    fill_price: None,
                    fill_time_ms: None,
                    missed: Some(MissedTrade { current_price: None }),
                    position: snap,
                }),
                Some(prev) if snap.volume < prev.volume => changes.push(MasterChange::Reduced {
                    closed: prev.volume - snap.volume,
                    before: prev.volume,
                    cause: CloseCause::Offline,
                    position: snap,
                }),
                Some(prev) if snap.volume > prev.volume => {
                    changes.push(MasterChange::Increased { added: snap.volume - prev.volume, fill_price: None, position: snap })
                }
                Some(prev) if snap.protection != prev.protection => {
                    changes.push(MasterChange::ProtectionChanged { previous: prev.protection, cause: ProtectionCause::Manual, position: snap })
                }
                Some(_) => {}
            }
        }
        changes
    }
}

impl MasterOrders {
    /// Like [`MasterBook::resync`] for pending orders. Orders that disappeared
    /// are reported as cancelled (if one filled, its position shows up as a
    /// missed trade and the follower copy's own fill is respected).
    pub fn resync(&mut self, current: Vec<OrderSnapshot>) -> Vec<OrderChange> {
        let mut changes = Vec::new();
        let current_ids: std::collections::HashSet<i64> = current.iter().map(|o| o.order_id).collect();
        let gone: Vec<i64> = self.orders.keys().copied().filter(|id| !current_ids.contains(id)).collect();
        for id in gone {
            if let Some(order) = self.orders.remove(&id) {
                changes.push(OrderChange::Ended { order, reason: OrderEnd::Cancelled });
            }
        }
        for snap in current {
            match self.orders.insert(snap.order_id, snap.clone()) {
                None => changes.push(OrderChange::Placed(snap)),
                Some(prev) if prev != snap => changes.push(OrderChange::Amended { order: snap, previous: Box::new(prev) }),
                Some(_) => {}
            }
        }
        changes
    }
}

/// A market order's SL/TP is sent as distances; the opening fill reports the
/// position without them and a server order sets them a moment later (seen on
/// FTMO). Derive them from the fill price so copies carry them from the start;
/// the server's update then matches and changes nothing.
fn add_market_order_protection(snap: &mut PositionSnapshot, ev: &proto::ProtoOaExecutionEvent, fill_price: Option<f64>) {
    let (Some(order), Some(fill)) = (&ev.order, fill_price) else { return };
    if !matches!(order.order_type(), ProtoOaOrderType::Market | ProtoOaOrderType::MarketRange) || order.closing_order == Some(true) {
        return;
    }
    let dir = if snap.side == Side::Buy { 1.0 } else { -1.0 };
    // Prices on the protocol's 10^-5 grid, like the server's own.
    let price = |distance: f64| from_relative_units(to_relative_units(fill + distance));
    let p = &mut snap.protection;
    if p.stop_loss.is_none() {
        p.stop_loss = order.relative_stop_loss.map(|u| price(-dir * from_relative_units(u)));
    }
    if p.take_profit.is_none() {
        p.take_profit = order.relative_take_profit.map(|u| price(dir * from_relative_units(u)));
    }
}

fn close_cause(ev: &proto::ProtoOaExecutionEvent) -> CloseCause {
    match &ev.order {
        Some(o) if o.is_stop_out == Some(true) => CloseCause::StopOut,
        Some(o) if o.order_type() == ProtoOaOrderType::StopLossTakeProfit => CloseCause::Protection,
        _ => CloseCause::Manual,
    }
}

/// Only the SL value changed, with trailing enabled before and after.
fn is_trailing_move(prev: &Protection, next: &Protection) -> bool {
    prev.trailing
        && next.trailing
        && prev.stop_loss != next.stop_loss
        && Protection { stop_loss: None, ..prev.clone() } == Protection { stop_loss: None, ..next.clone() }
}

/// Why a master pending order stopped working without filling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderEnd {
    Cancelled,
    Expired,
    Rejected,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OrderChange {
    Placed(OrderSnapshot),
    /// `previous` is boxed to keep the enum small.
    Amended { order: OrderSnapshot, previous: Box<OrderSnapshot> },
    /// Cancelled, expired or rejected; `order` is the last snapshot.
    Ended { order: OrderSnapshot, reason: OrderEnd },
    /// Filled; the resulting position is reported by [`MasterBook`].
    Filled(OrderSnapshot),
}

impl OrderChange {
    pub fn order(&self) -> &OrderSnapshot {
        match self {
            OrderChange::Placed(o) | OrderChange::Filled(o) => o,
            OrderChange::Amended { order, .. } | OrderChange::Ended { order, .. } => order,
        }
    }
}

/// The master's working pending orders as last seen.
#[derive(Debug, Default)]
pub struct MasterOrders {
    orders: HashMap<i64, OrderSnapshot>,
}

impl MasterOrders {
    pub fn seed(&mut self, orders: impl IntoIterator<Item = OrderSnapshot>) {
        for o in orders {
            self.orders.insert(o.order_id, o);
        }
    }

    pub fn get(&self, order_id: i64) -> Option<&OrderSnapshot> {
        self.orders.get(&order_id)
    }

    pub fn all(&self) -> impl Iterator<Item = &OrderSnapshot> {
        self.orders.values()
    }

    /// Applies a master execution event and returns pending-order changes.
    pub fn apply(&mut self, account_id: i64, ev: &proto::ProtoOaExecutionEvent) -> Vec<OrderChange> {
        let Some(o) = &ev.order else { return Vec::new() };
        if o.closing_order == Some(true) || super::model::PendingKind::from_proto(o.order_type()).is_none() {
            return Vec::new();
        }
        let id = o.order_id;
        match ev.execution_type() {
            Exec::OrderAccepted | Exec::OrderReplaced => {
                let Some(snap) = OrderSnapshot::from_proto(account_id, o) else { return Vec::new() };
                match self.orders.insert(id, snap.clone()) {
                    None => vec![OrderChange::Placed(snap)],
                    Some(prev) if prev != snap => vec![OrderChange::Amended { order: snap, previous: Box::new(prev) }],
                    Some(_) => Vec::new(),
                }
            }
            Exec::OrderCancelled | Exec::OrderExpired | Exec::OrderRejected => {
                let reason = match ev.execution_type() {
                    Exec::OrderExpired => OrderEnd::Expired,
                    Exec::OrderRejected => OrderEnd::Rejected,
                    _ => OrderEnd::Cancelled,
                };
                self.orders.remove(&id).map(|order| OrderChange::Ended { order, reason }).into_iter().collect()
            }
            Exec::OrderFilled => self.orders.remove(&id).map(OrderChange::Filled).into_iter().collect(),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::copy::Side;
    use crate::engine::model::test_support::proto_position;

    pub const MASTER: i64 = 1;

    pub fn event(exec: Exec, pos: proto::ProtoOaPosition) -> proto::ProtoOaExecutionEvent {
        proto::ProtoOaExecutionEvent {
            ctid_trader_account_id: MASTER,
            execution_type: exec as i32,
            position: Some(pos),
            ..Default::default()
        }
    }

    pub fn with_order(mut ev: proto::ProtoOaExecutionEvent, order_type: ProtoOaOrderType, closing: bool) -> proto::ProtoOaExecutionEvent {
        ev.order = Some(proto::ProtoOaOrder {
            order_type: order_type as i32,
            closing_order: Some(closing),
            ..Default::default()
        });
        ev
    }

    pub fn with_deal(mut ev: proto::ProtoOaExecutionEvent, price: f64, time: i64) -> proto::ProtoOaExecutionEvent {
        ev.deal = Some(proto::ProtoOaDeal { execution_price: Some(price), execution_timestamp: time, ..Default::default() });
        ev
    }

    /// Master BUY 1 lot EURUSD @ 1.10000, SL 1.09800, TP 1.10500, opened via a market fill.
    pub fn opened_book() -> (MasterBook, proto::ProtoOaPosition) {
        let mut pos = proto_position(100, Side::Buy, 10_000_000, 1.1);
        pos.stop_loss = Some(1.098);
        pos.take_profit = Some(1.105);
        let mut book = MasterBook::default();
        let ev = with_deal(with_order(event(Exec::OrderFilled, pos.clone()), ProtoOaOrderType::Market, false), 1.1, 1000);
        assert_eq!(book.apply(MASTER, &ev).len(), 1);
        (book, pos)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;
    use crate::copy::Side;
    use crate::engine::model::test_support::proto_position;

    #[test]
    fn market_fill_opens() {
        let pos = proto_position(100, Side::Buy, 10_000_000, 1.1);
        let mut book = MasterBook::default();
        // The ACCEPTED event carries an empty CREATED position: ignored.
        let mut created = pos.clone();
        created.position_status = ProtoOaPositionStatus::PositionStatusCreated as i32;
        assert!(book.apply(MASTER, &event(Exec::OrderAccepted, created)).is_empty());

        let ev = with_deal(event(Exec::OrderFilled, pos), 1.10003, 1234);
        match book.apply(MASTER, &ev).as_slice() {
            [MasterChange::Opened { position, fill_price, fill_time_ms, missed: None }] => {
                assert_eq!(position.position_id, 100);
                assert_eq!(*fill_price, Some(1.10003));
                assert_eq!(*fill_time_ms, Some(1234));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(book.len(), 1);
    }

    #[test]
    fn unknown_open_position_without_fill_is_tracked_not_copied() {
        let mut book = MasterBook::default();
        let pos = proto_position(5, Side::Sell, 100_000, 1.2);
        assert!(book.apply(MASTER, &event(Exec::OrderReplaced, pos)).is_empty());
        assert!(book.get(5).is_some());
    }

    #[test]
    fn manual_partial_close_reduces() {
        let (mut book, mut pos) = opened_book();
        pos.trade_data.volume = 6_000_000;
        let ev = with_order(event(Exec::OrderFilled, pos), ProtoOaOrderType::Market, true);
        match book.apply(MASTER, &ev).as_slice() {
            [MasterChange::Reduced { closed, before, cause, position }] => {
                assert_eq!((*closed, *before), (4_000_000, 10_000_000));
                assert_eq!(*cause, CloseCause::Manual);
                assert_eq!(position.volume, 6_000_000);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn tp_level_fill_is_a_protection_reduction() {
        let (mut book, mut pos) = opened_book();
        pos.trade_data.volume = 5_000_000;
        let ev = with_order(event(Exec::OrderFilled, pos), ProtoOaOrderType::StopLossTakeProfit, true);
        assert!(matches!(
            book.apply(MASTER, &ev).as_slice(),
            [MasterChange::Reduced { cause: CloseCause::Protection, .. }]
        ));
    }

    #[test]
    fn full_close_by_status_or_zero_volume() {
        for zero_volume in [false, true] {
            let (mut book, mut pos) = opened_book();
            if zero_volume {
                pos.trade_data.volume = 0;
            } else {
                pos.position_status = ProtoOaPositionStatus::PositionStatusClosed as i32;
            }
            let ev = with_order(event(Exec::OrderFilled, pos), ProtoOaOrderType::StopLossTakeProfit, true);
            match book.apply(MASTER, &ev).as_slice() {
                [MasterChange::Closed { position, cause }] => {
                    assert_eq!(position.volume, 10_000_000, "last known snapshot is reported");
                    assert_eq!(*cause, CloseCause::Protection);
                }
                other => panic!("{other:?}"),
            }
            assert!(book.is_empty());
        }
    }

    #[test]
    fn market_order_sl_tp_is_known_from_the_fill() {
        // Real FTMO sequence: the fill reports the position without SL/TP and the
        // order with distances (40.00); a server SL/TP order follows ~2 ms later.
        for (side, sl, tp) in [(Side::Buy, 27932.68, 28012.68), (Side::Sell, 28012.68, 27932.68)] {
            let mut book = MasterBook::default();
            let pos = proto_position(100, side, 2, 27972.68);
            let mut ev = with_deal(with_order(event(Exec::OrderFilled, pos.clone()), ProtoOaOrderType::Market, false), 27972.68, 1000);
            let order = ev.order.as_mut().unwrap();
            (order.relative_stop_loss, order.relative_take_profit) = (Some(4_000_000), Some(4_000_000));
            match book.apply(MASTER, &ev).as_slice() {
                [MasterChange::Opened { position, .. }] => {
                    assert_eq!((position.protection.stop_loss, position.protection.take_profit), (Some(sl), Some(tp)), "{side:?}");
                }
                other => panic!("{other:?}"),
            }
            let mut protected = pos;
            (protected.stop_loss, protected.take_profit) = (Some(sl), Some(tp));
            let server = with_order(event(Exec::OrderAccepted, protected), ProtoOaOrderType::StopLossTakeProfit, true);
            assert!(book.apply(MASTER, &server).is_empty(), "the server's SL/TP update matches");
        }
    }

    #[test]
    fn pending_order_fill_is_not_given_market_order_protection() {
        let mut book = MasterBook::default();
        let mut ev = with_deal(with_order(event(Exec::OrderFilled, proto_position(100, Side::Buy, 2, 1.1)), ProtoOaOrderType::Limit, false), 1.1, 1000);
        ev.order.as_mut().unwrap().relative_stop_loss = Some(200);
        match book.apply(MASTER, &ev).as_slice() {
            [MasterChange::Opened { position, .. }] => assert_eq!(position.protection.stop_loss, None),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn manual_close_of_position_with_sl_tp_is_manual() {
        // Real FTMO sequence: the closing market fill reports volume 0 with
        // status CREATED, then the SL/TP order is cancelled with status CLOSED.
        let (mut book, mut pos) = opened_book();
        pos.trade_data.volume = 0;
        pos.position_status = ProtoOaPositionStatus::PositionStatusCreated as i32;
        let fill = with_order(event(Exec::OrderFilled, pos.clone()), ProtoOaOrderType::Market, true);
        assert!(matches!(book.apply(MASTER, &fill).as_slice(), [MasterChange::Closed { cause: CloseCause::Manual, .. }]));

        pos.position_status = ProtoOaPositionStatus::PositionStatusClosed as i32;
        let cancelled = with_order(event(Exec::OrderCancelled, pos), ProtoOaOrderType::StopLossTakeProfit, true);
        assert!(book.apply(MASTER, &cancelled).is_empty(), "the SL/TP order's cancellation is not a second close");
    }

    #[test]
    fn pending_order_placeholder_is_not_a_close() {
        let mut book = MasterBook::default();
        let mut pos = proto_position(7, Side::Buy, 0, 1.1);
        pos.position_status = ProtoOaPositionStatus::PositionStatusCreated as i32;
        assert!(book.apply(MASTER, &event(Exec::OrderAccepted, pos)).is_empty());
    }

    #[test]
    fn stop_out_is_detected() {
        let (mut book, mut pos) = opened_book();
        pos.position_status = ProtoOaPositionStatus::PositionStatusClosed as i32;
        let mut ev = with_order(event(Exec::OrderFilled, pos), ProtoOaOrderType::Market, true);
        ev.order.as_mut().unwrap().is_stop_out = Some(true);
        assert!(matches!(book.apply(MASTER, &ev).as_slice(), [MasterChange::Closed { cause: CloseCause::StopOut, .. }]));
    }

    #[test]
    fn close_of_unknown_position_is_ignored() {
        let mut book = MasterBook::default();
        let mut pos = proto_position(9, Side::Buy, 100_000, 1.1);
        pos.position_status = ProtoOaPositionStatus::PositionStatusClosed as i32;
        assert!(book.apply(MASTER, &event(Exec::OrderFilled, pos)).is_empty());
    }

    #[test]
    fn volume_increase() {
        let (mut book, mut pos) = opened_book();
        pos.trade_data.volume = 15_000_000;
        let ev = with_deal(event(Exec::OrderFilled, pos), 1.1002, 2000);
        assert!(matches!(book.apply(MASTER, &ev).as_slice(), [MasterChange::Increased { added: 5_000_000, .. }]));
    }

    #[test]
    fn manual_sl_tp_amendment() {
        let (mut book, mut pos) = opened_book();
        pos.stop_loss = Some(1.0990);
        match book.apply(MASTER, &event(Exec::OrderReplaced, pos)).as_slice() {
            [MasterChange::ProtectionChanged { position, previous, cause }] => {
                assert_eq!(position.protection.stop_loss, Some(1.099));
                assert_eq!(previous.stop_loss, Some(1.098));
                assert_eq!(*cause, ProtectionCause::Manual);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn break_even_trigger_is_flagged() {
        let (mut book, mut pos) = opened_book();
        pos.stop_loss = Some(1.1001);
        assert!(matches!(
            book.apply(MASTER, &event(Exec::BreakEvenTriggered, pos)).as_slice(),
            [MasterChange::ProtectionChanged { cause: ProtectionCause::BreakEven, .. }]
        ));
    }

    #[test]
    fn break_even_firing_is_recognised_from_the_server_sl_move() {
        // Real FTMO sequence: ORDER_REPLACED [server] moves the SL to the entry and
        // drops break-even (and trailing), then BREAK_EVEN_TRIGGERED repeats the position.
        let (mut book, mut pos) = opened_book();
        pos.break_even_protection = Some(proto::ProtoOAv1BreakEvenProtection { trigger_price_pips: 5, additional_distance_pips: 0 });
        pos.trailing_stop_loss = Some(true);
        assert!(matches!(book.apply(MASTER, &event(Exec::OrderReplaced, pos.clone())).as_slice(), [MasterChange::ProtectionChanged { cause: ProtectionCause::Manual, .. }]));

        let mut fired = pos;
        (fired.stop_loss, fired.break_even_protection, fired.trailing_stop_loss) = (Some(1.1), None, Some(false));
        let mut ev = event(Exec::OrderReplaced, fired.clone());
        ev.is_server_event = Some(true);
        assert!(matches!(
            book.apply(MASTER, &ev).as_slice(),
            [MasterChange::ProtectionChanged { cause: ProtectionCause::BreakEven, position, .. }] if position.protection.stop_loss == Some(1.1)
        ));
        assert!(book.apply(MASTER, &event(Exec::BreakEvenTriggered, fired)).is_empty(), "nothing left to change");
    }

    #[test]
    fn trailing_moves_are_ignored_but_trailing_toggle_is_not() {
        let (mut book, mut pos) = opened_book();
        pos.trailing_stop_loss = Some(true);
        assert!(matches!(
            book.apply(MASTER, &event(Exec::OrderReplaced, pos.clone())).as_slice(),
            [MasterChange::ProtectionChanged { cause: ProtectionCause::Manual, .. }]
        ));
        pos.stop_loss = Some(1.0985); // server trailed the stop
        assert!(book.apply(MASTER, &event(Exec::OrderReplaced, pos.clone())).is_empty());
        assert_eq!(book.get(100).unwrap().protection.stop_loss, Some(1.0985), "snapshot still updated");
    }

    fn order_event(exec: Exec, order: proto::ProtoOaOrder) -> proto::ProtoOaExecutionEvent {
        proto::ProtoOaExecutionEvent { ctid_trader_account_id: MASTER, execution_type: exec as i32, order: Some(order), ..Default::default() }
    }

    #[test]
    fn pending_order_lifecycle() {
        use crate::engine::model::test_support::proto_limit;
        let mut book = MasterOrders::default();
        let o = proto_limit(7, 70, 1.095);
        assert!(matches!(book.apply(MASTER, &order_event(Exec::OrderAccepted, o.clone())).as_slice(), [OrderChange::Placed(s)] if s.order_id == 7));
        // Repeated accept with no change: nothing.
        assert!(book.apply(MASTER, &order_event(Exec::OrderAccepted, o.clone())).is_empty());

        let mut moved = o.clone();
        moved.limit_price = Some(1.094);
        moved.stop_loss = Some(1.092);
        match book.apply(MASTER, &order_event(Exec::OrderReplaced, moved.clone())).as_slice() {
            [OrderChange::Amended { order, previous }] => {
                assert_eq!((order.price, previous.price), (1.094, 1.095));
                assert_eq!(order.protection.stop_loss, Some(1.092));
            }
            other => panic!("{other:?}"),
        }

        let mut cancelled = moved.clone();
        cancelled.order_status = proto::ProtoOaOrderStatus::OrderStatusCancelled as i32;
        assert!(matches!(
            book.apply(MASTER, &order_event(Exec::OrderCancelled, cancelled)).as_slice(),
            [OrderChange::Ended { reason: OrderEnd::Cancelled, .. }]
        ));
        assert!(book.get(7).is_none());
    }

    #[test]
    fn pending_order_expiry_rejection_and_fill() {
        use crate::engine::model::test_support::proto_limit;
        let mut book = MasterOrders::default();
        for (id, exec, expected) in [(1, Exec::OrderExpired, Some(OrderEnd::Expired)), (2, Exec::OrderRejected, Some(OrderEnd::Rejected)), (3, Exec::OrderFilled, None)] {
            book.apply(MASTER, &order_event(Exec::OrderAccepted, proto_limit(id, id * 10, 1.1)));
            let mut done = proto_limit(id, id * 10, 1.1);
            done.order_status = proto::ProtoOaOrderStatus::OrderStatusFilled as i32;
            let changes = book.apply(MASTER, &order_event(exec, done));
            match (expected, changes.as_slice()) {
                (Some(r), [OrderChange::Ended { reason, .. }]) => assert_eq!(*reason, r),
                (None, [OrderChange::Filled(o)]) => assert_eq!(o.order_id, 3),
                (_, other) => panic!("{other:?}"),
            }
        }
        assert_eq!(book.all().count(), 0);
    }

    #[test]
    fn market_and_closing_orders_are_not_pending() {
        use crate::engine::model::test_support::proto_limit;
        let mut book = MasterOrders::default();
        let mut market = proto_limit(1, 10, 1.1);
        market.order_type = proto::ProtoOaOrderType::Market as i32;
        assert!(book.apply(MASTER, &order_event(Exec::OrderAccepted, market)).is_empty());
        let mut sltp = proto_limit(2, 20, 1.1);
        sltp.order_type = proto::ProtoOaOrderType::StopLossTakeProfit as i32;
        assert!(book.apply(MASTER, &order_event(Exec::OrderAccepted, sltp)).is_empty());
    }

    #[test]
    fn resync_reports_offline_changes() {
        use crate::engine::model::test_support::proto_position;
        let (mut book, mut pos) = opened_book(); // #100 BUY 1 lot, SL 1.098
        book.seed([PositionSnapshot::from_proto(MASTER, &proto_position(200, Side::Sell, 100_000, 1.2)).unwrap()]);

        pos.trade_data.volume = 6_000_000; // partially closed offline
        pos.stop_loss = Some(1.0990);
        let new = proto_position(300, Side::Buy, 200_000, 1.25); // opened offline
        let changes = book.resync(vec![
            PositionSnapshot::from_proto(MASTER, &pos).unwrap(),
            PositionSnapshot::from_proto(MASTER, &new).unwrap(),
        ]);
        // #200 closed offline, #100 reduced, #300 missed.
        assert!(changes.iter().any(|c| matches!(c, MasterChange::Closed { position, cause: CloseCause::Offline } if position.position_id == 200)));
        assert!(changes.iter().any(|c| matches!(c, MasterChange::Reduced { cause: CloseCause::Offline, closed: 4_000_000, .. })));
        assert!(changes.iter().any(|c| matches!(c, MasterChange::Opened { missed: Some(_), position, .. } if position.position_id == 300)));
        assert_eq!(book.len(), 2);

        // Same state again: nothing to do.
        let again = book.resync(book.positions().cloned().collect());
        assert!(again.is_empty());
    }

    #[test]
    fn resync_reports_protection_only_changes() {
        let (mut book, mut pos) = opened_book();
        pos.take_profit = Some(1.1100);
        let changes = book.resync(vec![PositionSnapshot::from_proto(MASTER, &pos).unwrap()]);
        assert!(matches!(changes.as_slice(), [MasterChange::ProtectionChanged { cause: ProtectionCause::Manual, .. }]));
    }

    #[test]
    fn order_resync_reports_new_changed_and_gone_orders() {
        use crate::engine::model::test_support::proto_limit;
        let mut orders = MasterOrders::default();
        orders.seed([OrderSnapshot::from_proto(MASTER, &proto_limit(1, 10, 1.1)).unwrap(), OrderSnapshot::from_proto(MASTER, &proto_limit(2, 20, 1.2)).unwrap()]);
        let mut moved = proto_limit(2, 20, 1.19);
        moved.stop_loss = Some(1.18);
        let changes = orders.resync(vec![OrderSnapshot::from_proto(MASTER, &moved).unwrap(), OrderSnapshot::from_proto(MASTER, &proto_limit(3, 30, 1.3)).unwrap()]);
        assert!(changes.iter().any(|c| matches!(c, OrderChange::Ended { order, reason: OrderEnd::Cancelled } if order.order_id == 1)));
        assert!(changes.iter().any(|c| matches!(c, OrderChange::Amended { order, .. } if order.order_id == 2)));
        assert!(changes.iter().any(|c| matches!(c, OrderChange::Placed(o) if o.order_id == 3)));
    }

    #[test]
    fn unchanged_events_produce_nothing() {
        let (mut book, pos) = opened_book();
        assert!(book.apply(MASTER, &event(Exec::Swap, pos)).is_empty());
        let no_position = proto::ProtoOaExecutionEvent { execution_type: Exec::DepositWithdraw as i32, ..Default::default() };
        assert!(book.apply(MASTER, &no_position).is_empty());
    }
}
