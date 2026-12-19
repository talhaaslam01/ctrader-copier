//! Follower position tracking, dry-run simulation, and turning planned
//! actions into Open API requests (live mode only).

use std::collections::HashMap;

use super::model::{PositionSnapshot, Protection};
use super::planner::{Action, AmendOrder, CloseOrder, OpenOrder};
use crate::client::Client;
use crate::copy::{from_relative_units, protection};
use crate::error::Result;
use crate::proto::{self, ProtoOaExecutionType as Exec, ProtoOaOrderType, ProtoOaPositionStatus};

/// Follower positions that copy master positions (real ones in live mode,
/// simulated ones — negative ids — in dry-run).
#[derive(Debug, Default)]
pub struct FollowerBook {
    positions: HashMap<i64, HashMap<i64, PositionSnapshot>>,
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

    /// Applies an execution event from a follower account.
    pub fn apply(&mut self, account_id: i64, ev: &proto::ProtoOaExecutionEvent) -> FollowerUpdate {
        let Some(pos) = &ev.position else { return FollowerUpdate::None };
        let status = pos.position_status();
        if status == ProtoOaPositionStatus::PositionStatusClosed
            || (status == ProtoOaPositionStatus::PositionStatusOpen && pos.trade_data.volume <= 0)
        {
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
        }
    }
}

/// The Open API request an action translates to.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    NewOrder(Box<proto::ProtoOaNewOrderReq>),
    ClosePosition(proto::ProtoOaClosePositionReq),
    AmendPosition(proto::ProtoOaAmendPositionSltpReq),
}

pub fn to_request(action: &Action) -> Request {
    match action {
        Action::Open(o) => Request::NewOrder(Box::new(new_order(o))),
        Action::Close(c) => Request::ClosePosition(close_position(c)),
        Action::Amend(a) => Request::AmendPosition(amend_position(a)),
    }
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

        let mut closed = amended;
        closed.position_status = ProtoOaPositionStatus::PositionStatusClosed as i32;
        assert!(matches!(book.apply(2, &fill(closed)), FollowerUpdate::Closed(_)));
        assert!(book.linked(2, 100).is_empty());
    }
}
