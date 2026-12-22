// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! The local HTTP proxy. Clients send `CONNECT host:443`; Discord's API and gateway hosts are opened up
//! with a certificate from the local CA, everything else (CDN, media, voice, other sites) is tunnelled
//! through byte for byte.

use crate::app::App;
use crate::gateway;
use crate::rest::{self, Body, Upstream, empty, full};
use anyhow::{Context, Result};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::{TcpListener, TcpStream};

pub async fn bind(addr: &str) -> Result<TcpListener> {
    Ok(TcpListener::bind(addr).await?)
}

pub async fn serve(app: Arc<App>, listener: TcpListener) -> Result<()> {
    loop {
        let (sock, peer) = listener.accept().await?;
        if !peer.ip().is_loopback() {
            tracing::warn!("refused a connection from {peer}: Fishcord only serves this computer");
            continue;
        }
        sock.set_nodelay(true).ok();
        let app = app.clone();
        tokio::spawn(async move {
            let svc = service_fn(move |req| front(app.clone(), req, peer));
            if let Err(e) = http1::Builder::new()
                .serve_connection(TokioIo::new(sock), svc)
                .with_upgrades()
                .await
            {
                tracing::debug!("proxy connection: {e}");
            }
        });
    }
}

async fn front(
    app: Arc<App>,
    req: Request<Incoming>,
    _peer: SocketAddr,
) -> Result<Response<Body>, Infallible> {
    if req.method() != Method::CONNECT {
        if req.uri().path().starts_with("/fishcord/") {
            return Ok(crate::admin::handle(app, req).await);
        }
        // Plain HTTP proxy request (absolute URI like `http://discord.com/...`). Forward it over
        // HTTP/1.1 to the origin instead of rejecting it: apps launched by Phoenix inherit
        // HTTP_PROXY and expect ordinary HTTP proxying to work.
        if req.uri().scheme_str() == Some("http") {
            return Ok(match forward_http(req).await {
                Ok(r) => r,
                Err(e) => {
                    tracing::debug!("http forward failed: {e:#}");
                    let mut r = Response::new(full("Fishcord could not reach the site\n"));
                    *r.status_mut() = StatusCode::BAD_GATEWAY;
                    r
                }
            });
        }
        let mut r = Response::new(full(
            "Fishcord is an HTTP/HTTPS proxy: use it as the client's proxy (CONNECT for HTTPS).\n",
        ));
        *r.status_mut() = StatusCode::METHOD_NOT_ALLOWED;
        return Ok(r);
    }
    let Some(auth) = req.uri().authority().cloned() else {
        let mut r = Response::new(empty());
        *r.status_mut() = StatusCode::BAD_REQUEST;
        return Ok(r);
    };
    let host = auth.host().to_string();
    let port = auth.port_u16().unwrap_or(443);
    let intercept = port == 443 && app.cfg().intercepts(&host);
    tokio::spawn(async move {
        let upgraded = match hyper::upgrade::on(req).await {
            Ok(u) => u,
            Err(e) => return tracing::debug!("CONNECT upgrade failed: {e}"),
        };
        let io = TokioIo::new(upgraded);
        let result = if intercept {
            mitm(app, io, host.clone()).await
        } else {
            tunnel(io, &host, port).await
        };
        if let Err(e) = result {
            tracing::debug!("{host}:{port}: {e:#}");
        }
    });
    Ok(Response::new(empty()))
}

async fn forward_http(req: Request<Incoming>) -> Result<Response<Body>> {
    const MAX_BODY: usize = 64 * 1024 * 1024;
    let uri = req.uri().clone();
    let host = uri
        .host()
        .context("HTTP proxy request without a host")?
        .to_string();
    let port = uri.port_u16().unwrap_or(80);
    let path = uri
        .path_and_query()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| "/".into());
    let (parts, body) = req.into_parts();
    let bytes = body.collect().await?.to_bytes();
    if bytes.len() > MAX_BODY {
        let mut r = Response::new(full("Request body too large for the HTTP proxy\n"));
        *r.status_mut() = StatusCode::PAYLOAD_TOO_LARGE;
        return Ok(r);
    }
    let mut headers = parts.headers;
    for name in [
        "proxy-connection",
        "proxy-authenticate",
        "proxy-authorization",
        "connection",
        "keep-alive",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
        header::CONTENT_LENGTH.as_str(),
    ] {
        headers.remove(name);
    }
    headers.insert(header::CONTENT_LENGTH, bytes.len().into());
    let mut out = Request::new(Full::new(Bytes::from(bytes)));
    *out.method_mut() = parts.method;
    *out.uri_mut() = path.parse()?;
    *out.headers_mut() = headers;

    let tcp = TcpStream::connect((host.as_str(), port)).await?;
    tcp.set_nodelay(true).ok();
    let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tcp)).await?;
    tokio::spawn(async move {
        if let Err(e) = conn.await {
            tracing::debug!("http upstream connection closed: {e}");
        }
    });
    let resp = sender.send_request(out).await?;
    let (mut rp, rb) = resp.into_parts();
    for name in [
        "connection",
        "keep-alive",
        "proxy-connection",
        "proxy-authenticate",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ] {
        rp.headers.remove(name);
    }
    Ok(Response::from_parts(rp, rest::incoming(rb)))
}

async fn tunnel(mut io: TokioIo<hyper::upgrade::Upgraded>, host: &str, port: u16) -> Result<()> {
    let mut up = TcpStream::connect((host, port)).await?;
    up.set_nodelay(true).ok();
    tokio::io::copy_bidirectional(&mut io, &mut up).await?;
    Ok(())
}

async fn mitm(app: Arc<App>, io: TokioIo<hyper::upgrade::Upgraded>, host: String) -> Result<()> {
    let tls = tokio_rustls::TlsAcceptor::from(app.server_tls.clone())
        .accept(io)
        .await?;
    let upstream = Arc::new(Upstream::new(host.clone(), app.upstream_tls.clone()));
    let svc = service_fn(move |req: Request<Incoming>| {
        let (app, upstream, host) = (app.clone(), upstream.clone(), host.clone());
        async move {
            if gateway::is_upgrade(&req) {
                Ok::<_, Infallible>(gateway::upgrade(app, req, host).await.unwrap_or_else(|e| {
                    tracing::warn!("gateway: {e:#}");
                    let mut r = Response::new(full("Fishcord could not reach the gateway"));
                    *r.status_mut() = StatusCode::BAD_GATEWAY;
                    r
                }))
            } else {
                rest::handle(app, upstream, req).await
            }
        }
    });
    http1::Builder::new()
        .serve_connection(TokioIo::new(tls), svc)
        .with_upgrades()
        .await?;
    Ok(())
}
