// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! `fishcord tray` on macOS: a menu bar icon that keeps the proxy running without a window.

use crate::config::{Config, Paths};
use crate::host::{Host, State};
use crate::{host, icon, launch, macos, notify, plugins};
use anyhow::{Context, Result};
use std::time::{Duration, Instant, SystemTime};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
use winit::window::WindowId;

struct MenuBar {
    paths: Paths,
    host: Host,
    tray: Option<TrayIcon>,
    shown: String,
    status: MenuItem,
    open: MenuItem,
    launch: MenuItem,
    plugins: Vec<(plugins::Info, CheckMenuItem)>,
    login: CheckMenuItem,
    quit: MenuItem,
    config_seen: Option<SystemTime>,
    next_poll: Instant,
    error: Option<anyhow::Error>,
}

pub fn run(paths: Paths) -> Result<()> {
    let cfg = Config::load_or_init(&paths.config)?;
    let event_loop = EventLoop::builder()
        // Menu bar only: no Dock icon.
        .with_activation_policy(ActivationPolicy::Accessory)
        .build()
        .context("creating the menu bar event loop")?;
    let mut app = MenuBar {
        host: Host::start(paths.clone(), || {}),
        tray: None,
        shown: String::new(),
        status: MenuItem::new("Starting…", false, None),
        open: MenuItem::new("Open Fishcord", cfg!(feature = "gui"), None),
        launch: MenuItem::new("Launch Discord Through Fishcord", true, None),
        plugins: plugins::all()
            .iter()
            .map(|p| {
                let info = p.info();
                let on = cfg.plugin_enabled(info.id) == Some(true);
                let item = CheckMenuItem::new(info.name, true, on, None);
                (info, item)
            })
            .collect(),
        login: CheckMenuItem::new("Start at Login", true, macos::autostart_enabled(), None),
        quit: MenuItem::new("Quit Fishcord", true, None),
        config_seen: modified(&paths),
        next_poll: Instant::now(),
        error: None,
        paths,
    };
    event_loop
        .run_app(&mut app)
        .context("running the menu bar app")?;
    app.host.stop();
    app.error.map_or(Ok(()), Err)
}

fn modified(paths: &Paths) -> Option<SystemTime> {
    std::fs::metadata(&paths.config).ok()?.modified().ok()
}

impl MenuBar {
    fn build(&self) -> Result<TrayIcon> {
        let plugin_menu = Submenu::new("Plugins", true);
        for (tag, title) in plugins::CATEGORIES {
            let category = Submenu::new(title, true);
            for (info, item) in &self.plugins {
                if info.tags[0] == *tag {
                    category.append(item)?;
                }
            }
            plugin_menu.append(&category)?;
        }
        let line = PredefinedMenuItem::separator;
        let menu = Menu::with_items(&[
            &self.status,
            &line(),
            &self.open,
            &self.launch,
            &plugin_menu,
            &line(),
            &self.login,
            &self.quit,
        ])?;
        const SIZE: u32 = 44;
        Ok(TrayIconBuilder::new()
            .with_tooltip("Fishcord")
            .with_icon(Icon::from_rgba(
                icon::icon_rgba(SIZE, icon::ACTIVE),
                SIZE,
                SIZE,
            )?)
            .with_menu(Box::new(menu))
            .build()?)
    }

    fn refresh(&mut self) {
        let state = self.host.state();
        let text = match &state {
            State::Starting => "Starting…".to_string(),
            State::Hosted(_) => "Fishcord is running".into(),
            State::Elsewhere => "Fishcord is running (another process)".into(),
            State::Stopped => "Stopped".into(),
            State::Failed(e) => format!("Failed: {}", e.chars().take(60).collect::<String>()),
        };
        if text != self.shown {
            self.status.set_text(&text);
            self.launch.set_enabled(state.running());
            self.shown = text;
        }
        let now = modified(&self.paths);
        if now != self.config_seen {
            self.config_seen = now;
            if let Ok(cfg) = Config::load(&self.paths.config) {
                for (info, item) in &self.plugins {
                    item.set_checked(cfg.plugin_enabled(info.id) == Some(true));
                }
            }
        }
    }

    fn set_plugin(&self, id: &str, on: bool) -> Result<()> {
        let mut cfg = Config::load_or_init(&self.paths.config)?;
        cfg.set_plugin(id, on)?;
        cfg.save(&self.paths.config)
    }

    /// Off the main thread: finding and starting Discord takes a moment.
    fn launch_discord(&self) {
        let paths = self.paths.clone();
        std::thread::spawn(move || {
            let start = || -> Result<()> {
                if launch::discord_running() {
                    anyhow::bail!(
                        "Discord is already open. Quit it first, then launch it from here."
                    );
                }
                let cfg = Config::load_or_init(&paths.config)?;
                let chosen = launch::configured(&cfg);
                let cmd = launch::command(&chosen, &cfg.listen, &paths, launch::Client::Auto)?;
                host::spawn_client(cmd).map(|_| ())
            };
            if let Err(e) = start() {
                notify::desktop("Fishcord", &format!("{e:#}"));
            }
        });
    }

    fn clicked(&mut self, event: &MenuEvent, event_loop: &ActiveEventLoop) -> Result<()> {
        if event.id == *self.quit.id() {
            event_loop.exit();
        } else if event.id == *self.open.id() {
            host::spawn_self("gui")?;
        } else if event.id == *self.launch.id() {
            self.launch_discord();
        } else if event.id == *self.login.id() {
            let want = self.login.is_checked();
            if let Err(e) = macos::set_autostart(want) {
                self.login.set_checked(!want);
                return Err(e);
            }
        } else if let Some((info, item)) = self.plugins.iter().find(|(_, i)| event.id == *i.id()) {
            self.set_plugin(info.id, item.is_checked())?;
        }
        Ok(())
    }
}

impl ApplicationHandler for MenuBar {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.tray.is_none() {
            match self.build() {
                Ok(tray) => self.tray = Some(tray),
                Err(e) => {
                    self.error = Some(e);
                    event_loop.exit();
                }
            }
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if let Err(e) = self.clicked(&event, event_loop) {
                notify::desktop("Fishcord", &format!("{e:#}"));
            }
        }
        if Instant::now() >= self.next_poll {
            self.refresh();
            // `fishcord stop`, or the window taking over.
            if matches!(self.host.state(), State::Stopped) {
                event_loop.exit();
            }
            self.next_poll = Instant::now() + Duration::from_secs(1);
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(
            Instant::now() + Duration::from_millis(200),
        ));
    }
}
