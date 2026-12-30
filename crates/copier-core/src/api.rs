//! Typed convenience calls on top of [`Client`].

use crate::client::Client;
use crate::config::{AppCredentials, Environment};
use crate::error::Result;
use crate::proto::{self, ProtoOaExecutionType as Exec};

/// A trading account the access token grants access to.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AccountInfo {
    pub ctid_trader_account_id: i64,
    /// Login number shown in the cTrader UI (e.g. the FTMO account number).
    pub trader_login: Option<i64>,
    pub is_live: bool,
    pub broker: Option<String>,
}

impl AccountInfo {
    pub fn environment(&self) -> Environment {
        Environment::for_account(self.is_live)
    }

    /// Human-readable label, e.g. `FTMO 5123456 (demo)`.
    pub fn label(&self) -> String {
        let broker = self.broker.as_deref().unwrap_or("account");
        match self.trader_login {
            Some(login) => format!("{broker} {login} ({})", self.environment()),
            None => format!("{broker} #{} ({})", self.ctid_trader_account_id, self.environment()),
        }
    }
}

/// Converts a monetary integer with `moneyDigits` precision to a float.
/// Open positions' unrealized P/L on an account.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Unrealized {
    pub pnl: f64,
    pub positions: usize,
}

pub fn money(value: i64, money_digits: Option<u32>) -> f64 {
    value as f64 / 10f64.powi(money_digits.unwrap_or(2) as i32)
}

impl Client {
    /// `ProtoOAVersionReq`. Works before authentication; useful as a connectivity check.
    pub async fn version(&self) -> Result<String> {
        let res: proto::ProtoOaVersionRes = self.request(proto::ProtoOaVersionReq::default()).await?;
        Ok(res.version)
    }

    /// Authorizes the application on this connection (`ProtoOAApplicationAuthReq`).
    pub async fn authorize_application(&self, creds: &AppCredentials) -> Result<()> {
        let _: proto::ProtoOaApplicationAuthRes = self
            .request(proto::ProtoOaApplicationAuthReq {
                client_id: creds.client_id.clone(),
                client_secret: creds.client_secret.clone(),
                ..Default::default()
            })
            .await?;
        Ok(())
    }

    /// Lists the trading accounts granted to the access token.
    pub async fn accounts(&self, access_token: &str) -> Result<Vec<AccountInfo>> {
        let res: proto::ProtoOaGetAccountListByAccessTokenRes = self
            .request(proto::ProtoOaGetAccountListByAccessTokenReq {
                access_token: access_token.to_owned(),
                ..Default::default()
            })
            .await?;
        Ok(res
            .ctid_trader_account
            .into_iter()
            .map(|a| AccountInfo {
                ctid_trader_account_id: a.ctid_trader_account_id as i64,
                trader_login: a.trader_login,
                is_live: a.is_live.unwrap_or(false),
                broker: a.broker_title_short,
            })
            .collect())
    }

    /// Authorizes a trading account session on this connection.
    pub async fn authorize_account(&self, account_id: i64, access_token: &str) -> Result<()> {
        let _: proto::ProtoOaAccountAuthRes = self
            .request(proto::ProtoOaAccountAuthReq {
                ctid_trader_account_id: account_id,
                access_token: access_token.to_owned(),
                ..Default::default()
            })
            .await?;
        Ok(())
    }

    /// Account details (balance, leverage, broker, …).
    pub async fn trader(&self, account_id: i64) -> Result<proto::ProtoOaTrader> {
        let res: proto::ProtoOaTraderRes = self
            .request(proto::ProtoOaTraderReq { ctid_trader_account_id: account_id, ..Default::default() })
            .await?;
        Ok(res.trader)
    }

    /// Name of an asset (e.g. the deposit currency) by id.
    pub async fn asset_name(&self, account_id: i64, asset_id: i64) -> Result<Option<String>> {
        let res: proto::ProtoOaAssetListRes = self
            .request(proto::ProtoOaAssetListReq { ctid_trader_account_id: account_id, ..Default::default() })
            .await?;
        Ok(res.asset.into_iter().find(|a| a.asset_id == asset_id).map(|a| a.display_name.unwrap_or(a.name)))
    }

