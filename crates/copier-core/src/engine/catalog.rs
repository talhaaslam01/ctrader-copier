//! Symbol names and specs per account. Symbols are matched between accounts by
//! name, so differing symbol ids across servers are handled.

use std::collections::HashMap;

use crate::client::Client;
use crate::copy::SymbolSpec;
use crate::error::Result;

#[derive(Debug, Default)]
pub struct SymbolCatalog {
    names: HashMap<(i64, i64), String>,
    ids: HashMap<(i64, String), i64>,
    specs: HashMap<(i64, i64), SymbolSpec>,
}

impl SymbolCatalog {
    /// Loads all symbol names for an account. Returns how many were loaded.
    pub async fn load_names(&mut self, client: &Client, account_id: i64) -> Result<usize> {
        let list = client.symbol_list(account_id).await?;
        let n = list.len();
        for s in list {
            if let Some(name) = s.symbol_name {
                self.insert_name(account_id, s.symbol_id, &name);
            }
        }
        Ok(n)
    }

    pub fn insert_name(&mut self, account_id: i64, symbol_id: i64, name: &str) {
        self.names.insert((account_id, symbol_id), name.to_owned());
        self.ids.insert((account_id, name.to_ascii_uppercase()), symbol_id);
    }

    pub fn name(&self, account_id: i64, symbol_id: i64) -> Option<&str> {
        self.names.get(&(account_id, symbol_id)).map(String::as_str)
    }

    pub fn id_by_name(&self, account_id: i64, name: &str) -> Option<i64> {
        self.ids.get(&(account_id, name.to_ascii_uppercase())).copied()
    }

    pub fn spec(&self, account_id: i64, symbol_id: i64) -> Option<&SymbolSpec> {
        self.specs.get(&(account_id, symbol_id))
    }

    pub fn insert_spec(&mut self, account_id: i64, spec: SymbolSpec) {
        self.specs.insert((account_id, spec.symbol_id), spec);
    }

    /// Fetches full specs for any of `symbol_ids` not loaded yet.
    pub async fn ensure_specs(&mut self, client: &Client, account_id: i64, symbol_ids: &[i64]) -> Result<()> {
        let mut missing: Vec<i64> = symbol_ids.iter().copied().filter(|id| self.spec(account_id, *id).is_none()).collect();
        missing.sort_unstable();
        missing.dedup();
        if missing.is_empty() {
            return Ok(());
        }
        for s in client.symbols_by_id(account_id, missing).await? {
            if let Some(spec) = SymbolSpec::from_proto(&s) {
                self.insert_spec(account_id, spec);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copy::test_support::eurusd;

    #[test]
    fn maps_symbols_between_accounts_by_name() {
        let mut c = SymbolCatalog::default();
        c.insert_name(1, 10, "EURUSD");
        c.insert_name(2, 77, "EURUSD");
        let name = c.name(1, 10).unwrap();
        assert_eq!(c.id_by_name(2, name), Some(77));
        assert_eq!(c.id_by_name(2, "eurusd"), Some(77), "case-insensitive");
        assert_eq!(c.id_by_name(2, "XAUUSD"), None);
        assert!(c.spec(2, 77).is_none());
        c.insert_spec(2, SymbolSpec { symbol_id: 77, ..eurusd() });
        assert_eq!(c.spec(2, 77).unwrap().symbol_id, 77);
    }
}
