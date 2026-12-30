# Changelog

Versions follow [semantic versioning](https://semver.org). Each version is
released once, when it first reaches `main` (see `scripts/bump-version.sh`).

## [Unreleased]

## [0.7.1] - 2026-12-30

- Accounts opened today: the first deposit no longer counts as "Realized today", and the daily loss limit is measured from it instead of from zero (the daily loss guard could not trip on an account's first day).

## [0.7.0] - 2026-12-28

- The sidebar can be collapsed to icons (button at the top left); the app remembers it.
- Trade history: each trade shows how far it went in pips or points instead of its costs. Pick one account to see its total costs under Net P/L.

## [0.6.0] - 2026-12-24

- Account cards show how far open positions are in profit or loss, per symbol: pips for FX, points for indices, metals, crypto and oil (cTrader's own pip for each symbol).
- "Realized today" on the cards counts closed trades only and no longer moves while a trade is open. The loss meters still follow equity, like FTMO.
- Back and forward buttons at the top left of the window.
- Opened from the tray, the app starts on the dashboard.
- No browser menu on right-click, except in text fields and on selected text (cut, copy, paste).

## [0.5.0] - 2026-12-24

- One theme: cool greys with the indigo accent. Dark mode is a dark grey instead of near-black; the other palettes are gone.
- The title bar (minimize, maximize, close) and the scrollbars are part of the app's design. The page scrolls below the title bar.
- Tray: a dot on the icon shows that copying is on (green: live, amber: dry run), the tooltip says how many sets run, and the menu starts and stops each set. "Go live…" in the menu opens the app's confirmation. The window opens with a short animation.
- Updates install themselves: new versions are downloaded in the background, checked against a built-in signing key, and used from the next start. The app never restarts on its own; "Restart to update" works once the copier is stopped. Can be turned off in Settings.
- Windows: the sign-in token and the Open API client secret are kept in the Windows Credential Manager. Existing files are moved there on first start (going back to 0.4.0 then needs a new sign-in). Portable mode (a `data` folder next to the app) keeps files.
- No dark, empty window at start: it appears once the app has loaded.
- Opening the app again shows the running window instead of starting a second copy.

## [0.4.0] - 2026-12-23

- Copy sets: configure several masters, each with its own followers (an account can be in one set). Each set is started, stopped and paused on its own, in dry run or live; the header shows what runs. Older settings files are read as one set. CLI: `copier run --set <master login>`.
- Copy settings redesigned around sets: the main follower settings in a compact table, everything else in a follower dialog.
- Going live asks for a confirmation instead of typing the master login.
- Cream · Lavender theme: creamy pastel light mode and a deeper, near-black dark mode with pastel accents (the earlier palettes stay available). New app logo.
- No white flash on start-up; loading skeletons instead of empty pages.
- The FTMO day reset is shown in your local time (it still follows midnight Prague time, like FTMO).
- Narrower bars in the latency chart.

## [0.3.0] - 2026-12-22

- Trade history comes from cTrader's own deal history: every closed trade on the master and the followers with its net P/L (after commission and swap), for today or the last 7 days. Copies are linked to their master trade through the order label, so copies closed while the copier was off and manual trades on a follower count too. Slippage, latency and missed copies still come from the copier's records.
- Dashboard: one card per account, master included, with balance, equity, today's P/L (closed and open) and both FTMO loss meters, shown whether the copier runs or not. The running copier's guard shows on the follower's card.

## [0.2.0] - 2026-12-21

- Trade history: a History page with every copy and its result (net P/L after commission and swap, slippage against the master's fill, copy latency), master trades that were not copied and why, per-follower stats and a latency chart; live and dry run kept apart. Stored in `history.db` in the data folder.
- Loss limits follow FTMO exactly: the account size is the account's first deposit (from cTrader) unless set, so the 10% max loss stays fixed instead of moving with the balance at start; the start-of-day balance also counts deposits and withdrawals. The risk meters show the account size and where it came from.
- Requests that cTrader rate-limits are retried after the wait it asks for.
- Stop takes effect at once (it no longer waits for a balance refresh or a reconnect attempt), shows "Stopping…" right away, and also cancels a start that is still connecting.
- Releases are published only after CI has passed on `main`.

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
