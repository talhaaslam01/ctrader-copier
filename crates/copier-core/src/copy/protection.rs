//! SL/TP translation (absolute vs relative), advanced take-profit scaling,
//! and price-distance checks for slippage and missed trades.

use super::{Side, SlTpMode, SymbolSpec, from_relative_units, to_relative_units};
use crate::proto::ProtoOAv1AdvancedTakeProfit;

/// Absolute SL/TP price levels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Levels {
    pub stop_loss: Option<f64>,
    pub take_profit: Option<f64>,
}

/// The follower's absolute SL/TP for a position.
///
/// - [`SlTpMode::Absolute`]: the master's prices.
/// - [`SlTpMode::Relative`]: the master's prices shifted by the difference in
///   entry prices, so the follower keeps the same distance from its own fill.
pub fn follower_levels(mode: SlTpMode, master_entry: f64, follower_entry: f64, master: Levels, spec: &SymbolSpec) -> Levels {
    let shift = match mode {
        SlTpMode::Absolute => 0.0,
        SlTpMode::Relative => follower_entry - master_entry,
    };
    let map = |p: Option<f64>| p.map(|p| spec.round_price(p + shift));
    Levels { stop_loss: map(master.stop_loss), take_profit: map(master.take_profit) }
}

/// SL/TP as distances from entry in protocol units (1/100000), as required
/// for market orders (which reject absolute SL/TP).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RelativeLevels {
    pub stop_loss: Option<i64>,
    pub take_profit: Option<i64>,
}

/// Distances of `levels` from `entry`. A level on the wrong side of entry
/// (e.g. a buy's SL above entry) cannot be expressed relatively and is `None`;
/// it must be set by amending the position after the fill.
pub fn relative_levels(side: Side, entry: f64, levels: Levels) -> RelativeLevels {
    let s = side.sign();
    let positive = |d: f64| Some(to_relative_units(d)).filter(|u| *u > 0);
    RelativeLevels {
        stop_loss: levels.stop_loss.and_then(|sl| positive((entry - sl) * s)),
        take_profit: levels.take_profit.and_then(|tp| positive((tp - entry) * s)),
    }
}

/// One advanced take-profit level with an absolute price.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TpLevel {
    pub price: f64,
    pub volume: i64,
}

/// Reads advanced TP levels from the protocol, resolving relative levels
/// against `entry`. Relative levels are skipped if `entry` is unknown.
pub fn tp_levels_from_proto(levels: &[ProtoOAv1AdvancedTakeProfit], side: Side, entry: Option<f64>) -> Vec<TpLevel> {
    levels
        .iter()
        .filter_map(|l| {
            let price = match (l.take_profit, l.relative_take_profit, entry) {
                (Some(p), _, _) => p,
                (None, Some(rel), Some(entry)) => entry + side.sign() * from_relative_units(rel),
                _ => return None,
            };
            Some(TpLevel { price, volume: l.volume })
        })
        .collect()
}

/// Result of scaling the master's TP levels to a follower.
#[derive(Debug, Clone, PartialEq)]
pub struct ScaledTpLevels {
    pub levels: Vec<TpLevel>,
    /// Levels whose scaled volume fell below the symbol minimum.
    pub dropped: usize,
}

/// Scales master TP levels to a follower position of `follower_volume`.
///
/// Each level keeps the same *fraction* of the position, rounded down to the
/// volume step (so early levels never close more than their share). Levels
/// below the minimum volume are dropped; the total never exceeds the position.
pub fn scale_tp_levels(
    master_levels: &[TpLevel],
    master_volume: i64,
    follower_volume: i64,
    spec: &SymbolSpec,
    mode: SlTpMode,
    master_entry: f64,
    follower_entry: f64,
) -> ScaledTpLevels {
    let mut out = ScaledTpLevels { levels: Vec::new(), dropped: 0 };
    if master_volume <= 0 {
        out.dropped = master_levels.len();
        return out;
    }
    let ratio = follower_volume as f64 / master_volume as f64;
    let mut remaining = follower_volume;
    for level in master_levels {
        let volume = spec.floor_to_step(level.volume as f64 * ratio).min(remaining);
        if volume < spec.min_volume {
            out.dropped += 1;
            continue;
        }
        let price = follower_levels(
            mode,
            master_entry,
            follower_entry,
            Levels { take_profit: Some(level.price), stop_loss: None },
            spec,
        )
        .take_profit
        .expect("take_profit was provided");
        out.levels.push(TpLevel { price, volume });
        remaining -= volume;
    }
    out
}

