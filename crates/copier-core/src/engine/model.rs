//! Snapshots of positions as the engine tracks them.

use crate::copy::protection::{self, TpLevel};
use crate::copy::{Side, SymbolSpec};
use crate::proto::{self, ProtoOaPositionStatus};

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

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::proto::{ProtoOaPosition, ProtoOaTradeData};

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
