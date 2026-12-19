//! Human-readable rendering of positions, orders and execution events.

use std::collections::HashMap;
use std::fmt::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use copier_core::ServerEvent;
use copier_core::copy::{Side, SymbolSpec, protection};
use copier_core::proto::{self, ProtoOaAccountType, ProtoOaExecutionType, ProtoOaOrderType};

type Names = HashMap<i64, String>;
type Specs = HashMap<i64, SymbolSpec>;

/// `HH:MM:SS.mmmZ` (UTC).
pub fn timestamp() -> String {
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let secs = (ms / 1000) % 86_400;
    format!("{:02}:{:02}:{:02}.{:03}Z", secs / 3600, (secs / 60) % 60, secs % 60, ms % 1000)
}

pub fn account_type(value: Option<i32>) -> &'static str {
    match value.and_then(|v| ProtoOaAccountType::try_from(v).ok()) {
        Some(ProtoOaAccountType::Hedged) | None => "HEDGED",
        Some(ProtoOaAccountType::Netted) => "NETTED",
        Some(ProtoOaAccountType::SpreadBetting) => "SPREADBET",
    }
}

fn symbol(id: i64, names: &Names) -> String {
    names.get(&id).cloned().unwrap_or_else(|| format!("#{id}"))
}

fn volume(v: i64, symbol_id: i64, specs: &Specs) -> String {
    match specs.get(&symbol_id) {
        Some(s) => format!("{:.2} lots", s.volume_to_lots(v)),
        None => format!("{:.2} units", v as f64 / 100.0),
    }
}

fn side(v: i32) -> &'static str {
    match Side::from_proto(v) {
        Some(Side::Buy) => "BUY",
        Some(Side::Sell) => "SELL",
        None => "?",
    }
}

/// SL/TP-related fields shared by positions and orders.
struct Protection<'a> {
    symbol_id: i64,
    side: i32,
    entry: Option<f64>,
    stop_loss: Option<f64>,
    take_profit: Option<f64>,
    levels: &'a [proto::ProtoOAv1AdvancedTakeProfit],
    break_even: Option<&'a proto::ProtoOAv1BreakEvenProtection>,
    trailing: Option<bool>,
}

fn protection_text(out: &mut String, p: &Protection<'_>, specs: &Specs) {
    if let Some(sl) = p.stop_loss {
        let _ = write!(out, "  SL {sl}");
    }
    if let Some(tp) = p.take_profit {
        let _ = write!(out, "  TP {tp}");
    }
    if !p.levels.is_empty() {
        let side = Side::from_proto(p.side).unwrap_or(Side::Buy);
        let levels: Vec<String> = protection::tp_levels_from_proto(p.levels, side, p.entry)
            .iter()
            .map(|l| format!("{}×{}", l.price, volume(l.volume, p.symbol_id, specs)))
            .collect();
        let _ = write!(out, "  TP-levels[{}]", levels.join(", "));
    }
    if let Some(be) = p.break_even {
        let _ = write!(out, "  BE(trigger {}p +{}p)", be.trigger_price_pips, be.additional_distance_pips);
    }
    if p.trailing == Some(true) {
        out.push_str("  trailing");
    }
}

pub fn position(p: &proto::ProtoOaPosition, names: &Names, specs: &Specs) -> String {
    let t = &p.trade_data;
    let mut out = format!(
        "POS #{} {} {} {} @ {}",
        p.position_id,
        side(t.trade_side),
        volume(t.volume, t.symbol_id, specs),
        symbol(t.symbol_id, names),
        p.price.map(|v| v.to_string()).unwrap_or_else(|| "?".into()),
    );
    let prot = Protection {
        symbol_id: t.symbol_id,
        side: t.trade_side,
        entry: p.price,
        stop_loss: p.stop_loss,
        take_profit: p.take_profit,
        levels: &p.advanced_take_profit,
        break_even: p.break_even_protection.as_ref(),
        trailing: p.trailing_stop_loss,
    };
    protection_text(&mut out, &prot, specs);
    if let Some(label) = t.label.as_deref().filter(|l| !l.is_empty()) {
        let _ = write!(out, "  label={label}");
    }
    out
}

fn order_type(v: i32) -> &'static str {
    ProtoOaOrderType::try_from(v).map(|t| t.as_str_name()).unwrap_or("?")
}

