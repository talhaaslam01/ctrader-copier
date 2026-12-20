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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopierSettings {
    /// Login number of the master account.
    pub master: i64,
    #[serde(default)]
    pub followers: Vec<FollowerSettings>,
    /// Optional display names, keyed by account login (as text).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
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
    #[serde(default = "default_slippage")]
    pub max_slippage_pips: Option<f64>,
    /// A master trade opened while the copier was offline is copied only if
    /// the price is still within this many pips of the master's entry.
    /// Omit to always copy missed trades.
    #[serde(default = "default_missed")]
    pub missed_trade_max_pips: Option<f64>,
    /// Per-trade cap in lots.
    #[serde(default)]
    pub max_lots: Option<f64>,
    /// Only copy these symbols (by name). Omit to copy everything.
    #[serde(default)]
    pub symbols: Option<Vec<String>>,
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
            symbols: None,
        }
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

impl CopierSettings {
    /// Matches logins in the settings to accessible accounts.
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
            return Err(Error::Config("no enabled followers".into()));
        }
        Ok(ResolvedAccounts { master, followers })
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

    pub fn from_toml(text: &str) -> Result<Self> {
        let settings: Self = toml::from_str(text).map_err(|e| Error::Config(format!("{SETTINGS_FILE}: {e}")))?;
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
        let mut seen = std::collections::HashSet::new();
        for f in &self.followers {
            if f.login == self.master {
                return bad(format!("follower {} is also the master", f.login));
            }
            if !seen.insert(f.login) {
                return bad(format!("follower {} is listed twice", f.login));
            }
            if !(f.multiplier.is_finite() && f.multiplier > 0.0) {
                return bad(format!("follower {}: multiplier must be > 0", f.login));
            }
            if f.max_slippage_pips.is_some_and(|p| !(p.is_finite() && p >= 0.0)) {
                return bad(format!("follower {}: max_slippage_pips must be >= 0", f.login));
            }
            if f.missed_trade_max_pips.is_some_and(|p| !(p.is_finite() && p >= 0.0)) {
                return bad(format!("follower {}: missed_trade_max_pips must be >= 0", f.login));
            }
            if f.max_lots.is_some_and(|l| !(l.is_finite() && l > 0.0)) {
                return bad(format!("follower {}: max_lots must be > 0", f.login));
            }
        }
        Ok(())
    }

    /// Human-friendly TOML with comments, used by `copier init`.
    pub fn to_commented_toml(&self) -> String {
        let mut out = String::from(
            "# cTrader copier settings.\n\
             # The copier always starts in DRY-RUN (logs what it would do, sends nothing).\n\
             # Live copying requires starting it explicitly with `copier run --live`.\n\n",
        );
        out.push_str(&format!("# Login number of the account whose trades are copied.\nmaster = {}\n", self.master));
        // `[names]` must come before the `[[followers]]` array of tables.
        let names: Vec<_> = self.names.iter().filter(|(_, n)| !n.trim().is_empty()).collect();
        if !names.is_empty() {
            out.push_str("\n# Display names for accounts (login = \"name\").\n[names]\n");
            for (login, name) in names {
                out.push_str(&format!("{login} = {}\n", toml::Value::String(name.trim().to_owned())));
            }
        }
        for f in &self.followers {
            out.push_str(&format!(
                "\n[[followers]]\nlogin = {}\nenabled = {}\n# follower lots = master lots × multiplier\nmultiplier = {}\n\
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
            match f.max_slippage_pips {
                Some(p) => out.push_str(&format!("max_slippage_pips = {}\n", fmt_f64(p))),
                None => out.push_str("# max_slippage_pips = 3.0\n"),
            }
            out.push_str("# copy a trade the master opened while the copier was offline only within this many pips\n");
            match f.missed_trade_max_pips {
                Some(p) => out.push_str(&format!("missed_trade_max_pips = {}\n", fmt_f64(p))),
                None => out.push_str("# missed_trade_max_pips = 3.0\n"),
            }
            match f.max_lots {
                Some(l) => out.push_str(&format!("max_lots = {}\n", fmt_f64(l))),
                None => out.push_str("# per-trade cap in lots\n# max_lots = 5.0\n"),
            }
            match &f.symbols {
                Some(list) => out.push_str(&format!("symbols = {list:?}\n")),
                None => out.push_str("# only copy these symbols\n# symbols = [\"EURUSD\", \"XAUUSD\"]\n"),
            }
        }
        out
    }
}

fn fmt_f64(v: f64) -> String {
    if v.fract() == 0.0 { format!("{v:.1}") } else { v.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minimal_settings_with_defaults() {
        let s = CopierSettings::from_toml("master = 1\n[[followers]]\nlogin = 2\n").unwrap();
        let f = &s.followers[0];
        assert!(f.enabled);
        assert_eq!(f.multiplier, 1.0);
        assert_eq!(f.sl_tp_mode, SlTpMode::Relative);
        assert_eq!(f.max_slippage_pips, Some(3.0));
        assert_eq!(f.missed_trade_max_pips, Some(3.0));
        assert_eq!(f.max_lots, None);
    }

    #[test]
    fn commented_template_roundtrips() {
        let mut f = FollowerSettings::new(5_100_002);
        f.max_lots = Some(2.5);
        f.symbols = Some(vec!["EURUSD".into()]);
        let s = CopierSettings {
            master: 5_100_001,
            followers: vec![f, FollowerSettings::new(42)],
            names: BTreeMap::from([("5100001".into(), "FTMO 10k \"Challenge\"".into()), ("42".into(), "Funded 200k".into())]),
        };
        let text = s.to_commented_toml();
        assert!(text.contains("DRY-RUN"));
        assert_eq!(CopierSettings::from_toml(&text).unwrap(), s);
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
        let s = CopierSettings { master: 1, followers: vec![FollowerSettings::new(2), off], names: BTreeMap::new() };
        let r = s.resolve(&accounts).unwrap();
        assert_eq!(r.master.ctid_trader_account_id, 10);
        assert_eq!(r.followers.len(), 1);
        assert_eq!(r.followers[0].0.ctid_trader_account_id, 20);
        assert_eq!(r.all().len(), 2);

        let missing = CopierSettings { master: 1, followers: vec![FollowerSettings::new(9)], names: BTreeMap::new() };
        assert!(missing.resolve(&accounts).unwrap_err().to_string().contains("9"));
        let none = CopierSettings { master: 1, followers: vec![], names: BTreeMap::new() };
        assert!(none.resolve(&accounts).unwrap_err().to_string().contains("no enabled followers"));
    }

    #[test]
    fn save_and_load_optional() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(CopierSettings::load_optional(dir.path()).unwrap(), None);
        let s = CopierSettings { master: 1, followers: vec![FollowerSettings::new(2)], names: BTreeMap::new() };
        s.save(dir.path()).unwrap();
        assert_eq!(CopierSettings::load_optional(dir.path()).unwrap(), Some(s));
        let bad = CopierSettings { master: 1, followers: vec![FollowerSettings::new(1)], names: BTreeMap::new() };
        assert!(bad.save(dir.path()).is_err());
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
