//! Copier settings stored as TOML (`copier.toml` in the data directory).
//!
//! Dry-run vs live is deliberately *not* a setting: the engine runs in dry-run
//! unless the caller explicitly asks for live mode (CLI `--live`), so editing a
//! file can never arm the copier by accident.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::api::AccountInfo;
use crate::copy::SlTpMode;
use crate::copy::volume::VolumeRules;
use crate::error::{Error, Result};

pub const SETTINGS_FILE: &str = "copier.toml";
/// Longest allowed account name.
pub const MAX_NAME_LEN: usize = 60;

/// All copy sets plus account names. Each account belongs to at most one set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopierSettings {
    #[serde(default)]
    pub sets: Vec<CopySet>,
    /// Optional display names, keyed by account login (as text).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
}

/// One master and the followers that copy it. A set is identified by its
/// master's login (unique, as an account is in one set only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopySet {
    /// Optional label, e.g. "FTMO challenges".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Login number of the master account.
    pub master: i64,
    #[serde(default)]
    pub followers: Vec<FollowerSettings>,
}

/// The file format before sets (one master), still read.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SingleSetFile {
    master: i64,
    #[serde(default)]
    followers: Vec<FollowerSettings>,
    #[serde(default)]
    names: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowerSettings {
    /// Login number of the follower account.
    pub login: i64,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Follower lots = master lots × multiplier.
    #[serde(default = "default_multiplier")]
    pub multiplier: f64,
    /// `absolute`: same SL/TP prices as the master. `relative`: same distance
    /// from the follower's own fill. Defaults to `relative`.
    #[serde(default = "default_mode")]
    pub sl_tp_mode: SlTpMode,
    /// Market copies only fill within this many pips of the master's fill
    /// price; otherwise they are skipped. Omit to always fill.
    #[serde(default = "default_slippage", deserialize_with = "number_or_off")]
    pub max_slippage_pips: Option<f64>,
    /// A master trade opened while the copier was offline is copied only if
    /// the price is still within this many pips of the master's entry.
    /// Omit to always copy missed trades.
    #[serde(default = "default_missed", deserialize_with = "number_or_off")]
    pub missed_trade_max_pips: Option<f64>,
    /// Per-trade cap in lots.
    #[serde(default)]
    pub max_lots: Option<f64>,
    /// Account size for the loss limits (FTMO's initial balance). Omit to use
    /// the account's first deposit as reported by cTrader.
    #[serde(default)]
    pub account_size: Option<f64>,
    /// Daily loss limit, % of account size below the day's starting balance
    /// (day starts at midnight Europe/Prague). Omit to disable.
    #[serde(default = "default_daily_loss", deserialize_with = "number_or_off")]
    pub daily_loss_limit_pct: Option<f64>,
    /// Max loss limit, % of account size below the account size. Omit to disable.
    #[serde(default = "default_max_loss", deserialize_with = "number_or_off")]
    pub max_loss_limit_pct: Option<f64>,
    /// Stop copying new trades this many % (of account size) before a limit.
    #[serde(default = "default_buffer")]
    pub loss_guard_buffer_pct: f64,
    /// Maximum open copies on this account. Omit for no cap.
    #[serde(default)]
    pub max_open_positions: Option<u32>,
    /// Only copy these symbols (by name). Omit to copy everything.
    #[serde(default)]
    pub symbols: Option<Vec<String>>,
}

/// A number, or `"off"` (TOML) / `null` (JSON from the app) to disable the setting.
/// TOML has no null, so a missing key means "use the default".
fn number_or_off<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<f64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Value {
        Number(f64),
        Text(String),
    }
    match Option::<Value>::deserialize(d)? {
        None => Ok(None),
        Some(Value::Number(n)) => Ok(Some(n)),
        Some(Value::Text(t)) if t.eq_ignore_ascii_case("off") => Ok(None),
        Some(Value::Text(t)) => Err(serde::de::Error::custom(format!("expected a number or \"off\", got {t:?}"))),
    }
}

fn default_true() -> bool {
    true
}
fn default_multiplier() -> f64 {
    1.0
}
fn default_mode() -> SlTpMode {
    SlTpMode::Relative
}
fn default_slippage() -> Option<f64> {
    Some(3.0)
}
fn default_missed() -> Option<f64> {
    Some(3.0)
}
fn default_daily_loss() -> Option<f64> {
    Some(5.0)
}
fn default_max_loss() -> Option<f64> {
    Some(10.0)
}
fn default_buffer() -> f64 {
    1.0
}

