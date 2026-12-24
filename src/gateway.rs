// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! The gateway websocket: Fishcord sits between client and Discord, decodes each payload, lets plugins
//! change it and re-encodes it with the client's own encoding and compression.

use crate::app::{AccountRef, App, lock};
use crate::codec::{Codec, Compression, Deflater, Encoding, Inflater};
use crate::rest::{Body, empty};
use crate::val::Val;
use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use hyper::body::Incoming;
use hyper::header::{self, HeaderValue};
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use lru::LruCache;
use std::num::NonZeroUsize;
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::MissedTickBehavior;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Bytes, Message};

pub fn is_upgrade<B>(req: &Request<B>) -> bool {
    req.headers()
        .get(header::UPGRADE)
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"))
}

/// The first payload of an account in hundreds of servers can pass the library's 16 MiB default.
fn unlimited() -> Option<WebSocketConfig> {
    Some(
        WebSocketConfig::default()
            .max_message_size(None)
            .max_frame_size(None),
    )
}

/// Headers worth passing on to Discord when opening the real gateway connection.
const FORWARD: &[header::HeaderName] = &[
    header::USER_AGENT,
    header::ORIGIN,
    header::ACCEPT_LANGUAGE,
    header::COOKIE,
];

pub async fn upgrade(
    app: Arc<App>,
    req: Request<Incoming>,
    host: String,
) -> Result<Response<Body>> {
    let key = req
        .headers()
        .get(header::SEC_WEBSOCKET_KEY)
        .context("websocket upgrade without a key")?;
    let accept = derive_accept_key(key.as_bytes());
    let path = req.uri().path_and_query().map_or("/", |p| p.as_str());
    let codec = Codec::from_query(req.uri().query().unwrap_or(""));

    let mut up_req = format!("wss://{host}{path}").into_client_request()?;
    for h in FORWARD {
        if let Some(v) = req.headers().get(h) {
            up_req.headers_mut().insert(h.clone(), v.clone());
        }
    }
    let tls = app.upstream.dial(&host).await?;
    let (upstream, _) = tokio_tungstenite::client_async_with_config(up_req, tls, unlimited())
        .await
        .context("gateway handshake")?;

    tokio::spawn(async move {
        let upgraded = match hyper::upgrade::on(req).await {
            Ok(u) => TokioIo::new(u),
            Err(e) => return tracing::warn!("client websocket upgrade failed: {e}"),
        };
        let client = WebSocketStream::from_raw_socket(upgraded, Role::Server, unlimited()).await;
        // Always decode the gateway. That keeps the proxy's picture of the account current and
        // lets plugins be switched on live without reconnecting.
        let result = match codec {
            Ok(c) => bridge(app, client, upstream, c).await,
            Err(e) => {
                tracing::warn!("{e:#}; passing the gateway through untouched");
                passthrough(client, upstream).await
            }
        };
        if let Err(e) = result {
            tracing::debug!("gateway connection ended: {e:#}");
        }
    });

    let mut r = Response::new(empty());
    *r.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    let h = r.headers_mut();
    h.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    h.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    h.insert(
        header::SEC_WEBSOCKET_ACCEPT,
        HeaderValue::from_str(&accept)?,
    );
    Ok(r)
}

async fn passthrough<C, U>(client: WebSocketStream<C>, upstream: WebSocketStream<U>) -> Result<()>
where
    C: AsyncRead + AsyncWrite + Unpin,
    U: AsyncRead + AsyncWrite + Unpin,
{
    let (mut c_tx, mut c_rx) = client.split();
    let (mut u_tx, mut u_rx) = upstream.split();
    loop {
        let (message, to_client) = tokio::select! {
            m = u_rx.next() => (m, true),
            m = c_rx.next() => (m, false),
        };
        let Some(Ok(m)) = message else { break };
        // Each side answers its own pings.
        if m.is_ping() || m.is_pong() {
            continue;
        }
        let last = m.is_close();
        if to_client {
            c_tx.send(m).await?;
        } else {
            u_tx.send(m).await?;
        }
        if last {
            break;
        }
    }
    let _ = c_tx.close().await;
    let _ = u_tx.close().await;
    Ok(())
}

