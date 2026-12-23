# cTrader Trade Copier — Requirements (v1)

Status: agreed 2026-12-19. Personal-use tool for copying trades between my own FTMO cTrader accounts.

## 1. Scope

| Area | Requirement |
|---|---|
| Accounts | One **master** account copies to **N follower** accounts. |
| Platform | cTrader, FTMO accounts only. |
| Identity | All accounts are linked to a **single cTrader ID**, so one OAuth sign-in covers all of them. |
| Integration | **cTrader Open API** (Protobuf over TLS) with my own Open API app credentials. The cTrader desktop app and cBots are not required. |
| Runtime | Windows desktop app. The engine is a separate core library so it can later run headless on a VPS. |
| GUI | Tauri (Rust backend with a web frontend). |

Out of scope for v1: other brokers or prop firms, multiple masters or copy groups, reverse copying, Telegram alerts, licensing and distribution.

## 2. What is copied

| Master action | Follower behaviour |
|---|---|
| Market order opened | Market-range order opened, sized and protected per follower settings (§3, §4, §5). |
| Limit / Stop / Stop-limit order placed | Same pending order type placed at the **same entry price** (all accounts share FTMO's price feed). |
| Pending order amended (price, SL/TP, expiry, volume) | Follower's pending order amended to match. |
| Pending order cancelled / expired | Follower's pending order cancelled. |
| Pending order filled | Follower's pending order fills on its own; the position is linked to the master position. |
| Position fully closed (manual, SL, TP, stop-out) | Follower position closed (if still open). |
| Position partially closed **manually** | Follower closes the same **percentage** of its position. |
| SL / TP amended | Follower SL/TP amended per the follower's SL/TP mode (§4). |
| Advanced (multi-level) take profit, up to 5 levels | Levels set **server-side** on the follower; level volumes scaled by the multiplier and rounded to the volume step. |
| Advanced TP level fills on master | **Not** mirrored as a partial close. The follower's own server-side level handles it, which avoids closing twice. |
| Break-even protection | Copied (trigger pips plus additional distance). |
| Trailing stop flag | Copied. |

Symbols: every symbol is copied by default. A per-follower symbol allow-list is optional.

## 3. Lot sizing

- **Fixed multiplier only:** `follower lots = master lots × multiplier` (set per follower).
- Rounded **down** to the symbol's volume step.
- If the result is below the symbol's minimum volume, the copy is **skipped** and flagged.
- If it is above the symbol's maximum volume, or above the follower's max-lot cap, it is **clamped** and flagged.

## 4. SL/TP mode (per follower)

Example: master BUY EURUSD @ 1.10000, SL 1.09800 (20 pips). Follower fills @ 1.10015.

| Mode | Follower SL | Meaning |
|---|---|---|
| **Absolute** | 1.09800 | Same price levels as the master. |
| **Relative** | 1.09815 | Same distance from the follower's **own** fill price. |

The mode applies to SL, TP, and advanced TP levels, both when an order opens and on later amendments.

Implementation note: the Open API does not accept absolute SL/TP on market orders. Market orders are therefore sent with relative SL/TP, so they are protected from the moment they fill. In Absolute mode the copier then amends the position to the exact master prices once the fill is confirmed.

## 5. Slippage and missed trades

- **Live copies:** sent as market-range orders. The broker fills only within **N pips** (per follower) of the master's fill price. Otherwise the copy is skipped and flagged.
- **Missed trades** (the master opened while the copier was off or disconnected): on reconnect, copy only if the current price is within **N pips** of the master's entry. Otherwise skip and flag.
- Closes and amendments of **already copied** trades are always reconciled on reconnect.

## 6. Risk protection (per follower)

| Guard | Behaviour |
|---|---|
| Daily loss guard | Stop copying **new** trades once the loss for the day is within a set buffer of the daily limit. Limit %, buffer, and reset time are configurable (FTMO programs differ). |
| Max loss guard | Same, measured against the overall maximum-loss limit. |
| Max lot cap | Copies above the cap are clamped. |
| Max open positions | New copies are skipped once the cap is reached. |
| Panic button | Closes all follower positions, cancels all follower pending orders, and pauses copying. |

## 7. GUI

- Copy sets: one or more masters, each with its own followers (an account belongs to one set); each set is started, stopped and paused on its own.
- Accounts: master and followers, connection status, balance and equity.
- Follower settings: multiplier, SL/TP mode, slippage pips, missed-trade pips, guards, caps, symbol filter, enable/disable.
- Live positions with the master ↔ follower mapping.
- Activity log.
- Risk meters (share of the daily and max loss limits used).
- Trade history and stats (P/L, slippage, missed copies).
- Latency stats (time from master fill to follower fill).
- Panic button.
- Minimize to the system tray, start with Windows, and reconnect automatically.

Alerts: desktop notifications, sound, and in-app (log plus status badges).

## 8. Robustness

- Follower orders are labelled with the master position ID, so the master ↔ follower mapping can be rebuilt after a restart even without the local database.
- The local SQLite database stores the position mapping, trade history, and latency data.
- Access tokens are refreshed automatically. The app reconnects with backoff and re-syncs with the server on every reconnect.

## 9. Build plan

Progress and remaining tasks are tracked in [TODO.md](TODO.md).

1. Connectivity: OAuth sign-in, listing accounts, and streaming master execution events. This step proves that FTMO accounts work through the Open API.
2. Market copy: open, close, partial close, SL/TP (both modes), multiplier, slippage limit.
3. Pending orders: limit, stop, stop-limit, amendments and cancellations, advanced TP, break-even, trailing stop.
4. Reconnect and reconcile; missed trades.
5. Risk guards, caps, panic button.
6. Tauri GUI, alerts, tray and autostart.
7. Windows installer.
