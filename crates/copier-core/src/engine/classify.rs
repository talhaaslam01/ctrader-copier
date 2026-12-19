//! Turns the master's execution events into position changes.
//!
//! Instead of trusting a particular sequence of execution types (FTMO's exact
//! sequences are confirmed against real logs separately), the [`MasterBook`]
//! keeps the last snapshot of every open master position and diffs it with
//! the position carried by each event. The event's order/type only decides the
//! *cause* of a change (manual close vs SL/TP vs stop-out, break-even, …).

use std::collections::HashMap;

use super::model::{PositionSnapshot, Protection};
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
}

/// Why a master position's protection changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectionCause {
    /// The trader amended SL/TP/levels/break-even/trailing.
    Manual,
    /// The server moved the SL to break-even.
    BreakEven,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MasterChange {
    Opened { position: PositionSnapshot, fill_price: Option<f64>, fill_time_ms: Option<i64> },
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

        if status == ProtoOaPositionStatus::PositionStatusClosed
            || (status == ProtoOaPositionStatus::PositionStatusOpen && pos.trade_data.volume <= 0)
        {
            return match self.positions.remove(&id) {
                Some(last) => vec![MasterChange::Closed { position: last, cause: close_cause(ev) }],
                None => Vec::new(),
            };
        }
        let Some(snap) = PositionSnapshot::from_proto(account_id, pos) else {
            return Vec::new(); // CREATED (pending order placeholder) or ERROR
        };
        let fill_price = ev.deal.as_ref().and_then(|d| d.execution_price);
        let is_fill = matches!(ev.execution_type(), Exec::OrderFilled | Exec::OrderPartialFill);

        let Some(prev) = self.positions.insert(id, snap.clone()) else {
            if !is_fill {
                // An open position we never saw filled; track it but don't copy it.
                return Vec::new();
            }
            let fill_time_ms = ev.deal.as_ref().map(|d| d.execution_timestamp);
            return vec![MasterChange::Opened { position: snap, fill_price, fill_time_ms }];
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
        if ev.execution_type() == Exec::BreakEvenTriggered {
            return vec![MasterChange::ProtectionChanged { previous: prev.protection, cause: ProtectionCause::BreakEven, position: snap }];
        }
        if is_trailing_move(&prev.protection, &snap.protection) {
            // Server-side trailing moved the SL; followers trail on their own.
            return Vec::new();
        }
        vec![MasterChange::ProtectionChanged { previous: prev.protection, cause: ProtectionCause::Manual, position: snap }]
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
            [MasterChange::Opened { position, fill_price, fill_time_ms }] => {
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

    #[test]
    fn unchanged_events_produce_nothing() {
        let (mut book, pos) = opened_book();
        assert!(book.apply(MASTER, &event(Exec::Swap, pos)).is_empty());
        let no_position = proto::ProtoOaExecutionEvent { execution_type: Exec::DepositWithdraw as i32, ..Default::default() };
        assert!(book.apply(MASTER, &no_position).is_empty());
    }
}
