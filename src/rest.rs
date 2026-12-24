// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! HTTPS requests to Discord's API (everything that isn't the gateway websocket).

use crate::app::App;
use crate::net::{Dialer, strip_hop_by_hop};
use crate::plugins::{self, route_of};
use crate::val::Val;
use anyhow::{Context, Result};
use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Full, combinators::BoxBody};
use hyper::body::{Body as _, Incoming};
use hyper::client::conn::http1::SendRequest;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use std::convert::Infallible;
use std::io::Read;
use std::sync::Arc;

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
pub type Body = BoxBody<Bytes, BoxError>;

pub fn full(b: impl Into<Bytes>) -> Body {
    Full::new(b.into()).map_err(|e| match e {}).boxed()
}

pub fn empty() -> Body {
    Empty::new().map_err(|e| match e {}).boxed()
}

pub fn incoming(b: Incoming) -> Body {
    b.map_err(|e| Box::new(e) as BoxError).boxed()
}

pub fn plain(status: StatusCode, text: &'static str) -> Response<Body> {
    let mut r = Response::new(full(text));
    *r.status_mut() = status;
    r
}

fn is_json(h: &HeaderMap) -> bool {
    h.get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"))
}

/// One kept-alive HTTPS connection to the real host, opened on first use and re-opened when it drops.
pub struct Upstream {
    host: String,
    dialer: Dialer,
    sender: tokio::sync::Mutex<Option<SendRequest<Body>>>,
}

impl Upstream {
    pub fn new(host: String, dialer: Dialer) -> Upstream {
        Upstream {
            host,
            dialer,
            sender: tokio::sync::Mutex::new(None),
        }
    }

    async fn connect(&self) -> Result<SendRequest<Body>> {
        let tls = self.dialer.dial(&self.host).await?;
        let (sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls)).await?;
        tokio::spawn(async move {
            if let Err(e) = conn.await {
                tracing::debug!("upstream connection closed: {e}");
            }
        });
        Ok(sender)
    }

    /// Send a request, on a fresh connection if Discord closed the old one in the meantime. That
    /// is normal after a pause, and must not reach the client as a failed request.
    async fn send(&self, mut req: Request<Body>) -> Result<Response<Incoming>> {
        // A read without a body can be repeated even if the connection broke halfway.
        let again = (matches!(*req.method(), Method::GET | Method::HEAD)
            && req.body().is_end_stream())
        .then(|| {
            (
                req.uri().clone(),
                req.method().clone(),
                req.headers().clone(),
            )
        });

        let mut slot = self.sender.lock().await;
        let mut fresh = false;
        loop {
            let ready = match slot.as_mut() {
                Some(s) => s.ready().await.is_ok(),
                None => false,
            };
            if !ready {
                *slot = Some(self.connect().await?);
                fresh = true;
            }
            let sender = slot.as_mut().context("no connection")?;
            let mut error = match sender.try_send_request(req).await {
                Ok(response) => return Ok(response),
                Err(e) => e,
            };
            *slot = None;
            if fresh {
                return Err(error.into_error().into());
            }
            req = match (error.take_message(), &again) {
                (Some(unsent), _) => unsent,
                (None, Some((uri, method, headers))) => {
                    let mut r = Request::new(empty());
                    *r.uri_mut() = uri.clone();
                    *r.method_mut() = method.clone();
                    *r.headers_mut() = headers.clone();
                    r
                }
                (None, None) => return Err(error.into_error().into()),
            };
        }
    }
}

pub async fn handle(
    app: Arc<App>,
    up: Arc<Upstream>,
    req: Request<Incoming>,
) -> Result<Response<Body>, Infallible> {
    let what = format!("{} {}", req.method(), req.uri().path());
    Ok(forward(app, up, req).await.unwrap_or_else(|e| {
        tracing::warn!("{what}: {e:#}");
        plain(StatusCode::BAD_GATEWAY, "Fishcord could not reach Discord")
    }))
}

