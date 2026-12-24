// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

//! Fishcord: Vencord-style plugins in Rust for Discord's native client (Phoenix) and today's client.

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use fishcord::config::{Config, Paths};
#[cfg(target_os = "linux")]
use fishcord::desktop;
use fishcord::service::ServiceCmd;
use fishcord::{ca, launch, plugins, selftest, service, tray, trust, vencord};
use std::fs::OpenOptions;

#[derive(Parser)]
#[command(
    name = "fishcord",
    version,
    about = "Vencord-style plugins in Rust for Discord Phoenix, through a local proxy"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the proxy in the console. Point a client at it with `--proxy-server=http://127.0.0.1:18463`.
    Run,
    /// Open the Fishcord window: plugins, settings, message log and setup.
    #[cfg(all(
        feature = "gui",
        any(target_os = "linux", target_os = "macos", windows)
    ))]
    Gui,
    /// Run the proxy as a tray icon (Windows notification area, Linux tray, macOS menu bar).
    Tray {
        #[arg(long, hide = true)]
        config: Option<std::path::PathBuf>,
        #[arg(long, hide = true)]
        data: Option<std::path::PathBuf>,
    },
    /// Stop a Fishcord that runs in the background.
    Stop,
    /// Run the proxy and start Discord Phoenix (or another client) through it. Optional: the client command.
    Launch {
        /// Launch the stock / normal Phoenix install (~/.config/discord/phoenix-*)
        #[arg(long, conflicts_with = "plugin")]
        normal: bool,
        /// Launch the plugin-enabled Phoenix install (~/.local/opt/discord-phoenix)
        #[arg(long)]
        plugin: bool,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Install and manage the proxy service (Windows service, systemd user service, or launchd agent on macOS).
    Service {
        #[command(subcommand)]
        command: ServiceCmd,
    },
    /// First-time setup: write the config, make the local CA and trust it, import plugin choices.
    Setup,
    /// Trust the local CA in the certificate stores Discord uses.
    Trust,
    /// Remove the local CA from those stores.
    Untrust,
    /// List plugins and whether they're on.
    Plugins,
    /// Switch a plugin on.
    Enable { name: String },
    /// Switch a plugin off.
    Disable { name: String },
    /// Flip a plugin (e.g. `fishcord toggle game_activity_toggle`).
    Toggle { name: String },
    /// Read or change plugin settings in config.toml (dotted paths like plugins.keyword_notify.keywords).
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Copy plugin choices from Vencord, Testcord, Fishcord JS, Equicord or Vesktop settings.
    ImportVencord { path: Option<std::path::PathBuf> },
    /// Show deleted and edited messages saved by the message logger.
    Log {
        #[arg(short, default_value_t = 20)]
        n: usize,
    },
    /// Check everything works against the real Discord (no login needed).
    Selftest,
    /// Print where config, CA, bundle and logs live.
    Paths,
    /// Locate Phoenix's client access gate and show how Fishcord will open it.
    #[cfg(target_os = "linux")]
    Gate { path: Option<std::path::PathBuf> },
    /// Add Fishcord to the app menu and start the tray at login (or remove that).
    #[cfg(target_os = "linux")]
    Desktop {
        #[command(subcommand)]
        action: DesktopAction,
    },
}

#[derive(Subcommand)]
enum ConfigAction {
    /// Print a setting (e.g. `plugins.message_logger.cache_size`).
    Get { path: String },
    /// Change a setting; booleans, numbers, arrays and strings are parsed as TOML.
    Set { path: String, value: String },
}

#[cfg(target_os = "linux")]
#[derive(Subcommand)]
enum DesktopAction {
    /// App menu entry and icon, plus tray autostart at login.
    Install {
        /// Only the app menu entry; don't start the tray at login.
        #[arg(long)]
        no_autostart: bool,
    },
    /// Remove the app menu entry, the autostart entry and the icon.
    Uninstall,
}

