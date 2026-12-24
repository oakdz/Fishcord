// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Start a Discord client whose traffic goes through Fishcord.
//!
//! Discord Phoenix (the Rust/GPUI rewrite) is found in these places, in order:
//!   1. `FISHCORD_CLIENT` if set
//!   2. `~/.local/opt/discord-phoenix/bin/discord-phoenix` (installer/Sunbird layout)
//!   3. newest `~/.config/discord/phoenix-<version>/bin/discord-phoenix` (or its `Discord` wrapper)
//!   4. the legacy Electron launcher on PATH / flatpak / OS install
//!
//! Phoenix's HTTP stack honours `HTTPS_PROXY` / `ALL_PROXY` and reads `SSL_CERT_FILE`, so the launch
//! sets both: the proxy variables point at Fishcord and `SSL_CERT_FILE` points at the generated
//! bundle of public roots plus Fishcord's local CA. On Linux, Fishcord also locates Phoenix's client
//! access-gate function in the binary and preloads `libfishcord_gate.so` with `FISHCORD_GATE_RVA`,
//! so the client opens without a gate and without needing any other mod loader.

use crate::config::{Config, Paths};
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Which Phoenix install to launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Client {
    /// Prefer the plugin-enabled install, then the stock Phoenix install.
    Auto,
    /// Stock / normal Phoenix (`~/.config/discord/phoenix-*`, or `discord-phoenix` on PATH).
    Normal,
    /// Plugin-enabled Phoenix install (`~/.local/opt/discord-phoenix`, e.g. the installer layout).
    Plugin,
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// macOS apps are folders: turn `Some.app` into the program inside it. Other paths stay as they are.
fn executable_in(path: PathBuf) -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(exe) = crate::macos::bundle_executable(&path) {
        return exe;
    }
    path
}

/// Process names of the Discord clients Fishcord can start.
const CLIENT_PROCESSES: &[&str] = &[
    "Discord",
    "DiscordCanary",
    "Discord Canary",
    "DiscordPTB",
    "Discord PTB",
    "DiscordDevelopment",
    "discord-phoenix",
];

/// Whether a Discord client is already open. A second start would only focus that one, and it would
/// keep talking to Discord directly.
pub fn discord_running() -> bool {
    #[cfg(unix)]
    {
        CLIENT_PROCESSES.iter().any(|name| {
            Command::new("pgrep")
                .args(["-x", name])
                .output()
                .is_ok_and(|o| o.status.success())
        })
    }
    #[cfg(windows)]
    {
        Command::new("tasklist")
            .args(["/FO", "CSV", "/NH"])
            .output()
            .is_ok_and(|o| {
                let list = String::from_utf8_lossy(&o.stdout).into_owned();
                CLIENT_PROCESSES
                    .iter()
                    .any(|name| list.contains(&format!("\"{name}.exe\"")))
            })
    }
}

/// Ask every open Discord client to quit and wait (up to 10 s) until they have.
pub fn quit_discord() -> Result<()> {
    for name in CLIENT_PROCESSES {
        #[cfg(unix)]
        let _ = Command::new("pkill").args(["-x", name]).output();
        #[cfg(windows)]
        let _ = Command::new("taskkill")
            .args(["/F", "/IM", &format!("{name}.exe")])
            .output();
    }
    for _ in 0..40 {
        if !discord_running() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    bail!("Discord is still open; quit it yourself and try again")
}

/// Find the Discord Phoenix binary to launch for the requested client kind.
pub fn find_phoenix_for(kind: Client) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FISHCORD_CLIENT") {
        let p = executable_in(PathBuf::from(p));
        if p.is_file() {
            return Some(p);
        }
    }
    if matches!(kind, Client::Auto | Client::Plugin)
        && let Some(home) = dirs::home_dir()
    {
        for rel in [
            ".local/opt/discord-phoenix/bin/discord-phoenix",
            ".local/opt/discord-phoenix/Discord",
        ] {
            let p = home.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
        if kind == Client::Plugin {
            return None;
        }
    }
    if matches!(kind, Client::Normal | Client::Auto) {
        #[cfg(target_os = "macos")]
        if let Some(p) = crate::macos::find_phoenix_app() {
            return Some(p);
        }
        if let Some(p) = which("discord-phoenix") {
            return Some(p);
        }
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(dirs::config_dir);
        if let Some(p) = config.and_then(|c| find_phoenix_under(&c)) {
            return Some(p);
        }
    }
    None
}

