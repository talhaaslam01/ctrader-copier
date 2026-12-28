//! Trade history from cTrader: closed trades and their realized P/L, taken
//! from each account's deal list (the broker's own figures), joined with the
//! copier's records (which master trade a copy belongs to, slippage, latency,
//! missed copies) from `history.db`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::api::money;
use crate::copy::{PriceMove, Side, SymbolSpec};
use crate::history::{CopyRecord, SkipRecord};
use crate::proto;

/// At most this many trades are listed (the totals cover all).
pub const TRADE_LIMIT: usize = 500;

/// One closing deal: (part of) a position closed, with what it realized.
#[derive(Debug, Clone, PartialEq)]
pub struct ClosedTrade {
    pub account_id: i64,
    pub position_id: i64,
    pub symbol_id: i64,
    /// The position's side (the closing deal trades the other way).
    pub side: Side,
    /// Closed volume in cents of units.
    pub volume: i64,
    pub open_price: Option<f64>,
    pub close_price: Option<f64>,
    pub closed_ms: i64,
    pub gross: f64,
    /// Commission, swap and conversion fees (usually negative).
    pub costs: f64,
    /// Realized net P/L: gross + costs.
    pub net: f64,
    /// The master position this is a copy of, from the `cpy:` label of the
    /// position's deals (set by [`closed_trades`]).
    pub copy_of: Option<i64>,
}

impl ClosedTrade {
    /// `None` for deals that don't close anything (openings, rejected deals).
    pub fn from_deal(account_id: i64, d: &proto::ProtoOaDeal) -> Option<Self> {
        let c = d.close_position_detail.as_ref()?;
        let closing_side = Side::from_proto(d.trade_side)?;
        let side = match closing_side {
            Side::Buy => Side::Sell,
            Side::Sell => Side::Buy,
        };
        let m = |v: i64| money(v, c.money_digits);
        let costs = c.swap + c.commission + c.pnl_conversion_fee.unwrap_or(0);
        Some(Self {
            account_id,
            position_id: d.position_id,
            symbol_id: d.symbol_id,
            side,
            volume: c.closed_volume.unwrap_or(d.filled_volume),
            open_price: Some(c.entry_price).filter(|p| *p > 0.0),
            close_price: d.execution_price,
            closed_ms: d.execution_timestamp,
            gross: m(c.gross_profit),
            costs: m(costs),
            net: m(c.gross_profit + costs),
            copy_of: None,
        })
    }

    /// Distance from entry to exit, positive in profit (before costs).
    pub fn price_move(&self, spec: &SymbolSpec) -> Option<PriceMove> {
        let up = self.close_price? - self.open_price?;
        spec.price_move(match self.side {
            Side::Buy => up,
            Side::Sell => -up,
        })
    }
}

/// The closed trades in an account's deal list. A copy is recognised by the
/// `cpy:` label on any deal of its position (the opening deal carries the
/// label of the copier's order).
pub fn closed_trades(account_id: i64, deals: &[proto::ProtoOaDeal]) -> Vec<ClosedTrade> {
    let labels: HashMap<i64, i64> = deals
        .iter()
        .filter_map(|d| Some((d.position_id, crate::engine::model::parse_copy_label(d.label.as_deref()?)?)))
        .collect();
    deals
        .iter()
        .filter_map(|d| ClosedTrade::from_deal(account_id, d))
        .map(|mut t| {
            t.copy_of = labels.get(&t.position_id).copied();
            t
        })
        .collect()
}

/// What to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Period {
    /// Since midnight Prague time (the FTMO day).
    Today,
    /// The last seven days.
    Week,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeHistoryQuery {
    /// One account's login, or all copier accounts.
    pub account: Option<i64>,
    pub period: Period,
}

/// A closed trade as listed in the app.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeRow {
    pub login: i64,
    pub position_id: i64,
    pub symbol: String,
    pub side: Side,
    pub lots: f64,
    pub open_price: Option<f64>,
    pub close_price: Option<f64>,
    pub closed_ms: i64,
    /// Entry to exit in pips or points; `None` without prices or symbol spec.
    pub price_move: Option<PriceMove>,
    pub costs: f64,
    pub net_pnl: f64,
    /// For a follower trade: the master position it copied.
    pub copy_of: Option<i64>,
    /// For a master trade: how many follower copies the copier made.
    pub copies: usize,
}

