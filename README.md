# cTrader Trade Copier

Copies trades from one FTMO cTrader account (master) to others (followers) through the cTrader Open API. See [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md) for the full spec and build plan.

## Status

Version 0.5.0. Every part is tested against a fake Open API server, and the copier was checked in **dry run** against real FTMO events (US100.cash, 2026-12-21). Live copying has not been exercised on real accounts yet. See [docs/TODO.md](docs/TODO.md).

| Milestone | State |
|---|---|
| 1. Connectivity: OAuth, accounts, live event stream | Done; checked on real accounts |
| 2. Market copy engine (open, close, partial close, SL/TP, TP levels, break-even, trailing) | Done; checked in dry run on real events. **Runs in dry run by default** |
| 3. Pending orders (limit, stop, stop-limit) | Done; checked in dry run on real events |
| 4. Reconnect, re-sync, missed trades, saved activity log | Done; missed trades checked on a real account |
| 5. Risk guards (FTMO loss limits, position cap, panic button, risk meters) | Done; loss-limit figures checked on real accounts |
| 6. Desktop app (Tauri + React + Mantine) | Done: copy sets (several masters, each run on its own), dashboard with one card per account (balance, today's P/L, FTMO limits), copy settings, positions, trade history from cTrader (P/L, slippage, latency, missed copies), activity, alerts, tray controls, automatic updates |
| 7. Windows and Linux/WSL builds | Portable zip and tar.gz, published on every new version |

## Layout

```
crates/copier-core   Open API client, OAuth, copy calculations (no UI)
  proto/             Spotware's Open API .proto files (MIT, vendored)
  src/client.rs      TLS connection, request/response matching, heartbeats, rate limit
  src/auth.rs        cTrader ID OAuth flow and token storage
  src/api.rs         Typed calls (accounts, trader, reconcile, symbols, …)
  src/copy/          Lot sizing, SL/TP absolute/relative, advanced TP scaling
  src/engine/        Copy engine: classify master changes → plan → simulate (dry-run) or send (live)
crates/copier-cli    Developer CLI (`copier`) used for the step-1 connection test
apps/desktop         Desktop app
  src/               React + TypeScript + Mantine UI (src/api/mock.ts = sample-data backend)
  src-tauri/         Tauri 2 backend (service.rs holds the logic, commands.rs exposes it)
  e2e/               Playwright check of every page (mock backend, saves screenshots)
docs/                Requirements
```

## Setup

1. Copy `.env.example` to `.env` and fill in your Open API client ID and client secret. `.env` is git-ignored. The redirect URI defaults to `http://localhost:8765/callback`; register that address on your Open API application (or set `CTRADER_REDIRECT_URI` to one you registered).
2. Build: `cargo build --release`. The binary is `target/release/copier`. No `protoc` install is needed.

## Step 1: connect your FTMO accounts

```sh
copier check            # network + app credentials, no login needed
copier login            # browser sign-in; grant access to ALL your FTMO accounts
copier accounts         # lists login, environment, HEDGED/NETTED, balance
copier watch <login>    # live events from one account; Ctrl+C to stop
```

While `watch` runs on the master account, place and manage a few trades in cTrader:
- a market order with SL/TP
- a limit order and a stop order (then edit and cancel them)
- a manual partial close
- a trade with multiple TP levels (Advanced Take Profit)
- a break-even setting

Each event is printed and also appended to `events-<login>.log` in the data directory. The copy engine is built against these real event sequences.

The access token lives in `token.json` in the data directory (Windows: in the Credential Manager) and is refreshed automatically. If you buy a new FTMO account later, run `copier login` again to grant access to it.

## Step 2: run the copier (dry-run)

```sh
copier init --master <login>   # writes copier.toml (one copy set: every other account becomes a follower)
copier run                     # DRY-RUN: shows what it would do, sends nothing
copier run --set <login>       # with several copy sets: which one (by its master's login)
```

`copier.toml` is in the data directory. It holds one or more copy sets (`[[sets]]`, each a master with its `[[sets.followers]]`); an account can be in one set only. Each follower has a multiplier, `sl_tp_mode` (`relative` or `absolute`), `max_slippage_pips`, an optional `max_lots` cap, an optional `symbols` list and its FTMO loss limits. Files written by older versions (a single `master`) are read as one set.

**Dry-run is the default and cannot be switched off from the settings file.** Sending real orders takes `copier run --live` *plus* typing the master login at the prompt.

In dry-run, each master trade prints `DRY-RUN` lines describing exactly what the follower would receive. Activity is also appended to `copier.log`.

## Desktop app

Requirements: Rust, Node (via fnm, version in `apps/desktop/.node-version`), and on Linux/WSL the WebKitGTK packages (`webkit2gtk4.1-devel openssl-devel libappindicator-gtk3-devel librsvg2-devel libxdo-devel` on Fedora).

```sh
cd apps/desktop
npm install
npm run tauri dev          # run the app with hot reload
npm run tauri build        # release build (portable exe in target/release; installers are off)
npm run dev                # UI only, in a browser, with sample data (nothing connects to cTrader)
```

The app keeps its credentials, token and `copier.toml` in the same data directory as the CLI.
- **Credentials:** environment variables (`.env`) take priority. Otherwise enter them under **Settings**. On Windows they (and the sign-in token) are kept in the Windows Credential Manager; elsewhere, and in portable mode, in owner-only files (`credentials.json`, `token.json`).
- **Copy sets:** each set (a master and its followers) is started, stopped and paused (panic) on its own, in dry run or live.
- **Dry-run first:** **Start dry run** is the normal start. **Go live…** asks for an explicit confirmation before a set sends real orders.

## Versions and releases

- The version lives in the workspace `Cargo.toml` (the app, CLI and `package.json` follow it). Changes are recorded in [CHANGELOG.md](CHANGELOG.md).
- To release: `scripts/bump-version.sh 0.2.0`, move the notes under the new heading in `CHANGELOG.md`, commit, and merge to `main`. GitHub Actions builds the portable Windows and Linux apps and publishes release `v0.2.0` (zip, tar.gz, checksums, signatures) with those notes. Each version is released only once.
- Releases are portable, no installer:
  - **Windows:** extract the zip and run `cTrader Copier.exe`.
  - **Linux / WSL:** extract the tar.gz and run `./ctrader-copier` (needs WebKitGTK 4.1; under WSL it renders on the GPU through WSLg).
  - Settings live in the per-user data folder, or in a `data` folder next to the app if you create one (portable mode).
- Releases are signed with an Ed25519 key. The public half is `crates/copier-core/update-public-key.pem`; the private half is the repository secret `UPDATE_SIGNING_KEY`. If it is lost, installed apps can't verify new releases and the next version has to be downloaded by hand.
- The app checks GitHub for a newer release once a day (and from Settings → About & updates), verifies its signature and puts it in place in the background; it is used from the next start.
- CI (clippy, all tests, the browser tests, portable Windows and Linux builds) runs on `main`, on pull requests, and on demand (`gh workflow run CI --ref <branch>`), not on every push. A release publishes the archives CI built.

## Tests

```sh
cargo test --workspace                                       # unit, mock-server and engine tests (offline)
cargo test -p copier-core --test live_smoke -- --ignored     # real TLS handshake with Spotware (no credentials needed)
cd apps/desktop && npm test                                  # UI unit/component tests (Vitest)
cd apps/desktop && npm run e2e                               # every page in a real browser (Playwright, mock backend)
```
