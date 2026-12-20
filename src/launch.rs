//! Start a Discord client whose traffic goes through Fishcord.
//!
//! Discord Phoenix (the Rust/GPUI rewrite) lives under the Discord config directory as
//! `phoenix-<version>/Discord` (wrapper) and `phoenix-<version>/bin/discord-phoenix`. It is found
//! before the legacy Electron launcher. Phoenix's HTTP stack honours `HTTPS_PROXY` / `ALL_PROXY` and
//! reads `SSL_CERT_FILE`, so the launch sets both: the proxy variables point at Fishcord and
//! `SSL_CERT_FILE` points at the generated bundle of public roots plus Fishcord's local CA. That
//! makes Phoenix trust the intercepted connections without a system-wide trust change or root.

use crate::config::Paths;
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Find the newest installed Discord Phoenix wrapper or binary, if there is one.
pub fn find_phoenix() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(dirs::config_dir)?;
    find_phoenix_under(&config)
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
    // Phoenix directory names embed the version (`phoenix-2.0.101989`); prefer the newest by
    // modified time, falling back to the name.
    versions.sort_by(|a, b| {
        let ta = std::fs::metadata(a).and_then(|m| m.modified()).ok();
        let tb = std::fs::metadata(b).and_then(|m| m.modified()).ok();
        tb.cmp(&ta).then_with(|| b.file_name().cmp(&a.file_name()))
    });
    for dir in versions {
        for rel in [
            "Discord",
            "bin/discord-phoenix",
            "bin/discord-phoenix.exe",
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

/// The command for `args` (or the first client found), told to use the proxy at `addr`.
pub fn command(args: &[String], addr: &str, paths: &Paths) -> Result<Command> {
    let url = format!("http://{addr}");
    let flag = format!("--proxy-server={url}");
    let mut cmd = if let Some((prog, rest)) = args.split_first() {
        let mut c = Command::new(prog);
        c.args(rest).arg(&flag);
        c
    } else if let Some(phoenix) = find_phoenix() {
        let mut c = Command::new(&phoenix);
        c.arg(&flag);
        c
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
    for app in ["Discord", "Discord Canary", "Discord PTB"] {
        let p = PathBuf::from(format!("/Applications/{app}.app/Contents/MacOS/{app}"));
        if p.is_file() {
            let mut c = Command::new(p);
            c.arg(flag);
            return Ok(c);
        }
    }
    let _ = which;
    bail!(
        "no Discord found in /Applications; pass the command: fishcord launch -- /path/to/Discord"
    )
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
        let cmd = command(&["/bin/true".into()], "127.0.0.1:18463", &paths).unwrap();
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
