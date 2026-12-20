//! Snapshots of positions as the engine tracks them.

use crate::copy::protection::{self, TpLevel};
use crate::copy::{Side, SymbolSpec};
use crate::copy::from_relative_units;
use crate::proto::{self, ProtoOaOrderStatus, ProtoOaOrderType, ProtoOaPositionStatus};

/// Prefix of the label put on follower orders; the rest is the master position id.
/// Lets the engine re-link follower positions after a restart.
pub const LABEL_PREFIX: &str = "cpy:";

pub fn copy_label(master_position_id: i64) -> String {
    format!("{LABEL_PREFIX}{master_position_id}")
}

pub fn parse_copy_label(label: &str) -> Option<i64> {
    label.strip_prefix(LABEL_PREFIX)?.parse().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakEven {
    pub trigger_pips: i64,
    pub extra_pips: i64,
}

impl BreakEven {
    pub fn from_proto(p: &proto::ProtoOAv1BreakEvenProtection) -> Self {
        Self { trigger_pips: p.trigger_price_pips, extra_pips: p.additional_distance_pips }
    }

    pub fn to_proto(self) -> proto::ProtoOAv1BreakEvenProtection {
        proto::ProtoOAv1BreakEvenProtection {
            trigger_price_pips: self.trigger_pips,
            additional_distance_pips: self.extra_pips,
        }
    }
}

/// Everything that protects a position: SL, TP, TP levels, break-even, trailing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Protection {
    pub stop_loss: Option<f64>,
    pub take_profit: Option<f64>,
    pub tp_levels: Vec<TpLevel>,
    pub break_even: Option<BreakEven>,
    pub trailing: bool,
}

impl Protection {
    /// Equal within half a point on prices (server prices vs computed ones).
    pub fn approx_eq(&self, other: &Protection, spec: &SymbolSpec) -> bool {
        let tol = spec.point_size() / 2.0;
        let price_eq = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => (a - b).abs() < tol,
            _ => false,
        };
        price_eq(self.stop_loss, other.stop_loss)
            && price_eq(self.take_profit, other.take_profit)
            && self.break_even == other.break_even
            && self.trailing == other.trailing
            && self.tp_levels.len() == other.tp_levels.len()
            && self
                .tp_levels
                .iter()
                .zip(&other.tp_levels)
                .all(|(a, b)| a.volume == b.volume && (a.price - b.price).abs() < tol)
    }
}

/// An open position on any account.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionSnapshot {
    pub account_id: i64,
    pub position_id: i64,
    pub symbol_id: i64,
    pub side: Side,
    pub volume: i64,
    /// Average entry price.
    pub entry: Option<f64>,
    pub protection: Protection,
    pub label: Option<String>,
}

impl PositionSnapshot {
    /// Builds a snapshot from an *open* position with volume; `None` otherwise.
    pub fn from_proto(account_id: i64, p: &proto::ProtoOaPosition) -> Option<Self> {
        if p.position_status() != ProtoOaPositionStatus::PositionStatusOpen || p.trade_data.volume <= 0 {
            return None;
        }
        let side = Side::from_proto(p.trade_data.trade_side)?;
        Some(Self {
            account_id,
            position_id: p.position_id,
            symbol_id: p.trade_data.symbol_id,
            side,
            volume: p.trade_data.volume,
            entry: p.price,
            protection: Protection {
                stop_loss: p.stop_loss,
                take_profit: p.take_profit,
                tp_levels: protection::tp_levels_from_proto(&p.advanced_take_profit, side, p.price),
                break_even: p.break_even_protection.as_ref().map(BreakEven::from_proto),
                trailing: p.trailing_stop_loss.unwrap_or(false),
            },
            label: p.trade_data.label.clone().filter(|l| !l.is_empty()),
        })
    }

    /// The master position this follower position copies, from its label.
    pub fn copied_from(&self) -> Option<i64> {
        self.label.as_deref().and_then(parse_copy_label)
    }
}

/// Kind of pending order the copier handles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PendingKind {
    Limit,
    Stop,
    StopLimit,
}

