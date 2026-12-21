//! FTMO-style loss limits for follower accounts.
//!
//! - Daily loss: equity must stay above the day's starting balance minus
//!   `daily_pct` % of the account size; the day starts at midnight
//!   Europe/Prague (CET/CEST).
//! - Max loss: equity must stay above the account size minus `max_pct` %.
//!
//! A guard trips (no new copies) once equity is within `buffer_pct` % of the
//! account size of either floor.

use serde::Serialize;

/// Balances needed to evaluate the limits (deposit currency).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiskInputs {
    pub balance: f64,
    pub equity: f64,
    pub day_start_balance: f64,
    pub account_size: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiskLimits {
    pub daily_pct: Option<f64>,
    pub max_pct: Option<f64>,
    pub buffer_pct: f64,
}

/// Evaluated state, also shown as risk meters in the UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskStatus {
    pub balance: f64,
    pub equity: f64,
    pub day_start_balance: f64,
    pub account_size: f64,
    /// Where `account_size` came from.
    pub account_size_source: AccountSizeSource,
    /// Equity level at which the daily limit is breached.
    pub daily_floor: Option<f64>,
    pub max_floor: Option<f64>,
    /// Share of the daily / max loss allowance used, in percent (0 = none, 100 = breached).
    pub daily_used_pct: Option<f64>,
    pub max_used_pct: Option<f64>,
    /// Why new copies are blocked, if they are.
    pub blocked: Option<String>,
}

/// Where the account size the limits are based on came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountSizeSource {
    /// `account_size` in the follower's settings.
    Settings,
    /// The account's initial balance, from its first deposit (FTMO: the account size).
    #[default]
    InitialDeposit,
    /// cTrader didn't report the first deposit: the balance when the copier started.
    StartingBalance,
}

pub fn evaluate(i: RiskInputs, l: RiskLimits) -> RiskStatus {
    let size = i.account_size.max(f64::EPSILON);
    let buffer = l.buffer_pct / 100.0 * size;
    let used = |loss: f64, allowance: f64| (loss.max(0.0) / allowance * 100.0).clamp(0.0, 999.0);

    let daily_allowance = l.daily_pct.map(|p| p / 100.0 * size);
    let daily_floor = daily_allowance.map(|a| i.day_start_balance - a);
    let max_allowance = l.max_pct.map(|p| p / 100.0 * size);
    let max_floor = max_allowance.map(|a| size - a);

    let mut blocked = None;
    if let (Some(floor), Some(pct)) = (max_floor, l.max_pct)
        && i.equity <= floor + buffer
    {
        blocked = Some(format!(
            "max loss guard: equity {:.2} is within {}% of the {pct}% max loss limit (floor {:.2})",
            i.equity, l.buffer_pct, floor
        ));
    }
    if blocked.is_none()
        && let (Some(floor), Some(pct)) = (daily_floor, l.daily_pct)
        && i.equity <= floor + buffer
    {
        blocked = Some(format!(
            "daily loss guard: equity {:.2} is within {}% of the {pct}% daily loss limit (floor {:.2})",
            i.equity, l.buffer_pct, floor
        ));
    }
    RiskStatus {
        balance: i.balance,
        equity: i.equity,
        day_start_balance: i.day_start_balance,
        account_size: i.account_size,
        account_size_source: Default::default(),
        daily_floor,
        max_floor,
        daily_used_pct: daily_allowance.map(|a| used(i.day_start_balance - i.equity, a)),
        max_used_pct: max_allowance.map(|a| used(size - i.equity, a)),
        blocked,
    }
}

// ---- Europe/Prague day boundary (EU daylight saving rules) ----------------

const DAY_MS: i64 = 86_400_000;
const HOUR_MS: i64 = 3_600_000;

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn year_of(days: i64) -> i64 {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    yoe + era * 400 + if m <= 2 { 1 } else { 0 }
}

/// Day number of the last Sunday of a month (1970-01-01 was a Thursday).
fn last_sunday(y: i64, m: i64) -> i64 {
    let last = days_from_civil(if m == 12 { y + 1 } else { y }, if m == 12 { 1 } else { m + 1 }, 1) - 1;
    let weekday = (last + 4).rem_euclid(7); // 0 = Sunday
    last - weekday
}

/// UTC offset of Europe/Prague in hours: +2 in summer time (last Sunday of
/// March 01:00 UTC until last Sunday of October 01:00 UTC), else +1.
pub fn prague_offset_hours(utc_ms: i64) -> i64 {
    let y = year_of(utc_ms.div_euclid(DAY_MS));
    let start = last_sunday(y, 3) * DAY_MS + HOUR_MS;
    let end = last_sunday(y, 10) * DAY_MS + HOUR_MS;
    if utc_ms >= start && utc_ms < end { 2 } else { 1 }
}

