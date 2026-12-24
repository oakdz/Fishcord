// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! The proxy/launcher runtime shared by the CLI, the tray controller and the Windows service.

use crate::app::App;
use crate::config::{Config, Paths};
use crate::launch::{self, Client};
use crate::{host, proxy};
use anyhow::{Context, Result, bail};
use std::time::{Duration, Instant};
use tokio::process::{Child, Command};
use tokio::sync::oneshot;

/// The command and client kind of `fishcord launch`.
type Launch = (Vec<String>, Client);

fn client(cfg: &Config, paths: &Paths, (mut args, kind): Launch) -> Result<Child> {
    if args.is_empty() && kind == Client::Auto {
        args = launch::configured(cfg);
    }
    let cmd = launch::command(&args, &cfg.listen, paths, kind)?;
    tracing::info!("starting {:?}", cmd.get_program());
    Command::from(cmd).spawn().context("starting Discord")
}

pub async fn run(
    paths: Paths,
    launch: Option<Launch>,
    shutdown: Option<oneshot::Receiver<()>>,
    started: Option<std::sync::mpsc::Sender<String>>,
) -> Result<()> {
    let cfg = Config::load_or_init(&paths.config)?;
    let listen = cfg.listen.clone();
    let listener = match proxy::bind(&listen).await {
        Ok(l) => l,
        Err(_) if host::healthy(&listen) => {
            let Some(launch) = launch else {
                bail!("Fishcord is already running on {listen} (`fishcord stop` ends it)");
            };
            // The service or tray does the work; just start Discord with it.
            tracing::info!("using the Fishcord already running on {listen}");
            client(&cfg, &paths, launch)?.wait().await?;
            return Ok(());
        }
        Err(e) => return Err(e).with_context(|| format!("listening on {listen}")),
    };
    let app = App::new(paths.clone(), cfg, false)?;
    app.spawn_reloader();
    if let Some(started) = started {
        let _ = started.send(format!("Running on {listen}"));
    }
    tracing::info!(
        "Fishcord listening on {listen} (plugins: {})",
        app.active_ids().join(", ")
    );
    let server = tokio::spawn(proxy::serve(app.clone(), listener));

    let done = async {
        tokio::select! {
            _ = wait_for_shutdown(shutdown) => {}
            _ = app.quit.notified() => tracing::info!("asked to quit"),
        }
    };
    let discord = async {
        let Some(launch) = launch else {
            return std::future::pending().await;
        };
        let started = Instant::now();
        let status = client(&app.cfg(), &paths, launch)?.wait().await?;
        // Launchers (Update.exe, flatpak) hand off and exit at once: keep serving then.
        if started.elapsed() < Duration::from_secs(15) {
            tracing::info!("launcher exited ({status}); still serving");
            std::future::pending::<()>().await;
        }
        tracing::info!("Discord exited ({status})");
        anyhow::Ok(())
    };
    tokio::select! {
        r = discord => r,
        r = server => {
            r??;
            bail!("proxy server stopped unexpectedly")
        }
        _ = done => Ok(()),
    }
}

async fn wait_for_shutdown(shutdown: Option<oneshot::Receiver<()>>) {
    if let Some(shutdown) = shutdown {
        let _ = shutdown.await;
    } else {
        let _ = tokio::signal::ctrl_c().await;
    }
}
