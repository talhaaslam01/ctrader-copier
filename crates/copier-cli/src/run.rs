//! `copier init` and `copier run`.

use std::io::Write as _;
use std::path::Path;

use anyhow::{Context, Result, bail};
use copier_core::engine::planner::NoticeKind;
use copier_core::engine::settings::{CopierSettings, FollowerSettings};
use copier_core::engine::{Engine, EngineEvent, EngineSetup, FollowerAccount, Mode, runner};
use copier_core::history::History;
use copier_core::session::Session;
use tokio::sync::mpsc;

use crate::{credentials, display, list_accounts, token};

/// Writes `copier.toml` with `master` and every other granted account as a follower.
pub async fn init(data_dir: &Path, master: i64, force: bool) -> Result<()> {
    let path = CopierSettings::path(data_dir);
    if path.exists() && !force {
        bail!("{} already exists (use --force to overwrite)", path.display());
    }
    let creds = credentials(data_dir)?;
    let token = token(data_dir, &creds).await?;
    let accounts = list_accounts(&creds, &token).await?;
    if !accounts.iter().any(|a| a.trader_login == Some(master)) {
        bail!("account {master} not found – run `copier accounts`");
    }
    let followers: Vec<FollowerSettings> = accounts
        .iter()
        .filter_map(|a| a.trader_login)
        .filter(|login| *login != master)
        .map(FollowerSettings::new)
        .collect();
    let settings = CopierSettings::single(master, followers);
    settings.validate()?;
    settings.save(data_dir)?;
    println!("✔ Wrote {}", path.display());
    println!("  master: {master}");
    for f in &settings.sets[0].followers {
        println!("  follower: {} (multiplier {}, {:?} SL/TP)", f.login, f.multiplier, f.sl_tp_mode);
    }
    println!("Edit the file to adjust multipliers, SL/TP mode, slippage and caps, then run `copier run`.");
    Ok(())
}

pub async fn run(data_dir: &Path, live: bool, set: Option<i64>) -> Result<()> {
    let all = CopierSettings::load(data_dir)?;
    let settings = match (set, all.sets.as_slice()) {
        (Some(master), _) => all.set(master).cloned().with_context(|| format!("there is no copy set with master {master}"))?,
        (None, [only]) => only.clone(),
        (None, []) => bail!("copier.toml has no copy sets"),
        (None, sets) => {
            let masters: Vec<String> = sets.iter().map(|s| s.master.to_string()).collect();
            bail!("copier.toml has {} copy sets; choose one with --set <master login> ({})", sets.len(), masters.join(", "))
        }
    };
    let creds = credentials(data_dir)?;
    let token = token(data_dir, &creds).await?;
    let accounts = list_accounts(&creds, &token).await?;
    let resolved = settings.resolve(&accounts)?;
    let mode = if live { confirm_live(settings.master)? } else { Mode::DryRun };

    let session = Session::open(&creds, &token, &resolved.all()).await.context("connecting the accounts")?;
    for w in &session.warnings {
        eprintln!("⚠ {w}");
    }
    let Session { clients, events, .. } = session;

    let setup = EngineSetup {
        mode,
        master_account_id: resolved.master.ctid_trader_account_id,
        master_login: settings.master,
        followers: resolved
            .followers
            .iter()
            .map(|(a, s)| FollowerAccount { account_id: a.ctid_trader_account_id, login: s.login, settings: s.clone() })
            .collect(),
        clients,
    };

    std::fs::create_dir_all(data_dir)?;
    let log_path = data_dir.join("copier.log");
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(&log_path)?;
    let history = match History::open(data_dir) {
        Ok(h) => Some(h),
        Err(e) => {
            eprintln!("⚠ trade history unavailable: {e}");
            None
        }
    };
    let follower_logins: Vec<i64> = setup.followers.iter().map(|f| f.login).collect();

    banner(mode);
    println!("Activity is also appended to {}. Press Ctrl+C to stop.\n", log_path.display());
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let engine = Engine::start(setup, out_tx).await?;
    if let Some(h) = &history
        && let Err(e) = h.reconcile_at_start(&engine.snapshot(), &follower_logins, now_ms())
    {
        eprintln!("⚠ trade history: {e}");
    }
    // Events print as they come; copy records go to the history database.
    let printer = tokio::spawn(async move {
        while let Some(ev) = out.recv().await {
            if let EngineEvent::History { record } = &ev {
                if let Some(h) = &history {
                    let _ = h.record(record);
                }
                continue;
            }
            let line = format_event(&ev);
            println!("{line}");
            let _ = writeln!(log, "{line}");
        }
    });

    let connector = copier_core::session::SessionConnector { data_dir: data_dir.to_path_buf(), creds: creds.clone(), accounts: resolved.all() };
    let result = runner::spawn_supervised(engine, events, connector, None)
        .run_until(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await;
    let _ = printer.await;
    result.context("copier stopped")?;
    println!("Stopped.");
    Ok(())
}

/// Live mode needs `--live` *and* typing the master login, so it can't be
/// switched on by accident or by a script.
fn confirm_live(master_login: i64) -> Result<Mode> {
    println!("\n⚠  LIVE MODE: real orders will be sent to the follower accounts.");
    print!("Type the master login ({master_login}) to confirm: ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    if line.trim() != master_login.to_string() {
        bail!("confirmation did not match – not starting");
    }
    Ok(Mode::Live)
}

fn banner(mode: Mode) {
    match mode {
        Mode::DryRun => {
            let lines = ["DRY RUN — nothing is sent to the follower accounts.", "Lines marked DRY-RUN show what the copier WOULD do."];
            let width = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) + 4;
            println!("\n┌{}┐", "─".repeat(width));
            for l in lines {
                println!("│  {l}{}│", " ".repeat(width - 2 - l.chars().count()));
            }
            println!("└{}┘\n", "─".repeat(width));
        }
        Mode::Live => println!("\n*** LIVE COPYING — orders are being sent to follower accounts ***\n"),
    }
}

