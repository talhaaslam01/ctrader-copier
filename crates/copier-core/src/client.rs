//! Low-level Open API connection.
//!
//! One [`Client`] owns one TLS connection. It
//! - correlates requests and responses through `clientMsgId`,
//! - forwards every server-pushed event (execution events, spots, …) to an
//!   event channel, *including* execution events that also answer a request,
//!   so the copy engine sees every fill exactly once,
//! - sends a heartbeat every 10 s (the server drops idle connections after 30 s),
//! - throttles outgoing messages to stay under the per-connection rate limit.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use tokio_util::codec::Framed;
use tokio_util::sync::CancellationToken;

use crate::codec::OpenApiCodec;
use crate::config::Environment;
use crate::error::{Error, Result};
use crate::messages::{self, OaMessage, ServerEvent};
use crate::proto::{self, ProtoMessage};

/// Tunables for a connection.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub request_timeout: Duration,
    pub heartbeat_interval: Duration,
    /// Spotware allows 50 non-historical requests per second per connection;
    /// we stay a little below that.
    pub max_messages_per_second: usize,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            request_timeout: Duration::from_secs(15),
            heartbeat_interval: Duration::from_secs(10),
            max_messages_per_second: 45,
        }
    }
}

type Pending = Arc<Mutex<HashMap<String, oneshot::Sender<ProtoMessage>>>>;

/// Receiving side of a connection's event stream.
pub type EventReceiver = mpsc::UnboundedReceiver<ServerEvent>;

struct Inner {
    outbound: mpsc::Sender<ProtoMessage>,
    pending: Pending,
    next_id: AtomicU64,
    config: ClientConfig,
    shutdown: CancellationToken,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

/// Handle to an Open API connection. Cheap to clone; the connection closes
/// when the last clone is dropped.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

impl Client {
    /// Opens a TLS connection to the given environment.
    pub async fn connect(env: Environment, config: ClientConfig) -> Result<(Client, EventReceiver)> {
        let tcp = TcpStream::connect((env.host(), Environment::PORT)).await?;
        tcp.set_nodelay(true)?;
        let tls = tls_connector()
            .connect(
                rustls::pki_types::ServerName::try_from(env.host().to_owned())
                    .map_err(|e| Error::Tls(e.to_string()))?,
                tcp,
            )
            .await
            .map_err(|e| Error::Tls(e.to_string()))?;
        Ok(Self::from_stream(tls, config))
    }

    /// Runs the protocol over an already-established stream (used by tests).
    /// Must be called inside a Tokio runtime.
    pub fn from_stream<S>(stream: S, config: ClientConfig) -> (Client, EventReceiver)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (sink, source) = Framed::new(stream, OpenApiCodec::default()).split();
        let (out_tx, out_rx) = mpsc::channel::<ProtoMessage>(1024);
        let (ev_tx, ev_rx) = mpsc::unbounded_channel();
        let pending: Pending = Arc::default();
        let shutdown = CancellationToken::new();

        tokio::spawn(writer_task(sink, out_rx, config.clone(), shutdown.clone()));
        tokio::spawn(reader_task(source, pending.clone(), ev_tx, shutdown.clone()));

        let inner = Inner { outbound: out_tx, pending, next_id: AtomicU64::new(1), config, shutdown };
        (Client { inner: Arc::new(inner) }, ev_rx)
    }

    /// True once the connection has been closed or has failed.
    pub fn is_closed(&self) -> bool {
        self.inner.shutdown.is_cancelled()
    }

    /// Closes the connection.
    pub fn close(&self) {
        self.inner.shutdown.cancel();
    }

    /// Sends `req` and waits for the matching response of type `Res`.
    ///
    /// Error responses (`ProtoOAErrorRes`, `ProtoOAOrderErrorEvent`) become [`Error`]s.
    pub async fn request<Req: OaMessage, Res: OaMessage>(&self, req: Req) -> Result<Res> {
        // A rate-limited request (`BLOCKED_PAYLOAD_TYPE`, e.g. history requests,
        // which have a much lower limit) was not processed, so it is safe to
        // send again once the server says the payload type is unlocked.
        const RETRIES: u32 = 3;
        let mut attempt = 0;
        loop {
            let env = self.request_raw(&req).await?;
            match messages::as_error(&env) {
                Some(Error::Server { retry_after: Some(secs), .. }) if attempt < RETRIES => {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_secs(secs.clamp(1, 5))).await;
                }
                Some(err) => return Err(err),
                None => return messages::decode(&env),
            }
        }
    }

    /// Sends `req` and returns the raw response envelope.
    pub async fn request_raw<Req: OaMessage>(&self, req: &Req) -> Result<ProtoMessage> {
        let id = format!("c{}", self.inner.next_id.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = oneshot::channel();
        self.inner.pending.lock().unwrap().insert(id.clone(), tx);

        if self.inner.outbound.send(messages::envelope(req, Some(id.clone()))).await.is_err() {
            self.inner.pending.lock().unwrap().remove(&id);
            return Err(Error::ConnectionClosed);
        }

        let timeout = self.inner.config.request_timeout;
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(env)) => Ok(env),
            Ok(Err(_)) => Err(Error::ConnectionClosed),
            Err(_) => {
                self.inner.pending.lock().unwrap().remove(&id);
                Err(Error::Timeout(timeout))
            }
        }
    }

    /// Sends a message without waiting for a response.
    pub async fn send<M: OaMessage>(&self, msg: &M) -> Result<()> {
        self.inner
            .outbound
            .send(messages::envelope(msg, None))
            .await
            .map_err(|_| Error::ConnectionClosed)
    }
}

