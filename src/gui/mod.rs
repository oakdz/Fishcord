// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! The Fishcord window (`fishcord gui`, and what the Mac app opens).
//!
//! It edits `config.toml`, which a running proxy re-reads by itself, so it works the same whether
//! this window hosts the proxy or a service or tray icon does.

mod log;
mod settings;
mod theme;

use crate::config::{Config, Paths};
use crate::host::{self, Host, State};
use crate::{ca, icon, launch, plugins, trust, vencord};
use anyhow::{Context as _, Result, anyhow};
use eframe::egui::{self, Align, Layout, RichText, Ui, ViewportCommand, vec2};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};
use theme::{BAD, CORAL, DEEP, GOOD, MUTED, TEXT, WATER, muted, primary, small, switch};

/// Wait this long after the last keystroke before saving.
const SAVE_DELAY: Duration = Duration::from_millis(500);

const LAUNCH: &str = "Launch Discord";
const TRAY: &str = if cfg!(target_os = "macos") {
    "menu bar"
} else {
    "tray"
};

pub fn run(paths: Paths) -> Result<()> {
    let cfg = Config::load_or_init(&paths.config)?;
    const ICON: u32 = 256;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Fishcord")
            .with_app_id("fishcord")
            .with_inner_size([940.0, 660.0])
            .with_min_inner_size([680.0, 440.0])
            .with_icon(egui::IconData {
                rgba: icon::icon_rgba(ICON, icon::ACTIVE),
                width: ICON,
                height: ICON,
            }),
        ..Default::default()
    };
    eframe::run_native(
        "Fishcord",
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(Window::new(paths, cfg, &cc.egui_ctx)))
        }),
    )
    .map_err(|e| anyhow!("opening the window: {e}"))
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Plugins,
    Messages,
    Setup,
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    On,
    Off,
}

/// Results of work done off the UI thread.
enum Done {
    Toast(Result<String, String>),
    Launched(Arc<AtomicBool>),
    DiscordOpen,
    Trusted(bool),
}

struct PluginRow {
    id: &'static str,
    name: &'static str,
    about: &'static str,
    upstream: &'static str,
    tags: &'static [&'static str],
}

struct Window {
    paths: Paths,
    cfg: Config,
    config_seen: Option<SystemTime>,
    unsaved: Option<Instant>,
    host: Host,
    rows: Vec<PluginRow>,
    page: Page,
    search: String,
    filter: Filter,
    log: log::Log,
    trusted: Option<bool>,
    autostart: bool,
    /// False once the Discord we started has quit.
    discord: Option<Arc<AtomicBool>>,
    busy: Option<&'static str>,
    ask_restart: bool,
    ask_close: bool,
    toast: Option<(Result<String, String>, Instant)>,
    next_poll: Instant,
    tx: Sender<Done>,
    rx: Receiver<Done>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

fn open_path(path: &Path) {
    #[cfg(target_os = "linux")]
    crate::desktop::open(path);
    #[cfg(target_os = "macos")]
    crate::macos::open(path);
    #[cfg(windows)]
    if let Err(e) = std::process::Command::new("explorer").arg(path).spawn() {
        tracing::warn!("explorer {}: {e}", path.display());
    }
}

/// Whether the tray starts at login, where Fishcord can manage that from here.
fn autostart() -> bool {
    #[cfg(target_os = "linux")]
    return crate::desktop::autostart_enabled();
    #[cfg(target_os = "macos")]
    return crate::macos::autostart_enabled();
    #[cfg(windows)]
    false
}

fn set_autostart(_on: bool) -> Result<()> {
    #[cfg(target_os = "linux")]
    return crate::desktop::set_autostart(_on);
    #[cfg(target_os = "macos")]
    return crate::macos::set_autostart(_on);
    #[cfg(windows)]
    anyhow::bail!("use `fishcord service install --auto-start --tray-at-logon`")
}

fn start_discord(paths: &Paths, cfg: &Config) -> Result<Arc<AtomicBool>> {
    let chosen = launch::configured(cfg);
    let automatic = chosen.is_empty();
    match launch::command(&chosen, &cfg.listen, paths, launch::Client::Auto) {
        Ok(cmd) => host::spawn_detached(cmd),
        Err(e) if automatic => {
            tracing::warn!("{e:#}");
            Err(anyhow!(
                "Discord wasn't found. Enter where it is under Setup."
            ))
        }
        Err(e) => Err(e),
    }
}

fn dialog(name: &str, ctx: &egui::Context) -> egui::Modal {
    egui::Modal::new(egui::Id::unique(name))
        .frame(egui::Frame::window(&ctx.global_style()).inner_margin(20))
}

impl Window {
    fn new(paths: Paths, cfg: Config, ctx: &egui::Context) -> Window {
        let (tx, rx) = channel();
        let repaint = ctx.clone();
        let window = Window {
            host: Host::start(paths.clone(), move || repaint.request_repaint()),
            rows: plugins::all()
                .iter()
                .map(|p| {
                    let i = p.info();
                    PluginRow {
                        id: i.id,
                        name: i.name,
                        about: i.about,
                        upstream: i.vencord,
                        tags: i.tags,
                    }
                })
                .collect(),
            config_seen: modified(&paths.config),
            paths,
            cfg,
            unsaved: None,
            page: Page::Plugins,
            search: String::new(),
            filter: Filter::All,
            log: log::Log::default(),
            trusted: None,
            autostart: autostart(),
            discord: None,
            busy: None,
            ask_restart: false,
            ask_close: false,
            toast: None,
            next_poll: Instant::now(),
            tx,
            rx,
        };
        window.check_trust(ctx);
        window
    }

