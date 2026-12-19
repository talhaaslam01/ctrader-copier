//! Developer CLI for the cTrader copier.
//!
//! Milestone 1 (connectivity) commands:
//!   copier check      – verify network + app credentials (no login needed)
//!   copier login      – sign in with cTrader ID and store the token
//!   copier accounts   – list granted accounts with balance and type
//!   copier watch      – stream live execution events from an account
//!
//! Milestone 2 (copy engine):
//!   copier init       – write copier.toml (master + followers)
//!   copier run        – run the copier (DRY-RUN unless --live)

mod display;
mod run;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand};
use copier_core::auth::{self, Scope, TokenSet, TokenStore};
use copier_core::copy::SymbolSpec;
use copier_core::{AccountInfo, AppCredentials, Client, ClientConfig, Environment, EventReceiver, ServerEvent, api};
use tokio::io::AsyncWriteExt;

#[derive(Parser)]
#[command(name = "copier", version, about = "cTrader trade copier – developer CLI")]
struct Cli {
    /// Data directory for the token and logs (default: per-user app data dir).
    #[arg(long, global = true, env = copier_core::config::ENV_DATA_DIR)]
    data_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check connectivity to both cTrader environments and validate the app credentials.
    Check,
    /// Sign in with your cTrader ID (opens the browser) and save the token.
    Login,
    /// List the trading accounts the token can access.
    Accounts,
    /// Stream live execution events (orders, fills, SL/TP changes) from one account.
    Watch {
        /// Account login number as shown in cTrader (e.g. your FTMO account number).
        account: i64,
    },
    /// Create copier.toml: the given master plus every other account as a follower.
    Init {
        /// Login number of the master account.
        #[arg(long)]
        master: i64,
        /// Overwrite an existing copier.toml.
        #[arg(long)]
        force: bool,
    },
    /// Run the copier. Dry-run (nothing sent) unless --live is given.
    Run {
        /// Send real orders to follower accounts (asks for confirmation).
        #[arg(long)]
        live: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn,copier_core=info".into()),
        )
        .with_target(false)
        .init();
    copier_core::init_crypto();

    let cli = Cli::parse();
    let data_dir = match cli.data_dir {
        Some(dir) => dir,
        None => copier_core::config::data_dir()?,
    };

    match cli.command {
        Command::Check => check().await,
        Command::Login => login(&data_dir).await,
        Command::Accounts => accounts(&data_dir).await,
        Command::Watch { account } => watch(&data_dir, account).await,
        Command::Init { master, force } => run::init(&data_dir, master, force).await,
        Command::Run { live } => run::run(&data_dir, live).await,
    }
}

pub(crate) fn credentials() -> Result<AppCredentials> {
    AppCredentials::from_env().context("missing Open API credentials – copy .env.example to .env and fill it in")
}

pub(crate) async fn connect_app(env: Environment, creds: &AppCredentials) -> Result<(Client, EventReceiver)> {
    let (client, events) = Client::connect(env, ClientConfig::default())
        .await
        .with_context(|| format!("could not connect to {}", env.host()))?;
    client
        .authorize_application(creds)
        .await
        .with_context(|| format!("application authorization failed on {env} – check CTRADER_CLIENT_ID/SECRET"))?;
    Ok((client, events))
}

async fn check() -> Result<()> {
    let creds = credentials()?;
    for env in [Environment::Demo, Environment::Live] {
        let (client, _events) = Client::connect(env, ClientConfig::default()).await?;
        let version = client.version().await?;
        client
            .authorize_application(&creds)
            .await
            .with_context(|| format!("{env}: application authorization failed"))?;
        println!("✔ {env:<4}  {}  proxy v{version}  app credentials accepted", env.host());
    }
    match auth::loopback_target(&creds.redirect_uri) {
        Some((addr, path)) => println!("✔ redirect URI is local – `copier login` will listen on {addr}{path}"),
        None => println!("ℹ redirect URI is not local – `copier login` will ask you to paste the redirected URL"),
    }
    Ok(())
}