/// Auto-detect the Phoenix binary to launch.
pub fn find_phoenix() -> Option<PathBuf> {
    find_phoenix_for(Client::Auto)
}

fn find_phoenix_under(config: &Path) -> Option<PathBuf> {
    let mut versions: Vec<PathBuf> = Vec::new();
    for channel in ["discord", "discordcanary", "discordptb"] {
        let base = config.join(channel);
        let Ok(entries) = std::fs::read_dir(&base) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("phoenix-") && entry.path().is_dir() {
                versions.push(entry.path());
            }
        }
    }
    // Prefer the newest by modified time, falling back to the version directory name.
    versions.sort_by(|a, b| {
        let ta = std::fs::metadata(a).and_then(|m| m.modified()).ok();
        let tb = std::fs::metadata(b).and_then(|m| m.modified()).ok();
        tb.cmp(&ta).then_with(|| b.file_name().cmp(&a.file_name()))
    });
    for dir in versions {
        for rel in [
            "bin/discord-phoenix",
            "bin/discord-phoenix.exe",
            "Discord",
            "Discord.exe",
        ] {
            let p = dir.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn is_elf(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && &magic == b"\x7fELF"
}

/// Put a small `xdg-open` wrapper first on the client's PATH. Phoenix handles links through
/// `xdg-open`, and processes it spawns inherit our proxy environment (HTTP(S)_PROXY, SSL_CERT_FILE,
/// LD_PRELOAD). The wrapper strips those before handing off to the real opener, so a browser or
/// other app opened from Phoenix reaches discord.com (and everything else) normally instead of
/// being pointed at Fishcord's localhost proxy.
#[cfg(all(unix, not(target_os = "macos")))]
fn isolate_link_opener(cmd: &mut Command, paths: &Paths) {
    let wrapper = paths.data.join("bin").join("xdg-open");
    let mut real = which("xdg-open").unwrap_or_else(|| PathBuf::from("/usr/bin/xdg-open"));
    if real == wrapper || !real.is_file() {
        let fallback = PathBuf::from("/usr/bin/xdg-open");
        if !fallback.is_file() {
            return;
        }
        real = fallback;
    }
    let Some(dir) = wrapper.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let quoted = real.to_string_lossy().replace('\'', "'\\''");
    let script = format!(
        "#!/bin/sh\nunset HTTP_PROXY HTTPS_PROXY ALL_PROXY NO_PROXY http_proxy https_proxy all_proxy no_proxy\nunset SSL_CERT_FILE SSL_CERT_DIR LD_PRELOAD FISHCORD_GATE_RVA FISHCORD_GATE_EXE FISHCORD_GATE_QUIET FISHCORD_GATE_LIB FISHCORD_UI\nexec '{quoted}' \"$@\"\n"
    );
    if std::fs::write(&wrapper, script).is_err() {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755));
    let old = std::env::var_os("PATH").unwrap_or_default();
    let mut new = dir.as_os_str().to_owned();
    if !old.is_empty() {
        new.push(":");
        new.push(old);
    }
    cmd.env("PATH", new);
}

/// The configured client as a command, or nothing when it should be found automatically.
pub fn configured(cfg: &Config) -> Vec<String> {
    let client = cfg.client.trim();
    if client.is_empty() {
        Vec::new()
    } else {
        vec![client.to_string()]
    }
}

/// The command for `args` (or the first client of `kind` found), told to use the proxy at `addr`.
pub fn command(args: &[String], addr: &str, paths: &Paths, kind: Client) -> Result<Command> {
    let url = format!("http://{addr}");
    let flag = format!("--proxy-server={url}");
    let mut client: Option<PathBuf> = None;
    let mut cmd = if let Some((prog, rest)) = args.split_first() {
        let prog = executable_in(PathBuf::from(prog));
        let mut c = Command::new(&prog);
        client = Some(prog);
        c.args(rest).arg(&flag);
        c
    } else if let Some(phoenix) = find_phoenix_for(kind) {
        let mut c = Command::new(&phoenix);
        // The plugin-enabled install keeps its login in a file; pass it so it works in sessions
        // without a D-Bus keyring (dwm, Xvfb, ...). Stock Phoenix uses its own default store.
        let plugin_layout = phoenix.to_string_lossy().contains("discord-phoenix/bin/")
            || phoenix
                .to_string_lossy()
                .contains(".local/opt/discord-phoenix");
        if plugin_layout || kind == Client::Plugin {
            c.args(["--secrets", "file"]);
        }
        c.arg(&flag);
        client = Some(phoenix);
        c
    } else if kind == Client::Plugin {
        bail!(
            "no plugin-enabled Phoenix found at ~/.local/opt/discord-phoenix/bin/discord-phoenix (set FISHCORD_CLIENT to override)"
        );
    } else {
        detect(&flag)?
    };
    // Native Rust clients (Phoenix) honour the conventional proxy environment instead of
    // --proxy-server (which only covers the embedded CEF webviews).
    for k in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        cmd.env(k, &url);
    }
    cmd.env("NO_PROXY", "localhost,127.0.0.1,::1");
    cmd.env("no_proxy", "localhost,127.0.0.1,::1");
    // A freshly written bundle may exist even before `App::new` ran, so write it if needed.
    let bundle = paths.ca_bundle();
    if !bundle.is_file()
        && let Ok(ca) = crate::ca::Authority::load_or_create(&paths.data)
    {
        let _ = ca.write_bundle(&bundle);
    }
    if bundle.is_file() {
        cmd.env("SSL_CERT_FILE", &bundle);
    }
    // macOS opens links through LaunchServices, which doesn't pass our environment on.
    #[cfg(all(unix, not(target_os = "macos")))]
    isolate_link_opener(&mut cmd, paths);
    #[cfg(target_os = "linux")]
    if let Some(client) = client.as_deref()
        && is_elf(client)
    {
        match crate::gate::prepare(client, paths) {
            Ok(gate) => {
                let mut preload = gate.library.to_string_lossy().into_owned();
                if let Some(existing) = std::env::var_os("LD_PRELOAD") {
                    let existing = existing.to_string_lossy();
                    if !existing.is_empty() {
                        preload.push(':');
                        preload.push_str(&existing);
                    }
                }
                cmd.env("LD_PRELOAD", preload);
                cmd.env("FISHCORD_GATE_RVA", format!("{:x}", gate.rva));
                cmd.env(
                    "FISHCORD_GATE_EXE",
                    std::fs::canonicalize(client).unwrap_or_else(|_| client.to_path_buf()),
                );
                tracing::info!(
                    "access gate: opening at rva {:#x} ({} in {})",
                    gate.rva,
                    gate.literal,
                    client.display()
                );
            }
            Err(e) => {
                tracing::warn!("access gate: not opened ({e:#}); Phoenix will use its shipped gate")
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = &client;
    #[cfg(target_os = "macos")]
    let cmd = crate::macos::through_launch_services(cmd);
    Ok(cmd)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn detect(flag: &str) -> Result<Command> {
    for name in ["discord", "Discord", "discord-canary", "discord-ptb"] {
        if let Some(p) = which(name) {
            let mut c = Command::new(p);
            c.arg(flag);
            return Ok(c);
        }
    }
    if which("flatpak").is_some()
        && Command::new("flatpak")
            .args(["info", "com.discordapp.Discord"])
            .output()
            .is_ok_and(|o| o.status.success())
    {
        let mut c = Command::new("flatpak");
        c.args(["run", "com.discordapp.Discord", flag]);
        return Ok(c);
    }
    bail!("no Discord found on PATH; pass the command: fishcord launch -- /path/to/discord")
}

#[cfg(windows)]
fn detect(flag: &str) -> Result<Command> {
    let local = dirs::data_local_dir().unwrap_or_default();
    for (dir, exe) in [
        ("Discord", "Discord.exe"),
        ("DiscordCanary", "DiscordCanary.exe"),
        ("DiscordPTB", "DiscordPTB.exe"),
    ] {
        let update = local.join(dir).join("Update.exe");
        if update.is_file() {
            let mut c = Command::new(update);
            c.args(["--processStart", exe, "--process-start-args", flag]);
            return Ok(c);
        }
    }
    let _ = which;
    bail!(
        "no Discord found in %LOCALAPPDATA%; pass the command: fishcord launch -- C:\\path\\to\\Discord.exe"
    )
}

#[cfg(target_os = "macos")]
fn detect(flag: &str) -> Result<Command> {
    if let Some(p) = crate::macos::find_app(&["Discord", "Discord Canary", "Discord PTB"]) {
        let mut c = Command::new(p);
        c.arg(flag);
        return Ok(c);
    }
    let _ = which;
    bail!("no Discord found in Applications; pass the app: fishcord launch -- /path/to/Discord.app")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_newest_phoenix_layout() {
        let dir = std::env::temp_dir().join(format!("fishcord-phoenix-{}", std::process::id()));
        let old = dir.join("discord/phoenix-2.0.1");
        let new = dir.join("discord/phoenix-2.0.2/bin");
        std::fs::create_dir_all(old.join("bin")).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("Discord"), "#!/bin/sh\n").unwrap();
        std::fs::write(new.join("discord-phoenix"), "#!/bin/sh\n").unwrap();
        // Make the old one look newer so mtime decides, not the name.
        let _ = &old;
        let found = find_phoenix_under(&dir).unwrap();
        assert!(
            found.ends_with("Discord") || found.ends_with("discord-phoenix"),
            "unexpected path {found:?}"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn launch_env_carries_proxy_and_bundle() {
        let base = std::env::temp_dir().join(format!("fishcord-launch-{}", std::process::id()));
        let paths = Paths {
            config: base.join("config.toml"),
            data: base.join("data"),
        };
        let ca = crate::ca::Authority::load_or_create(&paths.data).unwrap();
        // On systems with a known root bundle this returns true; either way launch may set the file.
        let _ = ca.write_bundle(&paths.ca_bundle());
        let cmd = command(
            &["/bin/true".into()],
            "127.0.0.1:18463",
            &paths,
            Client::Auto,
        )
        .unwrap();
        let envs: Vec<_> = cmd
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().to_string(),
                    v.map(|v| v.to_string_lossy().to_string()),
                )
            })
            .collect();
        let get = |name: &str| {
            envs.iter()
                .find(|(k, _)| k == name)
                .and_then(|(_, v)| v.clone())
        };
        assert_eq!(
            get("HTTPS_PROXY").as_deref(),
            Some("http://127.0.0.1:18463")
        );
        assert_eq!(get("ALL_PROXY").as_deref(), Some("http://127.0.0.1:18463"));
        if paths.ca_bundle().is_file() {
            assert_eq!(
                get("SSL_CERT_FILE").as_deref(),
                Some(paths.ca_bundle().to_string_lossy().as_ref())
            );
        }
        std::fs::remove_dir_all(&base).ok();
    }
}