    // ---- work --------------------------------------------------------------------------------------

    /// Run `job` on its own thread; its result arrives through `rx`.
    fn spawn(&self, ctx: &egui::Context, job: impl FnOnce() -> Done + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    fn check_trust(&self, ctx: &egui::Context) {
        self.spawn(ctx, || Done::Trusted(trust::is_trusted()));
    }

    fn say(&mut self, what: Result<String, String>) {
        self.toast = Some((what, Instant::now()));
    }

    fn save(&mut self) {
        self.unsaved = None;
        if let Err(e) = self.cfg.save(&self.paths.config) {
            self.say(Err(format!("{e:#}")));
        }
        self.config_seen = modified(&self.paths.config);
    }

    fn launch(&mut self, ctx: &egui::Context, quit_first: bool) {
        if self.unsaved.is_some() {
            self.save();
        }
        self.busy = Some(if quit_first {
            "Restarting Discord…"
        } else {
            "Starting Discord…"
        });
        let (paths, cfg) = (self.paths.clone(), self.cfg.clone());
        self.spawn(ctx, move || {
            let go = || -> Result<Done> {
                if quit_first {
                    launch::quit_discord()?;
                } else if launch::discord_running() {
                    return Ok(Done::DiscordOpen);
                }
                Ok(Done::Launched(start_discord(&paths, &cfg)?))
            };
            go().unwrap_or_else(|e| Done::Toast(Err(format!("{e:#}"))))
        });
    }

    fn set_trust(&mut self, ctx: &egui::Context, on: bool) {
        self.busy = Some("Waiting for your system…");
        let paths = self.paths.clone();
        let tx = self.tx.clone();
        self.spawn(ctx, move || {
            let go = || -> Result<&str> {
                if on {
                    let ca = ca::Authority::load_or_create(&paths.data)?;
                    ca.write_bundle(&paths.ca_bundle())?;
                    trust::install(&ca.ca_pem_path)?;
                    Ok("Certificate trusted")
                } else {
                    trust::uninstall()?;
                    Ok("Certificate removed")
                }
            };
            let result = go().map(str::to_string).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Done::Trusted(trust::is_trusted()));
            Done::Toast(result)
        });
    }

