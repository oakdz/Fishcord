// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! `fishcord tray` on Linux: a tray icon (StatusNotifierItem, the freedesktop/KDE tray protocol) so
//! the proxy runs without a terminal. If the systemd user service is installed the tray controls it;
//! otherwise the tray runs the proxy itself. The Windows tray is in `tray`.

use crate::config::{Config, Paths};
use crate::{app, desktop, launch, notify, plugins, proxy};
use anyhow::{Context, Result};
use ksni::TrayMethods;
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem, SubMenu};
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug, PartialEq)]
enum Proxy {
    /// This process runs the proxy.
    Hosted,
    /// Something else (another `fishcord run`, say) already listens on the address.
    Elsewhere,
    /// Couldn't start the proxy.
    Failed(String),
    /// The systemd user service runs the proxy; the tray only controls it.
    Service { active: bool },
}

struct AshTray {
    paths: Paths,
    listen: String,
    proxy: Proxy,
    cfg: Config,
    autostart: bool,
}

impl AshTray {
    fn running(&self) -> bool {
        matches!(
            self.proxy,
            Proxy::Hosted | Proxy::Elsewhere | Proxy::Service { active: true }
        )
    }

    fn status_line(&self) -> String {
        match &self.proxy {
            Proxy::Hosted => format!("Proxy running on {}", self.listen),
            Proxy::Elsewhere => format!("Proxy running elsewhere on {}", self.listen),
            Proxy::Failed(e) => format!("Proxy failed: {e}"),
            Proxy::Service { active: true } => format!("Service running on {}", self.listen),
            Proxy::Service { active: false } => "Service stopped".into(),
        }
    }

    fn toggle_plugin(&mut self, id: &str) {
        let r = (|| -> Result<bool> {
            let mut cfg = Config::load_or_init(&self.paths.config)?;
            let on = !cfg.plugin_enabled(id).context("unknown plugin")?;
            cfg.set_plugin(id, on)?;
            cfg.save(&self.paths.config)?;
            self.cfg = cfg;
            Ok(on)
        })();
        match r {
            Ok(true) => {
                if let Some(p) = plugins::all().iter().find(|p| p.info().id == id)
                    && p.needs_reload()
                {
                    notify::desktop(
                        &format!("{} is on", p.info().name),
                        &format!(
                            "Press {} in Discord to see it everywhere.",
                            plugins::RELOAD_KEYS
                        ),
                    );
                }
            }
            Ok(false) => {}
            Err(e) => notify::desktop("Fishcord", &format!("Couldn't switch {id}: {e:#}")),
        }
    }

    fn launch_discord(&self) {
        let r = launch::command(
            &launch::configured(&self.cfg),
            &self.listen,
            &self.paths,
            launch::Client::Auto,
        )
        .and_then(|cmd| {
            let mut cmd = cmd;
            cmd.stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            cmd.spawn().context("starting Discord")
        });
        match r {
            Ok(mut child) => {
                tracing::info!("started Discord (pid {})", child.id());
                std::thread::spawn(move || child.wait());
            }
            Err(e) => notify::desktop("Fishcord", &format!("{e:#}")),
        }
    }
}

/// Run a service command off the D-Bus task; the poller picks up the new state.
fn service_action(name: &'static str, f: fn() -> Result<()>) {
    std::thread::spawn(move || {
        if let Err(e) = f() {
            notify::desktop("Fishcord", &format!("Couldn't {name} the service: {e:#}"));
        }
    });
}

