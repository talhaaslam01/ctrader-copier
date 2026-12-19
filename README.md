# cTrader Trade Copier

Copies trades from one FTMO cTrader account (master) to others (followers) through the cTrader Open API. See [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md) for the full spec and build plan.

## Status

| Milestone | State |
|---|---|
| 1. Connectivity: OAuth, accounts, live event stream | Built. Sign-in and accounts confirmed on real accounts; trade events still to be recorded once markets open |
| 2. Market copy engine (open, close, partial close, SL/TP, TP levels, break-even) | Built and tested against a fake server. **Runs in dry-run by default** |
| 3–5. Pending orders, reconnect/missed trades, risk guards | Not started |
| 6–7. Tauri GUI, installer | Not started |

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
docs/                Requirements
```

## Setup

1. Copy `.env.example` to `.env` and fill in your Open API client ID, client secret and redirect URI. `.env` is git-ignored.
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

The access token lives in `token.json` in the data directory and is refreshed automatically. If you buy a new FTMO account later, run `copier login` again to grant access to it.

## Step 2: run the copier (dry-run)

```sh
copier init --master 5100001   # writes copier.toml (every other account becomes a follower)
copier run                     # DRY-RUN: shows what it would do, sends nothing
```

`copier.toml` is in the data directory. It sets each follower's multiplier, `sl_tp_mode` (`relative` or `absolute`), `max_slippage_pips`, an optional `max_lots` cap and an optional `symbols` list.

**Dry-run is the default and cannot be switched off from the settings file.** Sending real orders takes `copier run --live` *plus* typing the master login at the prompt.

In dry-run, each master trade prints `DRY-RUN` lines describing exactly what the follower would receive. Activity is also appended to `copier.log`.

## Tests

```sh
cargo test --workspace                                       # unit, mock-server and engine tests (offline)
cargo test -p copier-core --test live_smoke -- --ignored     # real TLS handshake with Spotware (no credentials needed)
```
