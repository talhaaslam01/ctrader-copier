//! Trade history: every copy the copier made (or simulated), its result, and
//! the master trades it did not copy, kept in a local SQLite file
//! (`history.db` in the data directory).

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::copy::Side;
use crate::engine::{EngineEvent, EngineSnapshot, HistoryEvent, Mode};
use crate::error::Result;

/// File name in the data directory.
pub const FILE: &str = "history.db";
/// At most this many copies / missed copies are listed per query (stats cover all).
pub const LIST_LIMIT: usize = 500;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS copies (
    id INTEGER PRIMARY KEY,
    mode TEXT NOT NULL,
    follower_login INTEGER NOT NULL,
    follower_position_id INTEGER NOT NULL,
    master_position_id INTEGER NOT NULL,
    symbol TEXT NOT NULL,
    side TEXT NOT NULL,
    lots REAL NOT NULL,
    master_price REAL,
    fill_price REAL,
    slippage_pips REAL,
    latency_ms INTEGER,
    opened_ms INTEGER NOT NULL,
    closed_lots REAL NOT NULL DEFAULT 0,
    close_price REAL,
    pnl REAL,
    closed_ms INTEGER,
    note TEXT
);
CREATE INDEX IF NOT EXISTS copies_by_time ON copies (mode, opened_ms);
CREATE TABLE IF NOT EXISTS skips (
    id INTEGER PRIMARY KEY,
    mode TEXT NOT NULL,
    follower_login INTEGER NOT NULL,
    master_position_id INTEGER NOT NULL,
    symbol TEXT,
    reason TEXT NOT NULL,
    time_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS skips_by_time ON skips (mode, time_ms);
PRAGMA user_version = 1;
";

/// One follower copy and its result.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyRecord {
    pub id: i64,
    pub mode: Mode,
    pub follower_login: i64,
    pub follower_position_id: i64,
    pub master_position_id: i64,
    pub symbol: String,
    pub side: Side,
    pub lots: f64,
    pub master_price: Option<f64>,
    pub fill_price: Option<f64>,
    pub slippage_pips: Option<f64>,
    pub latency_ms: Option<i64>,
    pub opened_ms: i64,
    pub closed_lots: f64,
    pub close_price: Option<f64>,
    /// Realized net P/L so far (partial closes included); `None` if not known.
    pub pnl: Option<f64>,
    /// `None` while (part of) the copy is open.
    pub closed_ms: Option<i64>,
    /// Why the record was closed without seeing the close (copier off, dry run ended).
    pub note: Option<String>,
}

/// A master trade that was not copied to a follower.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipRecord {
    pub id: i64,
    pub mode: Mode,
    pub follower_login: i64,
    pub master_position_id: i64,
    pub symbol: Option<String>,
    pub reason: String,
    pub time_ms: i64,
}

/// Totals for one follower (or all of them: `follower_login` 0).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryStats {
    pub follower_login: i64,
    pub copies: usize,
    pub open: usize,
    pub closed: usize,
    /// Sum of the known P/L; `None` if no P/L is known.
    pub net_pnl: Option<f64>,
    pub wins: usize,
    pub losses: usize,
    pub avg_slippage_pips: Option<f64>,
    pub max_slippage_pips: Option<f64>,
    pub latency_median_ms: Option<i64>,
    pub latency_p95_ms: Option<i64>,
    pub missed: usize,
}

/// What to list.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryQuery {
    pub mode: Mode,
    pub follower: Option<i64>,
    /// Only records from this time on (Unix ms).
    pub since_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryReport {
    /// Newest first, at most [`LIST_LIMIT`].
    pub copies: Vec<CopyRecord>,
    pub skips: Vec<SkipRecord>,
    /// Per follower, by login.
    pub followers: Vec<HistoryStats>,
    pub total: HistoryStats,
}

pub struct History {
    conn: Connection,
}

fn mode_text(mode: Mode) -> &'static str {
    match mode {
        Mode::Live => "live",
        Mode::DryRun => "dryRun",
    }
}

fn mode_from(s: &str) -> Mode {
    if s == "live" { Mode::Live } else { Mode::DryRun }
}

fn side_text(side: Side) -> &'static str {
    match side {
        Side::Buy => "Buy",
        Side::Sell => "Sell",
    }
}