impl FollowerSettings {
    pub fn new(login: i64) -> Self {
        Self {
            login,
            enabled: true,
            multiplier: default_multiplier(),
            sl_tp_mode: default_mode(),
            max_slippage_pips: default_slippage(),
            missed_trade_max_pips: default_missed(),
            max_lots: None,
            account_size: None,
            daily_loss_limit_pct: default_daily_loss(),
            max_loss_limit_pct: default_max_loss(),
            loss_guard_buffer_pct: default_buffer(),
            max_open_positions: None,
            symbols: None,
        }
    }

    pub fn risk_limits(&self) -> super::risk::RiskLimits {
        super::risk::RiskLimits { daily_pct: self.daily_loss_limit_pct, max_pct: self.max_loss_limit_pct, buffer_pct: self.loss_guard_buffer_pct }
    }

    pub fn volume_rules(&self) -> VolumeRules {
        VolumeRules { multiplier: self.multiplier, max_lots: self.max_lots }
    }

    /// True if the symbol passes the follower's allow-list.
    pub fn copies_symbol(&self, name: Option<&str>) -> bool {
        match (&self.symbols, name) {
            (None, _) => true,
            (Some(list), Some(name)) => list.iter().any(|s| s.eq_ignore_ascii_case(name)),
            (Some(_), None) => false,
        }
    }
}

/// Settings matched to the accounts the token can access.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedAccounts {
    pub master: AccountInfo,
    /// Enabled followers only.
    pub followers: Vec<(AccountInfo, FollowerSettings)>,
}

impl ResolvedAccounts {
    /// Master first, then followers.
    pub fn all(&self) -> Vec<AccountInfo> {
        std::iter::once(self.master.clone()).chain(self.followers.iter().map(|(a, _)| a.clone())).collect()
    }
}

impl CopySet {
    pub fn new(master: i64, followers: Vec<FollowerSettings>) -> Self {
        Self { name: None, master, followers }
    }

    /// Matches logins in the set to accessible accounts.
    pub fn resolve(&self, accounts: &[AccountInfo]) -> Result<ResolvedAccounts> {
        let find = |login: i64| {
            accounts.iter().find(|a| a.trader_login == Some(login)).cloned().ok_or_else(|| {
                Error::Config(format!("account {login} is not accessible with the current sign-in (sign in again and grant access to it)"))
            })
        };
        let master = find(self.master)?;
        let followers = self
            .followers
            .iter()
            .filter(|f| f.enabled)
            .map(|f| Ok((find(f.login)?, f.clone())))
            .collect::<Result<Vec<_>>>()?;
        if followers.is_empty() {
            return Err(Error::Config(format!("the set of master {} has no enabled followers", self.master)));
        }
        Ok(ResolvedAccounts { master, followers })
    }

    /// Master first, then followers.
    pub fn logins(&self) -> impl Iterator<Item = i64> + '_ {
        std::iter::once(self.master).chain(self.followers.iter().map(|f| f.login))
    }
}

impl CopierSettings {
    /// Settings with a single set (no names).
    pub fn single(master: i64, followers: Vec<FollowerSettings>) -> Self {
        Self { sets: vec![CopySet::new(master, followers)], names: BTreeMap::new() }
    }

    /// The set whose master is `master`.
    pub fn set(&self, master: i64) -> Option<&CopySet> {
        self.sets.iter().find(|s| s.master == master)
    }

    /// The set an account belongs to (as master or follower).
    pub fn set_of(&self, login: i64) -> Option<&CopySet> {
        self.sets.iter().find(|s| s.logins().any(|l| l == login))
    }

    /// A follower's settings, in whichever set it is.
    pub fn follower(&self, login: i64) -> Option<&FollowerSettings> {
        self.sets.iter().flat_map(|s| &s.followers).find(|f| f.login == login)
    }

    pub fn is_master(&self, login: i64) -> bool {
        self.sets.iter().any(|s| s.master == login)
    }

    /// Writes the settings file (with explanatory comments).
    pub fn save(&self, data_dir: &Path) -> Result<()> {
        self.validate()?;
        std::fs::create_dir_all(data_dir)?;
        std::fs::write(Self::path(data_dir), self.to_commented_toml())?;
        Ok(())
    }