/// Encodes levels with absolute prices (pending orders, position amendments).
pub fn tp_levels_to_proto_absolute(levels: &[TpLevel]) -> Vec<ProtoOAv1AdvancedTakeProfit> {
    levels
        .iter()
        .map(|l| ProtoOAv1AdvancedTakeProfit { take_profit: Some(l.price), relative_take_profit: None, volume: l.volume })
        .collect()
}

/// Encodes levels as distances from `entry` (market orders). Levels on the
/// wrong side of entry are dropped.
pub fn tp_levels_to_proto_relative(levels: &[TpLevel], side: Side, entry: f64) -> Vec<ProtoOAv1AdvancedTakeProfit> {
    levels
        .iter()
        .filter_map(|l| {
            let rel = to_relative_units((l.price - entry) * side.sign());
            (rel > 0).then_some(ProtoOAv1AdvancedTakeProfit {
                take_profit: None,
                relative_take_profit: Some(rel),
                volume: l.volume,
            })
        })
        .collect()
}

/// True if `a` and `b` are at most `max_pips` apart.
pub fn within_pips(a: f64, b: f64, max_pips: f64, spec: &SymbolSpec) -> bool {
    spec.to_pips((a - b).abs()) <= max_pips + 1e-9
}

/// Converts a pip distance to points (smallest price increments) for the
/// `slippageInPoints` field of MARKET_RANGE orders.
///
/// Assumes 1 point = 10^-digits (so 1 pip = 10 points on 5-digit FX).
/// To be confirmed against a demo account in the market-copy milestone.
pub fn pips_to_points(pips: f64, spec: &SymbolSpec) -> i32 {
    let points_per_pip = 10f64.powi(spec.digits as i32 - spec.pip_position as i32);
    (pips * points_per_pip).round().clamp(0.0, i32::MAX as f64) as i32
}

#[cfg(test)]
mod tests {
    use super::super::test_support::*;
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn spec_example_absolute_vs_relative() {
        // From docs/REQUIREMENTS.md §4: master BUY 1.10000 SL 1.09800, follower fills 1.10015.
        let s = eurusd();
        let master = Levels { stop_loss: Some(1.09800), take_profit: Some(1.10500) };

        let abs = follower_levels(SlTpMode::Absolute, 1.10000, 1.10015, master, &s);
        assert_eq!(abs, master);

        let rel = follower_levels(SlTpMode::Relative, 1.10000, 1.10015, master, &s);
        assert!(approx(rel.stop_loss.unwrap(), 1.09815));
        assert!(approx(rel.take_profit.unwrap(), 1.10515));
    }

    #[test]
    fn relative_mode_rounds_to_digits_and_keeps_missing_levels() {
        let s = eurusd();
        let master = Levels { stop_loss: Some(1.09800), take_profit: None };
        let rel = follower_levels(SlTpMode::Relative, 1.1, 1.100_153_3, master, &s);
        assert_eq!(rel.stop_loss, Some(1.09815));
        assert_eq!(rel.take_profit, None);
    }

    #[test]
    fn relative_distances_for_buys_and_sells() {
        let buy = relative_levels(Side::Buy, 1.10000, Levels { stop_loss: Some(1.09800), take_profit: Some(1.10500) });
        assert_eq!(buy, RelativeLevels { stop_loss: Some(200), take_profit: Some(500) });

        let sell = relative_levels(Side::Sell, 1.10000, Levels { stop_loss: Some(1.10200), take_profit: Some(1.09500) });
        assert_eq!(sell, RelativeLevels { stop_loss: Some(200), take_profit: Some(500) });
    }

    #[test]
    fn wrong_side_levels_are_not_relative() {
        // Buy with SL above entry (already in profit) cannot be expressed relatively.
        let r = relative_levels(Side::Buy, 1.10000, Levels { stop_loss: Some(1.10100), take_profit: Some(1.09900) });
        assert_eq!(r, RelativeLevels::default());
    }

