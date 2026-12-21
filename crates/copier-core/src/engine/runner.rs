//! Runs an [`Engine`] on a background task until it is stopped or fails.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::{Engine, EngineEvent, EngineSnapshot};
use crate::client::Client;
use crate::error::{Error, Result};
use crate::messages::ServerEvent;

/// New connections for the engine's accounts plus their merged events.
pub type Connection = (HashMap<i64, Client>, mpsc::UnboundedReceiver<ServerEvent>);
pub type ConnectFuture<'a> = Pin<Box<dyn Future<Output = Result<Connection>> + Send + 'a>>;

/// Re-opens authorized connections after a disconnect.
pub trait Connector: Send + 'static {
    /// `refresh_token`: cTrader invalidated the token; renew it first.
    fn connect(&mut self, refresh_token: bool) -> ConnectFuture<'_>;
}

/// Delays between reconnect attempts (the last one repeats).
pub const BACKOFF_SECS: [u64; 6] = [1, 2, 5, 10, 30, 60];

/// Errors after which reconnecting makes sense.
fn recoverable(e: &Error) -> bool {
    matches!(e, Error::ConnectionClosed | Error::Io(_) | Error::Tls(_) | Error::Timeout(_) | Error::Auth(_) | Error::Server { .. })
}

/// Token problems need a token refresh before reconnecting.
fn needs_token_refresh(e: &Error) -> bool {
    match e {
        Error::Auth(_) => true,
        Error::Server { code, .. } => code.contains("TOKEN"),
        _ => false,
    }
}

/// Commands for a running engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Close all copies, cancel pending copies, pause copying.
    Panic,
}

pub type CommandSender = mpsc::UnboundedSender<Command>;

/// How often follower balances/equity are re-read for the loss guards.
pub const RISK_REFRESH: Duration = Duration::from_secs(15);

/// Handle to a running engine.
pub struct RunnerHandle {
    cancel: CancellationToken,
    commands: CommandSender,
    task: JoinHandle<Result<()>>,
}

impl RunnerHandle {
    /// Asks the engine to stop after the event it is processing.
    pub fn stop(&self) {
        self.cancel.cancel();
    }

    /// A sender for commands (e.g. the panic button) that outlives the handle.
    pub fn commands(&self) -> CommandSender {
        self.commands.clone()
    }

    pub fn is_finished(&self) -> bool {
        self.task.is_finished()
    }

    /// Waits for the engine to end. `Ok` after [`stop`](Self::stop); an error
    /// if the connection or authorization was lost.
    pub async fn join(self) -> Result<()> {
        flatten(self.task.await)
    }

    /// Runs until `stop` resolves (then stops the engine cleanly) or the engine
    /// ends by itself (connection or authorization lost).
    pub async fn run_until(mut self, stop: impl std::future::Future<Output = ()>) -> Result<()> {
        tokio::select! {
            _ = stop => {
                self.cancel.cancel();
                flatten(self.task.await)
            }
            result = &mut self.task => flatten(result),
        }
    }
}

fn flatten(r: std::result::Result<Result<()>, tokio::task::JoinError>) -> Result<()> {
    r.unwrap_or_else(|e| Err(Error::Config(format!("engine task failed: {e}"))))
}

