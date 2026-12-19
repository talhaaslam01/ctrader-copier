//! Follower lot sizing (fixed multiplier) and partial-close sizing.

use serde::{Deserialize, Serialize};

use super::SymbolSpec;

/// Per-follower sizing rules.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VolumeRules {
    /// Follower lots = master lots × multiplier.
    pub multiplier: f64,
    /// Optional per-trade cap in lots.
    pub max_lots: Option<f64>,
}

/// Why a volume was reduced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeCap {
    /// Clamped to the follower's max-lot setting; `requested` is what the multiplier gave.
    MaxLots { requested: i64 },
    /// Clamped to the symbol's maximum order volume.
    SymbolMax { requested: i64 },
}

/// Why a trade is not copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeSkip {
    /// The scaled volume is below the symbol's minimum.
    BelowMinimum { computed: i64, min: i64 },
    /// Multiplier is zero, negative or not a number.
    InvalidMultiplier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeDecision {
    Copy { volume: i64, capped: Option<VolumeCap> },
    Skip(VolumeSkip),
}

/// Volume for a follower order copying a master order of `master_volume`.
///
/// Scales via lots (so differing lot sizes between accounts are handled),
/// rounds *down* to the volume step, applies caps, then checks the minimum.
pub fn follower_volume(master_volume: i64, master: &SymbolSpec, follower: &SymbolSpec, rules: &VolumeRules) -> VolumeDecision {
    if !(rules.multiplier.is_finite() && rules.multiplier > 0.0) {
        return VolumeDecision::Skip(VolumeSkip::InvalidMultiplier);
    }
    let mut raw = follower.lots_to_volume(master.volume_to_lots(master_volume) * rules.multiplier);
    let mut capped = None;

    if let Some(max_lots) = rules.max_lots.filter(|m| m.is_finite() && *m > 0.0) {
        let cap = follower.lots_to_volume(max_lots);
        if raw > cap + 1e-6 {
            capped = Some(VolumeCap::MaxLots { requested: follower.floor_to_step(raw) });
            raw = cap;
        }
    }

    let mut volume = follower.floor_to_step(raw);
    if volume > follower.max_volume {
        capped = Some(VolumeCap::SymbolMax { requested: volume });
        volume = follower.floor_to_step(follower.max_volume as f64);
    }

    if volume < follower.min_volume {
        return VolumeDecision::Skip(VolumeSkip::BelowMinimum { computed: volume, min: follower.min_volume });
    }
    VolumeDecision::Copy { volume, capped }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartialClose {
    /// Close the follower position completely.
    Full,
    /// Close this volume.
    Partial(i64),
    /// The proportional amount rounds to zero.
    Skip { computed: i64 },
}

/// How much of a follower position to close when the master closes
/// `master_closed` out of `master_before`.
///
/// Closes the same *fraction*, rounded to the nearest step. Closes everything
/// if the master closed fully or the remainder would be below the minimum volume.
pub fn partial_close_volume(master_closed: i64, master_before: i64, follower_open: i64, follower: &SymbolSpec) -> PartialClose {
    if master_before <= 0 || master_closed >= master_before {
        return PartialClose::Full;
    }
    let fraction = master_closed.max(0) as f64 / master_before as f64;
    let volume = follower.round_to_step(follower_open as f64 * fraction);
    if volume >= follower_open || follower_open - volume < follower.min_volume {
        return PartialClose::Full;
    }
    if volume < follower.min_volume {
        return PartialClose::Skip { computed: volume };
    }
    PartialClose::Partial(volume)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::*;
    use super::*;

    fn rules(multiplier: f64) -> VolumeRules {
        VolumeRules { multiplier, max_lots: None }
    }

    const LOT: i64 = 10_000_000; // EURUSD cents per lot

    #[test]
    fn scales_by_multiplier() {
        let s = eurusd();
        assert_eq!(follower_volume(LOT, &s, &s, &rules(1.0)), VolumeDecision::Copy { volume: LOT, capped: None });
        assert_eq!(follower_volume(LOT, &s, &s, &rules(0.5)), VolumeDecision::Copy { volume: LOT / 2, capped: None });
        assert_eq!(follower_volume(LOT, &s, &s, &rules(2.0)), VolumeDecision::Copy { volume: 2 * LOT, capped: None });
    }

    #[test]
    fn rounds_down_to_step() {
        let s = eurusd();
        // 1 lot × 0.333 = 0.333 → 0.33
        assert_eq!(follower_volume(LOT, &s, &s, &rules(0.333)), VolumeDecision::Copy { volume: 3_300_000, capped: None });
        // 0.7 × 0.1 is 0.06999… in floating point; must still give 0.07
        assert_eq!(follower_volume(7_000_000, &s, &s, &rules(0.1)), VolumeDecision::Copy { volume: 700_000, capped: None });
    }

    #[test]
    fn skips_below_minimum() {
        let s = eurusd();
        assert_eq!(
            follower_volume(LOT, &s, &s, &rules(0.005)),
            VolumeDecision::Skip(VolumeSkip::BelowMinimum { computed: 0, min: 100_000 })
        );
    }

    #[test]
    fn rejects_bad_multipliers() {
        let s = eurusd();
        for m in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(follower_volume(LOT, &s, &s, &rules(m)), VolumeDecision::Skip(VolumeSkip::InvalidMultiplier));
        }
    }

    #[test]
    fn applies_max_lot_cap() {
        let s = eurusd();
        let r = VolumeRules { multiplier: 5.0, max_lots: Some(2.0) };
        assert_eq!(
            follower_volume(LOT, &s, &s, &r),
            VolumeDecision::Copy { volume: 2 * LOT, capped: Some(VolumeCap::MaxLots { requested: 5 * LOT }) }
        );
        // Below the cap: untouched.
        let r = VolumeRules { multiplier: 1.0, max_lots: Some(2.0) };
        assert_eq!(follower_volume(LOT, &s, &s, &r), VolumeDecision::Copy { volume: LOT, capped: None });
    }

    #[test]
    fn applies_symbol_maximum() {
        let mut s = eurusd();
        s.max_volume = 3 * LOT;
        assert_eq!(
            follower_volume(LOT, &s, &s, &rules(10.0)),
            VolumeDecision::Copy { volume: 3 * LOT, capped: Some(VolumeCap::SymbolMax { requested: 10 * LOT }) }
        );
    }

    #[test]
    fn handles_different_lot_sizes() {
        let master = eurusd();
        let mut follower = eurusd();
        follower.lot_size = 1_000_000; // hypothetical 10k-unit lots
        follower.min_volume = 10_000;
        follower.step_volume = 10_000;
        // 1 master lot → 1 follower lot in the follower's units.
        assert_eq!(
            follower_volume(LOT, &master, &follower, &rules(1.0)),
            VolumeDecision::Copy { volume: 1_000_000, capped: None }
        );
    }

    #[test]
    fn index_cfd_volumes() {
        let s = us30();
        // 1.0 lot master (100 cents), ×0.25 → 0.25 lots → floor to 0.2 (step 0.1).
        assert_eq!(follower_volume(100, &s, &s, &rules(0.25)), VolumeDecision::Copy { volume: 20, capped: None });
    }

    #[test]
    fn partial_close_fractions() {
        let s = eurusd();
        // Master closes half of 1 lot; follower holds 2 lots → close 1 lot.
        assert_eq!(partial_close_volume(LOT / 2, LOT, 2 * LOT, &s), PartialClose::Partial(LOT));
        // Master closes 30% of 1 lot; follower 0.5 lots → 0.15 lots.
        assert_eq!(partial_close_volume(3_000_000, LOT, 5_000_000, &s), PartialClose::Partial(1_500_000));
        // Master closes everything.
        assert_eq!(partial_close_volume(LOT, LOT, 2 * LOT, &s), PartialClose::Full);
        assert_eq!(partial_close_volume(2 * LOT, LOT, 2 * LOT, &s), PartialClose::Full);
    }

    #[test]
    fn partial_close_edge_cases() {
        let s = eurusd();
        // 50% of 0.03 → 0.015 → nearest step 0.02 (0.01 remains).
        assert_eq!(partial_close_volume(LOT / 2, LOT, 300_000, &s), PartialClose::Partial(200_000));
        // 50% of the minimum lot → rounds to the whole position → full close.
        assert_eq!(partial_close_volume(LOT / 2, LOT, 100_000, &s), PartialClose::Full);
        // 90% of 0.10 → 0.09, leaving 0.01 = min → partial is fine.
        assert_eq!(partial_close_volume(9_000_000, LOT, 1_000_000, &s), PartialClose::Partial(900_000));
        // 2% of 0.10 → 0.002 → rounds to 0 → skip.
        assert_eq!(partial_close_volume(200_000, LOT, 1_000_000, &s), PartialClose::Skip { computed: 0 });
        // Degenerate master volume.
        assert_eq!(partial_close_volume(1, 0, LOT, &s), PartialClose::Full);
    }
}
