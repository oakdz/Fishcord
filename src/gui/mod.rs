// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! The Fishcord window (`fishcord gui`, and what the Mac app opens).
//!
//! It edits `config.toml`, which a running proxy re-reads by itself, so it works the same whether
//! this window hosts the proxy or a service or tray icon does.

mod bidi;
mod settings;
mod theme;

use crate::config::{Config, Paths};
use crate::host::{self, Host, State};
use crate::message_log::Log;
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

/// What happened to a plugin's card in this frame.
enum Edit {
    None,
    Switched,
    Option,
}

/// Results of work done off the UI thread.
enum Done {
    Toast(Result<String, String>),
    Launched(Arc<AtomicBool>),
    DiscordOpen,
    /// The background copy is gone; serve from this window.
    TakeOver,
    Trusted(bool),
}

struct PluginRow {
    info: plugins::Info,
    /// Everything the search looks at, in lower case.
    haystack: String,
    needs_reload: bool,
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
    /// A tag from `plugins::CATEGORIES`, or None for all.
    category: Option<&'static str>,
    log: Log,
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
        Ok(cmd) => host::spawn_client(cmd),
        Err(e) if automatic => {
            tracing::warn!("{e:#}");
            Err(anyhow!(
                "Discord wasn't found. Enter where it is under Setup."
            ))
        }
        Err(e) => Err(e),
    }
}

fn look(size: f32, color: egui::Color32) -> bidi::Look {
    bidi::Look {
        size,
        color,
        strike: false,
    }
}

