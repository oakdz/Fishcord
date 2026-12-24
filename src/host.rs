// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Runs the proxy on a background thread for the window and the macOS menu bar app, or recognises
//! that another Fishcord (service, tray, `fishcord run`) already serves the address.

use crate::app::App;
use crate::config::{Config, Paths};
use crate::proxy;
use anyhow::{Context, Result};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::oneshot;

#[derive(Clone)]
pub enum State {
    Starting,
    /// This process runs the proxy.
    Hosted(Arc<App>),
    /// Another Fishcord runs it.
    Elsewhere,
    Stopped,
    Failed(String),
}

impl State {
    pub fn running(&self) -> bool {
        matches!(self, State::Hosted(_) | State::Elsewhere)
    }
}

pub struct Host {
    state: Arc<Mutex<State>>,
    shutdown: Option<oneshot::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl Host {
    /// Start serving. `changed` is called from the worker thread after every state change.
    pub fn start(paths: Paths, changed: impl Fn() + Send + 'static) -> Host {
        let state = Arc::new(Mutex::new(State::Starting));
        let (tx, rx) = oneshot::channel();
        let shared = state.clone();
        let worker = std::thread::spawn(move || {
            let set = |s: State| {
                *shared.lock().unwrap() = s;
                changed();
            };
            match serve(paths, rx, &set) {
                Ok(end) => set(end),
                Err(e) => {
                    tracing::error!("proxy: {e:#}");
                    set(State::Failed(format!("{e:#}")));
                }
            }
        });
        Host {
            state,
            shutdown: Some(tx),
            worker: Some(worker),
        }
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    /// Stop a hosted proxy and wait until its port is free again.
    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop();
    }
}

fn serve(paths: Paths, shutdown: oneshot::Receiver<()>, set: &impl Fn(State)) -> Result<State> {
    let runtime = tokio::runtime::Runtime::new().context("starting the async runtime")?;
    let end = runtime.block_on(async {
        let cfg = Config::load_or_init(&paths.config)?;
        let listen = cfg.listen.clone();
        let listener = match proxy::bind(&listen).await {
            Ok(l) => l,
            Err(_) if healthy(&listen) => return Ok(State::Elsewhere),
            Err(e) => return Err(e).with_context(|| format!("listening on {listen}")),
        };
        let app = App::new(paths, cfg, false)?;
        app.spawn_reloader();
        tracing::info!("Fishcord listening on {listen}");
        let server = tokio::spawn(proxy::serve(app.clone(), listener));
        set(State::Hosted(app));
        tokio::select! {
            r = server => {
                r??;
                anyhow::bail!("the proxy stopped unexpectedly")
            }
            _ = shutdown => Ok(State::Stopped),
        }
    });
    runtime.shutdown_timeout(Duration::from_secs(2));
    end
}

/// Whether a Fishcord proxy answers on `listen`.
pub fn healthy(listen: &str) -> bool {
    let check = || -> Option<bool> {
        let addr = listen.parse().ok()?;
        let wait = Duration::from_millis(500);
        let mut s = TcpStream::connect_timeout(&addr, wait).ok()?;
        s.set_read_timeout(Some(wait)).ok()?;
        s.set_write_timeout(Some(wait)).ok()?;
        s.write_all(
            b"GET /fishcord/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .ok()?;
        let mut reply = String::new();
        s.take(4096).read_to_string(&mut reply).ok()?;
        Some(reply.starts_with("HTTP/1.1 200") && reply.ends_with("ok\n"))
    };
    check().unwrap_or(false)
}

/// Start another copy of this program (`gui`, `tray`) that outlives this one.
pub fn spawn_self(subcommand: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    if let Some(cmd) = crate::macos::bundled(subcommand) {
        return spawn_detached(cmd).map(|_| ());
    }
    let exe = std::env::current_exe().context("finding the fishcord binary")?;
    let mut cmd = Command::new(exe);
    cmd.arg(subcommand);
    spawn_detached(cmd).map(|_| ())
}

/// Spawn without tying the child to our terminal, and reap it when it exits.
pub fn spawn_detached(mut cmd: Command) -> Result<Arc<std::sync::atomic::AtomicBool>> {
    use std::sync::atomic::{AtomicBool, Ordering};
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let program = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("starting {program}"))?;
    let alive = Arc::new(AtomicBool::new(true));
    let flag = alive.clone();
    std::thread::spawn(move || {
        let _ = child.wait();
        flag.store(false, Ordering::Relaxed);
    });
    Ok(alive)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(host: &Host) -> State {
        for _ in 0..200 {
            match host.state() {
                State::Starting => std::thread::sleep(Duration::from_millis(25)),
                s => return s,
            }
        }
        panic!("proxy never started");
    }

    #[test]
    fn hosts_then_recognises_itself_then_frees_the_port() {
        let base = std::env::temp_dir().join(format!("fishcord-host-{}", std::process::id()));
        let paths = Paths {
            config: base.join("config.toml"),
            data: base.join("data"),
        };
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let cfg = Config {
            listen: format!("127.0.0.1:{port}"),
            ..Config::default()
        };
        cfg.save(&paths.config).unwrap();

        let mut first = Host::start(paths.clone(), || {});
        assert!(matches!(wait(&first), State::Hosted(_)));
        assert!(healthy(&cfg.listen));
        let second = Host::start(paths.clone(), || {});
        assert!(matches!(wait(&second), State::Elsewhere));
        first.stop();
        assert!(!healthy(&cfg.listen));
        let third = Host::start(paths, || {});
        assert!(matches!(wait(&third), State::Hosted(_)));
        drop(third);

        // A stranger on the port is an error, not "another Fishcord".
        let _stranger = std::net::TcpListener::bind(&cfg.listen).unwrap();
        assert!(!healthy(&cfg.listen));
        std::fs::remove_dir_all(&base).ok();
    }
}
