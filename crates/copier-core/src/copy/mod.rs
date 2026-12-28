//! Pure trade-copy calculations: lot sizing, SL/TP translation, advanced TP
//! scaling and slippage checks. No I/O lives here, so everything is unit-tested.
//!
//! Units follow the Open API:
//! - volumes are in *cents* of a unit (`1000` = 10.00 units); one lot is
//!   [`SymbolSpec::lot_size`] cents,
//! - absolute prices are `f64`,
//! - relative distances (relative SL/TP, spot prices) are integers in 1/100000
//!   of a price unit ([`PRICE_SCALE`]).

pub mod protection;
pub mod volume;

use serde::{Deserialize, Serialize};

use crate::proto::{self, ProtoOaTradeSide};

/// Scale of relative prices and spot prices in the protocol.
pub const PRICE_SCALE: f64 = 100_000.0;

/// Converts a price distance to protocol relative units, rounding to the nearest unit.
pub fn to_relative_units(distance: f64) -> i64 {
    (distance * PRICE_SCALE).round() as i64
}

/// Converts protocol relative units (or a spot price) to a price.
pub fn from_relative_units(units: i64) -> f64 {
    units as f64 / PRICE_SCALE
}

/// Trade direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Buy,
    Sell,
}

impl Side {
    pub fn from_proto(value: i32) -> Option<Self> {
        match ProtoOaTradeSide::try_from(value).ok()? {
            ProtoOaTradeSide::Buy => Some(Side::Buy),
            ProtoOaTradeSide::Sell => Some(Side::Sell),
        }
    }

    pub fn to_proto(self) -> i32 {
        match self {
            Side::Buy => ProtoOaTradeSide::Buy as i32,
            Side::Sell => ProtoOaTradeSide::Sell as i32,
        }
    }

    /// +1 for buys, -1 for sells: profit direction of a price move.
    pub fn sign(self) -> f64 {
        match self {
            Side::Buy => 1.0,
            Side::Sell => -1.0,
        }
    }
}

/// How a follower's SL/TP relate to the master's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SlTpMode {
    /// Same price levels as the master.
    #[default]
    Absolute,
    /// Same distance from the follower's own entry price.
    Relative,
}

/// What a [`PriceMove`] is counted in: cTrader's own pip, named as traders do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MoveUnit {
    Pips,
    /// Symbols whose pip is a whole unit of price: indices, metals, crypto, oil.
    Points,
}

/// A price distance as shown in the app, positive in profit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceMove {
    /// To one decimal.
    pub distance: f64,
    pub unit: MoveUnit,
}

/// The parts of a symbol's spec the copier needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolSpec {
    pub symbol_id: i64,
    pub digits: u32,
    pub pip_position: u32,
    /// Cents per lot.
    pub lot_size: i64,
    pub min_volume: i64,
    pub max_volume: i64,
    pub step_volume: i64,
}

impl SymbolSpec {
    /// Builds a spec from a full `ProtoOASymbol`; `None` if volume fields are missing.
    pub fn from_proto(s: &proto::ProtoOaSymbol) -> Option<Self> {
        Some(Self {
            symbol_id: s.symbol_id,
            digits: u32::try_from(s.digits).ok()?,
            pip_position: u32::try_from(s.pip_position).ok()?,
            lot_size: s.lot_size.filter(|v| *v > 0)?,
            min_volume: s.min_volume.filter(|v| *v > 0)?,
            max_volume: s.max_volume.filter(|v| *v > 0)?,
            step_volume: s.step_volume.filter(|v| *v > 0)?,
        })
    }

    /// Price size of one pip, e.g. 0.0001 for EURUSD.
    pub fn pip_size(&self) -> f64 {
        10f64.powi(-(self.pip_position as i32))
    }

    /// Price size of one point (smallest price increment), e.g. 0.00001 for EURUSD.
    pub fn point_size(&self) -> f64 {
        10f64.powi(-(self.digits as i32))
    }

    /// Rounds a price to the symbol's digits.
    pub fn round_price(&self, price: f64) -> f64 {
        let f = 10f64.powi(self.digits as i32);
        (price * f).round() / f
    }

