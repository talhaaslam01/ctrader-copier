# TODO

Remaining work after the desktop app's first version (updated 2026-12-20). Spec: [REQUIREMENTS.md](REQUIREMENTS.md).

## 0. Validate against real FTMO events (needs an open market, done by the user)

- [ ] Run a dry run (`copier run` or the app) plus `copier watch <master login>`. **The user** places test trades on the master: market with SL/TP, limit/stop (edit, cancel), manual partial close, multi-level TP, break-even.
- [ ] Check these assumptions against the logs (`~/.local/share/ctrader-copier/events-<login>.log`, `copier.log`):
  - [ ] A master TP-level fill arrives as a closing order of type `STOP_LOSS_TAKE_PROFIT`, so it is classified as a protection reduction (not mirrored), while manual partial closes are mirrored.
  - [ ] Follower positions echo the order `label` (`cpy:<master position id>`), which the engine uses to link copies.
  - [ ] `slippageInPoints` units: assumed 1 point = 10^-digits (3 pips = 30 points on 5-digit FX).
  - [ ] Advanced TP levels: confirm whether `advancedTakeProfit` includes the final TP or only the extra levels.
  - [ ] Pending orders: a new master limit/stop order arrives as `ORDER_ACCEPTED` with `positionId` already set (copies are labelled with it); edits arrive as `ORDER_REPLACED`; a fill arrives as `ORDER_FILLED` with the opened position.
  - [ ] Follower pending copies echo the `cpy:` label on their orders.
  - [ ] Loss guards: compare the dashboard's equity, start-of-day balance and limit floors with FTMO's account metrics.
- [ ] Fix whatever differs, then merge `feat/connectivity` → `feat/copy-engine` → `feat/gui` into `main`.

## 3. Pending orders (done on `feat/pending-orders`, pending real-market validation)

- [x] Copy limit, stop and stop-limit orders: same entry price, volume × multiplier, `cpy:` label.
- [x] Mirror amendments (price, SL/TP, expiry, volume), cancellations, expiries and rejections.
- [x] Pending SL/TP: relative mode anchors to the actual fill (relative fields), absolute mode uses exact prices; advanced TP and break-even on pending orders.
- [x] Classify master pending-order events (`MasterOrders` in classify.rs).
- [x] A filled master pending order does not trigger a market copy when the follower has a pending copy or already-filled position.
- [x] Dry-run simulates the copy filling with the master; the Positions page lists pending orders and their copies.
- [x] Engine + mock-server tests, including dry-run sends nothing.

## 4. Reconnect, missed trades, persistence (done on `feat/reconnect`)

- [x] Automatic reconnect with backoff (1, 2, 5, 10, 30, then every 60 s) on connection loss, client/account disconnects; re-authorize and re-subscribe (`runner::spawn_supervised` + `SessionConnector`).
- [x] Re-sync on every reconnect (`Engine::resync`): followers re-read, offline closes/partial closes/SL-TP changes applied (partial closes by target size, not percentage).
- [x] Missed trades (opened while the copier was off or disconnected): at start-up and on every re-sync, copied only if the latest tick is within `missed_trade_max_pips` (default 3) of the master's entry; otherwise skipped with the distance. Pending orders placed meanwhile are copied as they are.
- [x] Orphan copies (master position/order gone) are closed/cancelled at startup and after re-sync (closes always reconcile).
- [x] `AccountsTokenInvalidated` while running: token is force-refreshed and accounts re-authorized; stops only if the refresh is refused.
- [x] The desktop app saves its activity log to `activity.jsonl` and reloads it on startup.
- [ ] SQLite database for trade history and latency samples (moved to step 6 together with history/stats).

## 5. Risk guards (done on `feat/risk-guards`)

- [x] Daily and max loss guards per follower, FTMO 2-step defaults (5% daily from the start-of-day balance, 10% max, of `account_size`), 1% buffer, day resets at midnight Prague time (EU DST rules, `risk.rs`). Stops copying new trades; closes and SL/TP updates still go through.
- [x] Equity = balance + unrealized P/L; start-of-day balance from the first close of the day; refreshed every 15 s.
- [x] Max open positions per follower.
- [x] Panic button: closes copier-managed follower positions, cancels pending copies, pauses copying until restart (with confirmation; simulated in dry run).
- [x] Risk meters on the dashboard.
- [x] Disabling a limit/slippage/missed-trade setting now persists (`"off"` in copier.toml).

## 6. Desktop app (remaining)

- [x] Save the activity log to disk (`activity.jsonl`, done in step 4).
- [x] Desktop notifications and sound for failed copies, warnings (guards, panic) and disconnects (toggles in Settings).
- [x] System tray icon (show/quit), keep running in the tray when the window is closed, start with Windows. Auto-reconnect is done (step 4).
- [ ] Trade history and stats per follower (P/L, slippage, missed copies); latency chart.
- [x] Equity (not just balance) on account cards.
- [ ] Store credentials and token in the OS keychain (Windows Credential Manager) instead of JSON files.
- [ ] Decide whether to keep all four color palettes (Slate·Indigo is the default).

## 7. Windows build

- [x] Builds on Windows (GitHub Actions `windows-latest`, ~5 min): `aws-lc-rs` builds fine with NASM set up.
- [x] Portable release instead of installers: `cTrader-Copier-<version>-portable-windows-x64.zip` (exe + README) with SHA-256, built in CI and published by release.yml. Optional portable data mode (`data` folder next to the exe).
- [x] Portable Linux/WSL release (`…-portable-linux-x64.tar.gz`, built on Ubuntu 22.04) published alongside Windows; under WSL the web view renders on the GPU (WSLg d3d12), and the app runs without a tray if none is available.
- [ ] **User:** run the portable build on Windows: sign-in, accounts, dry run (not code-signed; unblock the zip or "Run anyway").
- [ ] Optional: code signing (removes the SmartScreen warning; needs a certificate).

## Housekeeping

- [x] Versioning: single version in Cargo.toml, `scripts/bump-version.sh`, CHANGELOG.md; release `vX.Y.Z` is published once per version on merge to `main`.
- [x] Update check in the app (GitHub releases API, daily + manual, download link). Optional later: signed auto-install with tauri-plugin-updater (needs a signing key as a repo secret).
- [x] GitHub Actions: CI on every push (clippy, Rust tests, frontend tests, e2e, Windows installer build) and a Windows release on every merge to `main` (`.github/workflows/`). Pushing workflow files needs the `workflow` scope on the gh token.