impl PendingKind {
    pub fn from_proto(t: ProtoOaOrderType) -> Option<Self> {
        match t {
            ProtoOaOrderType::Limit => Some(PendingKind::Limit),
            ProtoOaOrderType::Stop => Some(PendingKind::Stop),
            ProtoOaOrderType::StopLimit => Some(PendingKind::StopLimit),
            _ => None,
        }
    }

    pub fn to_proto(self) -> ProtoOaOrderType {
        match self {
            PendingKind::Limit => ProtoOaOrderType::Limit,
            PendingKind::Stop => ProtoOaOrderType::Stop,
            PendingKind::StopLimit => ProtoOaOrderType::StopLimit,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PendingKind::Limit => "LIMIT",
            PendingKind::Stop => "STOP",
            PendingKind::StopLimit => "STOP LIMIT",
        }
    }
}

/// A working (unfilled) limit/stop/stop-limit order on any account.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderSnapshot {
    pub account_id: i64,
    pub order_id: i64,
    /// Placeholder position the order fills into; copies are labelled with it.
    pub position_id: Option<i64>,
    pub symbol_id: i64,
    pub side: Side,
    pub kind: PendingKind,
    pub volume: i64,
    /// Limit price (limit orders) or stop price (stop / stop-limit).
    pub price: f64,
    /// Stop-limit range in points.
    pub slippage_points: Option<i64>,
    /// SL/TP as absolute prices (relative ones are resolved against `price`).
    pub protection: Protection,
    pub expires_at_ms: Option<i64>,
    pub label: Option<String>,
}

impl OrderSnapshot {
    /// Builds a snapshot from a working pending order; `None` for market,
    /// closing or protection orders and for orders no longer working.
    pub fn from_proto(account_id: i64, o: &proto::ProtoOaOrder) -> Option<Self> {
        if o.closing_order == Some(true) || o.order_status() != ProtoOaOrderStatus::OrderStatusAccepted {
            return None;
        }
        let kind = PendingKind::from_proto(o.order_type())?;
        let side = Side::from_proto(o.trade_data.trade_side)?;
        let price = match kind {
            PendingKind::Limit => o.limit_price?,
            PendingKind::Stop | PendingKind::StopLimit => o.stop_price?,
        };
        let s = side.sign();
        let stop_loss = o.stop_loss.or(o.relative_stop_loss.map(|r| price - s * from_relative_units(r)));
        let take_profit = o.take_profit.or(o.relative_take_profit.map(|r| price + s * from_relative_units(r)));
        Some(Self {
            account_id,
            order_id: o.order_id,
            position_id: o.position_id,
            symbol_id: o.trade_data.symbol_id,
            side,
            kind,
            volume: o.trade_data.volume,
            price,
            slippage_points: o.slippage_in_points,
            protection: Protection {
                stop_loss,
                take_profit,
                tp_levels: protection::tp_levels_from_proto(&o.advanced_take_profit, side, Some(price)),
                break_even: o.break_even_protection.as_ref().map(BreakEven::from_proto),
                trailing: o.trailing_stop_loss.unwrap_or(false),
            },
            expires_at_ms: o.expiration_timestamp,
            label: o.trade_data.label.clone().filter(|l| !l.is_empty()),
        })
    }

