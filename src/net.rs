// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Connections to the real Discord, shared by API requests and the gateway.

use anyhow::{Context, Result};
use hyper::header::HeaderMap;
use rustls::pki_types::ServerName;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

/// Give up on a connection attempt after this long, so a dead network shows up as an error in the
/// client instead of a request that hangs.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Opens verified TLS connections. The hosts Fishcord intercepts are always checked against the
/// public roots, whatever the client itself would have accepted.
#[derive(Clone)]
pub struct Dialer {
    tls: Arc<rustls::ClientConfig>,
    /// Tests send every connection here instead.
    #[cfg(test)]
    pub to: Option<std::net::SocketAddr>,
}

impl Dialer {
    pub fn new(extra_root: Option<rustls::pki_types::CertificateDer<'static>>) -> Dialer {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        if let Some(r) = extra_root {
            let _ = roots.add(r);
        }
        let mut c = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
        c.alpn_protocols = vec![b"http/1.1".to_vec()];
        Dialer {
            tls: Arc::new(c),
            #[cfg(test)]
            to: None,
        }
    }

    pub async fn dial(&self, host: &str) -> Result<TlsStream<TcpStream>> {
        let connect = async {
            #[cfg(test)]
            let tcp = match self.to {
                Some(addr) => TcpStream::connect(addr).await?,
                None => TcpStream::connect((host, 443)).await?,
            };
            #[cfg(not(test))]
            let tcp = TcpStream::connect((host, 443)).await?;
            tcp.set_nodelay(true).ok();
            let name = ServerName::try_from(host.to_string())?;
            anyhow::Ok(
                tokio_rustls::TlsConnector::from(self.tls.clone())
                    .connect(name, tcp)
                    .await?,
            )
        };
        tokio::time::timeout(CONNECT_TIMEOUT, connect)
            .await
            .context("timed out")
            .flatten()
            .with_context(|| format!("connecting to {host}"))
    }
}

/// Plain TCP with the same time limit, for traffic that is only passed along.
pub async fn dial_tcp(host: &str, port: u16) -> Result<TcpStream> {
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host, port)))
        .await
        .with_context(|| format!("connecting to {host}:{port} timed out"))??;
    tcp.set_nodelay(true).ok();
    Ok(tcp)
}

/// Remove headers that describe one connection rather than the message.
pub fn strip_hop_by_hop(h: &mut HeaderMap) {
    for name in [
        "connection",
        "keep-alive",
        "proxy-connection",
        "proxy-authenticate",
        "proxy-authorization",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ] {
        h.remove(name);
    }
}
