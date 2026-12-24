// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! End-to-end tests: a client talks through the real proxy to a stand-in Discord on this computer,
//! with real TLS, HTTP and websockets on both sides.

use crate::app::App;
use crate::ca::Authority;
use crate::codec::{Codec, Compression, Deflater, Encoding, Inflater};
use crate::config::{Config, Paths};
use crate::net::Dialer;
use crate::rest::{Body, full};
use crate::selftest::{trusting, via_proxy};
use crate::val::Val;
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode, header};
use hyper_util::rt::TokioIo;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Bytes, Message};

fn j(s: &str) -> Val {
    serde_json::from_str(s).unwrap()
}

/// What the stand-in Discord saw, and how it behaves.
#[derive(Default)]
struct Discord {
    requests: Mutex<Vec<(String, Val)>>,
    connections: AtomicUsize,
    /// Close each connection after one answer without announcing it.
    hang_up: bool,
    /// Extra characters in READY.
    padding: usize,
}

const HISTORY: &str = r#"[{"id":"2","content":"buy crypto","author":{"id":"9"},"attachments":[]},{"id":"1","content":"hello","author":{"id":"9"},"attachments":[]}]"#;

async fn answer(d: Arc<Discord>, req: Request<Incoming>) -> Result<Response<Body>, hyper::Error> {
    if crate::gateway::is_upgrade(&req) {
        let key = req.headers()[header::SEC_WEBSOCKET_KEY].clone();
        let codec = Codec::from_query(req.uri().query().unwrap()).unwrap();
        tokio::spawn(async move {
            let io = TokioIo::new(hyper::upgrade::on(req).await.unwrap());
            let ws = WebSocketStream::from_raw_socket(io, Role::Server, None).await;
            gateway(d, ws, codec).await;
        });
        return Ok(Response::builder()
            .status(StatusCode::SWITCHING_PROTOCOLS)
            .header(header::UPGRADE, "websocket")
            .header(header::CONNECTION, "Upgrade")
            .header(
                header::SEC_WEBSOCKET_ACCEPT,
                derive_accept_key(key.as_bytes()),
            )
            .body(crate::rest::empty())
            .unwrap());
    }
    let what = format!("{} {}", req.method(), req.uri());
    let gzip = req
        .headers()
        .get(header::ACCEPT_ENCODING)
        .is_some_and(|v| v.to_str().unwrap().contains("gzip"));
    let body = req.into_body().collect().await?.to_bytes();
    let seen = serde_json::from_slice(&body).unwrap_or(Val::Null);
    d.requests.lock().unwrap().push((what.clone(), seen));
    let json = if what.starts_with("GET") && what.contains("/messages") {
        Bytes::from(HISTORY)
    } else if body.is_empty() {
        Bytes::from("{}")
    } else {
        body
    };
    let mut r = Response::builder().header(header::CONTENT_TYPE, "application/json");
    let mut out = json.to_vec();
    if gzip {
        r = r.header(header::CONTENT_ENCODING, "gzip");
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(&json).unwrap();
        out = z.finish().unwrap();
    }
    Ok(r.body(full(out)).unwrap())
}