    /// The master position this follower order copies, from its label.
    pub fn copied_from(&self) -> Option<i64> {
        self.label.as_deref().and_then(parse_copy_label)
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::proto::{ProtoOaPosition, ProtoOaTradeData};

    /// A working BUY LIMIT order for 1 lot EURUSD at `price`, filling into position `pos`.
    pub fn proto_limit(order_id: i64, pos: i64, price: f64) -> proto::ProtoOaOrder {
        proto::ProtoOaOrder {
            order_id,
            trade_data: ProtoOaTradeData { symbol_id: 1, volume: 10_000_000, trade_side: Side::Buy.to_proto(), ..Default::default() },
            order_type: ProtoOaOrderType::Limit as i32,
            order_status: ProtoOaOrderStatus::OrderStatusAccepted as i32,
            limit_price: Some(price),
            position_id: Some(pos),
            ..Default::default()
        }
    }

    pub fn proto_position(id: i64, side: Side, volume: i64, entry: f64) -> ProtoOaPosition {
        ProtoOaPosition {
            position_id: id,
            trade_data: ProtoOaTradeData { symbol_id: 1, volume, trade_side: side.to_proto(), ..Default::default() },
            position_status: ProtoOaPositionStatus::PositionStatusOpen as i32,
            price: Some(entry),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;
    use crate::copy::test_support::eurusd;

    #[test]
    fn labels_roundtrip() {
        assert_eq!(copy_label(123), "cpy:123");
        assert_eq!(parse_copy_label("cpy:123"), Some(123));
        assert_eq!(parse_copy_label("cpy:abc"), None);
        assert_eq!(parse_copy_label("manual"), None);
    }

    #[test]
    fn snapshot_only_for_open_positions() {
        let mut p = proto_position(1, Side::Buy, 100_000, 1.1);
        p.stop_loss = Some(1.098);
        p.trailing_stop_loss = Some(true);
        p.trade_data.label = Some("cpy:77".into());
        let s = PositionSnapshot::from_proto(9, &p).unwrap();
        assert_eq!(s.account_id, 9);
        assert_eq!(s.protection.stop_loss, Some(1.098));
        assert!(s.protection.trailing);
        assert_eq!(s.copied_from(), Some(77));

        p.position_status = ProtoOaPositionStatus::PositionStatusClosed as i32;
        assert!(PositionSnapshot::from_proto(9, &p).is_none());
        let mut p = proto_position(1, Side::Buy, 0, 1.1);
        p.position_status = ProtoOaPositionStatus::PositionStatusOpen as i32;
        assert!(PositionSnapshot::from_proto(9, &p).is_none());
    }

    #[test]
    fn order_snapshot_resolves_relative_levels_and_ignores_non_pending() {
        let mut o = proto_limit(7, 70, 1.09500);
        o.relative_stop_loss = Some(200);
        o.take_profit = Some(1.10000);
        o.expiration_timestamp = Some(123);
        let s = OrderSnapshot::from_proto(1, &o).unwrap();
        assert_eq!((s.kind, s.price, s.position_id, s.expires_at_ms), (PendingKind::Limit, 1.095, Some(70), Some(123)));
        assert!((s.protection.stop_loss.unwrap() - 1.093).abs() < 1e-9);
        assert_eq!(s.protection.take_profit, Some(1.1));

        let mut stop = proto_limit(8, 80, 0.0);
        stop.order_type = ProtoOaOrderType::StopLimit as i32;
        stop.limit_price = None;
        stop.stop_price = Some(1.102);
        stop.slippage_in_points = Some(20);
        let s = OrderSnapshot::from_proto(1, &stop).unwrap();
        assert_eq!((s.kind, s.price, s.slippage_points), (PendingKind::StopLimit, 1.102, Some(20)));

        let mut market = proto_limit(9, 90, 1.1);
        market.order_type = ProtoOaOrderType::Market as i32;
        assert!(OrderSnapshot::from_proto(1, &market).is_none());
        let mut filled = proto_limit(9, 90, 1.1);
        filled.order_status = ProtoOaOrderStatus::OrderStatusFilled as i32;
        assert!(OrderSnapshot::from_proto(1, &filled).is_none());
        let mut closing = proto_limit(9, 90, 1.1);
        closing.closing_order = Some(true);
        assert!(OrderSnapshot::from_proto(1, &closing).is_none());
    }

    #[test]
    fn protection_approx_eq_tolerates_float_noise() {
        let s = eurusd();
        let a = Protection { stop_loss: Some(1.09815), ..Default::default() };
        let b = Protection { stop_loss: Some(1.098_150_000_001), ..Default::default() };
        let c = Protection { stop_loss: Some(1.09816), ..Default::default() };
        assert!(a.approx_eq(&b, &s));
        assert!(!a.approx_eq(&c, &s));
        assert!(!a.approx_eq(&Protection::default(), &s));
    }
}