    /// Loads the settings file if it exists.
    pub fn load_optional(data_dir: &Path) -> Result<Option<Self>> {
        if Self::path(data_dir).exists() { Self::load(data_dir).map(Some) } else { Ok(None) }
    }

    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join(SETTINGS_FILE)
    }

    /// Reads `[[sets]]`, or the older single-master format as one set.
    pub fn from_toml(text: &str) -> Result<Self> {
        let err = |e: toml::de::Error| Error::Config(format!("{SETTINGS_FILE}: {e}"));
        let table: toml::Table = toml::from_str(text).map_err(err)?;
        let settings = if table.contains_key("master") || table.contains_key("followers") {
            let old: SingleSetFile = toml::from_str(text).map_err(err)?;
            Self { sets: vec![CopySet::new(old.master, old.followers)], names: old.names }
        } else {
            toml::from_str(text).map_err(err)?
        };
        settings.validate()?;
        Ok(settings)
    }

    pub fn load(data_dir: &Path) -> Result<Self> {
        let path = Self::path(data_dir);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| Error::Config(format!("cannot read {}: {e} (run `copier init`)", path.display())))?;
        Self::from_toml(&text)
    }

    /// The display name given to an account, if any.
    pub fn name(&self, login: i64) -> Option<&str> {
        self.names.get(&login.to_string()).map(String::as_str).filter(|n| !n.is_empty())
    }

    pub fn validate(&self) -> Result<()> {
        let bad = |msg: String| Err(Error::Config(format!("{SETTINGS_FILE}: {msg}")));
        for (login, name) in &self.names {
            if login.parse::<i64>().is_err() {
                return bad(format!("names: \"{login}\" is not an account login"));
            }
            if name.chars().count() > MAX_NAME_LEN {
                return bad(format!("names: the name for {login} is longer than {MAX_NAME_LEN} characters"));
            }
        }
        // Every account is in one set only, as master or follower.
        let mut used = std::collections::HashMap::new();
        for set in &self.sets {
            if set.name.as_ref().is_some_and(|n| n.chars().count() > MAX_NAME_LEN) {
                return bad(format!("set of master {}: the name is longer than {MAX_NAME_LEN} characters", set.master));
            }
            for (login, role) in set.logins().zip(std::iter::once("master").chain(std::iter::repeat("follower"))) {
                if let Some(other) = used.insert(login, (set.master, role)) {
                    return bad(match (other, role) {
                        ((m, _), _) if m == set.master && login == set.master => format!("follower {login} is also the master"),
                        ((m, _), _) if m == set.master => format!("follower {login} is listed twice"),
                        ((m, r), _) => format!("account {login} is already the {r} of the set of master {m}; an account can only be in one set"),
                    });
                }
            }
        }
        for f in self.sets.iter().flat_map(|s| &s.followers) {
            if !(f.multiplier.is_finite() && f.multiplier > 0.0) {
                return bad(format!("follower {}: multiplier must be > 0", f.login));
            }
            if f.max_slippage_pips.is_some_and(|p| !(p.is_finite() && p >= 0.0)) {
                return bad(format!("follower {}: max_slippage_pips must be >= 0", f.login));
            }
            if f.missed_trade_max_pips.is_some_and(|p| !(p.is_finite() && p >= 0.0)) {
                return bad(format!("follower {}: missed_trade_max_pips must be >= 0", f.login));
            }
            for (name, pct) in [("daily_loss_limit_pct", f.daily_loss_limit_pct), ("max_loss_limit_pct", f.max_loss_limit_pct)] {
                if pct.is_some_and(|p| !(p.is_finite() && p > 0.0 && p <= 100.0)) {
                    return bad(format!("follower {}: {name} must be between 0 and 100", f.login));
                }
            }
            if !(f.loss_guard_buffer_pct.is_finite() && f.loss_guard_buffer_pct >= 0.0) {
                return bad(format!("follower {}: loss_guard_buffer_pct must be >= 0", f.login));
            }
            if f.account_size.is_some_and(|a| !(a.is_finite() && a > 0.0)) {
                return bad(format!("follower {}: account_size must be > 0", f.login));
            }
            if f.max_open_positions == Some(0) {
                return bad(format!("follower {}: max_open_positions must be at least 1", f.login));
            }
            if f.max_lots.is_some_and(|l| !(l.is_finite() && l > 0.0)) {
                return bad(format!("follower {}: max_lots must be > 0", f.login));
            }
        }
        Ok(())
    }

    /// Human-friendly TOML with comments, used by `copier init` and the app.
    pub fn to_commented_toml(&self) -> String {
        let mut out = String::from(
            "# cTrader copier settings.\n\
             # The copier always starts in DRY-RUN (logs what it would do, sends nothing).\n\
             # Live copying is started explicitly, per set, from the app or `copier run --live`.\n",
        );
        // `[names]` comes before the `[[sets]]` array of tables.
        let names: Vec<_> = self.names.iter().filter(|(_, n)| !n.trim().is_empty()).collect();
        if !names.is_empty() {
            out.push_str("\n# Display names for accounts (login = \"name\").\n[names]\n");
            for (login, name) in names {
                out.push_str(&format!("{login} = {}\n", toml::Value::String(name.trim().to_owned())));
            }
        }
        for set in &self.sets {
            out.push_str("\n# A copy set: the master's trades are copied to its followers.\n[[sets]]\n");
            if let Some(name) = set.name.as_ref().map(|n| n.trim()).filter(|n| !n.is_empty()) {
                out.push_str(&format!("name = {}\n", toml::Value::String(name.to_owned())));
            }
            out.push_str(&format!("# Login number of the account whose trades are copied.\nmaster = {}\n", set.master));
            Self::push_followers(&mut out, &set.followers);
        }
        out
    }

    fn push_followers(out: &mut String, followers: &[FollowerSettings]) {
        for f in followers {
            out.push_str(&format!(
                "\n[[sets.followers]]\nlogin = {}\nenabled = {}\n# follower lots = master lots × multiplier\nmultiplier = {}\n\
                 # \"absolute\" = same SL/TP prices as master, \"relative\" = same distance from own fill\n\
                 sl_tp_mode = \"{}\"\n# skip a copy if it would fill further than this from the master's price\n",
                f.login,
                f.enabled,
                fmt_f64(f.multiplier),
                match f.sl_tp_mode {
                    SlTpMode::Absolute => "absolute",
                    SlTpMode::Relative => "relative",
                },
            ));
            out.push_str(&format!("max_slippage_pips = {}\n", number_or_off_text(f.max_slippage_pips)));
            out.push_str("# copy a trade the master opened while the copier was offline only within this many pips\n");
            out.push_str(&format!("missed_trade_max_pips = {}\n", number_or_off_text(f.missed_trade_max_pips)));
            match f.max_lots {
                Some(l) => out.push_str(&format!("max_lots = {}\n", fmt_f64(l))),
                None => out.push_str("# per-trade cap in lots\n# max_lots = 5.0\n"),
            }
            out.push_str("# FTMO loss limits (% of account size); the day resets at midnight Prague time, as FTMO counts it\n");
            match f.account_size {
                Some(a) => out.push_str(&format!("account_size = {}\n", fmt_f64(a))),
                None => out.push_str("# account_size = 100000.0   # default: the account's first deposit (its initial balance)\n"),
            }
            out.push_str(&format!("daily_loss_limit_pct = {}\n", number_or_off_text(f.daily_loss_limit_pct)));
            out.push_str(&format!("max_loss_limit_pct = {}\n", number_or_off_text(f.max_loss_limit_pct)));
            out.push_str(&format!("# stop copying new trades this close to a limit\nloss_guard_buffer_pct = {}\n", fmt_f64(f.loss_guard_buffer_pct)));
            match f.max_open_positions {
                Some(n) => out.push_str(&format!("max_open_positions = {n}\n")),
                None => out.push_str("# max_open_positions = 5\n"),
            }
            match &f.symbols {
                Some(list) => out.push_str(&format!("symbols = {list:?}\n")),
                None => out.push_str("# only copy these symbols\n# symbols = [\"EURUSD\", \"XAUUSD\"]\n"),
            }
        }
    }
}