/// Turn a payload into a websocket message the way this connection expects it.
fn frame(codec: Codec, deflater: Option<&mut Deflater>, plain: Vec<u8>) -> Result<Message> {
    if let (Some(d), true) = (deflater, codec.compression != Compression::None) {
        return Ok(Message::Binary(Bytes::from(d.push(&plain)?)));
    }
    Ok(match codec.encoding {
        Encoding::Json => {
            Message::text(String::from_utf8(plain).context("gateway JSON is not UTF-8")?)
        }
        Encoding::Etf => Message::Binary(Bytes::from(plain)),
    })
}

/// The status a client last broadcast: as it sent it, and as Fishcord passed it on. When a config
/// change alters what plugins make of it, it is sent again, so hiding a game or forcing a status
/// applies at once.
#[derive(Clone)]
struct Presence {
    raw: Val,
    sent: Val,
}

/// Presences by gateway session. A resumed connection continues a session without repeating its
/// presence, so it has to outlive the connection.
static SESSIONS: LazyLock<Mutex<LruCache<String, Presence>>> =
    LazyLock::new(|| Mutex::new(LruCache::new(NonZeroUsize::new(16).unwrap())));

/// The presence update inside a payload: the payload itself (op 3), or the initial status that an
/// IDENTIFY (op 2) carries.
fn presence_update(v: &Val) -> Option<Val> {
    match v.op()? {
        3 => Some(v.clone()),
        2 => {
            let presence = v.at(&["d", "presence"])?.clone();
            let mut p = v.clone();
            p.set("op", Val::Int(3));
            p.set("d", presence);
            Some(p)
        }
        _ => None,
    }
}

/// Counts a gateway connection for as long as it lives.
struct Counted(Arc<App>);

