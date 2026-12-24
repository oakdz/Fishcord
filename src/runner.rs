// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! The proxy/launcher runtime shared by the CLI, the tray controller and the Windows service.

use crate::app::App;
use crate::config::{Config, Paths};
use crate::launch::{self, Client};
use crate::proxy;
use anyhow::{Context, Result};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

pub async fn run(
    paths: Paths,
    launch_args: Option<(Vec<String>, Client)>,
    shutdown: Option<oneshot::Receiver<()>>,
    started: Option<std::sync::mpsc::Sender<String>>,
) -> Result<()> {
    let cfg = Config::load_or_init(&paths.config)?;
    let listen = cfg.listen.clone();
    let app = App::new(paths.clone(), cfg, false)?;
    app.spawn_reloader();
    let listener = proxy::bind(&listen)
        .await
        .with_context(|| format!("listening on {listen}"))?;
    if let Some(started) = started {
        let _ = started.send(format!("Running on {listen}"));
    }
    tracing::info!("Fishcord listening on {listen} (plugins: {})", {
        let cfg = app.cfg();
        app.plugins
            .iter()
            .filter(|p| p.enabled(&cfg))
            .map(|p| p.info().id)
            .collect::<Vec<_>>()
            .join(", ")
    });
    let server = tokio::spawn(proxy::serve(app.clone(), listener));

    let shutdown = wait_for_shutdown(shutdown);
    tokio::pin!(shutdown);
    if let Some((mut args, kind)) = launch_args {
        if args.is_empty() && kind == Client::Auto {
            args = launch::configured(&app.cfg());
        }
        let cmd = launch::command(&args, &listen, &paths, kind)?;
        tracing::info!("starting {:?}", cmd.get_program());
        let started = Instant::now();
        let mut child = tokio::process::Command::from(cmd)
            .spawn()
            .context("starting Discord")?;
        tokio::select! {
            status = child.wait() => {
                let status = status?;
                // Launchers (Update.exe, flatpak) hand off and exit at once: keep serving then.
                if started.elapsed() < Duration::from_secs(15) {
                    tracing::info!("launcher exited ({status}); still serving");
                    shutdown.await;
                } else {
                    tracing::info!("Discord exited ({status})");
                }
            }
            _ = &mut shutdown => {}
        }
        return Ok(());
    }
    tokio::select! {
        r = server => {
            r??;
            anyhow::bail!("proxy server stopped unexpectedly");
        },
        _ = &mut shutdown => {}
    }
    Ok(())
}

async fn wait_for_shutdown(shutdown: Option<oneshot::Receiver<()>>) {
    if let Some(shutdown) = shutdown {
        let _ = shutdown.await;
    } else {
        let _ = tokio::signal::ctrl_c().await;
    }
}