    /// Price distance expressed in pips.
    pub fn to_pips(&self, distance: f64) -> f64 {
        distance / self.pip_size()
    }

    /// A price distance in pips or points; `None` if it isn't a number.
    pub fn price_move(&self, distance: f64) -> Option<PriceMove> {
        let distance = (self.to_pips(distance) * 10.0).round() / 10.0;
        let unit = if self.pip_position == 0 { MoveUnit::Points } else { MoveUnit::Pips };
        // `+ 0.0` turns -0.0 into 0.0.
        distance.is_finite().then_some(PriceMove { distance: distance + 0.0, unit })
    }

    pub fn volume_to_lots(&self, volume: i64) -> f64 {
        volume as f64 / self.lot_size as f64
    }

    pub fn lots_to_volume(&self, lots: f64) -> f64 {
        lots * self.lot_size as f64
    }

    /// Rounds a volume *down* to the volume step.
    pub fn floor_to_step(&self, volume: f64) -> i64 {
        let steps = (volume / self.step_volume as f64 + 1e-9).floor().max(0.0);
        steps as i64 * self.step_volume
    }

    /// Rounds a volume to the *nearest* volume step.
    pub fn round_to_step(&self, volume: f64) -> i64 {
        let steps = (volume / self.step_volume as f64).round().max(0.0);
        steps as i64 * self.step_volume
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::SymbolSpec;

    /// EURUSD as typically configured: 5 digits, pip at 4, 1 lot = 100k units,
    /// min/step 0.01 lot.
    pub fn eurusd() -> SymbolSpec {
        SymbolSpec {
            symbol_id: 1,
            digits: 5,
            pip_position: 4,
            lot_size: 10_000_000,
            min_volume: 100_000,
            max_volume: 5_000_000_000,
            step_volume: 100_000,
        }
    }

    /// An index CFD: 2 digits, pip at 0, 1 lot = 1 unit, min/step 0.1 lot.
    pub fn us30() -> SymbolSpec {
        SymbolSpec {
            symbol_id: 2,
            digits: 2,
            pip_position: 0,
            lot_size: 100,
            min_volume: 10,
            max_volume: 100_000,
            step_volume: 10,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    #[test]
    fn symbol_math() {
        let s = eurusd();
        assert!((s.pip_size() - 0.0001).abs() < 1e-15);
        assert!((s.point_size() - 0.00001).abs() < 1e-15);
        assert_eq!(s.round_price(1.1234567), 1.12346);
        assert!((s.to_pips(0.0020) - 20.0).abs() < 1e-9);
        assert_eq!(s.volume_to_lots(5_000_000), 0.5);
        assert_eq!(s.floor_to_step(699_999.999_999_9), 700_000, "FP noise must not lose a step");
        assert_eq!(s.floor_to_step(150_000.0), 100_000);
        assert_eq!(s.round_to_step(150_000.0), 200_000);
        assert_eq!(s.round_to_step(149_999.0), 100_000);
    }

    #[test]
    fn relative_units() {
        assert_eq!(to_relative_units(0.002), 200);
        assert_eq!(to_relative_units(1.23), 123_000);
        assert_eq!(from_relative_units(53_423_782), 534.23782);
    }

    #[test]
    fn side_conversion() {
        assert_eq!(Side::from_proto(1), Some(Side::Buy));
        assert_eq!(Side::from_proto(2), Some(Side::Sell));
        assert_eq!(Side::from_proto(9), None);
        assert_eq!(Side::from_proto(Side::Sell.to_proto()), Some(Side::Sell));
    }

    #[test]
    fn spec_from_proto_requires_volume_fields() {
        let mut p = proto::ProtoOaSymbol {
            symbol_id: 1,
            digits: 5,
            pip_position: 4,
            lot_size: Some(10_000_000),
            min_volume: Some(100_000),
            max_volume: Some(5_000_000_000),
            step_volume: Some(100_000),
            ..Default::default()
        };
        assert_eq!(SymbolSpec::from_proto(&p), Some(eurusd()));
        p.step_volume = None;
        assert_eq!(SymbolSpec::from_proto(&p), None);
    }
}