async fn writer_task<S>(
    mut sink: S,
    mut outbound: mpsc::Receiver<ProtoMessage>,
    config: ClientConfig,
    shutdown: CancellationToken,
) where
    S: futures_util::Sink<ProtoMessage, Error = Error> + Unpin,
{
    let mut limiter = RateLimiter::new(config.max_messages_per_second, Duration::from_secs(1));
    let mut heartbeat = tokio::time::interval(config.heartbeat_interval);
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    heartbeat.tick().await; // first tick fires immediately

    loop {
        let msg = tokio::select! {
            _ = shutdown.cancelled() => break,
            _ = heartbeat.tick() => messages::envelope(&proto::ProtoHeartbeatEvent::default(), None),
            msg = outbound.recv() => match msg {
                Some(msg) => msg,
                None => break,
            },
        };
        limiter.acquire().await;
        if let Err(e) = sink.send(msg).await {
            tracing::warn!("write to cTrader failed: {e}");
            break;
        }
    }
    let _ = sink.close().await;
    shutdown.cancel();
}

async fn reader_task<S>(
    mut source: S,
    pending: Pending,
    events: mpsc::UnboundedSender<ServerEvent>,
    shutdown: CancellationToken,
) where
    S: futures_util::Stream<Item = Result<ProtoMessage>> + Unpin,
{
    let reason = loop {
        let frame = tokio::select! {
            _ = shutdown.cancelled() => break "closed locally".to_owned(),
            frame = source.next() => frame,
        };
        let env = match frame {
            Some(Ok(env)) => env,
            Some(Err(e)) => break format!("read error: {e}"),
            None => break "server closed the connection".to_owned(),
        };
        if env.payload_type == proto::ProtoHeartbeatEvent::PAYLOAD_TYPE {
            continue;
        }

        // Server-pushed events always go to the event stream, even when they
        // also answer a request (e.g. ORDER_ACCEPTED for a new order).
        let is_event = match ServerEvent::from_envelope(&env) {
            Ok(Some(event)) => {
                let _ = events.send(event);
                true
            }
            Ok(None) => false,
            Err(e) => {
                tracing::warn!("could not decode event {}: {e}", env.payload_type);
                false
            }
        };

        let waiter = env.client_msg_id.as_ref().and_then(|id| pending.lock().unwrap().remove(id));
        match waiter {
            Some(waiter) => {
                let _ = waiter.send(env);
            }
            None if !is_event => match messages::as_error(&env) {
                Some(err) => tracing::warn!("unsolicited error from cTrader: {err}"),
                None => tracing::debug!("ignoring unsolicited message type {}", env.payload_type),
            },
            None => {}
        }
    };

    if shutdown.is_cancelled() {
        tracing::debug!("cTrader connection ended: {reason}");
    } else {
        tracing::info!("cTrader connection ended: {reason}");
    }
    shutdown.cancel();
    // Dropping the waiters wakes pending requests with ConnectionClosed.
    pending.lock().unwrap().clear();
    let _ = events.send(ServerEvent::ConnectionLost { reason });
}

/// Sliding-window rate limiter: at most `max` acquisitions per `window`.
#[derive(Debug)]
pub(crate) struct RateLimiter {
    max: usize,
    window: Duration,
    sent: VecDeque<Instant>,
}

impl RateLimiter {
    pub(crate) fn new(max: usize, window: Duration) -> Self {
        Self { max: max.max(1), window, sent: VecDeque::new() }
    }

    pub(crate) async fn acquire(&mut self) {
        loop {
            let now = Instant::now();
            while self.sent.front().is_some_and(|t| now.duration_since(*t) >= self.window) {
                self.sent.pop_front();
            }
            if self.sent.len() < self.max {
                self.sent.push_back(now);
                return;
            }
            let oldest = *self.sent.front().expect("non-empty when full");
            tokio::time::sleep_until(oldest + self.window).await;
        }
    }
}

fn tls_connector() -> tokio_rustls::TlsConnector {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("ring supports the default protocol versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    tokio_rustls::TlsConnector::from(Arc::new(config))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn rate_limiter_caps_messages_per_window() {
        let mut limiter = RateLimiter::new(3, Duration::from_secs(1));
        let start = Instant::now();
        for _ in 0..3 {
            limiter.acquire().await;
        }
        assert_eq!(Instant::now(), start, "first burst is immediate");
        limiter.acquire().await;
        assert!(Instant::now() >= start + Duration::from_secs(1), "fourth waits for the window");
    }
}