    fn import(&mut self) {
        let result = (|| {
            let file = vencord::find().context("No Vencord, Equicord or Vesktop settings found")?;
            let changes = vencord::import(&file, &mut self.cfg)?;
            self.cfg.save(&self.paths.config)?;
            Ok(match changes.len() {
                0 => "Nothing new to import".to_string(),
                1 => "Imported 1 plugin choice".into(),
                n => format!("Imported {n} plugin choices"),
            })
        })()
        .map_err(|e: anyhow::Error| format!("{e:#}"));
        self.config_seen = modified(&self.paths.config);
        self.say(result);
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(done) = self.rx.try_recv() {
            match done {
                Done::Trusted(t) => self.trusted = Some(t),
                Done::DiscordOpen => {
                    self.busy = None;
                    self.ask_restart = true;
                }
                Done::Launched(alive) => {
                    self.busy = None;
                    self.discord = Some(alive);
                    self.say(Ok("Discord is starting through Fishcord".into()));
                }
                Done::Toast(t) => {
                    self.busy = None;
                    self.say(t);
                }
            }
        }
        if let Some(at) = self.unsaved {
            match SAVE_DELAY.checked_sub(at.elapsed()) {
                Some(left) => ctx.request_repaint_after(left),
                None => self.save(),
            }
        }
        if Instant::now() >= self.next_poll {
            self.next_poll = Instant::now() + Duration::from_secs(1);
            let now = modified(&self.paths.config);
            if self.unsaved.is_none() && now != self.config_seen {
                self.config_seen = now;
                if let Ok(cfg) = Config::load(&self.paths.config) {
                    self.cfg = cfg;
                }
            }
            if self.page == Page::Messages {
                self.log.refresh(&self.paths.message_log());
            }
        }
        ctx.request_repaint_after(Duration::from_secs(1));

        // An app dropped on the window becomes the Discord to launch.
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(path) = dropped {
            self.cfg.client = path.to_string_lossy().into_owned();
            self.save();
            self.page = Page::Setup;
            self.say(Ok("That's now the Discord to launch".into()));
        }
    }

    fn discord_uses_us(&self) -> bool {
        matches!(self.host.state(), State::Hosted(_))
            && self
                .discord
                .as_ref()
                .is_some_and(|d| d.load(Ordering::Relaxed))
    }