/// HELLO, then READY once the client identifies. Every later payload from the client comes back
/// inside an ECHO event.
async fn gateway<S>(d: Arc<Discord>, mut ws: WebSocketStream<S>, codec: Codec)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut deflater = Deflater::new(codec.compression).unwrap();
    let mut pack = |v: Val| {
        let plain = codec.encode(&v).unwrap();
        match (codec.compression, codec.encoding) {
            (Compression::None, Encoding::Json) => Message::text(String::from_utf8(plain).unwrap()),
            _ => Message::Binary(deflater.push(&plain).unwrap().into()),
        }
    };
    let hello = pack(j(r#"{"op":10,"d":{"heartbeat_interval":41250}}"#));
    ws.send(hello).await.unwrap();
    while let Some(Ok(m)) = ws.next().await {
        let data = match m {
            Message::Text(t) => Bytes::from(t),
            Message::Binary(b) => b,
            _ => break,
        };
        let v = codec.decode(&data).unwrap();
        let mut reply = match v.op() {
            Some(2) => {
                let mut ready = j(
                    r#"{"op":0,"s":1,"t":"READY","d":{"session_id":"s1","user":{"id":"1","username":"me","premium_type":0},"guilds":[{"id":"10","emojis":[],"channels":[{"id":"11","type":0,"name":"🎉general"}]}]}}"#,
                );
                let token = v.str_at(&["d", "token"]).unwrap().to_string();
                let data = ready.get_mut("d").unwrap();
                data.set("session_id", Val::Str(format!("session of {token}")));
                data.set("padding", Val::Str("x".repeat(d.padding)));
                if token == "other" {
                    data.get_mut("user")
                        .unwrap()
                        .set("id", Val::Str("2".into()));
                }
                ready
            }
            Some(6) => j(r#"{"op":0,"s":2,"t":"RESUMED","d":{}}"#),
            _ => j(r#"{"op":0,"s":3,"t":"ECHO","d":{}}"#),
        };
        reply.get_mut("d").unwrap().set("echo", v);
        if ws.send(pack(reply)).await.is_err() {
            break;
        }
    }
}

struct Rig {
    dir: PathBuf,
    app: Arc<App>,
    proxy: String,
    discord: Arc<Discord>,
}

impl Rig {
    async fn new(name: &str, cfg: Config, discord: Discord) -> Rig {
        let dir = std::env::temp_dir().join(format!("fishcord-e2e-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let discord = Arc::new(discord);

        // Discord's side, with a certificate authority of its own.
        let theirs = Arc::new(Authority::load_or_create(&dir.join("discord")).unwrap());
        let acceptor = tokio_rustls::TlsAcceptor::from(theirs.server_config());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut dialer = Dialer::new(Some(theirs.ca_der.clone()));
        dialer.to = Some(listener.local_addr().unwrap());
        let d = discord.clone();
        tokio::spawn(async move {
            loop {
                let (tcp, _) = listener.accept().await.unwrap();
                d.connections.fetch_add(1, Ordering::Relaxed);
                let (d, acceptor) = (d.clone(), acceptor.clone());
                tokio::spawn(async move {
                    let tls = acceptor.accept(tcp).await.unwrap();
                    let served = Arc::new(tokio::sync::Notify::new());
                    let (hang_up, done) = (d.hang_up, served.clone());
                    let svc = service_fn(move |req| {
                        let (d, done) = (d.clone(), done.clone());
                        async move {
                            let r = answer(d, req).await;
                            done.notify_one();
                            r
                        }
                    });
                    let conn = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(tls), svc)
                        .with_upgrades();
                    if hang_up {
                        tokio::select! {
                            _ = conn => {}
                            _ = async { served.notified().await; tokio::time::sleep(Duration::from_millis(80)).await } => {}
                        }
                    } else {
                        let _ = conn.await;
                    }
                });
            }
        });

        let paths = Paths {
            config: dir.join("config.toml"),
            data: dir.join("data"),
        };
        let app = App::with_upstream(paths, cfg, false, dialer).unwrap();
        let listener = crate::proxy::bind("127.0.0.1:0").await.unwrap();
        let proxy = listener.local_addr().unwrap().to_string();
        tokio::spawn(crate::proxy::serve(app.clone(), listener));
        Rig {
            dir,
            app,
            proxy,
            discord,
        }
    }

    async fn tls(&self, host: &str) -> TlsStream<TcpStream> {
        let ca = trusting(self.app.ca.ca_der.clone()).unwrap();
        via_proxy(&self.proxy, host, ca).await.unwrap()
    }

    async fn api(&self) -> Api {
        let tls = self.tls("discord.com").await;
        let (tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
            .await
            .unwrap();
        tokio::spawn(conn);
        Api(tx)
    }

    async fn gateway(&self, query: &str, token: &str) -> Client {
        let tls = self.tls("gateway.discord.gg").await;
        let url = format!("wss://gateway.discord.gg/?v=9&{query}");
        let cfg = WebSocketConfig::default()
            .max_message_size(None)
            .max_frame_size(None);
        let (ws, _) = tokio_tungstenite::client_async_with_config(url, tls, Some(cfg))
            .await
            .unwrap();
        let codec = Codec::from_query(query).unwrap();
        let mut c = Client {
            ws,
            codec,
            inflater: Inflater::new(codec.compression).unwrap(),
        };
        assert_eq!(c.next().await.op(), Some(10));
        c.send(&format!(
            r#"{{"op":2,"d":{{"token":"{token}","presence":{{"status":"online","activities":[{{"type":0,"name":"CS2"}}]}}}}}}"#
        ))
        .await;
        c
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

struct Api(hyper::client::conn::http1::SendRequest<Body>);

impl Api {
    async fn call(&mut self, method: &str, path: &str, body: &str) -> (StatusCode, bool, Val) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "discord.com")
            .header(header::AUTHORIZATION, "mine");
        if !body.is_empty() {
            req = req.header(header::CONTENT_TYPE, "application/json");
        }
        let body = if body.is_empty() {
            crate::rest::empty()
        } else {
            full(body.to_string())
        };
        self.0.ready().await.unwrap();
        let r = self.0.send_request(req.body(body).unwrap()).await.unwrap();
        let (parts, body) = r.into_parts();
        let bytes = body.collect().await.unwrap().to_bytes();
        let packed = parts.headers.contains_key(header::CONTENT_ENCODING);
        if let Some(len) = parts.headers.get(header::CONTENT_LENGTH) {
            assert_eq!(len.to_str().unwrap(), bytes.len().to_string());
        }
        let v = serde_json::from_slice(&bytes).unwrap_or(Val::Null);
        (parts.status, packed, v)
    }
}

struct Client {
    ws: WebSocketStream<TlsStream<TcpStream>>,
    codec: Codec,
    inflater: Inflater,
}

impl Client {
    async fn next(&mut self) -> Val {
        let wait = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let data = match self.ws.next().await.expect("open").unwrap() {
                    Message::Text(t) => Bytes::from(t),
                    Message::Binary(b) => b,
                    _ => continue,
                };
                if let Some(plain) = self.inflater.push(&data).unwrap() {
                    return self.codec.decode(&plain).unwrap();
                }
            }
        });
        wait.await.expect("a payload in time")
    }

    async fn send(&mut self, json: &str) {
        let plain = self.codec.encode(&j(json)).unwrap();
        let m = match self.codec.encoding {
            Encoding::Json => Message::text(String::from_utf8(plain).unwrap()),
            Encoding::Etf => Message::Binary(plain.into()),
        };
        self.ws.send(m).await.unwrap();
    }
}

fn config(on: &[&str]) -> Config {
    let mut cfg = Config::default();
    for id in on {
        cfg.set_plugin(id, true).unwrap();
    }
    cfg
}

#[tokio::test(flavor = "multi_thread")]
async fn api_requests_and_responses_are_rewritten() {
    let mut cfg = config(&[
        "text_replace",
        "block_keywords",
        "signature",
        "silent_messages",
    ]);
    cfg.plugins.text_replace.rules = vec!["brb => be right back".into()];
    cfg.plugins.signature.text = "from a fish".into();
    cfg.plugins.block_keywords.keywords = vec!["crypto".into()];
    let rig = Rig::new("rest", cfg, Discord::default()).await;
    let mut api = rig.api().await;

    // Sending: every plugin gets its turn, and the server sees one consistent body.
    let (status, _, echoed) = api
        .call(
            "POST",
            "/api/v9/channels/11/messages",
            r#"{"content":"brb","nonce":"1"}"#,
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(
        echoed.str_at(&["content"]),
        Some("be right back\n-# from a fish")
    );
    assert_eq!(echoed.get("flags"), Some(&Val::Int(4096)));
    assert_eq!(echoed.str_at(&["nonce"]), Some("1"));

    // Receiving: Discord answers with gzip because Fishcord asked for it. The client didn't.
    let (_, packed, list) = api
        .call("GET", "/api/v9/channels/11/messages?limit=50", "")
        .await;
    assert!(!packed);
    let texts: Vec<_> = list
        .as_list()
        .iter()
        .map(|m| m.str_at(&["content"]).unwrap())
        .collect();
    assert_eq!(texts, ["-# Hidden: blocked keyword", "hello"]);

    // Tracking is answered here and never leaves the computer.
    let (status, _, _) = api
        .call("POST", "/api/v9/science", r#"{"events":[]}"#)
        .await;
    assert_eq!(status, 204);
    let seen = rig.discord.requests.lock().unwrap();
    let seen: Vec<_> = seen.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(
        seen,
        [
            "POST /api/v9/channels/11/messages",
            "GET /api/v9/channels/11/messages?limit=50"
        ]
    );
    assert_eq!(rig.discord.connections.load(Ordering::Relaxed), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn encrypted_chats_never_reach_discord_in_the_clear() {
    let mut cfg = config(&["encrypted_chat", "signature", "send_guard"]);
    cfg.plugins.encrypted_chat.chats = vec!["11 correct horse battery".into()];
    cfg.plugins.signature.text = "blub".into();
    cfg.plugins.send_guard.words = vec!["my address".into()];
    let rig = Rig::new("encrypted", cfg, Discord::default()).await;
    let mut api = rig.api().await;
    let path = "/api/v9/channels/11/messages";

    // The client gets its message back readable, though Discord echoes the encrypted one.
    let (status, _, back) = api
        .call("POST", path, r#"{"content":"meet at 5","channel_id":"11"}"#)
        .await;
    assert_eq!(status, 200);
    assert_eq!(back.str_at(&["content"]), Some("meet at 5\n-# blub"));
    let stored = rig.discord.requests.lock().unwrap()[0].1.clone();
    let stored = stored.str_at(&["content"]).unwrap();
    assert!(stored.starts_with('🔒') && !stored.contains("meet"));

    // Refused messages stay here, with a reason: too long, on the guard's list, or an upload in a
    // form that can't be encrypted.
    let long = format!(r#"{{"content":"{}"}}"#, "x".repeat(1990));
    for (body, why) in [
        (long.as_str(), "too long"),
        (r#"{"content":"My address is"}"#, "Send Guard"),
    ] {
        let (status, _, answer) = api.call("POST", path, body).await;
        assert_eq!(status, 400);
        assert!(
            answer.str_at(&["message"]).unwrap().contains(why),
            "{answer:?}"
        );
    }
    let form = Request::post(path)
        .header(header::HOST, "discord.com")
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x")
        .body(full("--x\r\nmeet at 6\r\n--x--"))
        .unwrap();
    api.0.ready().await.unwrap();
    let r = api.0.send_request(form).await.unwrap();
    assert_eq!(r.status(), 400);
    r.into_body().collect().await.unwrap();
    assert_eq!(
        rig.discord.requests.lock().unwrap().len(),
        1,
        "nothing else left"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn joining_voice_changes_the_status() {
    let mut cfg = config(&["auto_dnd", "game_activity_toggle"]);
    cfg.plugins.auto_dnd.in_voice = true;
    let rig = Rig::new("voice", cfg, Discord::default()).await;
    let mut c = rig
        .gateway("encoding=etf&compress=zstd-stream", "mine")
        .await;
    // The game counts for Do Not Disturb although it is hidden.
    let sent = c.next().await;
    let sent = sent.at(&["d", "echo", "d", "presence"]).unwrap();
    assert_eq!(sent.str_at(&["status"]), Some("dnd"));
    c.send(r#"{"op":3,"d":{"status":"online","activities":[]}}"#)
        .await;
    assert_eq!(
        c.next().await.str_at(&["d", "echo", "d", "status"]),
        Some("online")
    );

    for (channel, status) in [(r#""11""#, "dnd"), ("null", "online")] {
        c.send(&format!(
            r#"{{"op":4,"d":{{"guild_id":"10","channel_id":{channel}}}}}"#
        ))
        .await;
        assert_eq!(c.next().await.at(&["d", "echo", "op"]), Some(&Val::Int(4)));
        assert_eq!(
            c.next().await.str_at(&["d", "echo", "d", "status"]),
            Some(status)
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_connection_does_not_fail_the_next_request() {
    let discord = Discord {
        hang_up: true,
        ..Default::default()
    };
    let rig = Rig::new("hangup", Config::default(), discord).await;
    let mut api = rig.api().await;
    for (method, body) in [
        ("GET", ""),
        ("POST", r#"{"a":1}"#),
        ("GET", ""),
        ("DELETE", ""),
    ] {
        let (status, _, _) = api.call(method, "/api/v9/users/@me/thing", body).await;
        assert_eq!(status, 200, "{method}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(rig.discord.requests.lock().unwrap().len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn every_gateway_format_is_rewritten_both_ways() {
    let cfg = config(&["game_activity_toggle", "clean_channel_names"]);
    let rig = Rig::new("gateway", cfg, Discord::default()).await;
    for encoding in ["json", "etf"] {
        for compress in ["", "&compress=zlib-stream", "&compress=zstd-stream"] {
            let query = format!("encoding={encoding}{compress}");
            let mut c = rig.gateway(&query, "mine").await;
            let ready = c.next().await;
            assert_eq!(ready.str_at(&["t"]), Some("READY"), "{query}");
            // The game was hidden from the very first payload on.
            let sent = ready.at(&["d", "echo", "d", "presence", "activities"]);
            assert_eq!(sent.unwrap().as_list().len(), 0, "{query}");
            let guild = &ready.at(&["d", "guilds"]).unwrap().as_list()[0];
            let channel = &guild.get("channels").unwrap().as_list()[0];
            assert_eq!(channel.str_at(&["name"]), Some("general"), "{query}");
            // Heartbeats pass through untouched.
            c.send(r#"{"op":1,"d":1}"#).await;
            assert_eq!(c.next().await.at(&["d", "echo", "op"]), Some(&Val::Int(1)));
        }
    }
    assert_eq!(rig.app.stats.undecodable.load(Ordering::Relaxed), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_config_change_updates_your_status_at_once() {
    let rig = Rig::new("live", Config::default(), Discord::default()).await;
    let mut c = rig
        .gateway("encoding=json&compress=zstd-stream", "mine")
        .await;
    c.next().await;
    rig.app.set_cfg(config(&["game_activity_toggle"]));
    let echo = c.next().await;
    assert_eq!(echo.at(&["d", "echo", "op"]), Some(&Val::Int(3)));
    let games = echo.at(&["d", "echo", "d", "activities"]).unwrap();
    assert!(games.as_list().is_empty());

    // The same after resuming the session on a new connection, where the client doesn't repeat
    // its status.
    drop(c);
    let mut c = rig.gateway("encoding=json", "mine").await;
    c.next().await;
    drop(c);
    let tls = rig.tls("gateway.discord.gg").await;
    let url = "wss://gateway.discord.gg/?encoding=json";
    let (ws, _) = tokio_tungstenite::client_async(url, tls).await.unwrap();
    let codec = Codec::from_query("encoding=json").unwrap();
    let mut c = Client {
        ws,
        codec,
        inflater: Inflater::None,
    };
    c.next().await;
    c.send(r#"{"op":6,"d":{"token":"mine","session_id":"session of mine","seq":1}}"#)
        .await;
    assert_eq!(c.next().await.str_at(&["t"]), Some("RESUMED"));
    rig.app.set_cfg(Config::default());
    let echo = c.next().await;
    let games = echo.at(&["d", "echo", "d", "activities"]).unwrap();
    assert_eq!(games.as_list().len(), 1, "the game is back");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_accounts_stay_apart() {
    let rig = Rig::new("accounts", Config::default(), Discord::default()).await;
    let mut a = rig.gateway("encoding=json", "mine").await;
    a.next().await;
    let mut b = rig.gateway("encoding=json", "other").await;
    b.next().await;
    let id = |token| crate::app::lock(&rig.app.account_for(token)).user_id;
    assert_eq!(id(Some("mine")), Some(1));
    assert_eq!(id(Some("other")), Some(2));
    assert_eq!(id(Some("unknown")), Some(2), "falls back to the latest");

    let open = || rig.app.stats.gateways.load(Ordering::Relaxed);
    assert_eq!(open(), 2);
    drop(a);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(open(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_huge_first_payload_gets_through() {
    let discord = Discord {
        padding: 20 << 20,
        ..Default::default()
    };
    let rig = Rig::new("huge", config(&["fake_nitro"]), discord).await;
    let mut c = rig.gateway("encoding=json", "mine").await;
    let ready = c.next().await;
    assert_eq!(ready.at(&["d", "user", "premium_type"]), Some(&Val::Int(2)));
    assert_eq!(ready.str_at(&["d", "padding"]).unwrap().len(), 20 << 20);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_without_the_certificate_is_noticed() {
    let rig = Rig::new("untrusted", Config::default(), Discord::default()).await;
    let nobody = Authority::load_or_create(&rig.dir.join("nobody")).unwrap();
    let ca = trusting(nobody.ca_der.clone()).unwrap();
    assert!(via_proxy(&rig.proxy, "discord.com", ca).await.is_err());
    let untrusted = || rig.app.stats.untrusted.load(Ordering::Relaxed);
    for _ in 0..50 {
        if untrusted() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(untrusted());
    rig.tls("discord.com").await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!untrusted(), "cleared once a client accepts it");
}