impl ksni::Tray for AshTray {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "fishcord".into()
    }

    fn title(&self) -> String {
        "Fishcord".into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let colour = if self.running() {
            desktop::ACTIVE
        } else {
            desktop::INACTIVE
        };
        [16, 22, 24, 32, 48, 64]
            .into_iter()
            .map(|s| ksni::Icon {
                width: s as i32,
                height: s as i32,
                data: desktop::icon_argb(s, colour),
            })
            .collect()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let on = plugins::all()
            .iter()
            .filter(|p| self.cfg.plugin_enabled(p.info().id) == Some(true))
            .count();
        ksni::ToolTip {
            title: "Fishcord".into(),
            description: format!("{}\n{on} plugins on", self.status_line()),
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items: Vec<MenuItem<Self>> = vec![
            StandardItem {
                label: self.status_line(),
                enabled: false,
                ..Default::default()
            }
            .into(),
        ];

        if let Proxy::Service { active } = self.proxy {
            items.push(if active {
                StandardItem {
                    label: "Stop service".into(),
                    icon_name: "media-playback-stop".into(),
                    activate: Box::new(|_: &mut Self| {
                        service_action("stop", desktop::service_stop)
                    }),
                    ..Default::default()
                }
                .into()
            } else {
                StandardItem {
                    label: "Start service".into(),
                    icon_name: "media-playback-start".into(),
                    activate: Box::new(|_: &mut Self| {
                        service_action("start", desktop::service_start)
                    }),
                    ..Default::default()
                }
                .into()
            });
            items.push(
                StandardItem {
                    label: "Restart service".into(),
                    icon_name: "view-refresh".into(),
                    activate: Box::new(|_: &mut Self| {
                        service_action("restart", desktop::service_restart)
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }

        #[cfg(feature = "gui")]
        items.push(
            StandardItem {
                label: "Open Fishcord".into(),
                icon_name: "fishcord".into(),
                activate: Box::new(|_: &mut Self| {
                    if let Err(e) = crate::host::spawn_self("gui") {
                        notify::desktop("Fishcord", &format!("{e:#}"));
                    }
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: "Launch Discord through Fishcord".into(),
                icon_name: "system-run".into(),
                enabled: self.running(),
                activate: Box::new(|t: &mut Self| t.launch_discord()),
                ..Default::default()
            }
            .into(),
        );
        items.push(MenuItem::Separator);

        let all = plugins::all();
        let plugin_items = plugins::CATEGORIES
            .iter()
            .map(|(tag, title)| {
                let submenu = all
                    .iter()
                    .map(|p| p.info())
                    .filter(|i| i.tags[0] == *tag)
                    .map(|info| {
                        let id = info.id;
                        CheckmarkItem {
                            label: info.name.into(),
                            checked: self.cfg.plugin_enabled(id) == Some(true),
                            activate: Box::new(move |t: &mut Self| t.toggle_plugin(id)),
                            ..Default::default()
                        }
                        .into()
                    })
                    .collect();
                SubMenu {
                    label: title.to_string(),
                    submenu,
                    ..Default::default()
                }
                .into()
            })
            .collect();
        items.push(
            SubMenu {
                label: "Plugins".into(),
                icon_name: "application-x-addon".into(),
                submenu: plugin_items,
                ..Default::default()
            }
            .into(),
        );

        items.push(
            StandardItem {
                label: "Edit config".into(),
                icon_name: "document-edit".into(),
                activate: Box::new(|t: &mut Self| desktop::open(&t.paths.config)),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: "Open data folder".into(),
                icon_name: "folder".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = std::fs::create_dir_all(&t.paths.data);
                    desktop::open(&t.paths.data)
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(MenuItem::Separator);
        items.push(
            CheckmarkItem {
                label: "Start tray at login".into(),
                checked: self.autostart,
                activate: Box::new(|t: &mut Self| {
                    let want = !t.autostart;
                    match desktop::set_autostart(want) {
                        Ok(()) => t.autostart = want,
                        Err(e) => notify::desktop("Fishcord", &format!("{e:#}")),
                    }
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: match self.proxy {
                    Proxy::Service { active: true } => "Quit tray (service keeps running)".into(),
                    Proxy::Hosted => "Quit Fishcord (stops the proxy)".into(),
                    _ => "Quit".into(),
                },
                icon_name: "application-exit".into(),
                activate: Box::new(|_: &mut Self| std::process::exit(0)),
                ..Default::default()
            }
            .into(),
        );
        items
    }
}

/// Only one tray per user: hold an abstract unix socket for as long as we run.
fn single_instance() -> Option<std::os::unix::net::UnixListener> {
    use std::os::linux::net::SocketAddrExt;
    let user = std::env::var("USER").unwrap_or_default();
    let addr =
        std::os::unix::net::SocketAddr::from_abstract_name(format!("fishcord-tray-{user}")).ok()?;
    std::os::unix::net::UnixListener::bind_addr(&addr).ok()
}

pub async fn run(paths: Paths) -> Result<()> {
    let Some(_lock) = single_instance() else {
        notify::desktop("Fishcord", "Fishcord is already running in the tray.");
        return Ok(());
    };

    let cfg = Config::load_or_init(&paths.config)?;
    let listen = cfg.listen.clone();

    let proxy = if desktop::service_installed() {
        Proxy::Service {
            active: desktop::service_active(),
        }
    } else {
        match proxy::bind(&listen).await {
            Ok(listener) => {
                let app = app::App::new(paths.clone(), cfg.clone(), false)?;
                app.spawn_reloader();
                tracing::info!("Fishcord listening on {listen}");
                tokio::spawn(async move {
                    tokio::select! {
                        _ = proxy::serve(app.clone(), listener) => {}
                        _ = app.quit.notified() => std::process::exit(0),
                    }
                });
                Proxy::Hosted
            }
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse) =>
            {
                tracing::info!("{listen} is in use: assuming another Fishcord is serving it");
                Proxy::Elsewhere
            }
            Err(e) => {
                tracing::error!("listening on {listen}: {e:#}");
                notify::desktop("Fishcord", &format!("Couldn't listen on {listen}: {e:#}"));
                Proxy::Failed(e.to_string())
            }
        }
    };

    let hosted = proxy == Proxy::Hosted;
    let tray = AshTray {
        paths: paths.clone(),
        listen,
        proxy,
        cfg,
        autostart: desktop::autostart_enabled(),
    };
    // Don't fail if no tray host is up yet (e.g. started at login before the panel): register
    // as soon as one appears.
    let handle = match tray.assume_sni_available(true).spawn().await {
        Ok(handle) => handle,
        Err(e) if hosted => {
            // Discord depends on the proxy, not on its icon.
            tracing::warn!("no tray icon ({e}). The proxy keeps running; `fishcord stop` ends it");
            return std::future::pending().await;
        }
        Err(e) => return Err(e).context("starting the tray icon (is D-Bus running?)"),
    };

    // Keep the menu in step with changes made elsewhere: the config file, the service, autostart.
    let mtime = |p: &std::path::Path| -> Option<SystemTime> {
        std::fs::metadata(p).and_then(|m| m.modified()).ok()
    };
    let mut last = mtime(&paths.config);
    let mut last_service = None;
    let mut last_autostart = desktop::autostart_enabled();
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        if handle.is_closed() {
            return Ok(());
        }
        let now = mtime(&paths.config);
        let cfg = if now != last {
            last = now;
            Config::load(&paths.config).ok()
        } else {
            None
        };
        let service = if desktop::service_installed() {
            Some(
                tokio::task::spawn_blocking(desktop::service_active)
                    .await
                    .unwrap_or(false),
            )
        } else {
            None
        };
        let autostart = desktop::autostart_enabled();
        if cfg.is_none() && service == last_service && autostart == last_autostart {
            continue;
        }
        last_service = service;
        last_autostart = autostart;
        handle
            .update(move |t| {
                if let Some(c) = cfg {
                    t.cfg = c;
                }
                if let (Some(active), Proxy::Service { .. }) = (service, &t.proxy) {
                    t.proxy = Proxy::Service { active };
                }
                t.autostart = autostart;
            })
            .await;
    }
}
