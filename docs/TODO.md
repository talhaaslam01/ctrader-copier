# TODO

Remaining work after the desktop app's first version (updated 2026-12-20). Spec: [REQUIREMENTS.md](REQUIREMENTS.md).

## 0. Validate against real FTMO events (needs an open market, done by the user)

- [ ] Run a dry run (`copier run` or the app) plus `copier watch <master login>`. **The user** places test trades on the master: market with SL/TP, limit/stop (edit, cancel), manual partial close, multi-level TP, break-even.
- [ ] Check these assumptions against the logs (`~/.local/share/ctrader-copier/events-<login>.log`, `copier.log`):
  - [ ] A master TP-level fill arrives as a closing order of type `STOP_LOSS_TAKE_PROFIT`, so it is classified as a protection reduction (not mirrored), while manual partial closes are mirrored.
  - [ ] Follower positions echo the order `label` (`cpy:<master position id>`), which the engine uses to link copies.
  - [ ] `slippageInPoints` units: assumed 1 point = 10^-digits (3 pips = 30 points on 5-digit FX).
  - [ ] Advanced TP levels: confirm whether `advancedTakeProfit` includes the final TP or only the extra levels.
- [ ] Fix whatever differs, then merge `feat/connectivity` → `feat/copy-engine` → `feat/gui` into `main`.

## 3. Pending orders

- [ ] Copy limit, stop and stop-limit orders: same entry price, volume × multiplier, `cpy:` label.
- [ ] Mirror amendments (price, SL/TP, expiry, volume), cancellations and expiries.
- [ ] Pending SL/TP: relative mode anchors to the actual fill (relative fields), absolute mode uses exact prices; advanced TP and break-even on pending orders.
- [ ] Classify master pending-order events (`ORDER_ACCEPTED` / `ORDER_REPLACED` / `ORDER_CANCELLED` / `ORDER_EXPIRED` with no open position).
- [ ] Engine + mock-server tests, including dry-run sends nothing.

## 4. Reconnect, missed trades, persistence

- [ ] Automatic reconnect with backoff on `ConnectionLost` / `ClientDisconnected` / account disconnect; re-authorize and re-subscribe.
- [ ] Re-sync on every (re)connect: reconcile master and followers, re-link copies by label (startup already does this).
- [ ] Missed trades: copy a master position opened while offline only if the price is within `missed_trade_max_pips`; otherwise skip and flag. Always reconcile closes and SL/TP of existing copies.
- [ ] Decide what to do with orphan copies (follower copy whose master position is gone): close or flag.
- [ ] Handle `AccountsTokenInvalidated` while running: refresh the token and re-authorize instead of stopping.
- [ ] Local SQLite database: activity log, trade history, latency samples.

## 5. Risk guards

- [ ] Daily loss guard and max loss guard per follower (limit %, buffer, reset time configurable); stop copying new trades when hit.
- [ ] Max open positions per follower.
- [ ] Panic button: close all follower positions, cancel follower pending orders, pause copying (with confirmation).
- [ ] Risk meters in the GUI (share of daily/max loss used, balance and equity).

## 6. Desktop app (remaining)

- [ ] Save the activity log to disk (today it is in memory only; the CLI writes `copier.log`).
- [ ] Desktop notifications and sound for failed copies, warnings and disconnects.
- [ ] System tray icon, minimize to tray, start with Windows, auto-reconnect on launch.
- [ ] Trade history and stats per follower (P/L, slippage, missed copies); latency chart.
- [ ] Equity (not just balance) on account cards.
- [ ] Store credentials and token in the OS keychain (Windows Credential Manager) instead of JSON files.
- [ ] Decide whether to keep all four color palettes (Slate·Indigo is the default).

## 7. Windows build

- [ ] Build on Windows (Rust MSVC toolchain + Node via fnm). Check that `aws-lc-rs` builds there.
- [ ] `npm run tauri build` → installer (MSI/NSIS); test on a clean Windows user profile.
- [ ] Optional: code signing.

## Housekeeping

- [ ] GitHub Actions CI: `cargo clippy`, `cargo test --workspace`, `npm test`, Playwright e2e.
