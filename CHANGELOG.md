# Changelog

Versions follow [semantic versioning](https://semver.org). Each version is
released once, when it first reaches `main` (see `scripts/bump-version.sh`).

## [Unreleased]

## [0.1.0] - 2026-12-21

First version.

- Copies one FTMO master account to any number of followers through the cTrader Open API: market and pending (limit, stop, stop-limit) orders, closes, partial closes, SL/TP, multi-level TPs, break-even and trailing.
- Lot multiplier, absolute or relative SL/TP, slippage limit, max lots, symbol filter, account names.
- Dry run by default; live copying needs "Go live" and the master login.
- Automatic reconnect and re-sync: offline closes are reconciled, and trades opened while the copier was off or disconnected are copied only near the master's entry.
- A market order's SL/TP travels with the copy itself, so a live copy is protected from its fill.
- FTMO loss guards (5% daily, 10% max, configurable), max open positions, panic button, risk meters.
- Desktop app: dashboard with live balance and equity, copy settings, positions, activity log, four color palettes, notifications, sound, tray, start with Windows, update check.
- Portable builds for Windows (zip) and Linux/WSL (tar.gz), no installer; optional fully portable mode with a `data` folder next to the app. Under WSLg the app renders on the GPU, and closing the window quits (there is no tray).
- Checked in dry run against real FTMO events: market and pending orders, SL/TP changes, partial closes, TP levels, break-even, trailing stop, missed trades and loss-limit figures.
- Sign-in redirect defaults to `http://localhost:8765/callback`; the app listens on both IPv4 and IPv6 loopback so the browser redirect is captured automatically.