fn local_reply(reply: plugins::Reply) -> Result<Response<Body>> {
    let mut r = match reply.body {
        Some(v) => {
            let mut r = Response::new(full(serde_json::to_vec(&v)?));
            r.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            );
            r
        }
        None => Response::new(empty()),
    };
    *r.status_mut() = StatusCode::from_u16(reply.status)?;
    Ok(r)
}

fn gunzip(data: &[u8]) -> Result<Bytes> {
    let mut out = Vec::with_capacity(data.len() * 4);
    flate2::read::MultiGzDecoder::new(data)
        .read_to_end(&mut out)
        .context("gzip response")?;
    Ok(out.into())
}

async fn forward(
    app: Arc<App>,
    up: Arc<Upstream>,
    req: Request<Incoming>,
) -> Result<Response<Body>> {
    let (mut parts, body) = req.into_parts();
    let method = parts.method.as_str().to_string();
    let route = route_of(parts.uri.path());
    let account = app.account_for(
        parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok()),
    );

    // Read the body only if a plugin wants to see it; uploads stream straight through.
    let read = app.wants_request(&method, &route) && is_json(&parts.headers);
    let (kept, stream) = if read {
        (Some(body.collect().await?.to_bytes()), None)
    } else {
        (None, Some(body))
    };
    let mut preq = plugins::Request {
        method,
        route,
        body: kept.as_deref().and_then(|b| serde_json::from_slice(b).ok()),
        body_changed: false,
    };
    if let Some(reply) = app.on_request(&account, &mut preq) {
        return local_reply(reply);
    }

    let out = match (preq.body.take(), kept, stream) {
        (Some(v), _, _) if preq.body_changed => {
            let b = serde_json::to_vec(&v)?;
            parts
                .headers
                .insert(header::CONTENT_LENGTH, HeaderValue::from(b.len()));
            full(b)
        }
        (_, Some(b), _) => full(b),
        (_, None, Some(s)) => incoming(s),
        _ => empty(),
    };

    strip_hop_by_hop(&mut parts.headers);
    parts.uri = parts
        .uri
        .path_and_query()
        .map_or("/", |p| p.as_str())
        .parse()?;
    let wants_response = app.wants_response(&preq.method, &preq.route);
    let client_takes_gzip = parts
        .headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("gzip"));
    if wants_response {
        // Fishcord reads gzip only, so don't let Discord pick anything else.
        parts
            .headers
            .insert(header::ACCEPT_ENCODING, HeaderValue::from_static("gzip"));
    }

    let resp = up.send(Request::from_parts(parts, out)).await?;
    let (mut rp, rb) = resp.into_parts();
    strip_hop_by_hop(&mut rp.headers);

    let encoding = rp.headers.get(header::CONTENT_ENCODING);
    let gzip = encoding.is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"gzip"));
    let readable = gzip || encoding.is_none();
    let rewrite = wants_response && readable && rp.status.is_success() && is_json(&rp.headers);
    // Also unpack answers we only asked to be gzipped for our own sake.
    let unpack = wants_response && gzip && !client_takes_gzip;
    if !rewrite && !unpack {
        return Ok(Response::from_parts(rp, incoming(rb)));
    }

    let raw = rb.collect().await?.to_bytes();
    let mut data = if gzip { gunzip(&raw)? } else { raw };
    if rewrite && let Ok(body) = serde_json::from_slice::<Val>(&data) {
        let mut pres = plugins::Response {
            status: rp.status.as_u16(),
            body,
            changed: false,
        };
        app.on_response(&account, &preq, &mut pres);
        if pres.changed {
            data = serde_json::to_vec(&pres.body)?.into();
            rp.status = StatusCode::from_u16(pres.status).unwrap_or(rp.status);
        }
    }
    rp.headers.remove(header::CONTENT_ENCODING);
    rp.headers
        .insert(header::CONTENT_LENGTH, HeaderValue::from(data.len()));
    Ok(Response::from_parts(rp, full(data)))
}