pub fn order_line(o: &proto::ProtoOaOrder, names: &Names, specs: &Specs) -> String {
    let t = &o.trade_data;
    let mut out = format!(
        "ORDER #{} {} {} {} {}",
        o.order_id,
        order_type(o.order_type),
        side(t.trade_side),
        volume(t.volume, t.symbol_id, specs),
        symbol(t.symbol_id, names),
    );
    if let Some(p) = o.limit_price {
        let _ = write!(out, " limit {p}");
    }
    if let Some(p) = o.stop_price {
        let _ = write!(out, " stop {p}");
    }
    if let Some(pos) = o.position_id {
        let _ = write!(out, "  pos #{pos}");
    }
    if o.closing_order == Some(true) {
        out.push_str("  (closing)");
    }
    let prot = Protection {
        symbol_id: t.symbol_id,
        side: t.trade_side,
        entry: o.limit_price.or(o.stop_price),
        stop_loss: o.stop_loss,
        take_profit: o.take_profit,
        levels: &o.advanced_take_profit,
        break_even: o.break_even_protection.as_ref(),
        trailing: o.trailing_stop_loss,
    };
    protection_text(&mut out, &prot, specs);
    if let Some(rel) = o.relative_stop_loss {
        let _ = write!(out, "  relSL {rel}");
    }
    if let Some(rel) = o.relative_take_profit {
        let _ = write!(out, "  relTP {rel}");
    }
    if let Some(exp) = o.expiration_timestamp {
        let _ = write!(out, "  expires {exp}");
    }
    if let Some(label) = t.label.as_deref().filter(|l| !l.is_empty()) {
        let _ = write!(out, "  label={label}");
    }
    out
}

pub fn event(ev: &ServerEvent, names: &Names, specs: &Specs) -> String {
    let ts = timestamp();
    match ev {
        ServerEvent::Execution(e) => {
            let kind = ProtoOaExecutionType::try_from(e.execution_type).map(|t| t.as_str_name()).unwrap_or("?");
            let mut out = format!("[{ts}] {kind:<20}");
            if e.is_server_event == Some(true) {
                out.push_str(" [server]");
            }
            if let Some(o) = &e.order {
                let _ = write!(out, "\n    {}", order_line(o, names, specs));
            }
            if let Some(d) = &e.deal {
                let _ = write!(
                    out,
                    "\n    DEAL #{} filled {} @ {}",
                    d.deal_id,
                    volume(d.filled_volume, d.symbol_id, specs),
                    d.execution_price.map(|p| p.to_string()).unwrap_or_else(|| "?".into()),
                );
                if let Some(c) = &d.close_position_detail {
                    let _ = write!(
                        out,
                        "  closed {}  gross {:.2}",
                        c.closed_volume.map(|v| volume(v, d.symbol_id, specs)).unwrap_or_else(|| "?".into()),
                        copier_core::api::money(c.gross_profit, c.money_digits),
                    );
                }
            }
            if let Some(p) = &e.position {
                let _ = write!(out, "\n    {}", position(p, names, specs));
            }
            if let Some(dw) = &e.deposit_withdraw {
                let _ = write!(out, "\n    balance change {:.2}", copier_core::api::money(dw.delta, dw.money_digits));
            }
            if let Some(code) = &e.error_code {
                let _ = write!(out, "\n    error {code}");
            }
            out
        }
        ServerEvent::OrderError(e) => format!(
            "[{ts}] ORDER_ERROR          {}: {}",
            e.error_code,
            e.description.as_deref().unwrap_or("")
        ),
        ServerEvent::TrailingSlChanged(e) => {
            format!("[{ts}] TRAILING_SL_CHANGED  pos #{} → SL {}", e.position_id, e.stop_price)
        }
        ServerEvent::TraderUpdated(e) => format!(
            "[{ts}] ACCOUNT_UPDATED      balance {:.2}",
            copier_core::api::money(e.trader.balance, e.trader.money_digits)
        ),
        ServerEvent::MarginChanged(e) => format!("[{ts}] MARGIN_CHANGED       pos #{}", e.position_id),
        ServerEvent::SymbolChanged(e) => format!("[{ts}] SYMBOL_CHANGED       {:?}", e.symbol_id),
        ServerEvent::AccountsTokenInvalidated(e) => format!(
            "[{ts}] TOKEN_INVALIDATED    {}",
            e.reason.as_deref().unwrap_or("re-run `copier login`")
        ),
        ServerEvent::AccountDisconnected(_) => format!("[{ts}] ACCOUNT_DISCONNECTED"),
        ServerEvent::ClientDisconnected(e) => {
            format!("[{ts}] CLIENT_DISCONNECTED  {}", e.reason.as_deref().unwrap_or(""))
        }
        ServerEvent::Spot(_) => format!("[{ts}] SPOT"),
        ServerEvent::ConnectionLost { reason } => format!("[{ts}] CONNECTION_LOST      {reason}"),
    }
}