fn format_event(ev: &EngineEvent) -> String {
    let ts = display::timestamp();
    match ev {
        EngineEvent::Started { mode, master_login, followers, master_positions, linked_positions } => format!(
            "[{ts}] START    {} master {master_login} → followers {followers:?}; {master_positions} open master position(s), {linked_positions} existing copies",
            if *mode == Mode::Live { "LIVE" } else { "dry-run" },
        ),
        EngineEvent::MasterChange { description } => format!("[{ts}] MASTER   {description}"),
        EngineEvent::Action { mode, login, description } => {
            format!("[{ts}] {:<8} {login}  {description}", if *mode == Mode::Live { "SENT" } else { "DRY-RUN" })
        }
        EngineEvent::ActionFailed { login, description, error } => format!("[{ts}] FAILED   {login}  {description} → {error}"),
        EngineEvent::Notice { login, kind, message } => {
            let tag = match kind {
                NoticeKind::Skipped => "SKIP",
                NoticeKind::Adjusted => "ADJUST",
                NoticeKind::Info => "INFO",
            };
            format!("[{ts}] {tag:<8} {login}  {message}")
        }
        EngineEvent::FollowerFilled { login, master_position_id, position_id, latency_ms } => format!(
            "[{ts}] FILLED   {login}  #{position_id} (copy of master #{master_position_id}){}",
            latency_ms.map_or(String::new(), |ms| format!(", {ms} ms after master"))
        ),
        EngineEvent::Warning { message } => format!("[{ts}] WARN     {message}"),
        EngineEvent::Reconnecting { attempt, delay_secs, reason } => {
            format!("[{ts}] RECONN   connection lost ({reason}); attempt {attempt} in {delay_secs}s")
        }
        EngineEvent::Reconnected { attempts } => format!("[{ts}] RECONN   reconnected after {attempts} attempt(s) and re-synced"),
        EngineEvent::History { .. } => String::new(), // stored, not printed
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}