    #[test]
    fn reads_advanced_tp_levels() {
        let proto_levels = vec![
            ProtoOAv1AdvancedTakeProfit { take_profit: Some(1.10200), relative_take_profit: None, volume: 500 },
            ProtoOAv1AdvancedTakeProfit { take_profit: None, relative_take_profit: Some(400), volume: 300 },
        ];
        let levels = tp_levels_from_proto(&proto_levels, Side::Buy, Some(1.10000));
        assert_eq!(levels.len(), 2);
        assert!(approx(levels[1].price, 1.10400));

        let sell = tp_levels_from_proto(&proto_levels, Side::Sell, Some(1.10000));
        assert!(approx(sell[1].price, 1.09600));

        // Relative level without a known entry is skipped.
        assert_eq!(tp_levels_from_proto(&proto_levels, Side::Buy, None).len(), 1);
    }

    #[test]
    fn scales_tp_levels_by_volume_ratio() {
        let s = eurusd();
        const LOT: i64 = 10_000_000;
        let master = [TpLevel { price: 1.10200, volume: LOT / 2 }, TpLevel { price: 1.10400, volume: 3_000_000 }];

        let scaled = scale_tp_levels(&master, LOT, 2 * LOT, &s, SlTpMode::Relative, 1.10000, 1.10015);
        assert_eq!(scaled.dropped, 0);
        assert_eq!(scaled.levels[0].volume, LOT);
        assert_eq!(scaled.levels[1].volume, 6_000_000);
        assert!(approx(scaled.levels[0].price, 1.10215));
        assert!(approx(scaled.levels[1].price, 1.10415));

        let abs = scale_tp_levels(&master, LOT, 2 * LOT, &s, SlTpMode::Absolute, 1.10000, 1.10015);
        assert!(approx(abs.levels[0].price, 1.10200));
    }

    #[test]
    fn tiny_followers_drop_levels_instead_of_overclosing() {
        let s = eurusd();
        const LOT: i64 = 10_000_000;
        let master = [TpLevel { price: 1.102, volume: LOT / 2 }, TpLevel { price: 1.104, volume: 3_000_000 }];
        // Follower 0.01 lots: 50% → 0.005 → 0 → dropped; 30% likewise.
        let scaled = scale_tp_levels(&master, LOT, 100_000, &s, SlTpMode::Absolute, 1.1, 1.1);
        assert!(scaled.levels.is_empty());
        assert_eq!(scaled.dropped, 2);
    }

    #[test]
    fn scaled_levels_never_exceed_position() {
        let s = eurusd();
        // Master levels sum to the whole position.
        let master = [TpLevel { price: 1.102, volume: 600_000 }, TpLevel { price: 1.104, volume: 400_000 }];
        let scaled = scale_tp_levels(&master, 1_000_000, 300_000, &s, SlTpMode::Absolute, 1.1, 1.1);
        let total: i64 = scaled.levels.iter().map(|l| l.volume).sum();
        assert!(total <= 300_000);
    }

    #[test]
    fn encodes_levels_for_orders() {
        let levels = [TpLevel { price: 1.10200, volume: 100 }, TpLevel { price: 1.09900, volume: 50 }];
        let abs = tp_levels_to_proto_absolute(&levels);
        assert_eq!(abs[0].take_profit, Some(1.10200));
        assert_eq!(abs[0].relative_take_profit, None);

        let rel = tp_levels_to_proto_relative(&levels, Side::Buy, 1.10000);
        assert_eq!(rel.len(), 1, "level below entry is dropped for a buy");
        assert_eq!(rel[0].relative_take_profit, Some(200));
    }

    #[test]
    fn pip_distance_checks() {
        let s = eurusd();
        assert!(within_pips(1.10000, 1.10030, 3.0, &s));
        assert!(!within_pips(1.10000, 1.10031, 3.0, &s));
        assert!(within_pips(1.10030, 1.10000, 3.0, &s), "symmetric");

        let idx = us30();
        assert!(within_pips(39_000.0, 39_004.5, 5.0, &idx));
        assert!(!within_pips(39_000.0, 39_005.5, 5.0, &idx));
    }

    #[test]
    fn pips_to_points_conversion() {
        assert_eq!(pips_to_points(3.0, &eurusd()), 30);
        assert_eq!(pips_to_points(0.5, &eurusd()), 5);
        assert_eq!(pips_to_points(5.0, &us30()), 500);
    }
}