/// Like [`spawn`], but reconnects with backoff when the connection drops or
/// the token is invalidated, then re-syncs the engine. Ends with an error
/// only when reconnecting can't work (e.g. the token can't be renewed).
pub fn spawn_supervised(
    mut engine: Engine,
    mut events: mpsc::UnboundedReceiver<ServerEvent>,
    mut connector: impl Connector,
    snapshots: Option<watch::Sender<EngineSnapshot>>,
) -> RunnerHandle {
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let (commands, mut command_rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        let publish = |engine: &Engine| {
            if let Some(tx) = &snapshots {
                let snap = engine.snapshot();
                tx.send_if_modified(|cur| {
                    let changed = *cur != snap;
                    *cur = snap;
                    changed
                });
            }
        };
        publish(&engine);
        let mut risk_tick = tokio::time::interval_at(tokio::time::Instant::now() + RISK_REFRESH, RISK_REFRESH);
        loop {
            // Run until stopped or the connection fails.
            let failure = loop {
                let event = tokio::select! {
                    _ = token.cancelled() => return Ok(()),
                    Some(cmd) = command_rx.recv() => {
                        match cmd {
                            Command::Panic => engine.panic().await,
                        }
                        publish(&engine);
                        continue;
                    }
                    _ = risk_tick.tick() => {
                        // Read-only, and slow with many followers or rate limits:
                        // a stop doesn't wait for it.
                        tokio::select! {
                            _ = token.cancelled() => return Ok(()),
                            _ = engine.refresh_risk() => {}
                        }
                        publish(&engine);
                        continue;
                    }
                    ev = events.recv() => ev,
                };
                // Handling an event (and the panic button above) runs to the end,
                // so a stop never leaves a plan half-sent to the followers.
                let Some(event) = event else { break Error::ConnectionClosed };
                if let Err(e) = engine.handle(event).await {
                    break e;
                }
                publish(&engine);
            };
            if !recoverable(&failure) {
                return Err(failure);
            }
            let mut refresh = needs_token_refresh(&failure);
            let mut reason = failure.to_string();

            // Reconnect with backoff.
            let mut attempt: u32 = 0;
            loop {
                let delay = BACKOFF_SECS[(attempt as usize).min(BACKOFF_SECS.len() - 1)];
                attempt += 1;
                engine.notify(EngineEvent::Reconnecting { attempt, delay_secs: delay, reason: reason.clone() });
                tokio::select! {
                    _ = token.cancelled() => return Ok(()),
                    _ = tokio::time::sleep(Duration::from_secs(delay)) => {}
                }
                // Connecting only reads (accounts, authorization), so a stop cancels it.
                let connected = tokio::select! {
                    _ = token.cancelled() => return Ok(()),
                    c = connector.connect(refresh) => c,
                };
                match connected {
                    Ok((clients, new_events)) => match engine.reconnect(clients).await {
                        Ok(()) => {
                            events = new_events;
                            engine.notify(EngineEvent::Reconnected { attempts: attempt });
                            publish(&engine);
                            break;
                        }
                        Err(e) => {
                            refresh = needs_token_refresh(&e);
                            reason = format!("re-sync failed: {e}");
                        }
                    },
                    // The token could not be renewed: only signing in again helps.
                    Err(e @ Error::Auth(_)) if refresh => return Err(e),
                    Err(e) => {
                        refresh = needs_token_refresh(&e);
                        reason = format!("reconnect failed: {e}");
                    }
                }
            }
        }
    });
    RunnerHandle { cancel, commands, task }
}

/// Spawns the engine. After every processed event the latest positions are
/// published on `snapshots` (if given).
pub fn spawn(
    mut engine: Engine,
    mut events: mpsc::UnboundedReceiver<ServerEvent>,
    snapshots: Option<watch::Sender<EngineSnapshot>>,
) -> RunnerHandle {
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let (commands, mut command_rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        let publish = |engine: &Engine| {
            if let Some(tx) = &snapshots {
                let snap = engine.snapshot();
                tx.send_if_modified(|cur| {
                    let changed = *cur != snap;
                    *cur = snap;
                    changed
                });
            }
        };
        publish(&engine);
        loop {
            let event = tokio::select! {
                _ = token.cancelled() => return Ok(()),
                Some(cmd) = command_rx.recv() => {
                    match cmd {
                        Command::Panic => engine.panic().await,
                    }
                    publish(&engine);
                    continue;
                }
                ev = events.recv() => ev.ok_or(Error::ConnectionClosed)?,
            };
            engine.handle(event).await?;
            publish(&engine);
        }
    });
    RunnerHandle { cancel, commands, task }
}
