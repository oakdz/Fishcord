// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Local control API on the proxy port (loopback only): used by the in-client Fishcord settings
//! page and handy from curl for scripting. Only non-CONNECT requests to `/fishcord/*` reach here.
//!
//! - `GET /fishcord/plugins` -> tab-separated `id, name, description, enabled(0|1)` lines
//! - `POST /fishcord/toggle?id=<plugin>&enabled=0|1` -> toggles (or sets) a plugin, saves config live

use crate::app::App;
use crate::rest::{Body, full};
use anyhow::Result;
use hyper::body::Incoming;
use hyper::header::{self, HeaderValue};
use hyper::{Request, Response, StatusCode};
use std::sync::Arc;

fn text(status: StatusCode, body: impl Into<bytes::Bytes>) -> Response<Body> {
    let body = body.into();
    let mut r = Response::new(full(body.clone()));
    *r.status_mut() = status;
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    r.headers_mut()
        .insert(header::CONTENT_LENGTH, HeaderValue::from(body.len()));
    r
}

fn query_value<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then_some(v)
    })
}

pub fn plugins_listing(app: &App) -> String {
    let cfg = app.cfg();
    let mut out = String::new();
    for p in &app.plugins {
        let info = p.info();
        let on = if p.enabled(&cfg) { 1 } else { 0 };
        out.push_str(&format!(
            "{}\t{}\t{}\t{on}\n",
            info.id, info.name, info.about
        ));
    }
    out
}

pub async fn handle(app: Arc<App>, req: Request<Incoming>) -> Response<Body> {
    match handle_inner(app, req).await {
        Ok(r) => r,
        Err(e) => text(StatusCode::BAD_REQUEST, format!("{e:#}\n")),
    }
}

async fn handle_inner(app: Arc<App>, req: Request<Incoming>) -> Result<Response<Body>> {
    let path = req.uri().path().to_string();
    let query = req.uri().query().unwrap_or("").to_string();
    match (req.method().as_str(), path.as_str()) {
        ("GET", "/fishcord/plugins") => Ok(text(StatusCode::OK, plugins_listing(&app))),
        ("GET", "/fishcord/health") => Ok(text(StatusCode::OK, "ok\n")),
        ("POST", "/fishcord/toggle") => {
            let id = query_value(&query, "id").ok_or_else(|| anyhow::anyhow!("missing id"))?;
            let enabled = query_value(&query, "enabled").map(|v| matches!(v, "1" | "true" | "on"));
            let now = app.set_plugin_enabled(id, enabled)?;
            Ok(text(
                StatusCode::OK,
                format!("{id}={}\n", if now { "on" } else { "off" }),
            ))
        }
        _ => Ok(text(StatusCode::NOT_FOUND, "unknown fishcord endpoint\n")),
    }
}