    /// The latest bid (`buy_side == false`) or ask (`buy_side == true`) from
    /// the last few minutes of ticks; `None` if there were none (e.g. market closed).
    pub async fn latest_price(&self, account_id: i64, symbol_id: i64, buy_side: bool) -> Result<Option<f64>> {
        let now = crate::auth::unix_now() * 1000;
        let quote = if buy_side { proto::ProtoOaQuoteType::Ask } else { proto::ProtoOaQuoteType::Bid };
        let res: proto::ProtoOaGetTickDataRes = self
            .request(proto::ProtoOaGetTickDataReq {
                ctid_trader_account_id: account_id,
                symbol_id,
                r#type: quote as i32,
                from_timestamp: Some(now - 10 * 60_000),
                to_timestamp: Some(now),
                ..Default::default()
            })
            .await?;
        // Newest first; the first tick holds the absolute price.
        Ok(res.tick_data.first().map(|t| crate::copy::from_relative_units(t.tick)))
    }

    /// Sum of the open positions' net unrealized P/L (deposit currency).
    pub async fn unrealized_pnl(&self, account_id: i64) -> Result<f64> {
        Ok(self.unrealized(account_id).await?.pnl)
    }

    /// Open positions' net unrealized P/L (deposit currency) and how many there are.
    pub async fn unrealized(&self, account_id: i64) -> Result<Unrealized> {
        let res: proto::ProtoOaGetPositionUnrealizedPnLRes = self
            .request(proto::ProtoOaGetPositionUnrealizedPnLReq { ctid_trader_account_id: account_id, ..Default::default() })
            .await?;
        let total: i64 = res.position_unrealized_pn_l.iter().map(|p| p.net_unrealized_pn_l).sum();
        Ok(Unrealized { pnl: money(total, Some(res.money_digits)), positions: res.position_unrealized_pn_l.len() })
    }

    /// Balance at `since_ms`, worked out from the first balance change after
    /// it (balance after that change minus its amount). `current_balance` if
    /// nothing changed since. For an account first funded after `since_ms`,
    /// the balance it was funded with.
    pub async fn balance_since(&self, account_id: i64, since_ms: i64, current_balance: f64) -> Result<f64> {
        let now = crate::auth::unix_now() * 1000 + 60_000;
        let res: proto::ProtoOaDealListRes = self
            .request(proto::ProtoOaDealListReq {
                ctid_trader_account_id: account_id,
                from_timestamp: Some(since_ms),
                to_timestamp: Some(now),
                max_rows: Some(1000),
                ..Default::default()
            })
            .await?;
        let cash = self.cash_flows(account_id, since_ms, now).await?;
        let events: Vec<BalanceChange> = res.deal.iter().filter_map(BalanceChange::from_deal).chain(cash.iter().map(BalanceChange::from_cash_flow)).collect();
        Ok(starting_balance(&events).unwrap_or(current_balance))
    }

    /// All deals executed in `[from_ms, to_ms]`, newest first; pages through
    /// the server's chunks when it reports more.
    pub async fn deals(&self, account_id: i64, from_ms: i64, to_ms: i64) -> Result<Vec<proto::ProtoOaDeal>> {
        let mut out: Vec<proto::ProtoOaDeal> = Vec::new();
        let mut to = to_ms;
        loop {
            let res: proto::ProtoOaDealListRes = self
                .request(proto::ProtoOaDealListReq { ctid_trader_account_id: account_id, from_timestamp: Some(from_ms), to_timestamp: Some(to), max_rows: Some(1000), ..Default::default() })
                .await?;
            let oldest = res.deal.iter().map(|d| d.execution_timestamp).min();
            for d in res.deal {
                if !out.iter().any(|o| o.deal_id == d.deal_id) {
                    out.push(d);
                }
            }
            match oldest {
                // The next chunk ends where this one started (deals at that
                // millisecond come again and are skipped above).
                Some(t) if res.has_more && t < to => to = t,
                _ => break,
            }
        }
        out.sort_by_key(|d| std::cmp::Reverse(d.execution_timestamp));
        Ok(out)
    }