fn main() -> Result<()> {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            #[cfg(windows)]
            attach_console()?;
            error.exit();
        }
    };
    let bare = cli.cmd.is_none();
    let command = cli.cmd.unwrap_or_else(default_command);
    let service_mode = cfg!(windows)
        && matches!(
            command,
            Cmd::Service {
                command: ServiceCmd::Run { .. }
            }
        );
    let mut paths = Paths::resolve();
    match &command {
        Cmd::Tray { config, data } => {
            if let Some(config) = config {
                paths.config = config.clone();
            }
            if let Some(data) = data {
                paths.data = data.clone();
            }
        }
        Cmd::Service {
            command: ServiceCmd::Run { config, data },
        } => {
            paths.config = config.clone();
            paths.data = data.clone();
        }
        _ => {}
    }
    let tray_mode =
        cfg!(windows) && (bare || matches!(command, Cmd::Tray { .. } | Cmd::Launch { .. }));
    // A tray or window started without a terminal (app menu, Finder, login) logs to the file as well.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let tray_mode = tray_mode
        || (matches!(command, Cmd::Tray { .. })
            && !std::io::IsTerminal::is_terminal(&std::io::stderr()));
    #[cfg(all(
        feature = "gui",
        any(target_os = "linux", target_os = "macos", windows)
    ))]
    let tray_mode = tray_mode
        || (matches!(command, Cmd::Gui)
            && (cfg!(windows) || !std::io::IsTerminal::is_terminal(&std::io::stderr())));
    #[cfg(windows)]
    if !tray_mode && !service_mode {
        attach_console()?;
    }
    init_logging(&paths, tray_mode || service_mode)?;

    let result = match command {
        #[cfg(all(
            feature = "gui",
            any(target_os = "linux", target_os = "macos", windows)
        ))]
        Cmd::Gui => fishcord::gui::run(paths),
        Cmd::Run => {
            tokio::runtime::Runtime::new()?.block_on(fishcord::runner::run(paths, None, None, None))
        }
        Cmd::Tray { .. } => tray::run(paths, None, launch::Client::Auto),
        Cmd::Launch {
            normal,
            plugin,
            command,
        } => {
            let kind = if normal {
                launch::Client::Normal
            } else if plugin {
                launch::Client::Plugin
            } else {
                launch::Client::Auto
            };
            #[cfg(windows)]
            {
                tray::run(paths, Some(command), kind)
            }
            #[cfg(not(windows))]
            {
                tokio::runtime::Runtime::new()?.block_on(fishcord::runner::run(
                    paths,
                    Some((command, kind)),
                    None,
                    None,
                ))
            }
        }
        Cmd::Stop => {
            let listen = Config::load_or_init(&paths.config)?.listen;
            println!(
                "{}",
                if fishcord::host::stop_running(&listen)? {
                    "stopped"
                } else {
                    "not running"
                }
            );
            Ok(())
        }
        Cmd::Service { command } => service::handle(command, &paths),
        Cmd::Setup => setup(&paths),
        Cmd::Trust => {
            let ca = ca::Authority::load_or_create(&paths.data)?;
            ca.write_bundle(&paths.ca_bundle())?;
            trust::install(&ca.ca_pem_path)
        }
        Cmd::Untrust => trust::uninstall(),
        Cmd::Plugins => list_plugins(&paths),
        Cmd::Enable { name } => switch(&paths, &name, Some(true)),
        Cmd::Disable { name } => switch(&paths, &name, Some(false)),
        Cmd::Toggle { name } => switch(&paths, &name, None),
        Cmd::Config { action } => match action {
            ConfigAction::Get { path } => {
                let cfg = Config::load_or_init(&paths.config)?;
                println!("{}", cfg.get_value(&path)?);
                Ok(())
            }
            ConfigAction::Set { path, value } => {
                let mut cfg = Config::load_or_init(&paths.config)?;
                check_choice(&path, &value)?;
                let change = cfg.set_value(&path, &value)?;
                cfg.save(&paths.config)?;
                println!("{change}");
                Ok(())
            }
        },
        Cmd::ImportVencord { path } => import(&paths, path),
        Cmd::Log { n } => show_log(&paths, n),
        Cmd::Selftest => tokio::runtime::Runtime::new()?.block_on(selftest::run(paths)),
        Cmd::Paths => {
            let show = |kind| match launch::find_phoenix_for(kind) {
                Some(p) => p.display().to_string(),
                None => "not found".into(),
            };
            write_out(&format!(
                "config        {}\nCA            {}\nbundle        {}\nlog           {}\nphoenix       {}\nplugin-phoenix {}\n",
                paths.config.display(),
                paths.data.join("ca.pem").display(),
                paths.ca_bundle().display(),
                paths.message_log().display(),
                show(launch::Client::Normal),
                show(launch::Client::Plugin)
            ));
            Ok(())
        }
        #[cfg(target_os = "linux")]
        Cmd::Gate { path } => {
            let client = path
                .or_else(launch::find_phoenix)
                .context("no Discord Phoenix found; pass its binary path")?;
            let loc = fishcord::gate::locate_gate(&client)?;
            let lib = fishcord::gate::install_library(&paths)?;
            let mut text = format!(
                "client  {}\ngate    rva {:#x} ({}; call site {:#x}; bytes {:02x} {:02x} {:02x})\n",
                client.display(),
                loc.rva,
                loc.literal,
                loc.call_site,
                loc.original[0],
                loc.original[1],
                loc.original[2],
            );
            match lib {
                Some(p) => text.push_str(&format!("shim    {}\n", p.display())),
                None => text.push_str("shim    libfishcord_gate.so not found beside the binary; run cargo build --release\n"),
            }
            write_out(&text);
            Ok(())
        }
        #[cfg(target_os = "linux")]
        Cmd::Desktop { action } => match action {
            DesktopAction::Install { no_autostart } => desktop::install(!no_autostart),
            DesktopAction::Uninstall => desktop::uninstall(),
        },
    };
    if (tray_mode || service_mode)
        && let Err(error) = &result
    {
        tracing::error!("Fishcord failed: {error:#}");
    }
    result
}

