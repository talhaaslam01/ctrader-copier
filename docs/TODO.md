# TODO

Remaining work after the desktop app's first version (updated 2026-12-21). Spec: [REQUIREMENTS.md](REQUIREMENTS.md).

## 0. Validate against real FTMO events

Dry-run session on 2026-12-21 (US100.cash, FTMO demo): `copier run` + `copier watch` on the master and the follower (the follower watcher stayed silent throughout).

- [x] Market order with SL/TP, SL/TP changes, manual partial close, full close, TP level + final TP, limit (edit, SL/TP added/changed, cancel), stop (cancel), limit that filled, SL hit, trade opened while the copier was off.
- [x] A master TP-level fill arrives as a closing order of type `STOP_LOSS_TAKE_PROFIT` (classified as a protection reduction, not mirrored); manual partial closes are `MARKET` closing orders (mirrored).
- [x] `advancedTakeProfit` holds only the extra levels; the final TP stays in `takeProfit` (as a separate `STOP_LOSS_TAKE_PROFIT` order).
- [x] Pending orders: `ORDER_ACCEPTED` already carries `positionId`; edits (price, relative SL/TP) arrive as `ORDER_REPLACED`; a fill arrives as `ORDER_FILLED` with the position.
- [x] A market order's SL/TP arrives ~2 ms after the fill (separate server `STOP_LOSS_TAKE_PROFIT` order); live copies get it through the post-fill amend.
- [x] Loss guards: day starts at Prague midnight; start-of-day balance from today's deals matched the deals exactly (−0.30 on the master); follower floors 95,000 / 90,000 on a 100,000 account.
- Fixed during the session: a manual close of a position with SL/TP reports volume 0 with status `CREATED` (cause was reported as SL/TP, one event late); trades opened while the copier was off were not checked at start-up.
- [x] Break-even and trailing: setting them on the master is copied; the master's `TRAILING_SL_CHANGED` moves are not mirrored (the copy trails on its own). When break-even triggers, the server sends `ORDER_REPLACED` (SL at entry, break-even and trailing removed) *before* `BREAK_EVEN_TRIGGERED`, now recognised as the break-even firing; the copy's SL is moved to its own entry at the same moment (no longer left to the copy's own trigger).
- [ ] Needs live copying (user's decision): follower positions and pending copies echo the `cpy:` label; `slippageInPoints` units (assumed 1 point = 10^-digits).
- [x] The master's market-order SL/TP (distances on the order) is known from the fill, so the copy's market order carries it: protected from its fill, and the server's SL/TP update right after changes nothing.
- [x] Dry run: a master TP-level fill also fills the simulated copy's own matching level, so the final close shows only what is left.
- [x] Merged into `main` after the user's validation (v0.1.0).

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
- [x] SQLite database for trade history and latency samples (`history.db`, see step 6).

## 5. Risk guards (done on `feat/risk-guards`)

- [x] Daily and max loss guards per follower, FTMO 2-step defaults (daily floor = balance at Prague midnight − 5% of the account size; max floor = account size − 10%, static). The account size is `account_size` if set, else the account's first deposit (cash-flow history from its registration); the start-of-day balance comes from today's closing deals and cash operations, 1% buffer, day resets at midnight Prague time (EU DST rules, `risk.rs`). Stops copying new trades; closes and SL/TP updates still go through.
- [x] Equity = balance + unrealized P/L; start-of-day balance from the first close of the day; refreshed every 15 s.
- [x] Max open positions per follower.
- [x] Panic button: closes copier-managed follower positions, cancels pending copies, pauses copying until restart (with confirmation; simulated in dry run).
- [x] Risk meters on the dashboard.
- [x] Disabling a limit/slippage/missed-trade setting now persists (`"off"` in copier.toml).

## 6. Desktop app (remaining)

- [x] Save the activity log to disk (`activity.jsonl`, done in step 4).
- [x] Desktop notifications and sound for failed copies, warnings (guards, panic) and disconnects (toggles in Settings).
- [x] System tray icon (show/quit), keep running in the tray when the window is closed, start with Windows. Auto-reconnect is done (step 4).
- [x] Trade history and stats per follower (P/L, slippage, missed copies); latency chart. Since v0.3.0 the closed trades and P/L come from cTrader's deal list (`trades.rs`), copies linked by the `cpy:` deal label; `history.db` adds slippage, latency and missed copies.
- [x] Dashboard account cards combine balance, equity, today's P/L and the FTMO meters for every account (master included), computed by the account monitor whether the copier runs or not. History page with live/dry-run, follower and period filters; records in `history.db` (`history.rs`). P/L comes from the copies' closing deals; copies that closed while the copier was off are marked without a result.
- [x] Equity (not just balance) on account cards, updated live: an account monitor (its own read-only connection) polls unrealized P/L every second and takes balance changes from trader updates and deals.
- [x] Credentials and token in the Windows Credential Manager (`secrets.rs`; files in portable mode and on Linux).
- [x] One theme, Slate · Indigo with a dark grey dark mode (`colors.ts`); own title bar and scrollbars.
- [x] Tray shows what runs and starts/stops sets; single instance; window shown only once loaded.
- [ ] **User:** check on Windows: title bar (drag, resize, snap), tray dot and menu, Credential Manager entries, no dark start.

## 7. Windows build

- [x] Builds on Windows (GitHub Actions `windows-latest`, ~5 min): `aws-lc-rs` builds fine with NASM set up.
- [x] Portable release instead of installers: `cTrader-Copier-<version>-portable-windows-x64.zip` (exe + README) with SHA-256, built in CI and published by release.yml. Optional portable data mode (`data` folder next to the exe).
- [x] Portable Linux/WSL release (`…-portable-linux-x64.tar.gz`, built on Ubuntu 22.04) published alongside Windows; under WSL the web view renders on the GPU (WSLg d3d12), and the app runs without a tray if none is available.
- [ ] **User:** run the portable build on Windows: sign-in, accounts, dry run (not code-signed; unblock the zip or "Run anyway").
- [ ] Optional: code signing (removes the SmartScreen warning; needs a certificate).

## Housekeeping

- [x] Versioning: single version in Cargo.toml, `scripts/bump-version.sh`, CHANGELOG.md; release `vX.Y.Z` is published once per version on merge to `main`.
- [x] Automatic updates for the portable app (`self_update.rs`): signed releases, installed in the background, used from the next start. tauri-plugin-updater only supports installers.
- [ ] **User:** back up the signing key and check the first real update (0.5.0 → next).
- [x] GitHub Actions: CI on `main`, pull requests and on demand (clippy, Rust tests, frontend tests, e2e, portable Windows and Linux builds); the release runs after CI has passed on `main` and publishes the archives CI built (`.github/workflows/`). Pushing workflow files needs the `workflow` scope on the gh token.
