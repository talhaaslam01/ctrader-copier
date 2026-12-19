//! `copier init` and `copier run`.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use copier_core::engine::planner::NoticeKind;
use copier_core::engine::settings::{CopierSettings, FollowerSettings};
use copier_core::engine::{Engine, EngineEvent, EngineSetup, FollowerAccount, Mode};
use copier_core::{AccountInfo, Environment, ServerEvent};
use tokio::sync::mpsc;

use crate::{connect_app, credentials, display, list_accounts, token};

/// Writes `copier.toml` with `master` and every other granted account as a follower.
pub async fn init(data_dir: &Path, master: i64, force: bool) -> Result<()> {
    let path = CopierSettings::path(data_dir);
    if path.exists() && !force {
        bail!("{} already exists (use --force to overwrite)", path.display());
    }
    let creds = credentials()?;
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
    let creds = credentials()?;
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

    // One connection per environment; every account authorized on its own.
    let mut env_clients = HashMap::new();
    let (merged_tx, mut merged) = mpsc::unbounded_channel::<ServerEvent>();
    let mut needed: Vec<Environment> = std::iter::once(master.environment()).chain(followers.iter().map(|(a, _)| a.environment())).collect();
    needed.dedup();
    for env in needed {
        if env_clients.contains_key(&env) {
            continue;
        }
        let (client, mut events) = connect_app(env, &creds).await?;
        let tx = merged_tx.clone();
        tokio::spawn(async move {
            while let Some(ev) = events.recv().await {
                if tx.send(ev).is_err() {
                    break;
                }
            }
        });
        env_clients.insert(env, client);
    }
    let mut clients = HashMap::new();
    for acc in std::iter::once(&master).chain(followers.iter().map(|(a, _)| a)) {
        let client = env_clients[&acc.environment()].clone();
        client
            .authorize_account(acc.ctid_trader_account_id, &token.access_token)
            .await
            .with_context(|| format!("authorizing {}", acc.label()))?;
        if let Err(e) = client.subscribe_all_execution_events(acc.ctid_trader_account_id).await {
            eprintln!("⚠ {}: extended execution events unavailable ({e})", acc.label());
        }
        clients.insert(acc.ctid_trader_account_id, client);
    }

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
    let mut engine = Engine::start(setup, out_tx).await?;

    let result = loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break Ok(()),
            ev = merged.recv() => match ev {
                Some(ev) => if let Err(e) = engine.handle(ev).await { break Err(e) },
                None => break Err(copier_core::Error::ConnectionClosed),
            },
        }
    };
    drop(engine);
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
        EngineEvent::Warning(msg) => format!("[{ts}] WARN     {msg}"),
    }
}