/// How the copier did for one follower.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyStats {
    pub copies: usize,
    pub avg_slippage_pips: Option<f64>,
    pub max_slippage_pips: Option<f64>,
    pub latency_median_ms: Option<i64>,
    pub latency_p95_ms: Option<i64>,
    pub missed: usize,
}

/// Totals for one account.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountHistory {
    pub login: i64,
    pub trades: usize,
    pub wins: usize,
    pub losses: usize,
    pub net_pnl: f64,
    pub costs: f64,
    /// Followers only.
    pub copy: Option<CopyStats>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LatencyPoint {
    pub time_ms: i64,
    pub login: i64,
    pub symbol: String,
    pub latency_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeHistory {
    pub since_ms: i64,
    /// Master first, then followers, in the order given.
    pub accounts: Vec<AccountHistory>,
    /// Newest first, at most [`TRADE_LIMIT`].
    pub trades: Vec<TradeRow>,
    /// Missed copies (live and dry run), newest first.
    pub skips: Vec<SkipRecord>,
    /// Latency of live copies, oldest first.
    pub latency: Vec<LatencyPoint>,
}

/// One account's input to [`build`].
pub struct AccountTrades {
    pub login: i64,
    pub is_follower: bool,
    /// Closed trades with their symbol's name and spec (if known).
    pub trades: Vec<(ClosedTrade, String, Option<SymbolSpec>)>,
}

/// Joins the accounts' closed trades with the copier's records.
/// `copies` are live copies opened in the period, `skips` missed copies in it.
pub fn build(since_ms: i64, accounts: Vec<AccountTrades>, copies: &[CopyRecord], skips: Vec<SkipRecord>) -> TradeHistory {
    // Copy links: the deal labels, else the copier's own records.
    let recorded: HashMap<(i64, i64), i64> = copies.iter().map(|c| ((c.follower_login, c.follower_position_id), c.master_position_id)).collect();
    let link = |login: i64, t: &ClosedTrade| t.copy_of.or_else(|| recorded.get(&(login, t.position_id)).copied());
    let mut copied: HashMap<i64, std::collections::HashSet<(i64, i64)>> = HashMap::new();
    for c in copies {
        copied.entry(c.master_position_id).or_default().insert((c.follower_login, c.follower_position_id));
    }
    for a in accounts.iter().filter(|a| a.is_follower) {
        for (t, _, _) in &a.trades {
            if let Some(m) = link(a.login, t) {
                copied.entry(m).or_default().insert((a.login, t.position_id));
            }
        }
    }

    let mut summaries = Vec::new();
    let mut rows = Vec::new();
    for a in accounts {
        let mut s = AccountHistory { login: a.login, ..Default::default() };
        for (t, symbol, spec) in a.trades {
            s.trades += 1;
            s.net_pnl += t.net;
            s.costs += t.costs;
            if t.net > 0.0 {
                s.wins += 1;
            } else if t.net < 0.0 {
                s.losses += 1;
            }
            rows.push(TradeRow {
                login: a.login,
                position_id: t.position_id,
                symbol,
                side: t.side,
                lots: spec.as_ref().map_or(0.0, |s| s.volume_to_lots(t.volume)),
                open_price: t.open_price,
                close_price: t.close_price,
                closed_ms: t.closed_ms,
                price_move: spec.as_ref().and_then(|s| t.price_move(s)),
                costs: t.costs,
                net_pnl: t.net,
                copy_of: if a.is_follower { link(a.login, &t) } else { None },
                copies: if a.is_follower { 0 } else { copied.get(&t.position_id).map_or(0, |s| s.len()) },
            });
        }
        s.net_pnl = round2(s.net_pnl);
        s.costs = round2(s.costs);
        if a.is_follower {
            let mine: Vec<&CopyRecord> = copies.iter().filter(|c| c.follower_login == a.login).collect();
            let missed = skips.iter().filter(|k| k.follower_login == a.login && k.mode == crate::engine::Mode::Live).count();
            s.copy = Some(copy_stats(&mine, missed));
        }
        summaries.push(s);
    }
    rows.sort_by(|a, b| b.closed_ms.cmp(&a.closed_ms).then(b.position_id.cmp(&a.position_id)));
    rows.truncate(TRADE_LIMIT);

    let mut latency: Vec<LatencyPoint> = copies
        .iter()
        .filter_map(|c| Some(LatencyPoint { time_ms: c.opened_ms, login: c.follower_login, symbol: c.symbol.clone(), latency_ms: c.latency_ms? }))
        .collect();
    latency.sort_by_key(|p| p.time_ms);

    let mut skips = skips;
    skips.sort_by_key(|s| std::cmp::Reverse(s.time_ms));
    TradeHistory { since_ms, accounts: summaries, trades: rows, skips, latency }
}

fn copy_stats(copies: &[&CopyRecord], missed: usize) -> CopyStats {
    let slippage: Vec<f64> = copies.iter().filter_map(|c| c.slippage_pips).collect();
    let mut latency: Vec<i64> = copies.iter().filter_map(|c| c.latency_ms).collect();
    latency.sort_unstable();
    CopyStats {
        copies: copies.len(),
        avg_slippage_pips: (!slippage.is_empty()).then(|| slippage.iter().sum::<f64>() / slippage.len() as f64),
        max_slippage_pips: slippage.iter().copied().reduce(f64::max),
        latency_median_ms: crate::history::percentile(&latency, 50),
        latency_p95_ms: crate::history::percentile(&latency, 95),
        missed,
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copy::MoveUnit;
    use crate::engine::Mode;

    const MASTER: i64 = 5_100_001;
    const FOLLOWER: i64 = 5_100_002;

    /// A closing deal as FTMO sends it (values from a real US100.cash close).
    fn closing(position: i64, closing_side: Side, volume: i64, gross: i64, commission: i64, time: i64) -> proto::ProtoOaDeal {
        proto::ProtoOaDeal {
            position_id: position,
            symbol_id: 335,
            trade_side: closing_side.to_proto(),
            volume,
            filled_volume: volume,
            execution_price: Some(27_418.88),
            execution_timestamp: time,
            close_position_detail: Some(proto::ProtoOaClosePositionDetail {
                entry_price: 27_456.63,
                gross_profit: gross,
                commission,
                closed_volume: Some(volume),
                money_digits: Some(2),
                pnl_conversion_fee: Some(0),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn us100() -> SymbolSpec {
        SymbolSpec { symbol_id: 335, digits: 2, pip_position: 0, lot_size: 100, min_volume: 1, max_volume: 100_000, step_volume: 1 }
    }

    fn copy(position: i64, master: i64, slippage: Option<f64>, latency: Option<i64>) -> CopyRecord {
        CopyRecord {
            id: position,
            mode: Mode::Live,
            follower_login: FOLLOWER,
            follower_position_id: position,
            master_position_id: master,
            symbol: "US100.cash".into(),
            side: Side::Sell,
            lots: 25.0,
            master_price: None,
            fill_price: None,
            slippage_pips: slippage,
            latency_ms: latency,
            opened_ms: position,
            closed_lots: 25.0,
            close_price: None,
            pnl: None,
            closed_ms: None,
            note: None,
        }
    }

    #[test]
    fn closing_deals_become_closed_trades() {
        // A buy closing a sell position: +943.75 gross, 3.50 commission.
        let t = ClosedTrade::from_deal(10, &closing(900, Side::Buy, 2_500, 94_375, -350, 1_000)).unwrap();
        assert_eq!((t.side, t.volume, t.gross, t.costs, t.net), (Side::Sell, 2_500, 943.75, -3.5, 940.25));
        assert_eq!((t.open_price, t.close_price, t.closed_ms), (Some(27_456.63), Some(27_418.88), 1_000));
        let opening = proto::ProtoOaDeal { trade_side: Side::Sell.to_proto(), ..Default::default() };
        assert_eq!(ClosedTrade::from_deal(10, &opening), None);
    }

    #[test]
    fn price_moves_are_positive_in_profit() {
        // Sold at 27,456.63, bought back at 27,418.88.
        let sell = ClosedTrade::from_deal(10, &closing(900, Side::Buy, 2_500, 94_375, -350, 1_000)).unwrap();
        assert_eq!(sell.price_move(&us100()), Some(PriceMove { distance: 37.8, unit: MoveUnit::Points }));
        let eurusd = SymbolSpec { digits: 5, pip_position: 4, ..us100() };
        let buy = ClosedTrade { side: Side::Buy, open_price: Some(1.1), close_price: Some(1.09877), ..sell.clone() };
        assert_eq!(buy.price_move(&eurusd), Some(PriceMove { distance: -12.3, unit: MoveUnit::Pips }));
        assert_eq!(ClosedTrade { open_price: None, ..sell }.price_move(&us100()), None);
    }

    #[test]
    fn copies_are_recognised_by_the_label_of_their_opening_deal() {
        let open = proto::ProtoOaDeal { position_id: 900, trade_side: Side::Sell.to_proto(), label: Some("cpy:100".into()), ..Default::default() };
        let manual_open = proto::ProtoOaDeal { position_id: 950, trade_side: Side::Sell.to_proto(), ..Default::default() };
        let deals = [closing(900, Side::Buy, 2_500, 1_000, 0, 2), open, manual_open, closing(950, Side::Buy, 2_500, 1_000, 0, 3)];
        let t = closed_trades(10, &deals);
        assert_eq!(t.iter().map(|t| (t.position_id, t.copy_of)).collect::<Vec<_>>(), vec![(900, Some(100)), (950, None)]);
    }

    #[test]
    fn report_uses_the_brokers_figures_and_links_copies() {
        let t = |pos, net_cents, time| ClosedTrade::from_deal(1, &closing(pos, Side::Buy, 2_500, net_cents, 0, time)).unwrap();
        let accounts = vec![
            AccountTrades { login: MASTER, is_follower: false, trades: vec![(t(100, 1_000, 10), "US100.cash".into(), Some(us100()))] },
            AccountTrades {
                login: FOLLOWER,
                is_follower: true,
                trades: vec![
                    (t(900, 100_375, 20), "US100.cash".into(), Some(us100())),
                    // Closed while the copier was off: still counted, from cTrader.
                    (t(901, 3_938, 30), "US100.cash".into(), Some(us100())),
                    // A manual trade on the follower: counted, not a copy.
                    (t(950, -50_813, 40), "US100.cash".into(), None),
                ],
            },
        ];
        let copies = [copy(900, 100, Some(0.5), Some(180)), copy(901, 101, Some(1.5), Some(420))];
        let skip = |mode| SkipRecord { id: 1, mode, follower_login: FOLLOWER, master_position_id: 102, symbol: None, reason: "max open positions (5) reached".into(), time_ms: 5 };
        let h = build(0, accounts, &copies, vec![skip(Mode::Live), skip(Mode::DryRun)]);

        let (m, f) = (&h.accounts[0], &h.accounts[1]);
        assert_eq!((m.login, m.trades, m.net_pnl, m.copy.is_none()), (MASTER, 1, 10.0, true));
        assert_eq!((f.trades, f.wins, f.losses, f.net_pnl), (3, 2, 1, 535.0), "1003.75 + 39.38 - 508.13");
        let cs = f.copy.as_ref().unwrap();
        assert_eq!((cs.copies, cs.avg_slippage_pips, cs.max_slippage_pips, cs.missed), (2, Some(1.0), Some(1.5), 1), "dry-run skips aren't missed live copies");
        assert_eq!((cs.latency_median_ms, cs.latency_p95_ms), (Some(180), Some(420)));

        assert_eq!(h.trades.iter().map(|r| r.position_id).collect::<Vec<_>>(), vec![950, 901, 900, 100], "newest first");
        assert_eq!(h.trades[0].copy_of, None);
        assert_eq!((h.trades[0].lots, h.trades[0].price_move), (0.0, None), "symbol spec unknown");
        assert_eq!((h.trades[1].lots, h.trades[1].price_move.map(|m| m.distance)), (25.0, Some(37.8)));
        assert_eq!(h.trades[1].copy_of, Some(101));
        assert_eq!(h.trades[3].copies, 1, "master #100 was copied once (follower #900)");
        assert_eq!(h.latency.iter().map(|p| p.latency_ms).collect::<Vec<_>>(), vec![180, 420]);
        assert_eq!(h.skips.len(), 2);
    }
}