/// `3.0`, or `"off"` for a disabled setting.
fn number_or_off_text(v: Option<f64>) -> String {
    v.map_or_else(|| "\"off\"".to_owned(), fmt_f64)
}

fn fmt_f64(v: f64) -> String {
    if v.fract() == 0.0 { format!("{v:.1}") } else { v.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minimal_settings_with_defaults() {
        let s = CopierSettings::from_toml("[[sets]]\nmaster = 1\n[[sets.followers]]\nlogin = 2\n").unwrap();
        let f = &s.sets[0].followers[0];
        assert!(f.enabled);
        assert_eq!(f.multiplier, 1.0);
        assert_eq!(f.sl_tp_mode, SlTpMode::Relative);
        assert_eq!(f.max_slippage_pips, Some(3.0));
        assert_eq!(f.missed_trade_max_pips, Some(3.0));
        assert_eq!((f.daily_loss_limit_pct, f.max_loss_limit_pct, f.loss_guard_buffer_pct), (Some(5.0), Some(10.0), 1.0));
        assert_eq!((f.account_size, f.max_open_positions), (None, None));
        assert_eq!(f.max_lots, None);
    }

    #[test]
    fn commented_template_roundtrips() {
        let mut f = FollowerSettings::new(5_100_002);
        f.max_lots = Some(2.5);
        f.account_size = Some(100_000.0);
        f.max_open_positions = Some(4);
        f.daily_loss_limit_pct = None;
        f.max_slippage_pips = None;
        f.missed_trade_max_pips = None;
        f.symbols = Some(vec!["EURUSD".into()]);
        let mut second = CopySet::new(6_100_001, vec![FollowerSettings::new(6_100_002)]);
        second.name = Some("Swing \"accounts\"".into());
        let s = CopierSettings {
            sets: vec![CopySet::new(5_100_001, vec![f, FollowerSettings::new(42)]), second],
            names: BTreeMap::from([("5100001".into(), "FTMO 10k \"Challenge\"".into()), ("42".into(), "Funded 200k".into())]),
        };
        let text = s.to_commented_toml();
        assert!(text.contains("DRY-RUN"));
        assert_eq!(CopierSettings::from_toml(&text).unwrap(), s);
    }

    #[test]
    fn reads_the_single_master_format_as_one_set() {
        let s = CopierSettings::from_toml("master = 1\n[names]\n1 = \"M\"\n[[followers]]\nlogin = 2\nmultiplier = 2.5\n").unwrap();
        assert_eq!(s.sets.len(), 1);
        assert_eq!((s.sets[0].master, s.sets[0].followers[0].login, s.sets[0].followers[0].multiplier), (1, 2, 2.5));
        assert_eq!(s.name(1), Some("M"));
        // Saved again in the new format.
        assert!(s.to_commented_toml().contains("[[sets]]"));
    }

    #[test]
    fn an_account_is_in_one_set_only() {
        for (toml, needle) in [
            ("[[sets]]\nmaster = 1\n[[sets.followers]]\nlogin = 2\n[[sets]]\nmaster = 2\n", "already the follower of the set of master 1"),
            ("[[sets]]\nmaster = 1\n[[sets]]\nmaster = 3\n[[sets.followers]]\nlogin = 1\n", "already the master of the set of master 1"),
            ("[[sets]]\nmaster = 1\n[[sets.followers]]\nlogin = 2\n[[sets]]\nmaster = 3\n[[sets.followers]]\nlogin = 2\n", "only be in one set"),
        ] {
            let err = CopierSettings::from_toml(toml).unwrap_err().to_string();
            assert!(err.contains(needle), "{toml:?} → {err}");
        }
        let s = CopierSettings::from_toml("[[sets]]\nmaster = 1\n[[sets.followers]]\nlogin = 2\n[[sets]]\nmaster = 3\n[[sets.followers]]\nlogin = 4\n").unwrap();
        assert_eq!(s.set_of(4).map(|s| s.master), Some(3));
        assert_eq!(s.follower(2).map(|f| f.login), Some(2));
        assert!(s.is_master(3) && !s.is_master(4));
    }

    #[test]
    fn rejects_invalid_settings() {
        for (toml, needle) in [
            ("master = 1\n[[followers]]\nlogin = 1\n", "also the master"),
            ("master = 1\n[[followers]]\nlogin = 2\n[[followers]]\nlogin = 2\n", "twice"),
            ("master = 1\n[[followers]]\nlogin = 2\nmultiplier = 0\n", "multiplier"),
            ("master = 1\n[[followers]]\nlogin = 2\nmax_lots = -1\n", "max_lots"),
            ("master = 1\n[[followers]]\nlogin = 2\nsl_tp_mode = \"sideways\"\n", "sl_tp_mode"),
            ("master = 1\ndry_run = false\n", "dry_run"),
            ("master = 1\n[[followers]]\nlogin = 2\ndaily_loss_limit_pct = 150\n", "daily_loss_limit_pct"),
            ("master = 1\n[[followers]]\nlogin = 2\nmax_open_positions = 0\n", "max_open_positions"),
        ] {
            let err = CopierSettings::from_toml(toml).unwrap_err().to_string();
            assert!(err.contains(needle), "{toml:?} → {err}");
        }
    }

    fn account(login: i64, ctid: i64) -> AccountInfo {
        AccountInfo { ctid_trader_account_id: ctid, trader_login: Some(login), is_live: false, broker: Some("FTMO".into()) }
    }

    #[test]
    fn resolves_accounts_and_skips_disabled_followers() {
        let accounts = [account(1, 10), account(2, 20), account(3, 30)];
        let mut off = FollowerSettings::new(3);
        off.enabled = false;
        let s = CopySet::new(1, vec![FollowerSettings::new(2), off]);
        let r = s.resolve(&accounts).unwrap();
        assert_eq!(r.master.ctid_trader_account_id, 10);
        assert_eq!(r.followers.len(), 1);
        assert_eq!(r.followers[0].0.ctid_trader_account_id, 20);
        assert_eq!(r.all().len(), 2);

        let missing = CopySet::new(1, vec![FollowerSettings::new(9)]);
        assert!(missing.resolve(&accounts).unwrap_err().to_string().contains("9"));
        let none = CopySet::new(1, vec![]);
        assert!(none.resolve(&accounts).unwrap_err().to_string().contains("no enabled followers"));
    }

    #[test]
    fn save_and_load_optional() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(CopierSettings::load_optional(dir.path()).unwrap(), None);
        let s = CopierSettings::single(1, vec![FollowerSettings::new(2)]);
        s.save(dir.path()).unwrap();
        assert_eq!(CopierSettings::load_optional(dir.path()).unwrap(), Some(s));
        let bad = CopierSettings::single(1, vec![FollowerSettings::new(1)]);
        assert!(bad.save(dir.path()).is_err());
    }

    #[test]
    fn settings_can_be_switched_off_explicitly() {
        let s = CopierSettings::from_toml(
            "master = 1\n[[followers]]\nlogin = 2\nmax_slippage_pips = \"off\"\ndaily_loss_limit_pct = \"OFF\"\nmissed_trade_max_pips = 4\n",
        )
        .unwrap();
        let f = &s.sets[0].followers[0];
        assert_eq!((f.max_slippage_pips, f.daily_loss_limit_pct, f.missed_trade_max_pips), (None, None, Some(4.0)));
        assert_eq!(f.max_loss_limit_pct, Some(10.0), "missing key keeps the default");
        let err = CopierSettings::from_toml("master = 1\n[[followers]]\nlogin = 2\nmax_slippage_pips = \"lots\"\n").unwrap_err();
        assert!(err.to_string().contains("off"), "{err}");
        // JSON from the app uses null.
        let json: FollowerSettings = serde_json::from_str(r#"{"login":2,"max_slippage_pips":null}"#).unwrap();
        assert_eq!(json.max_slippage_pips, None);
    }

    #[test]
    fn account_names() {
        let s = CopierSettings::from_toml("master = 1\n\n[names]\n1 = \"FTMO 10k\"\n2 = \"\"\n\n[[followers]]\nlogin = 2\n").unwrap();
        assert_eq!(s.name(1), Some("FTMO 10k"));
        assert_eq!(s.name(2), None, "empty names are treated as unnamed");
        assert_eq!(s.name(3), None);
        let long = format!("master = 1\n[names]\n1 = \"{}\"\n", "x".repeat(MAX_NAME_LEN + 1));
        assert!(CopierSettings::from_toml(&long).unwrap_err().to_string().contains("longer"));
        assert!(CopierSettings::from_toml("master = 1\n[names]\nabc = \"x\"\n").unwrap_err().to_string().contains("not an account login"));
    }

    #[test]
    fn symbol_filter() {
        let mut f = FollowerSettings::new(2);
        assert!(f.copies_symbol(Some("EURUSD")));
        f.symbols = Some(vec!["eurusd".into()]);
        assert!(f.copies_symbol(Some("EURUSD")));
        assert!(!f.copies_symbol(Some("XAUUSD")));
        assert!(!f.copies_symbol(None));
    }
}
