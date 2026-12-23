# CLAUDE.md

cTrader trade copier for the user's own FTMO accounts: one or more copy sets, each a master copying to its followers, through the cTrader Open API. Rust core + CLI + Tauri 2 desktop app (React, TypeScript, Mantine).

- Spec: [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md)
- Remaining work: [docs/TODO.md](docs/TODO.md). **Start here when resuming.**

## Hard rules

- **Never send or attempt any trading request** (new order, close, amend, cancel) to the user's real cTrader/FTMO accounts, not even on demo accounts. Read-only calls are fine (accounts, trader, reconcile, symbols, watching events).
- **Dry-run is the default and stays on** unless the user explicitly says otherwise. Never run `copier run --live` or click "Go live" yourself. Running the engine in dry-run against the real accounts is allowed.
- Test order-sending code only against the mock servers in `crates/copier-core/tests/` and the frontend mock backend.
- Git: work on `feat/*` branches. Merge into `main` only after tests pass and the user has validated against real accounts. Don't commit `.env`, `credentials.json` or `token.json`.
- **Push only to release or when merged into `main`**; keep feature branches local and run the tests here. CI runs on `main`, on pull requests and on demand, not on branch pushes.
- **The repo is public** (github.com/talhaaslam01/ctrader-copier). Never commit secrets or personal data. Don't put the user's real account numbers in code, docs or commit messages; tests use fictional logins (5100001, 5100002, …). Commits use the GitHub no-reply email (set in this repo's git config).

## Environment

- Fedora 44 on WSL2, login shell **fish**; WSLg shows GUI windows on the Windows desktop.
- Node via **fnm** (not dnf). In bash tool calls run `eval "$(fnm env --shell bash)"` first; the version is in `apps/desktop/.node-version`.
- WebKitGTK dev packages are installed for Tauri on Linux.
- Credentials for the CLI live in `.env` (git-ignored, see `.env.example`). The desktop app uses env vars if set, else the saved credentials (Windows Credential Manager; `credentials.json` on Linux and in portable mode).
- Data dir `~/.local/share/ctrader-copier/`: `token.json`, `credentials.json`, `copier.toml` (master/followers/names), `copier.log`, `events-<login>.log`.

## Layout

```
crates/copier-core     Open API client (TLS, protobuf framing, request matching, heartbeats, rate limit),
                       OAuth (auth.rs), session.rs (connect/authorize/merge events), copy math (copy/),
                       engine/ (classify → planner → executor, runner, settings, catalog)
crates/copier-cli      `copier` dev CLI: check, login, accounts, watch, init, run [--live]
apps/desktop           Tauri app: src-tauri/ (service.rs = testable logic, commands.rs = thin wrappers, tray.rs),
                       src/ (React UI; api/mock.ts = sample-data backend), e2e/ (Playwright)
docs/                  REQUIREMENTS.md, TODO.md
```

## Commands

```sh
cargo clippy --workspace --all-targets          # must stay warning-free
cargo test --workspace                          # Rust unit + mock-server tests (offline)
cargo test -p copier-core --test live_smoke -- --ignored   # real TLS to Spotware, no credentials

cd apps/desktop
npx tsc --noEmit && npm test                    # type-check + Vitest
SCREENSHOT_DIR=<dir> npm run e2e                # Playwright on the mock backend; saves screenshots to review UI
npm run dev                                     # UI in a browser with sample data
npx tauri build --debug --no-bundle             # desktop binary → target/debug/copier-desktop

scripts/bump-version.sh X.Y.Z                   # set the version everywhere + CHANGELOG section; merging to main releases vX.Y.Z once CI passes
                                                # (signed with the repo secret UPDATE_SIGNING_KEY, see scripts/sign-release.mjs)

# run the desktop app in WSLg with .env credentials (from repo root)
set -a; . ./.env; set +a; ./target/debug/copier-desktop   # build it with `npx tauri build --debug --no-bundle` first; a plain cargo build loads the dev server (blank "could not connect to localhost" page)
```

## How the engine works

- `classify.rs` diffs master position snapshots per execution event (it doesn't rely on exact event sequences) into Opened / Increased / Reduced / Closed / ProtectionChanged, with a cause (manual, SL/TP or TP level, stop-out, break-even).
- `planner.rs` is pure: change + follower state → actions (open / close / amend) plus notices (skipped / adjusted / info).
- `executor.rs`: in dry-run it simulates on a `FollowerBook` (negative ids); in live mode it builds the Open API requests.
- Follower orders carry the label `cpy:<master position id>`, which links copies across restarts.
- Market orders reject absolute SL/TP, so copies send relative SL/TP; absolute mode then amends after the fill.
- Master TP-level fills are not mirrored (followers have their own levels); manual partial closes are mirrored proportionally.

## UI conventions

- One theme in `src/colors.ts`: cool greys (dark mode is a dark grey, not near-black) with an indigo accent; WCAG AA enforced by `colors.test.ts`. `public/boot.js` and `tauri.conf.json` repeat the page color.
- The window has no system decorations: the header is the title bar (`data-tauri-drag-region`), above dialogs. The page scrolls in `.app-scroll`, not the window.
- The window starts hidden and is shown when the UI calls `ui_ready`.
- The tray never starts live copying itself; "Go live…" opens the app's confirmation.
- Inter font (bundled), body 15 px, sentence-case labels, color only where it carries meaning (buy/sell, warnings, dry run amber, live green).
- Accounts show the user's custom name (`[names]` in copier.toml) with the login.
- After UI changes, generate Playwright screenshots and look at them before reporting.