impl History {
    pub fn open(data_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        Self::with(Connection::open(data_dir.join(FILE))?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::with(Connection::open_in_memory()?)
    }

    fn with(conn: Connection) -> Result<Self> {
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    /// Stores what an engine event says about copies; other events are ignored.
    pub fn record_event(&self, event: &EngineEvent) -> Result<()> {
        match event {
            EngineEvent::History { record } => self.record(record),
            _ => Ok(()),
        }
    }

    pub fn record(&self, record: &HistoryEvent) -> Result<()> {
        match record {
            HistoryEvent::CopyOpened {
                mode,
                follower_login,
                follower_position_id,
                master_position_id,
                symbol,
                side,
                lots,
                master_price,
                fill_price,
                slippage_pips,
                latency_ms,
                time_ms,
            } => {
                // More volume on a copy that is still open (e.g. a partial fill).
                let open = self.open_copy(*mode, *follower_login, *follower_position_id)?;
                if let Some(id) = open {
                    self.conn.execute("UPDATE copies SET lots = lots + ?1 WHERE id = ?2", params![lots, id])?;
                } else {
                    self.conn.execute(
                        "INSERT INTO copies (mode, follower_login, follower_position_id, master_position_id, symbol, side, lots,
                                             master_price, fill_price, slippage_pips, latency_ms, opened_ms)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                        params![
                            mode_text(*mode),
                            follower_login,
                            follower_position_id,
                            master_position_id,
                            symbol,
                            side_text(*side),
                            lots,
                            master_price,
                            fill_price,
                            slippage_pips,
                            latency_ms,
                            time_ms
                        ],
                    )?;
                }
            }
            HistoryEvent::CopyClosed { mode, follower_login, follower_position_id, lots, close_price, pnl, full, time_ms, .. } => {
                if let Some(id) = self.open_copy(*mode, *follower_login, *follower_position_id)? {
                    self.conn.execute(
                        "UPDATE copies SET closed_lots = closed_lots + ?1,
                                           close_price = COALESCE(?2, close_price),
                                           pnl = CASE WHEN ?3 IS NULL THEN pnl ELSE COALESCE(pnl, 0) + ?3 END,
                                           closed_ms = CASE WHEN ?4 THEN ?5 ELSE closed_ms END
                         WHERE id = ?6",
                        params![lots, close_price, pnl, full, time_ms, id],
                    )?;
                }
            }
            HistoryEvent::CopySkipped { mode, follower_login, master_position_id, symbol, reason, time_ms } => {
                self.conn.execute(
                    "INSERT INTO skips (mode, follower_login, master_position_id, symbol, reason, time_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![mode_text(*mode), follower_login, master_position_id, symbol, reason, time_ms],
                )?;
            }
        }
        Ok(())
    }

    /// The newest still-open record of a copy (dry-run ids repeat across runs).
    fn open_copy(&self, mode: Mode, follower_login: i64, position_id: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM copies WHERE mode = ?1 AND follower_login = ?2 AND follower_position_id = ?3 AND closed_ms IS NULL
                 ORDER BY id DESC LIMIT 1",
                params![mode_text(mode), follower_login, position_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Simulated copies end with their dry run.
    pub fn end_dry_runs(&self, time_ms: i64) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE copies SET closed_ms = ?1, note = 'dry run ended' WHERE mode = 'dryRun' AND closed_ms IS NULL",
            params![time_ms],
        )?)
    }