async fn login(data_dir: &std::path::Path) -> Result<()> {
    let creds = credentials()?;
    let url = auth::authorize_url(&creds, Scope::Trading);

    // Bind before opening the browser so the redirect can't race us.
    let listener = match auth::loopback_target(&creds.redirect_uri) {
        Some((addr, path)) => match tokio::net::TcpListener::bind(&addr).await {
            Ok(l) => Some((l, path)),
            Err(e) => {
                eprintln!("⚠ could not listen on {addr} ({e}); falling back to pasting the URL");
                None
            }
        },
        None => None,
    };

    println!("Opening the cTrader ID sign-in page. If it doesn't open, visit:\n\n  {url}\n");
    let _ = open::that_detached(url.as_str());
    println!("Grant access to ALL the FTMO accounts you want to copy between.");
    if listener.is_some() {
        println!("Waiting for the redirect… (or paste the URL you were redirected to and press Enter)");
    } else {
        println!("After allowing access, paste the full URL you were redirected to and press Enter:");
    }

    let pasted = tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map(|_| line)
    });
    let code = tokio::time::timeout(Duration::from_secs(600), async {
        match listener {
            Some((l, path)) => tokio::select! {
                code = auth::receive_code_on_loopback(l, &path) => Ok(code?),
                line = pasted => auth::extract_code(&line??).map_err(Into::into),
            },
            None => auth::extract_code(&pasted.await??).map_err(anyhow::Error::from),
        }
    })
    .await
    .map_err(|_| anyhow!("timed out waiting for sign-in"))??;

    let http = auth::http_client();
    let token = auth::exchange_code(&http, &creds, &code).await.context("exchanging the authorization code failed")?;
    let store = TokenStore::new(data_dir);
    store.save(&token)?;
    println!("\n✔ Signed in. Token saved to {}", store.path().display());

    // Show what we got access to right away.
    let (client, _events) = connect_app(Environment::Demo, &creds).await?;
    let list = client.accounts(&token.access_token).await?;
    println!("✔ Access granted to {} account(s). Run `copier accounts` for details.", list.len());
    std::process::exit(0); // the stdin reader thread may still be blocked
}

/// Loads the stored token, refreshing it if it expires within a week.
pub(crate) async fn token(data_dir: &std::path::Path, creds: &AppCredentials) -> Result<TokenSet> {
    let store = TokenStore::new(data_dir);
    let token = store.load()?.ok_or_else(|| anyhow!("not signed in – run `copier login` first"))?;
    if token.expires_within(7 * 86_400, auth::unix_now()) {
        println!("Refreshing access token…");
        let http = auth::http_client();
        let fresh = auth::refresh(&http, creds, &token.refresh_token).await.context("token refresh failed – run `copier login`")?;
        store.save(&fresh)?;
        return Ok(fresh);
    }
    Ok(token)
}

pub(crate) async fn list_accounts(creds: &AppCredentials, token: &TokenSet) -> Result<Vec<AccountInfo>> {
    let (client, _events) = connect_app(Environment::Demo, creds).await?;
    Ok(client.accounts(&token.access_token).await?)
}

async fn accounts(data_dir: &std::path::Path) -> Result<()> {
    let creds = credentials()?;
    let token = token(data_dir, &creds).await?;
    let list = list_accounts(&creds, &token).await?;
    if list.is_empty() {
        bail!("the token has no accounts – run `copier login` and grant access to your FTMO accounts");
    }

    println!("{:<12} {:<12} {:<6} {:<16} {:<8} {:>14}  LEVERAGE", "LOGIN", "CTID ACC ID", "ENV", "BROKER", "TYPE", "BALANCE");
    for env in [Environment::Demo, Environment::Live] {
        let in_env: Vec<_> = list.iter().filter(|a| a.environment() == env).collect();
        if in_env.is_empty() {
            continue;
        }
        let (client, _events) = connect_app(env, &creds).await?;
        for acc in in_env {
            let row = async {
                client.authorize_account(acc.ctid_trader_account_id, &token.access_token).await?;
                client.trader(acc.ctid_trader_account_id).await
            }
            .await;
            let login = acc.trader_login.map(|l| l.to_string()).unwrap_or_else(|| "?".into());
            let broker = acc.broker.as_deref().unwrap_or("?");
            match row {
                Ok(t) => println!(
                    "{:<12} {:<12} {:<6} {:<16} {:<8} {:>14.2}  1:{}",
                    login,
                    acc.ctid_trader_account_id,
                    env,
                    broker,
                    display::account_type(t.account_type),
                    api::money(t.balance, t.money_digits),
                    t.leverage_in_cents.unwrap_or(0) / 100,
                ),
                Err(e) => println!("{login:<12} {:<12} {env:<6} {broker:<16} error: {e}", acc.ctid_trader_account_id),
            }
        }
    }
    Ok(())
}

