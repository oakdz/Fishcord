// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! The local HTTP proxy. Clients send `CONNECT host:443`; Discord's API and gateway hosts are opened up
//! with a certificate from the local CA, everything else (CDN, media, voice, other sites) is tunnelled
//! through byte for byte.

use crate::app::App;
use crate::net::{dial_tcp, strip_hop_by_hop};
use crate::rest::{self, Body, Upstream, empty, plain};
use crate::{admin, gateway};
use anyhow::{Context, Result};
use hyper::body::Incoming;
use hyper::header::{self, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::upgrade::Upgraded;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use rustls::AlertDescription;
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::net::TcpListener;

pub async fn bind(addr: &str) -> Result<TcpListener> {
    Ok(TcpListener::bind(addr).await?)
}

/// Serve until the task is dropped.
pub async fn serve(app: Arc<App>, listener: TcpListener) -> Result<()> {
    // Connections end with the proxy, so stopping it really stops it.
    let mut connections = tokio::task::JoinSet::new();
    loop {
        while connections.try_join_next().is_some() {}
        let (sock, peer) = match listener.accept().await {
            Ok(c) => c,
            Err(e) => {
                // Out of file handles, or a client that gave up: neither is a reason to stop.
                tracing::warn!("accepting a connection: {e}");
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        if !peer.ip().is_loopback() {
            tracing::warn!("refused a connection from {peer}: Fishcord only serves this computer");
            continue;
        }
        sock.set_nodelay(true).ok();
        let app = app.clone();
        connections.spawn(async move {
            let svc = service_fn(move |req| front(app.clone(), req));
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

async fn front(app: Arc<App>, req: Request<Incoming>) -> Result<Response<Body>, Infallible> {
    if req.method() == Method::CONNECT {
        return Ok(connect(app, req));
    }
    // An absolute URI (`GET http://example.com/`) is ordinary HTTP proxying: apps started by the
    // client inherit HTTP_PROXY and expect that to work.
    if req.uri().scheme_str() == Some("http") {
        return Ok(forward_http(req).await.unwrap_or_else(|e| {
            tracing::debug!("http forward failed: {e:#}");
            plain(
                StatusCode::BAD_GATEWAY,
                "Fishcord could not reach the site\n",
            )
        }));
    }
    if req.uri().path().starts_with("/fishcord/") {
        return Ok(admin::handle(app, req).await);
    }
    Ok(plain(
        StatusCode::METHOD_NOT_ALLOWED,
        "Fishcord is an HTTP/HTTPS proxy: use it as the client's proxy (CONNECT for HTTPS).\n",
    ))
}

fn connect(app: Arc<App>, req: Request<Incoming>) -> Response<Body> {
    let Some(auth) = req.uri().authority().cloned() else {
        return plain(StatusCode::BAD_REQUEST, "CONNECT needs host:port\n");
    };
    tokio::spawn(async move {
        let (host, port) = (auth.host(), auth.port_u16().unwrap_or(443));
        let io = match hyper::upgrade::on(req).await {
            Ok(u) => TokioIo::new(u),
            Err(e) => return tracing::debug!("CONNECT upgrade failed: {e}"),
        };
        let result = if port == 443 && app.cfg().intercepts(host) {
            intercept(app, io, host).await
        } else {
            tunnel(io, host, port).await
        };
        if let Err(e) = result {
            tracing::debug!("{host}:{port}: {e:#}");
        }
    });
    Response::new(empty())
}

async fn forward_http(mut req: Request<Incoming>) -> Result<Response<Body>> {
    let authority = req
        .uri()
        .authority()
        .context("HTTP proxy request without a host")?
        .clone();
    if !req.headers().contains_key(header::HOST) {
        req.headers_mut()
            .insert(header::HOST, HeaderValue::from_str(authority.as_str())?);
    }
    strip_hop_by_hop(req.headers_mut());
    *req.uri_mut() = req
        .uri()
        .path_and_query()
        .map_or("/", |p| p.as_str())
        .parse()?;

    let tcp = dial_tcp(authority.host(), authority.port_u16().unwrap_or(80)).await?;
    let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tcp)).await?;
    tokio::spawn(async move {
        if let Err(e) = conn.await {
            tracing::debug!("http upstream connection closed: {e}");
        }
    });
    let mut resp = sender.send_request(req.map(rest::incoming)).await?;
    strip_hop_by_hop(resp.headers_mut());
    Ok(resp.map(rest::incoming))
}

async fn tunnel(mut io: TokioIo<Upgraded>, host: &str, port: u16) -> Result<()> {
    let mut up = dial_tcp(host, port).await?;
    tokio::io::copy_bidirectional(&mut io, &mut up).await?;
    Ok(())
}

/// Whether the client hung up because it doesn't trust the local CA.
fn refused_certificate(e: &std::io::Error) -> bool {
    matches!(
        e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()),
        Some(rustls::Error::AlertReceived(
            AlertDescription::UnknownCA
                | AlertDescription::BadCertificate
                | AlertDescription::CertificateUnknown
                | AlertDescription::CertificateExpired
                // An older Fishcord CA with the same name but another key.
                | AlertDescription::DecryptError
        ))
    )
}

async fn intercept(app: Arc<App>, io: TokioIo<Upgraded>, host: &str) -> Result<()> {
    let tls = match tokio_rustls::TlsAcceptor::from(app.server_tls.clone())
        .accept(io)
        .await
    {
        Ok(tls) => tls,
        Err(e) => {
            if refused_certificate(&e) && !app.stats.untrusted.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    "Discord refused Fishcord's certificate. Run `fishcord trust` (or use Setup in the window), then restart Discord"
                );
            }
            return Err(e.into());
        }
    };
    app.stats.untrusted.store(false, Ordering::Relaxed);
    let host = host.to_string();
    let upstream = Arc::new(Upstream::new(host.clone(), app.upstream.clone()));
    let svc = service_fn(move |req: Request<Incoming>| {
        let (app, upstream, host) = (app.clone(), upstream.clone(), host.clone());
        async move {
            if gateway::is_upgrade(&req) {
                Ok::<_, Infallible>(gateway::upgrade(app, req, host).await.unwrap_or_else(|e| {
                    tracing::warn!("gateway: {e:#}");
                    plain(
                        StatusCode::BAD_GATEWAY,
                        "Fishcord could not reach the gateway",
                    )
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