    /// Live copies of `follower_login` still open in the history but not on the
    /// account any more closed while the copier was off (result not seen).
    pub fn close_missing(&self, follower_login: i64, open_position_ids: &[i64], time_ms: i64) -> Result<usize> {
        let mut stmt = self.conn.prepare("SELECT id, follower_position_id FROM copies WHERE mode = 'live' AND follower_login = ?1 AND closed_ms IS NULL")?;
        let open: Vec<(i64, i64)> = stmt.query_map(params![follower_login], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut closed = 0;
        for (id, _) in open.into_iter().filter(|(_, position)| !open_position_ids.contains(position)) {
            closed += self.conn.execute(
                "UPDATE copies SET closed_ms = ?1, note = 'closed while the copier was off' WHERE id = ?2",
                params![time_ms, id],
            )?;
        }
        Ok(closed)
    }

    /// At start-up: simulated copies from earlier dry runs are over, and live
    /// copies that are no longer on the follower accounts closed meanwhile.
    pub fn reconcile_at_start(&self, snapshot: &EngineSnapshot, follower_logins: &[i64], time_ms: i64) -> Result<()> {
        self.end_dry_runs(time_ms)?;
        for &login in follower_logins {
            let open: Vec<i64> = snapshot.followers.iter().filter(|p| p.login == login && !p.simulated).map(|p| p.position_id).collect();
            self.close_missing(login, &open, time_ms)?;
        }
        Ok(())
    }

    pub fn query(&self, q: &HistoryQuery) -> Result<HistoryReport> {
        let since = q.since_ms.unwrap_or(i64::MIN);
        let mut stmt = self.conn.prepare(
            "SELECT id, mode, follower_login, follower_position_id, master_position_id, symbol, side, lots, master_price, fill_price,
                    slippage_pips, latency_ms, opened_ms, closed_lots, close_price, pnl, closed_ms, note
             FROM copies WHERE mode = ?1 AND opened_ms >= ?2 AND (?3 IS NULL OR follower_login = ?3)
             ORDER BY opened_ms DESC, id DESC",
        )?;
        let copies: Vec<CopyRecord> = stmt
            .query_map(params![mode_text(q.mode), since, q.follower], |r| {
                Ok(CopyRecord {
                    id: r.get(0)?,
                    mode: mode_from(&r.get::<_, String>(1)?),
                    follower_login: r.get(2)?,
                    follower_position_id: r.get(3)?,
                    master_position_id: r.get(4)?,
                    symbol: r.get(5)?,
                    side: if r.get::<_, String>(6)? == "Sell" { Side::Sell } else { Side::Buy },
                    lots: r.get(7)?,
                    master_price: r.get(8)?,
                    fill_price: r.get(9)?,
                    slippage_pips: r.get(10)?,
                    latency_ms: r.get(11)?,
                    opened_ms: r.get(12)?,
                    closed_lots: r.get(13)?,
                    close_price: r.get(14)?,
                    pnl: r.get(15)?,
                    closed_ms: r.get(16)?,
                    note: r.get(17)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;

        let mut stmt = self.conn.prepare(
            "SELECT id, mode, follower_login, master_position_id, symbol, reason, time_ms
             FROM skips WHERE mode = ?1 AND time_ms >= ?2 AND (?3 IS NULL OR follower_login = ?3)
             ORDER BY time_ms DESC, id DESC",
        )?;
        let skips: Vec<SkipRecord> = stmt
            .query_map(params![mode_text(q.mode), since, q.follower], |r| {
                Ok(SkipRecord {
                    id: r.get(0)?,
                    mode: mode_from(&r.get::<_, String>(1)?),
                    follower_login: r.get(2)?,
                    master_position_id: r.get(3)?,
                    symbol: r.get(4)?,
                    reason: r.get(5)?,
                    time_ms: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;

        let mut logins: Vec<i64> = copies.iter().map(|c| c.follower_login).chain(skips.iter().map(|s| s.follower_login)).collect();
        logins.sort_unstable();
        logins.dedup();
        let followers = logins.iter().map(|&l| stats(l, copies.iter().filter(|c| c.follower_login == l), skips.iter().filter(|s| s.follower_login == l).count())).collect();
        let total = stats(0, copies.iter(), skips.len());
        Ok(HistoryReport {
            copies: copies.into_iter().take(LIST_LIMIT).collect(),
            skips: skips.into_iter().take(LIST_LIMIT).collect(),
            followers,
            total,
        })
    }
}

fn stats<'a>(follower_login: i64, copies: impl Iterator<Item = &'a CopyRecord>, missed: usize) -> HistoryStats {
    let mut s = HistoryStats { follower_login, missed, ..Default::default() };
    let mut slippage = Vec::new();
    let mut latency = Vec::new();
    for c in copies {
        s.copies += 1;
        if c.closed_ms.is_some() {
            s.closed += 1;
        } else {
            s.open += 1;
        }
        if let Some(p) = c.pnl {
            s.net_pnl = Some(s.net_pnl.unwrap_or(0.0) + p);
            if c.closed_ms.is_some() {
                if p > 0.0 {
                    s.wins += 1;
                } else if p < 0.0 {
                    s.losses += 1;
                }
            }
        }
        slippage.extend(c.slippage_pips);
        latency.extend(c.latency_ms);
    }
    if !slippage.is_empty() {
        s.avg_slippage_pips = Some(slippage.iter().sum::<f64>() / slippage.len() as f64);
        s.max_slippage_pips = slippage.iter().copied().reduce(f64::max);
    }
    latency.sort_unstable();
    s.latency_median_ms = percentile(&latency, 50);
    s.latency_p95_ms = percentile(&latency, 95);
    s
}

/// Nearest-rank percentile of sorted values.
pub(crate) fn percentile(sorted: &[i64], p: usize) -> Option<i64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = (p * sorted.len()).div_ceil(100).max(1);
    sorted.get(rank - 1).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    const F1: i64 = 5_100_002;
    const F2: i64 = 5_100_003;

    fn opened(mode: Mode, login: i64, position: i64, master: i64, slippage: Option<f64>, latency: Option<i64>, time_ms: i64) -> HistoryEvent {
        HistoryEvent::CopyOpened {
            mode,
            follower_login: login,
            follower_position_id: position,
            master_position_id: master,
            symbol: "EURUSD".into(),
            side: Side::Buy,
            lots: 1.0,
            master_price: Some(1.1),
            fill_price: Some(1.1001),
            slippage_pips: slippage,
            latency_ms: latency,
            time_ms,
        }
    }

    fn closed(mode: Mode, login: i64, position: i64, lots: f64, pnl: Option<f64>, full: bool, time_ms: i64) -> HistoryEvent {
        HistoryEvent::CopyClosed {
            mode,
            follower_login: login,
            follower_position_id: position,
            master_position_id: 0,
            lots,
            close_price: Some(1.102),
            pnl,
            full,
            time_ms,
        }
    }

    fn live(follower: Option<i64>) -> HistoryQuery {
        HistoryQuery { mode: Mode::Live, follower, since_ms: None }
    }

    #[test]
    fn records_copies_partial_closes_and_results() {
        let h = History::in_memory().unwrap();
        h.record(&opened(Mode::Live, F1, 900, 100, Some(1.0), Some(180), 1_000)).unwrap();
        h.record(&closed(Mode::Live, F1, 900, 0.5, Some(10.0), false, 2_000)).unwrap();
        let r = h.query(&live(None)).unwrap();
        assert_eq!((r.copies[0].closed_lots, r.copies[0].pnl, r.copies[0].closed_ms), (0.5, Some(10.0), None), "partly closed, still open");

        h.record(&closed(Mode::Live, F1, 900, 0.5, Some(5.5), true, 3_000)).unwrap();
        let c = &h.query(&live(None)).unwrap().copies[0];
        assert_eq!((c.closed_lots, c.pnl, c.closed_ms, c.close_price), (1.0, Some(15.5), Some(3_000), Some(1.102)));
        assert_eq!((c.symbol.as_str(), c.side, c.slippage_pips, c.latency_ms), ("EURUSD", Side::Buy, Some(1.0), Some(180)));

        // A close for an unknown copy changes nothing.
        h.record(&closed(Mode::Live, F1, 999, 1.0, Some(1.0), true, 4_000)).unwrap();
        assert_eq!(h.query(&live(None)).unwrap().copies.len(), 1);
    }

    #[test]
    fn stats_per_follower_and_in_total() {
        let h = History::in_memory().unwrap();
        for (i, (login, slip, lat, pnl)) in [(F1, 0.5, 100, 20.0), (F1, 1.5, 300, -5.0), (F2, -0.5, 200, 7.0)].into_iter().enumerate() {
            let pos = 900 + i as i64;
            h.record(&opened(Mode::Live, login, pos, 100 + i as i64, Some(slip), Some(lat), 1_000 + i as i64)).unwrap();
            h.record(&closed(Mode::Live, login, pos, 1.0, Some(pnl), true, 5_000)).unwrap();
        }
        h.record(&opened(Mode::Live, F1, 950, 150, None, None, 6_000)).unwrap(); // still open
        h.record(&HistoryEvent::CopySkipped { mode: Mode::Live, follower_login: F2, master_position_id: 160, symbol: None, reason: "max open positions (5) reached".into(), time_ms: 6_500 })
            .unwrap();

        let r = h.query(&live(None)).unwrap();
        let f1 = &r.followers[0];
        assert_eq!((f1.follower_login, f1.copies, f1.open, f1.closed, f1.wins, f1.losses, f1.missed), (F1, 3, 1, 2, 1, 1, 0));
        assert_eq!((f1.net_pnl, f1.avg_slippage_pips, f1.max_slippage_pips), (Some(15.0), Some(1.0), Some(1.5)));
        assert_eq!((f1.latency_median_ms, f1.latency_p95_ms), (Some(100), Some(300)));
        assert_eq!((r.followers[1].follower_login, r.followers[1].missed), (F2, 1));
        assert_eq!((r.total.copies, r.total.net_pnl, r.total.missed, r.total.latency_median_ms), (4, Some(22.0), 1, Some(200)));
        assert_eq!(r.copies[0].follower_position_id, 950, "newest first");
        assert_eq!(r.skips[0].reason, "max open positions (5) reached");

        let only_f2 = h.query(&live(Some(F2))).unwrap();
        assert_eq!((only_f2.copies.len(), only_f2.skips.len(), only_f2.total.net_pnl), (1, 1, Some(7.0)));
        let recent = h.query(&HistoryQuery { mode: Mode::Live, follower: None, since_ms: Some(5_500) }).unwrap();
        assert_eq!((recent.copies.len(), recent.skips.len()), (1, 1));
    }

    #[test]
    fn modes_are_kept_apart_and_dry_runs_end() {
        let h = History::in_memory().unwrap();
        h.record(&opened(Mode::DryRun, F1, -1, 100, None, None, 1_000)).unwrap();
        h.record(&opened(Mode::Live, F1, 900, 100, Some(0.2), Some(150), 1_000)).unwrap();
        assert_eq!(h.query(&live(None)).unwrap().copies.len(), 1);
        assert_eq!(h.end_dry_runs(2_000).unwrap(), 1);

        // The next dry run reuses simulated id -1: its close must not touch the old record.
        h.record(&opened(Mode::DryRun, F1, -1, 101, None, None, 3_000)).unwrap();
        h.record(&closed(Mode::DryRun, F1, -1, 1.0, None, true, 4_000)).unwrap();
        let dry = h.query(&HistoryQuery { mode: Mode::DryRun, follower: None, since_ms: None }).unwrap();
        assert_eq!(dry.copies[0].closed_ms, Some(4_000));
        assert_eq!((dry.copies[1].closed_ms, dry.copies[1].note.as_deref()), (Some(2_000), Some("dry run ended")));
    }

    #[test]
    fn copies_closed_while_off_are_marked() {
        let h = History::in_memory().unwrap();
        h.record(&opened(Mode::Live, F1, 900, 100, None, None, 1_000)).unwrap();
        h.record(&opened(Mode::Live, F1, 901, 101, None, None, 1_000)).unwrap();
        assert_eq!(h.close_missing(F1, &[901], 5_000).unwrap(), 1);
        let r = h.query(&live(None)).unwrap();
        let gone = r.copies.iter().find(|c| c.follower_position_id == 900).unwrap();
        assert_eq!((gone.closed_ms, gone.note.as_deref(), gone.pnl), (Some(5_000), Some("closed while the copier was off"), None));
        assert!(r.copies.iter().find(|c| c.follower_position_id == 901).unwrap().closed_ms.is_none());
    }

    #[test]
    fn persists_in_the_data_directory() {
        let dir = tempfile::tempdir().unwrap();
        History::open(dir.path()).unwrap().record(&opened(Mode::Live, F1, 900, 100, None, None, 1_000)).unwrap();
        assert_eq!(History::open(dir.path()).unwrap().query(&live(None)).unwrap().copies.len(), 1);
    }

    #[test]
    fn percentiles() {
        assert_eq!(percentile(&[], 50), None);
        assert_eq!(percentile(&[7], 95), Some(7));
        assert_eq!(percentile(&(1..=100).collect::<Vec<_>>(), 95), Some(95));
        assert_eq!(percentile(&[10, 20, 30, 40], 50), Some(20));
    }
}