    /// Deposits, withdrawals and other balance operations in `[from_ms, to_ms)`
    /// (asked for one week at a time, the protocol's limit).
    pub async fn cash_flows(&self, account_id: i64, from_ms: i64, to_ms: i64) -> Result<Vec<proto::ProtoOaDepositWithdraw>> {
        const WEEK_MS: i64 = 7 * 24 * 3_600_000;
        let mut out = Vec::new();
        let mut from = from_ms;
        while from < to_ms {
            let to = (from + WEEK_MS).min(to_ms);
            let res: proto::ProtoOaCashFlowHistoryListRes = self
                .request(proto::ProtoOaCashFlowHistoryListReq { ctid_trader_account_id: account_id, from_timestamp: from, to_timestamp: to, ..Default::default() })
                .await?;
            out.extend(res.deposit_withdraw);
            from = to;
        }
        Ok(out)
    }

    /// The account's initial balance: the balance after its first deposit
    /// (FTMO: the account size). `None` if cTrader doesn't report one.
    pub async fn initial_balance(&self, account_id: i64) -> Result<Option<f64>> {
        let t = self.trader(account_id).await?;
        let Some(registered) = t.registration_timestamp else { return Ok(None) };
        let first_week = self.cash_flows(account_id, registered - 60_000, registered + 7 * 24 * 3_600_000).await?;
        let events: Vec<BalanceChange> = first_week.iter().map(BalanceChange::from_cash_flow).collect();
        Ok(in_order(&events).first().map(|e| e.balance_after))
    }

    /// Open positions and pending orders.
    pub async fn reconcile(&self, account_id: i64) -> Result<proto::ProtoOaReconcileRes> {
        self.request(proto::ProtoOaReconcileReq { ctid_trader_account_id: account_id, ..Default::default() })
            .await
    }

    /// Full symbol specs (volume limits, digits, pip position, …).
    pub async fn symbols_by_id(&self, account_id: i64, symbol_ids: Vec<i64>) -> Result<Vec<proto::ProtoOaSymbol>> {
        let res: proto::ProtoOaSymbolByIdRes = self
            .request(proto::ProtoOaSymbolByIdReq {
                ctid_trader_account_id: account_id,
                symbol_id: symbol_ids,
                ..Default::default()
            })
            .await?;
        Ok(res.symbol)
    }

    /// Light list of all symbols (id and name) for the account.
    pub async fn symbol_list(&self, account_id: i64) -> Result<Vec<proto::ProtoOaLightSymbol>> {
        let res: proto::ProtoOaSymbolsListRes = self
            .request(proto::ProtoOaSymbolsListReq { ctid_trader_account_id: account_id, ..Default::default() })
            .await?;
        Ok(res.symbol)
    }

    /// Starts live price events (`ServerEvent::Spot`) for symbols. The first
    /// event carries the latest prices, even while the market is closed.
    pub async fn subscribe_spots(&self, account_id: i64, symbol_ids: Vec<i64>) -> Result<()> {
        let _: proto::ProtoOaSubscribeSpotsRes = self
            .request(proto::ProtoOaSubscribeSpotsReq { ctid_trader_account_id: account_id, symbol_id: symbol_ids, ..Default::default() })
            .await?;
        Ok(())
    }

    /// Stops live price events for symbols.
    pub async fn unsubscribe_spots(&self, account_id: i64, symbol_ids: Vec<i64>) -> Result<()> {
        let _: proto::ProtoOaUnsubscribeSpotsRes = self
            .request(proto::ProtoOaUnsubscribeSpotsReq { ctid_trader_account_id: account_id, symbol_id: symbol_ids, ..Default::default() })
            .await?;
        Ok(())
    }