    fn close(&mut self, ctx: &egui::Context, keep_running: bool) {
        self.host.stop();
        if keep_running && let Err(e) = host::spawn_self("tray") {
            tracing::error!("{e:#}");
        }
        self.discord = None;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    // ---- views -------------------------------------------------------------------------------------

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let texture = ui
                .data(|d| d.get_temp::<egui::TextureHandle>(egui::Id::unique("logo")))
                .unwrap_or_else(|| {
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [96, 96],
                        &icon::icon_rgba(96, icon::ACTIVE),
                    );
                    let t = ui
                        .ctx()
                        .load_texture("logo", image, egui::TextureOptions::LINEAR);
                    ui.data_mut(|d| d.insert_temp(egui::Id::unique("logo"), t.clone()));
                    t
                });
            ui.image((texture.id(), vec2(32.0, 32.0)));
            ui.label(RichText::new("Fishcord").size(20.0).strong().color(TEXT));
        });
        ui.add_space(14.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        for (page, label) in [
            (Page::Plugins, "Plugins"),
            (Page::Messages, "Messages"),
            (Page::Setup, "Setup"),
        ] {
            if theme::nav(ui, self.page == page, label).clicked() {
                self.page = page;
                self.next_poll = Instant::now();
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.label(small(format!("Version {}", env!("CARGO_PKG_VERSION"))));
            self.status(ui);
        });
    }

    fn status(&mut self, ui: &mut Ui) {
        let state = self.host.state();
        let (color, title, detail) = match &state {
            State::Starting => (MUTED, "Starting", String::new()),
            State::Hosted(app) => {
                let account = app.account.lock().unwrap();
                let who = match account.user_id {
                    Some(id) => format!("Signed in as {}", account.name_of(id)),
                    None => "Waiting for Discord".into(),
                };
                (GOOD, "Running", who)
            }
            State::Elsewhere => (GOOD, "Running", "In the background".into()),
            State::Stopped => (BAD, "Stopped", String::new()),
            State::Failed(e) => (BAD, "Not running", e.clone()),
        };
        // Bottom-up layout: the detail line comes first.
        if matches!(state, State::Failed(_) | State::Stopped) && ui.button("Try again").clicked() {
            let ctx = ui.ctx().clone();
            self.host = Host::start(self.paths.clone(), move || ctx.request_repaint());
        }
        if !detail.is_empty() {
            ui.add(egui::Label::new(small(detail)).wrap());
        }
        ui.horizontal(|ui| {
            theme::dot(ui, color);
            ui.label(title);
        });
    }

    fn header(&mut self, ui: &mut Ui, title: &str, detail: &str) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).heading().strong());
                ui.label(muted(detail));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ready = self.busy.is_none() && self.host.state().running();
                let button = primary(LAUNCH).min_size(vec2(130.0, 36.0));
                if ui.add_enabled(ready, button).clicked() {
                    self.launch(ui.ctx(), false);
                }
                if let Some(busy) = self.busy {
                    ui.label(muted(busy));
                    ui.spinner();
                }
            });
        });
        ui.add_space(8.0);
    }

    fn plugins_page(&mut self, ui: &mut Ui) {
        let on = self
            .rows
            .iter()
            .filter(|r| self.cfg.plugin_enabled(r.id) == Some(true))
            .count();
        let detail = format!("{on} of {} on. Changes apply right away.", self.rows.len());
        self.header(ui, "Plugins", &detail);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Search plugins")
                    .margin(egui::Margin::symmetric(10, 7))
                    .desired_width(260.0),
            );
            for (f, label) in [
                (Filter::All, "All"),
                (Filter::On, "On"),
                (Filter::Off, "Off"),
            ] {
                ui.selectable_value(&mut self.filter, f, label);
            }
        });
        ui.add_space(4.0);

        let needle = self.search.trim().to_lowercase();
        let mut changed_now = false;
        let mut changed_soon = false;
        let mut shown = 0;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for row in &self.rows {
                    let mut on = self.cfg.plugin_enabled(row.id).unwrap_or(false);
                    let wanted = match self.filter {
                        Filter::All => true,
                        Filter::On => on,
                        Filter::Off => !on,
                    };
                    let text = [row.name, row.id, row.about, row.upstream]
                        .join(" ")
                        .to_lowercase();
                    if !wanted || !(text.contains(&needle) || row.tags.iter().any(|t| *t == needle))
                    {
                        continue;
                    }
                    shown += 1;
                    ui.push_id(row.id, |ui| {
                        theme::card(ui, |ui| {
                            ui.horizontal(|ui| {
                                let text_width = ui.available_width() - 64.0;
                                ui.vertical(|ui| {
                                    ui.set_width(text_width);
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    ui.label(RichText::new(row.name).size(16.0).strong());
                                    ui.add(egui::Label::new(muted(row.about)).wrap());
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if switch(ui, &mut on, row.name).changed()
                                        && self.cfg.set_plugin(row.id, on).is_ok()
                                    {
                                        changed_now = true;
                                    }
                                });
                            });
                            if settings::has_options(&self.cfg, row.id) {
                                egui::CollapsingHeader::new(muted("Options"))
                                    .id_salt("options")
                                    .show(ui, |ui| {
                                        changed_soon |= settings::show(ui, &mut self.cfg, row.id);
                                    });
                            }
                        });
                    });
                }
                if shown == 0 {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| {
                        ui.label(muted("No plugins match."));
                        if ui.button("Show all plugins").clicked() {
                            self.search.clear();
                            self.filter = Filter::All;
                        }
                    });
                }
            });
        if changed_now {
            self.save();
        } else if changed_soon {
            self.unsaved = Some(Instant::now());
        }
    }

    fn messages_page(&mut self, ui: &mut Ui) {
        self.header(
            ui,
            "Messages",
            "Deleted and edited messages, newest first. Times are UTC.",
        );
        if self.log.entries.is_empty() {
            let logger = &self.cfg.plugins.message_logger;
            let on = logger.enabled && logger.write_log;
            ui.add_space(60.0);
            ui.vertical_centered(|ui| {
                if on {
                    ui.label(muted(
                        "Nothing yet. Messages show up here once someone deletes or edits one.",
                    ));
                } else {
                    ui.label(muted("Message Logger is off, so nothing is being saved."));
                    if ui.button("Turn on Message Logger").clicked() {
                        self.cfg.plugins.message_logger.enabled = true;
                        self.cfg.plugins.message_logger.write_log = true;
                        self.save();
                    }
                }
            });
            return;
        }
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for e in self.log.entries.iter().take(300) {
                    theme::card(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&e.author).strong());
                            ui.label(small(format!("{}  {}", e.place, e.time)));
                            let (word, color) = if e.edited {
                                ("Edited", MUTED)
                            } else {
                                ("Deleted", BAD)
                            };
                            ui.label(RichText::new(word).small().color(color));
                        });
                        let line = |ui: &mut Ui, text: RichText| {
                            ui.add(egui::Label::new(text).wrap().selectable(true));
                        };
                        if e.edited {
                            line(ui, muted(&e.was).strikethrough());
                        }
                        if !e.content.is_empty() {
                            line(ui, RichText::new(&e.content));
                        }
                        match e.attachments {
                            0 => {}
                            1 => {
                                ui.label(small("1 attachment"));
                            }
                            n => {
                                ui.label(small(format!("{n} attachments")));
                            }
                        }
                    });
                }
            });
    }

    fn setup_page(&mut self, ui: &mut Ui) {
        self.header(ui, "Setup", "What Fishcord needs from this computer.");
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                self.certificate_card(ui);
                self.discord_card(ui);
                if cfg!(not(windows)) {
                    self.background_card(ui);
                }
                theme::card(ui, |ui| {
                    ui.label(RichText::new("Your files").size(16.0).strong());
                    ui.label(muted(
                        "Plugin choices can be copied from Vencord, Equicord or Vesktop.",
                    ));
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Import plugin choices").clicked() {
                            self.import();
                        }
                        if ui.button("Open config file").clicked() {
                            open_path(&self.paths.config);
                        }
                        if ui.button("Open data folder").clicked() {
                            open_path(&self.paths.data);
                        }
                    });
                });
            });
    }

    fn certificate_card(&mut self, ui: &mut Ui) {
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Certificate").size(16.0).strong());
                match self.trusted {
                    None => {
                        ui.label(small("Checking"));
                    }
                    Some(true) => {
                        theme::dot(ui, GOOD);
                        ui.label(small("Trusted"));
                    }
                    Some(false) => {
                        theme::dot(ui, BAD);
                        ui.label(small("Not trusted yet"));
                    }
                }
            });
            ui.add(
                egui::Label::new(muted(
                    "Discord has to trust Fishcord's certificate before plugins can work. It was \
                     made on this computer and is only valid for Discord's own addresses.",
                ))
                .wrap(),
            );
            if cfg!(target_os = "macos") && self.trusted == Some(false) {
                ui.label(small("macOS will ask for your password."));
            }
            let free = self.busy.is_none();
            match self.trusted {
                Some(false) => {
                    if ui
                        .add_enabled(free, egui::Button::new("Trust certificate"))
                        .clicked()
                    {
                        self.set_trust(ui.ctx(), true);
                    }
                }
                Some(true)
                    if ui
                        .add_enabled(free, egui::Button::new("Remove certificate"))
                        .clicked() =>
                {
                    self.set_trust(ui.ctx(), false);
                }
                _ => {}
            }
        });
    }

    fn discord_card(&mut self, ui: &mut Ui) {
        theme::card(ui, |ui| {
            let title = ui.label(RichText::new("Discord to launch").size(16.0).strong());
            ui.add(
                egui::Label::new(muted(if cfg!(target_os = "macos") {
                    "Leave this empty to find Discord in Applications, or drop a Discord app on this window."
                } else {
                    "Leave this empty to find Discord automatically, or enter the path of its program."
                }))
                .wrap(),
            );
            let edit = egui::TextEdit::singleline(&mut self.cfg.client)
                .hint_text("Find automatically")
                .margin(egui::Margin::symmetric(10, 7))
                .desired_width(ui.available_width().min(520.0));
            if ui.add(edit).labelled_by(title.id).changed() {
                self.unsaved = Some(Instant::now());
            }
        });
    }

    fn background_card(&mut self, ui: &mut Ui) {
        theme::card(ui, |ui| {
            ui.label(RichText::new("Keep running").size(16.0).strong());
            ui.add(
                egui::Label::new(muted(format!(
                    "Fishcord has to be running while you use Discord. Start it in the {TRAY} at \
                     login and you won't need this window."
                )))
                .wrap(),
            );
            ui.horizontal(|ui| {
                let label = format!("Start in the {TRAY} at login");
                if switch(ui, &mut self.autostart, &label).changed()
                    && let Err(e) = set_autostart(self.autostart)
                {
                    self.autostart = !self.autostart;
                    self.say(Err(format!("{e:#}")));
                }
                ui.label(label);
            });
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.ask_restart {
            let r = dialog("restart", ctx).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new("Discord is already open").size(18.0).strong());
                ui.label(muted(
                    "Plugins only work when Discord is started from here. Restarting ends any call you're in.",
                ));
                ui.add_space(6.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(primary("Restart Discord")).clicked() {
                        self.launch(ctx, true);
                        ui.close();
                    }
                    if ui.button("Cancel").clicked() {
                        ui.close();
                    }
                });
            });
            self.ask_restart = !r.should_close();
        }
        if self.ask_close {
            let r = dialog("close", ctx).show(ctx, |ui| {
                ui.set_width(400.0);
                ui.label(
                    RichText::new("Discord is using Fishcord")
                        .size(18.0)
                        .strong(),
                );
                ui.label(muted(format!(
                    "If Fishcord quits, Discord loses its connection until you restart it. You can \
                     close the window and keep Fishcord in the {TRAY}."
                )));
                ui.add_space(6.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(primary(&format!("Keep in {TRAY}"))).clicked() {
                        self.close(ctx, true);
                        ui.close();
                    }
                    if ui.button("Quit").clicked() {
                        self.close(ctx, false);
                        ui.close();
                    }
                    if ui.button("Cancel").clicked() {
                        ui.close();
                    }
                });
            });
            self.ask_close = !r.should_close();
        }
    }

    fn toast(&mut self, ctx: &egui::Context) {
        let Some((what, at)) = &self.toast else {
            return;
        };
        // Errors stay until dismissed.
        if what.is_ok() && at.elapsed() > Duration::from_secs(4) {
            self.toast = None;
            return;
        }
        let mut dismiss = false;
        egui::Area::new(egui::Id::unique("toast"))
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-20.0, -20.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(ui.style())
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.set_max_width(400.0);
                        match what {
                            Ok(text) => {
                                ui.label(text);
                            }
                            Err(text) => {
                                ui.add(
                                    egui::Label::new(RichText::new(text).color(BAD))
                                        .wrap()
                                        .selectable(true),
                                );
                                dismiss = ui.button("Dismiss").clicked();
                            }
                        }
                    });
            });
        if dismiss {
            self.toast = None;
        }
    }
}

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.unsaved.is_some() {
                self.save();
            }
            if self.discord_uses_us() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.ask_close = true;
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        egui::Panel::left("sidebar")
            .resizable(false)
            .exact_size(190.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(DEEP).inner_margin(14))
            .show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(WATER).inner_margin(20))
            .show(ui, |ui| {
                if self.trusted == Some(false) && self.page != Page::Setup {
                    theme::card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("One step left: trust the certificate.").color(CORAL),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.button("Open Setup").clicked() {
                                    self.page = Page::Setup;
                                }
                            });
                        });
                    });
                    ui.add_space(8.0);
                }
                match self.page {
                    Page::Plugins => self.plugins_page(ui),
                    Page::Messages => self.messages_page(ui),
                    Page::Setup => self.setup_page(ui),
                }
            });
        let ctx = ui.ctx().clone();
        self.dialogs(&ctx);
        self.toast(&ctx);
    }
}