/// UTC time (ms) of the most recent midnight in Europe/Prague.
pub fn prague_day_start_ms(now_ms: i64) -> i64 {
    let local_midnight = (now_ms + prague_offset_hours(now_ms) * HOUR_MS).div_euclid(DAY_MS) * DAY_MS;
    let guess = local_midnight - prague_offset_hours(now_ms) * HOUR_MS;
    // DST switches happen at 01:00 UTC, after midnight: use the offset in force at midnight.
    local_midnight - prague_offset_hours(guess) * HOUR_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(y: i64, m: i64, d: i64, h: i64) -> i64 {
        days_from_civil(y, m, d) * DAY_MS + h * HOUR_MS
    }

    const FTMO: RiskLimits = RiskLimits { daily_pct: Some(5.0), max_pct: Some(10.0), buffer_pct: 1.0 };

    fn inputs(equity: f64, day_start: f64) -> RiskInputs {
        RiskInputs { balance: day_start, equity, day_start_balance: day_start, account_size: 100_000.0 }
    }

    #[test]
    fn healthy_account_is_not_blocked() {
        let s = evaluate(inputs(99_000.0, 100_000.0), FTMO);
        assert_eq!(s.daily_floor, Some(95_000.0));
        assert_eq!(s.max_floor, Some(90_000.0));
        assert!((s.daily_used_pct.unwrap() - 20.0).abs() < 1e-9, "lost 1k of a 5k daily allowance");
        assert!((s.max_used_pct.unwrap() - 10.0).abs() < 1e-9);
        assert_eq!(s.blocked, None);
    }

    #[test]
    fn daily_guard_trips_within_the_buffer() {
        // Floor 95k + 1% buffer (1k) = 96k.
        assert_eq!(evaluate(inputs(96_100.0, 100_000.0), FTMO).blocked, None);
        let s = evaluate(inputs(96_000.0, 100_000.0), FTMO);
        assert!(s.blocked.as_deref().unwrap().starts_with("daily loss guard"), "{s:?}");
    }

    #[test]
    fn daily_floor_follows_the_day_start_balance() {
        // Up 3k yesterday: today's floor is 103k - 5k = 98k.
        let ok = evaluate(RiskInputs { balance: 103_000.0, equity: 99_500.0, day_start_balance: 103_000.0, account_size: 100_000.0 }, FTMO);
        assert_eq!(ok.blocked, None, "99.5k is above the 98k floor + 1k buffer");
        let s = evaluate(RiskInputs { balance: 103_000.0, equity: 98_900.0, day_start_balance: 103_000.0, account_size: 100_000.0 }, FTMO);
        assert_eq!(s.daily_floor, Some(98_000.0));
        assert!(s.blocked.as_deref().unwrap().starts_with("daily loss guard"));
    }

    #[test]
    fn max_guard_takes_priority() {
        let s = evaluate(inputs(90_800.0, 91_000.0), FTMO);
        assert!(s.blocked.as_deref().unwrap().starts_with("max loss guard"), "{s:?}");
    }

    #[test]
    fn limits_can_be_disabled() {
        let none = RiskLimits { daily_pct: None, max_pct: None, buffer_pct: 1.0 };
        let s = evaluate(inputs(50_000.0, 100_000.0), none);
        assert_eq!((s.blocked, s.daily_floor, s.max_used_pct), (None, None, None));
    }

    #[test]
    fn prague_offset_follows_eu_summer_time() {
        assert_eq!(prague_offset_hours(utc(2026, 12, 20, 12)), 1);
        assert_eq!(prague_offset_hours(utc(2026, 7, 15, 12)), 2);
        // 2026: summer time from 29 March 01:00 UTC to 25 October 01:00 UTC.
        assert_eq!(prague_offset_hours(utc(2026, 3, 29, 0)), 1);
        assert_eq!(prague_offset_hours(utc(2026, 3, 29, 1)), 2);
        assert_eq!(prague_offset_hours(utc(2026, 10, 25, 0)), 2);
        assert_eq!(prague_offset_hours(utc(2026, 10, 25, 1)), 1);
    }

    #[test]
    fn prague_day_start() {
        // Winter: midnight CET = 23:00 UTC the day before.
        assert_eq!(prague_day_start_ms(utc(2026, 12, 20, 12)), utc(2026, 12, 19, 23));
        // Summer: midnight CEST = 22:00 UTC the day before.
        assert_eq!(prague_day_start_ms(utc(2026, 7, 15, 12)), utc(2026, 7, 14, 22));
        // Just after Prague midnight in winter (23:30 UTC) is already the new day.
        assert_eq!(prague_day_start_ms(utc(2026, 12, 19, 23) + 30 * 60_000), utc(2026, 12, 19, 23));
        // DST switch day: the day started under CET.
        assert_eq!(prague_day_start_ms(utc(2026, 3, 29, 10)), utc(2026, 3, 28, 23));
        assert_eq!(prague_day_start_ms(utc(2026, 10, 25, 10)), utc(2026, 10, 24, 22));
    }
}