/// A page's scrolling part, with room for the floating scroll bar beside the cards.
fn scroll(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 12.0);
            add(ui);
        });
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
                    let info = p.info();
                    let words = [info.name, info.id, info.about, info.vencord, info.tags[0]];
                    PluginRow {
                        haystack: words.join(" ").to_lowercase(),
                        needs_reload: p.needs_reload(),
                        info,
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
            category: None,
            log: Log::default(),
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

    fn start_host(&mut self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        self.host = Host::start(self.paths.clone(), move || ctx.request_repaint());
    }

    fn check_trust(&self, ctx: &egui::Context) {
        let ca = self.paths.data.join("ca.pem");
        self.spawn(ctx, move || Done::Trusted(trust::is_trusted(&ca)));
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
            let _ = tx.send(Done::Trusted(trust::is_trusted(&paths.data.join("ca.pem"))));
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
                Done::TakeOver => {
                    self.busy = None;
                    self.start_host(ctx);
                }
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

    /// Whether quitting would cut Discord off.
    fn discord_uses_us(&self) -> bool {
        let State::Hosted(app) = self.host.state() else {
            return false;
        };
        let started_here = self
            .discord
            .as_ref()
            .is_some_and(|d| d.load(Ordering::Relaxed));
        started_here || app.stats.gateways.load(Ordering::Relaxed) > 0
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
                let account = app.latest_account();
                let account = crate::app::lock(&account);
                let connected = app.stats.gateways.load(Ordering::Relaxed) > 0;
                let who = match account.user_id.filter(|_| connected) {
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
            self.start_host(ui.ctx());
        }
        if !detail.is_empty() {
            bidi::label(ui, &detail, look(12.5, MUTED));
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
            .filter(|r| self.cfg.plugin_enabled(r.info.id) == Some(true))
            .count();
        let detail = format!("{on} of {} on. Changes apply right away.", self.rows.len());
        self.header(ui, "Plugins", &detail);
        self.plugin_filters(ui);
        ui.add_space(4.0);

        let mut shown = 0;
        let mut switched = None;
        let mut edited = false;
        scroll(ui, |ui| {
            for (tag, title) in plugins::CATEGORIES {
                let rows: Vec<usize> = (0..self.rows.len())
                    .filter(|i| self.rows[*i].info.tags[0] == *tag && self.wanted(*i))
                    .collect();
                if rows.is_empty() {
                    continue;
                }
                if shown > 0 {
                    ui.add_space(12.0);
                }
                shown += rows.len();
                ui.label(muted(*title));
                for i in rows {
                    match self.plugin_card(ui, i) {
                        Edit::None => {}
                        Edit::Switched => switched = Some(i),
                        Edit::Option => edited = true,
                    }
                }
            }
            if shown == 0 {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.label(muted("No plugins match."));
                    if ui.button("Show all plugins").clicked() {
                        self.search.clear();
                        self.filter = Filter::All;
                        self.category = None;
                    }
                });
            }
        });
        if let Some(i) = switched {
            self.save();
            if self.rows[i].needs_reload {
                self.say(Ok(format!(
                    "Press {} in Discord to see it everywhere",
                    plugins::RELOAD_KEYS
                )));
            }
        } else if edited {
            self.unsaved = Some(Instant::now());
        }
    }

    fn plugin_filters(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Search plugins")
                    .margin(egui::Margin::symmetric(10, 7))
                    .desired_width(220.0),
            );
            let title = |tag: Option<&str>| {
                plugins::CATEGORIES
                    .iter()
                    .find(|(t, _)| Some(*t) == tag)
                    .map_or("All categories", |(_, title)| title)
            };
            egui::ComboBox::from_id_salt("category")
                .selected_text(title(self.category))
                .width(180.0)
                .height(400.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.category, None, title(None));
                    for (tag, name) in plugins::CATEGORIES {
                        ui.selectable_value(&mut self.category, Some(*tag), *name);
                    }
                });
            for (f, label) in [
                (Filter::All, "All"),
                (Filter::On, "On"),
                (Filter::Off, "Off"),
            ] {
                ui.selectable_value(&mut self.filter, f, label);
            }
        });
    }

    /// Whether the search and filters keep this plugin.
    fn wanted(&self, row: usize) -> bool {
        let row = &self.rows[row];
        let on = self.cfg.plugin_enabled(row.info.id) == Some(true);
        let state = match self.filter {
            Filter::All => true,
            Filter::On => on,
            Filter::Off => !on,
        };
        state
            && self.category.is_none_or(|c| c == row.info.tags[0])
            && self
                .search
                .to_lowercase()
                .split_whitespace()
                .all(|word| row.haystack.contains(word))
    }

    fn plugin_card(&mut self, ui: &mut Ui, row: usize) -> Edit {
        let info = &self.rows[row].info;
        let mut on = self.cfg.plugin_enabled(info.id) == Some(true);
        let mut edit = Edit::None;
        ui.push_id(info.id, |ui| {
            theme::card(ui, |ui| {
                ui.horizontal(|ui| {
                    let text_width = ui.available_width() - 64.0;
                    ui.vertical(|ui| {
                        ui.set_width(text_width);
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.label(RichText::new(info.name).size(16.0).strong());
                        ui.add(egui::Label::new(muted(info.about)).wrap());
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if switch(ui, &mut on, info.name).changed()
                            && self.cfg.set_plugin(info.id, on).is_ok()
                        {
                            edit = Edit::Switched;
                        }
                    });
                });
                if settings::has_options(&self.cfg, info.id) {
                    egui::CollapsingHeader::new(muted("Options"))
                        .id_salt("options")
                        .show(ui, |ui| {
                            if settings::show(ui, &mut self.cfg, info.id) {
                                edit = Edit::Option;
                            }
                        });
                }
            });
        });
        edit
    }

    fn messages_page(&mut self, ui: &mut Ui) {
        self.header(ui, "Messages", "Deleted and edited messages, newest first.");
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
        scroll(ui, |ui| {
            for e in self.log.entries.iter().take(300) {
                theme::card(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal_wrapped(|ui| {
                        // Separate labels, so a name written right to left stays by itself.
                        bidi::label(ui, &e.author, look(14.5, TEXT));
                        bidi::label(ui, &e.place, look(12.5, MUTED));
                        ui.label(small(&e.time));
                        let (word, color) = if e.edited {
                            ("Edited", MUTED)
                        } else {
                            ("Deleted", BAD)
                        };
                        ui.label(RichText::new(word).small().color(color));
                    });
                    if e.edited {
                        let was = bidi::Look {
                            strike: true,
                            ..look(14.5, MUTED)
                        };
                        bidi::label(ui, &e.was, was);
                    }
                    if !e.content.is_empty() {
                        bidi::label(ui, &e.content, look(14.5, TEXT));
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
        scroll(ui, |ui| {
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
        let elsewhere = matches!(self.host.state(), State::Elsewhere);
        theme::card(ui, |ui| {
            ui.label(RichText::new("Keep running").size(16.0).strong());
            let text = if elsewhere {
                "Fishcord is running in the background, so you can close this window.".to_string()
            } else {
                format!(
                    "Fishcord has to be running while you use Discord. Start it in the {TRAY} at \
                     login and you won't need this window."
                )
            };
            ui.add(egui::Label::new(muted(text)).wrap());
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
            let free = self.busy.is_none();
            if elsewhere
                && ui
                    .add_enabled(free, egui::Button::new("Stop it and run it here"))
                    .clicked()
            {
                self.busy = Some("Stopping the background copy…");
                let listen = self.cfg.listen.clone();
                self.spawn(ui.ctx(), move || match host::stop_running(&listen) {
                    Ok(_) => Done::TakeOver,
                    Err(e) => Done::Toast(Err(format!("{e:#}"))),
                });
            }
        });
    }

    /// The one thing standing in the way, if there is one.
    fn banner(&mut self, ui: &mut Ui) {
        let refused = match self.host.state() {
            State::Hosted(app) => app.stats.untrusted.load(Ordering::Relaxed),
            _ => false,
        };
        let setup = self.trusted == Some(false);
        let text = match (setup, refused) {
            (true, _) if self.page != Page::Setup => "One step left: trust the certificate.",
            (false, true) => {
                "Discord refused Fishcord's certificate. Restart it with Launch Discord."
            }
            _ => return,
        };
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(text).color(CORAL));
                if setup {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Open Setup").clicked() {
                            self.page = Page::Setup;
                        }
                    });
                }
            });
        });
        ui.add_space(8.0);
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
                self.banner(ui);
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