async fn watch(data_dir: &std::path::Path, login: i64) -> Result<()> {
    let creds = credentials()?;
    let token = token(data_dir, &creds).await?;
    let list = list_accounts(&creds, &token).await?;
    let acc = list
        .iter()
        .find(|a| a.trader_login == Some(login) || a.ctid_trader_account_id == login)
        .ok_or_else(|| anyhow!("account {login} not found – run `copier accounts` to see available logins"))?
        .clone();
    let id = acc.ctid_trader_account_id;

    let (client, mut events) = connect_app(acc.environment(), &creds).await?;
    client.authorize_account(id, &token.access_token).await?;
    if let Err(e) = client.subscribe_all_execution_events(id).await {
        eprintln!("⚠ extended execution events unavailable ({e}); break-even events won't be shown");
    }

    let names: HashMap<i64, String> = client
        .symbol_list(id)
        .await?
        .into_iter()
        .map(|s| (s.symbol_id, s.symbol_name.unwrap_or_else(|| s.symbol_id.to_string())))
        .collect();
    let mut specs: HashMap<i64, SymbolSpec> = HashMap::new();

    std::fs::create_dir_all(data_dir)?;
    let log_path = data_dir.join(format!("events-{}.log", acc.trader_login.unwrap_or(id)));
    let mut log = tokio::fs::OpenOptions::new().create(true).append(true).open(&log_path).await?;

    let state = client.reconcile(id).await?;
    let symbol_ids: Vec<i64> = state
        .position
        .iter()
        .map(|p| p.trade_data.symbol_id)
        .chain(state.order.iter().map(|o| o.trade_data.symbol_id))
        .collect();
    load_specs(&client, id, symbol_ids, &mut specs).await;

    println!("Watching {} – {} open position(s), {} pending order(s)", acc.label(), state.position.len(), state.order.len());
    for p in &state.position {
        println!("  {}", display::position(p, &names, &specs));
    }
    for o in &state.order {
        println!("  {}", display::order_line(o, &names, &specs));
    }
    println!("Raw events are appended to {}\nPress Ctrl+C to stop.\n", log_path.display());

    loop {
        let event = tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            ev = events.recv() => match ev {
                Some(ev) => ev,
                None => break,
            },
        };
        if matches!(event, ServerEvent::Spot(_)) {
            continue;
        }
        if event.account_id().is_some_and(|a| a != id) {
            continue;
        }
        if let ServerEvent::Execution(e) = &event {
            let symbol = e.order.as_ref().map(|o| o.trade_data.symbol_id).or(e.deal.as_ref().map(|d| d.symbol_id));
            if let Some(s) = symbol.filter(|s| !specs.contains_key(s)) {
                load_specs(&client, id, vec![s], &mut specs).await;
            }
        }
        println!("{}", display::event(&event, &names, &specs));
        log.write_all(format!("{} {event:?}\n", display::timestamp()).as_bytes()).await?;

        if let ServerEvent::ConnectionLost { .. } | ServerEvent::ClientDisconnected(_) = event {
            bail!("connection lost (automatic reconnect comes with the copy engine)");
        }
    }
    log.flush().await?;
    Ok(())
}

async fn load_specs(client: &Client, account: i64, mut ids: Vec<i64>, specs: &mut HashMap<i64, SymbolSpec>) {
    ids.sort_unstable();
    ids.dedup();
    ids.retain(|i| !specs.contains_key(i));
    if ids.is_empty() {
        return;
    }
    match client.symbols_by_id(account, ids).await {
        Ok(list) => specs.extend(list.iter().filter_map(SymbolSpec::from_proto).map(|s| (s.symbol_id, s))),
        Err(e) => eprintln!("⚠ could not load symbol details: {e}"),
    }
}