impl Counted {
    fn new(app: Arc<App>) -> Counted {
        app.stats.gateways.fetch_add(1, Ordering::Relaxed);
        Counted(app)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.stats.gateways.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Bridge {
    app: Arc<App>,
    codec: Codec,
    account: AccountRef,
    session: Option<String>,
    presence: Option<Presence>,
    /// Joining or leaving a voice channel can change what plugins make of the status.
    voice_changed: bool,
}

impl Bridge {
    /// What to send the client for one payload from Discord.
    fn incoming(&mut self, plain: Vec<u8>) -> Result<Vec<Vec<u8>>> {
        let payload = match self.codec.decode(&plain) {
            Ok(v) => v,
            Err(e) => {
                self.app.stats.undecodable.fetch_add(1, Ordering::Relaxed);
                tracing::debug!("undecodable gateway payload passed through: {e:#}");
                return Ok(vec![plain]);
            }
        };
        self.app.stats.decoded.fetch_add(1, Ordering::Relaxed);
        // Names only: `FISHCORD_LOG=fishcord=trace` lists the events for plugin authors.
        if let Some(t) = payload.str_at(&["t"]) {
            tracing::trace!("{t} ({} bytes)", plain.len());
        }
        if payload.str_at(&["t"]) == Some("READY") {
            self.session = payload.str_at(&["d", "session_id"]).map(str::to_string);
            self.remember();
        }
        let d = self.app.on_dispatch(&self.account, payload);
        if d.drop {
            return Ok(Vec::new());
        }
        if !d.changed && d.extra.is_empty() && !self.app.force_encode {
            return Ok(vec![plain]);
        }
        std::iter::once(&d.payload)
            .chain(&d.extra)
            .map(|p| self.codec.encode(p))
            .collect()
    }

    /// The rewritten payload if a plugin changed what the client sends, else None.
    fn outgoing(&mut self, data: &[u8]) -> Result<Option<Vec<u8>>> {
        let Ok(mut v) = self.codec.decode(data) else {
            return Ok(None);
        };
        if let (Some(2 | 6), Some(token)) = (v.op(), v.str_at(&["d", "token"])) {
            self.account = self.app.sign_in(token);
        }
        if v.op() == Some(6) {
            self.session = v.str_at(&["d", "session_id"]).map(str::to_string);
            self.presence = self
                .session
                .as_ref()
                .and_then(|s| lock(&SESSIONS).get(s).cloned());
        }
        self.voice_changed |= v.op() == Some(4);
        let raw = presence_update(&v);
        let changed = self.app.on_send(&self.account, &mut v);
        if let (Some(raw), Some(sent)) = (raw, presence_update(&v)) {
            self.presence = Some(Presence { raw, sent });
            self.remember();
        }
        changed.then(|| self.codec.encode(&v)).transpose()
    }

    /// The status to send again after a config change, if it now comes out differently.
    fn refreshed_presence(&mut self) -> Result<Option<Vec<u8>>> {
        // Before READY, Discord would close the connection over it.
        if self.session.is_none() {
            return Ok(None);
        }
        let Some(p) = self.presence.as_mut() else {
            return Ok(None);
        };
        let mut now = p.raw.clone();
        self.app.on_send(&self.account, &mut now);
        if now == p.sent {
            return Ok(None);
        }
        p.sent = now.clone();
        self.remember();
        tracing::debug!("status sent again");
        self.codec.encode(&now).map(Some)
    }

    fn remember(&self) {
        if let (Some(session), Some(p)) = (&self.session, &self.presence) {
            lock(&SESSIONS).put(session.clone(), p.clone());
        }
    }
}

pub async fn bridge<C, U>(
    app: Arc<App>,
    client: WebSocketStream<C>,
    upstream: WebSocketStream<U>,
    codec: Codec,
) -> Result<()>
where
    C: AsyncRead + AsyncWrite + Unpin,
    U: AsyncRead + AsyncWrite + Unpin,
{
    tracing::info!(
        "gateway connected ({:?}, {:?})",
        codec.encoding,
        codec.compression
    );
    let _counted = Counted::new(app.clone());
    let (mut c_tx, mut c_rx) = client.split();
    let (mut u_tx, mut u_rx) = upstream.split();
    let mut inflater = Inflater::new(codec.compression)?;
    let mut deflater = Deflater::new(codec.compression)?;
    let mut reloads = app.reloads.subscribe();
    let mut bridge = Bridge {
        account: AccountRef::default(),
        app,
        codec,
        session: None,
        presence: None,
        voice_changed: false,
    };
    // Some statuses change with time (status_rotator).
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            m = u_rx.next() => {
                let data = match m {
                    Some(Ok(Message::Binary(b))) => b,
                    Some(Ok(Message::Text(t))) => Bytes::from(t),
                    Some(Ok(m @ Message::Close(_))) => { let _ = c_tx.send(m).await; break }
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(e.into()),
                    None => break,
                };
                let Some(plain) = inflater.push(&data)? else { continue };
                for p in bridge.incoming(plain)? {
                    c_tx.send(frame(codec, Some(&mut deflater), p)?).await?;
                }
                continue;
            }
            m = c_rx.next() => {
                let m = match m {
                    Some(Ok(m @ (Message::Text(_) | Message::Binary(_)))) => m,
                    Some(Ok(m @ Message::Close(_))) => { let _ = u_tx.send(m).await; break }
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(e.into()),
                    None => break,
                };
                // Clients never compress what they send.
                let rewritten = match &m {
                    Message::Text(t) => bridge.outgoing(t.as_bytes())?,
                    Message::Binary(b) => bridge.outgoing(b)?,
                    _ => None,
                };
                u_tx.send(match rewritten {
                    Some(p) => frame(codec, None, p)?,
                    None => m,
                }).await?;
                if !std::mem::take(&mut bridge.voice_changed) {
                    continue;
                }
            }
            Ok(()) = reloads.changed() => {}
            _ = tick.tick() => {}
        }
        if let Some(p) = bridge.refreshed_presence()? {
            u_tx.send(frame(codec, None, p)?).await?;
        }
    }
    let _ = c_tx.close().await;
    let _ = u_tx.close().await;
    Ok(())
}