    /// Opts in to the newer execution event types (break-even set/updated/
    /// cleared/triggered) on top of the classic ones.
    pub async fn subscribe_all_execution_events(&self, account_id: i64) -> Result<()> {
        let all = [
            Exec::OrderAccepted,
            Exec::OrderFilled,
            Exec::OrderReplaced,
            Exec::OrderCancelled,
            Exec::OrderExpired,
            Exec::OrderRejected,
            Exec::OrderCancelRejected,
            Exec::Swap,
            Exec::DepositWithdraw,
            Exec::OrderPartialFill,
            Exec::BonusDepositWithdraw,
            Exec::BreakEvenSet,
            Exec::BreakEvenUpdated,
            Exec::BreakEvenCleared,
            Exec::BreakEvenTriggered,
        ];
        let _: proto::ProtoOAv1SubscribeExecutionEventsRes = self
            .request(proto::ProtoOAv1SubscribeExecutionEventsReq {
                ctid_trader_account_id: account_id,
                execution_types: all.iter().map(|e| *e as i32).collect(),
                ..Default::default()
            })
            .await?;
        Ok(())
    }
}

/// One change of an account's balance: a closing deal or a cash operation.
#[derive(Debug, Clone, Copy, PartialEq)]
struct BalanceChange {
    /// Increments with every balance change (orders them exactly).
    version: Option<i64>,
    time_ms: i64,
    balance_after: f64,
    delta: f64,
    /// A deposit, withdrawal or similar, not a closed position.
    cash: bool,
}

impl BalanceChange {
    /// Only closing deals change the balance.
    fn from_deal(d: &proto::ProtoOaDeal) -> Option<Self> {
        let c = d.close_position_detail.as_ref()?;
        let delta = c.gross_profit + c.swap + c.commission + c.pnl_conversion_fee.unwrap_or(0);
        Some(Self { version: c.balance_version, time_ms: d.execution_timestamp, balance_after: money(c.balance, c.money_digits), delta: money(delta, c.money_digits), cash: false })
    }

    /// Withdrawal-type operations lower the balance, the others raise it.
    fn from_cash_flow(c: &proto::ProtoOaDepositWithdraw) -> Self {
        let withdrawal = c.operation_type().as_str_name().contains("WITHDRAW");
        let amount = money(c.delta.abs(), c.money_digits);
        Self {
            version: c.balance_version,
            time_ms: c.change_balance_timestamp,
            balance_after: money(c.balance, c.money_digits),
            delta: if withdrawal { -amount } else { amount },
            cash: true,
        }
    }
}

/// Oldest first: by balance version when every change has one (exact, also
/// within one millisecond), else by time.
fn in_order(events: &[BalanceChange]) -> Vec<BalanceChange> {
    let mut sorted = events.to_vec();
    if events.iter().all(|e| e.version.is_some()) {
        sorted.sort_by_key(|e| e.version);
    } else {
        sorted.sort_by_key(|e| e.time_ms);
    }
    sorted
}

