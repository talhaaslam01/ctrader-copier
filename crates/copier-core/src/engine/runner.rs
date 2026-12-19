//! Runs an [`Engine`] on a background task until it is stopped or fails.

use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::{Engine, EngineSnapshot};
use crate::error::{Error, Result};
use crate::messages::ServerEvent;

/// Handle to a running engine.
pub struct RunnerHandle {
    cancel: CancellationToken,
    task: JoinHandle<Result<()>>,
}

impl RunnerHandle {
    /// Asks the engine to stop after the event it is processing.
    pub fn stop(&self) {
        self.cancel.cancel();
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

/// Spawns the engine. After every processed event the latest positions are
/// published on `snapshots` (if given).
pub fn spawn(
    mut engine: Engine,
    mut events: mpsc::UnboundedReceiver<ServerEvent>,
    snapshots: Option<watch::Sender<EngineSnapshot>>,
) -> RunnerHandle {
    let cancel = CancellationToken::new();
    let token = cancel.clone();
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
                ev = events.recv() => ev.ok_or(Error::ConnectionClosed)?,
            };
            engine.handle(event).await?;
            publish(&engine);
        }
    });
    RunnerHandle { cancel, task }
}