/// What a plain `fishcord` does: the tray on Windows, the window for a double-clicked Mac app,
/// otherwise the proxy in the foreground.
fn default_command() -> Cmd {
    #[cfg(target_os = "macos")]
    if fishcord::macos::is_menu_bar_helper() {
        return Cmd::Tray {
            config: None,
            data: None,
        };
    }
    #[cfg(all(feature = "gui", target_os = "macos"))]
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        return Cmd::Gui;
    }
    if cfg!(windows) {
        Cmd::Tray {
            config: None,
            data: None,
        }
    } else {
        Cmd::Run
    }
}

fn init_logging(paths: &Paths, tray_mode: bool) -> Result<()> {
    let filter = tracing_subscriber::EnvFilter::try_from_env("FISHCORD_LOG")
        .unwrap_or_else(|_| "fishcord=info".into());
    if tray_mode {
        let log_dir = paths.data.join("logs");
        std::fs::create_dir_all(&log_dir)
            .with_context(|| format!("creating log directory {}", log_dir.display()))?;
        let path = log_dir.join("fishcord.log");
        // Keep one old log, so it can't grow for ever.
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > 5 * 1024 * 1024) {
            let _ = std::fs::rename(&path, log_dir.join("fishcord.old.log"));
        }
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .context("opening Fishcord log")?;
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_target(false)
            .with_ansi(false)
            .with_writer(log)
            .try_init()
            .map_err(|error| anyhow::anyhow!("initializing file logger: {error}"))?;
    } else {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_target(false)
            .try_init()
            .map_err(|error| anyhow::anyhow!("initializing console logger: {error}"))?;
    }
    Ok(())
}

#[cfg(windows)]
fn attach_console() -> Result<()> {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole};

    // The GUI-subsystem executable has no console of its own when launched from a terminal.
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } != 0
        || std::io::Error::last_os_error().raw_os_error() == Some(5)
    {
        return Ok(());
    }
    if unsafe { AllocConsole() } != 0 {
        return Ok(());
    }
    Err(std::io::Error::last_os_error()).context("attaching to a console")
}

fn setup(paths: &Paths) -> Result<()> {
    let first_time = !paths.config.exists();
    let mut cfg = Config::load_or_init(&paths.config)?;
    println!("config: {}", paths.config.display());
    if let Some(p) = launch::find_phoenix() {
        println!("Discord Phoenix: {}", p.display());
        #[cfg(target_os = "linux")]
        match fishcord::gate::locate_gate(&p) {
            Ok(loc) => println!(
                "access gate: rva {:#x} ({}); Fishcord will open it on launch",
                loc.rva, loc.literal
            ),
            Err(e) => println!("access gate: not located ({e:#})"),
        }
    }
    #[cfg(target_os = "linux")]
    match fishcord::gate::install_library(paths)? {
        Some(p) => println!("gate shim: {}", p.display()),
        None => println!(
            "gate shim: libfishcord_gate.so not found beside the binary (build the whole workspace: cargo build --release)"
        ),
    }
    // Only the first time: running setup again must not undo choices made since.
    if first_time && let Some(v) = vencord::find() {
        let changes = vencord::import(&v, &mut cfg)?;
        cfg.save(&paths.config)?;
        println!(
            "imported from {}: {}",
            v.display(),
            if changes.is_empty() {
                "nothing new".into()
            } else {
                changes.join(", ")
            }
        );
    }
    let ca = ca::Authority::load_or_create(&paths.data)?;
    println!(
        "local CA: {} (only valid for {})",
        ca.ca_pem_path.display(),
        ca::CONSTRAINED_TO.join(", ")
    );
    if ca.write_bundle(&paths.ca_bundle())? {
        println!(
            "client bundle: {} (given to launched clients as SSL_CERT_FILE)",
            paths.ca_bundle().display()
        );
    }
    trust::install(&ca.ca_pem_path)?;
    println!("\nDone. Quit Discord fully, then start it with `fishcord launch`.");
    Ok(())
}