/// The balance just before the first of `events`. An account that was empty
/// then was only funded now: it starts with what was paid in before its first
/// closed position, so the deposit is neither profit nor lowers the loss limit.
fn starting_balance(events: &[BalanceChange]) -> Option<f64> {
    let events = in_order(events);
    let first = events.first()?;
    let before = first.balance_after - first.delta;
    if before.abs() >= 0.005 {
        return Some(before);
    }
    Some(events.iter().take_while(|e| e.cash).last().map_or(before, |e| e.balance_after))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deal(t: i64, version: Option<i64>, balance: i64, gross: i64, commission: i64) -> proto::ProtoOaDeal {
        proto::ProtoOaDeal {
            execution_timestamp: t,
            close_position_detail: Some(proto::ProtoOaClosePositionDetail {
                balance,
                gross_profit: gross,
                commission,
                balance_version: version,
                money_digits: Some(2),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn cash(t: i64, version: Option<i64>, kind: proto::ProtoOaChangeBalanceType, balance: i64, delta: i64) -> proto::ProtoOaDepositWithdraw {
        proto::ProtoOaDepositWithdraw {
            operation_type: kind as i32,
            balance,
            delta,
            change_balance_timestamp: t,
            balance_version: version,
            money_digits: Some(2),
            ..Default::default()
        }
    }

    fn changes(deals: &[proto::ProtoOaDeal], cash_flows: &[proto::ProtoOaDepositWithdraw]) -> Vec<BalanceChange> {
        deals.iter().filter_map(BalanceChange::from_deal).chain(cash_flows.iter().map(BalanceChange::from_cash_flow)).collect()
    }

    #[test]
    fn balance_before_the_first_close_of_the_day() {
        let opening = proto::ProtoOaDeal { execution_timestamp: 1, ..Default::default() };
        // Earliest close: balance after 1,015.00 = before + 20.00 profit - 5.00 commission → 1,000.00 before.
        let deals = vec![deal(30, None, 99_000, -1_500, 0), opening, deal(20, None, 101_500, 2_000, -500)];
        assert_eq!(starting_balance(&changes(&deals, &[])), Some(1_000.0));
        assert_eq!(starting_balance(&[]), None, "nothing changed today: the caller keeps the current balance");
    }

    #[test]
    fn cash_operations_count_and_versions_order_changes() {
        use proto::ProtoOaChangeBalanceType as Op;
        // A withdrawal of 500.00 came first (balance 9,500.00 after), then a close of +20.00.
        let w = cash(50, Some(7), Op::BalanceWithdraw, 950_000, 50_000);
        let d = deal(50, Some(8), 952_000, 2_000, 0);
        assert_eq!(starting_balance(&changes(std::slice::from_ref(&d), std::slice::from_ref(&w))), Some(10_000.0));
        // Some servers send the withdrawal amount negative: same result.
        let w_neg = proto::ProtoOaDepositWithdraw { delta: -50_000, ..w };
        assert_eq!(starting_balance(&changes(&[d], &[w_neg])), Some(10_000.0));
        // A deposit adds to the balance.
        let dep = cash(10, Some(3), Op::BalanceDeposit, 10_050_000, 50_000);
        assert_eq!(starting_balance(&changes(&[], &[dep])), Some(100_000.0));
    }

    #[test]
    fn a_new_account_starts_the_day_with_its_deposit() {
        use proto::ProtoOaChangeBalanceType as Op;
        // Opened today with 10,000.00, then a close of +6.13.
        let dep = cash(10, Some(1), Op::BalanceDeposit, 1_000_000, 1_000_000);
        let win = deal(20, Some(2), 1_000_613, 613, 0);
        assert_eq!(starting_balance(&changes(&[], std::slice::from_ref(&dep))), Some(10_000.0));
        assert_eq!(starting_balance(&changes(std::slice::from_ref(&win), std::slice::from_ref(&dep))), Some(10_000.0));
        // Funded in two parts before the first trade.
        let more = cash(15, Some(2), Op::BalanceDeposit, 1_500_000, 500_000);
        let later = deal(20, Some(3), 1_500_613, 613, 0);
        assert_eq!(starting_balance(&changes(&[later], &[more, dep])), Some(15_000.0));
    }

    #[test]
    fn initial_balance_is_the_balance_after_the_first_deposit() {
        use proto::ProtoOaChangeBalanceType as Op;
        let first_week = changes(&[], &[cash(2_000, Some(2), Op::BalanceDeposit, 10_050_000, 50_000), cash(1_000, Some(1), Op::BalanceDeposit, 10_000_000, 10_000_000)]);
        assert_eq!(in_order(&first_week).first().map(|e| e.balance_after), Some(100_000.0));
    }

    #[test]
    fn money_uses_money_digits() {
        assert_eq!(money(10_053_099_944, Some(8)), 100.53099944);
        assert_eq!(money(12_345, None), 123.45);
    }

    #[test]
    fn account_label() {
        let a = AccountInfo { ctid_trader_account_id: 1, trader_login: Some(5_123_456), is_live: false, broker: Some("FTMO".into()) };
        assert_eq!(a.label(), "FTMO 5123456 (demo)");
    }
}
