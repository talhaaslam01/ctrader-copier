//! `copier init` and `copier run`.

use std::io::Write as _;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use copier_core::engine::planner::NoticeKind;
use copier_core::engine::settings::{CopierSettings, FollowerSettings};
use copier_core::engine::{Engine, EngineEvent, EngineSetup, FollowerAccount, Mode, runner};
use copier_core::session::Session;
use copier_core::AccountInfo;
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
    let settings = CopierSettings { master, followers };
    settings.validate()?;
    std::fs::create_dir_all(data_dir)?;
    std::fs::write(&path, settings.to_commented_toml())?;
    println!("✔ Wrote {}", path.display());
    println!("  master: {master}");
    for f in &settings.followers {
        println!("  follower: {} (multiplier {}, {:?} SL/TP)", f.login, f.multiplier, f.sl_tp_mode);
    }
    println!("Edit the file to adjust multipliers, SL/TP mode, slippage and caps, then run `copier run`.");
    Ok(())
}

pub async fn run(data_dir: &Path, live: bool) -> Result<()> {
    let settings = CopierSettings::load(data_dir)?;
    let creds = credentials(data_dir)?;
    let token = token(data_dir, &creds).await?;
    let accounts = list_accounts(&creds, &token).await?;
    let find = |login: i64| -> Result<AccountInfo> {
        accounts
            .iter()
            .find(|a| a.trader_login == Some(login))
            .cloned()
            .ok_or_else(|| anyhow!("account {login} from copier.toml is not accessible – run `copier login`"))
    };
    let master = find(settings.master)?;
    let followers: Vec<(AccountInfo, FollowerSettings)> = settings
        .followers
        .iter()
        .filter(|f| f.enabled)
        .map(|f| Ok((find(f.login)?, f.clone())))
        .collect::<Result<_>>()?;
    if followers.is_empty() {
        bail!("no enabled followers in copier.toml");
    }

    let mode = if live { confirm_live(settings.master)? } else { Mode::DryRun };

    let mut all = vec![master.clone()];
    all.extend(followers.iter().map(|(a, _)| a.clone()));
    let session = Session::open(&creds, &token, &all).await.context("connecting the accounts")?;
    for w in &session.warnings {
        eprintln!("⚠ {w}");
    }
    let Session { clients, events, .. } = session;

    let setup = EngineSetup {
        mode,
        master_account_id: master.ctid_trader_account_id,
        master_login: settings.master,
        followers: followers
            .iter()
            .map(|(a, s)| FollowerAccount { account_id: a.ctid_trader_account_id, login: s.login, settings: s.clone() })
            .collect(),
        clients,
    };

    std::fs::create_dir_all(data_dir)?;
    let log_path = data_dir.join("copier.log");
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(&log_path)?;
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let printer = tokio::spawn(async move {
        while let Some(ev) = out.recv().await {
            let line = format_event(&ev);
            println!("{line}");
            let _ = writeln!(log, "{line}");
        }
    });

    banner(mode);
    println!("Activity is also appended to {}. Press Ctrl+C to stop.\n", log_path.display());
    let engine = Engine::start(setup, out_tx).await?;

    let result = runner::spawn(engine, events, None)
        .run_until(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await;
    let _ = printer.await;
    result.context("copier stopped (automatic reconnect comes in milestone 4)")?;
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
    }
}