fn list_plugins(paths: &Paths) -> Result<()> {
    let cfg = Config::load_or_init(&paths.config)?;
    let all = plugins::all();
    let mut text = String::new();
    for (tag, title) in plugins::CATEGORIES {
        text.push_str(&format!("{title}\n"));
        for i in all.iter().map(|p| p.info()).filter(|i| i.tags[0] == *tag) {
            let on = if cfg.plugin_enabled(i.id) == Some(true) {
                "on "
            } else {
                "off"
            };
            text.push_str(&format!("  {on}  {:<22} {}\n", i.id, i.about));
        }
        text.push('\n');
    }
    text.push_str(&format!("Config: {}\n", paths.config.display()));
    write_out(&text);
    Ok(())
}

/// Options with a fixed list of values: catch a typo here, where it can be explained.
fn check_choice(path: &str, value: &str) -> Result<()> {
    let mut parts = path.splitn(3, '.');
    let (Some("plugins"), Some(id), Some(key)) = (parts.next(), parts.next(), parts.next()) else {
        return Ok(());
    };
    let Some(list) = plugins::choices(id, key) else {
        return Ok(());
    };
    let value = value.trim().trim_matches('"');
    if !list.iter().any(|(v, _)| *v == value) {
        let known: Vec<String> = list.iter().map(|(v, _)| format!("{v:?}")).collect();
        anyhow::bail!("{path} can be one of: {}", known.join(", "));
    }
    Ok(())
}

fn switch(paths: &Paths, name: &str, to: Option<bool>) -> Result<()> {
    let mut cfg = Config::load_or_init(&paths.config)?;
    let now = cfg
        .plugin_enabled(name)
        .with_context(|| format!("no plugin named {name} (see `fishcord plugins`)"))?;
    let on = to.unwrap_or(!now);
    cfg.set_plugin(name, on)?;
    cfg.save(&paths.config)?;
    println!("{name}: {}", if on { "on" } else { "off" });
    let reload = plugins::all()
        .iter()
        .any(|p| p.info().id == name && p.needs_reload());
    if reload && on != now {
        println!(
            "(press {} in Discord to see it everywhere)",
            plugins::RELOAD_KEYS
        );
    }
    Ok(())
}

fn import(paths: &Paths, path: Option<std::path::PathBuf>) -> Result<()> {
    let path = path
        .or_else(vencord::find)
        .context("no Vencord/Testcord/Fishcord settings found; pass the path to settings.json")?;
    let mut cfg = Config::load_or_init(&paths.config)?;
    let changes = vencord::import(&path, &mut cfg)?;
    cfg.save(&paths.config)?;
    println!("from {}:", path.display());
    if changes.is_empty() {
        println!("  nothing to change");
    }
    for c in changes {
        println!("  {c}");
    }
    Ok(())
}

fn write_out(text: &str) {
    use std::io::Write;
    let _ = std::io::stdout().write_all(text.as_bytes());
}

fn show_log(paths: &Paths, n: usize) -> Result<()> {
    let path = paths.message_log();
    let entries = fishcord::message_log::read(&path)
        .with_context(|| format!("reading {}", path.display()))?;
    if entries.is_empty() {
        println!("nothing logged yet ({})", path.display());
    }
    let mut text = String::new();
    for e in entries.iter().take(n).rev() {
        let (time, who, place) = (&e.time, &e.author, &e.place);
        text.push_str(&if e.edited {
            format!(
                "{time}  ✏ {who} in {place}: {:?} → {:?}\n",
                e.was, e.content
            )
        } else {
            format!("{time}  🗑 {who} in {place}: {:?}\n", e.content)
        });
    }
    write_out(&text);
    Ok(())
}
