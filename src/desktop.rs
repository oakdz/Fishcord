// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Linux desktop integration: an app-menu entry and login autostart for the tray, and the systemd
//! user service behind `fishcord service` on Linux (the Windows service lives in `service`).

pub use crate::icon::{ACTIVE, INACTIVE, icon_argb, icon_svg};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const UNIT: &str = "fishcord.service";

fn home_config() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from("."))
}

fn home_data() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn menu_entry_path() -> PathBuf {
    home_data().join("applications").join("fishcord.desktop")
}

pub fn autostart_path() -> PathBuf {
    home_config().join("autostart").join("fishcord.desktop")
}

pub fn icon_path() -> PathBuf {
    home_data().join("icons/hicolor/scalable/apps/fishcord.svg")
}

pub fn unit_path() -> PathBuf {
    home_config().join("systemd").join("user").join(UNIT)
}

fn exe() -> Result<PathBuf> {
    std::env::current_exe().context("finding the fishcord binary")
}

/// Quote one argument for a desktop entry's `Exec=` line.
fn exec_quote(p: &Path) -> String {
    let s = p.display().to_string();
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/-_.+".contains(c))
    {
        return s;
    }
    let escaped = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('`', "\\`")
        .replace('$', "\\$");
    format!("\"{}\"", escaped.replace('%', "%%"))
}

fn desktop_entry(autostart: bool) -> Result<String> {
    let mut s = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Fishcord\n\
         GenericName=Discord plugins\n\
         Comment=Vencord-style plugins for Discord, through a local proxy\n\
         Exec={} {}\n\
         Icon=fishcord\n\
         Terminal=false\n\
         Categories=Network;Chat;\n\
         Keywords=discord;vencord;plugins;proxy;\n\
         StartupNotify=false\n\
         StartupWMClass=fishcord\n",
        exec_quote(&exe()?),
        if autostart || !cfg!(feature = "gui") {
            "tray"
        } else {
            "gui"
        }
    );
    if autostart {
        s.push_str("X-GNOME-Autostart-enabled=true\nX-GNOME-Autostart-Delay=3\n");
    }
    Ok(s)
}

fn write(path: &Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}

fn remove(path: &Path) -> Result<bool> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("removing {}", path.display())),
    }
}

/// Add Fishcord to the app menu (and, with `autostart`, start the tray at login).
pub fn install(autostart: bool) -> Result<()> {
    write(&icon_path(), &icon_svg())?;
    write(&menu_entry_path(), &desktop_entry(false)?)?;
    println!("app menu entry: {}", menu_entry_path().display());
    if autostart {
        set_autostart(true)?;
        println!("starts at login: {}", autostart_path().display());
    }
    let _ = Command::new("update-desktop-database")
        .arg(menu_entry_path().parent().unwrap())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    println!("\nOpen \"Fishcord\" from your app menu, or run `fishcord gui` / `fishcord tray`.");
    Ok(())
}

pub fn uninstall() -> Result<()> {
    for p in [menu_entry_path(), autostart_path(), icon_path()] {
        if remove(&p)? {
            println!("removed {}", p.display());
        }
    }
    Ok(())
}

pub fn autostart_enabled() -> bool {
    autostart_path().is_file()
}

pub fn set_autostart(on: bool) -> Result<()> {
    if on {
        write(&icon_path(), &icon_svg())?;
        write(&autostart_path(), &desktop_entry(true)?)
    } else {
        remove(&autostart_path()).map(|_| ())
    }
}

// ---- systemd user service ----------------------------------------------------------------------

fn systemctl(args: &[&str]) -> Result<std::process::Output> {
    Command::new("systemctl")
        .arg("--user")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .context("running systemctl --user (is systemd available?)")
}

fn systemctl_ok(args: &[&str]) -> Result<()> {
    let out = systemctl(args)?;
    if !out.status.success() {
        bail!(
            "systemctl --user {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

pub fn service_installed() -> bool {
    unit_path().is_file()
}

pub fn service_active() -> bool {
    systemctl(&["is-active", "--quiet", UNIT]).is_ok_and(|o| o.status.success())
}

pub fn service_start() -> Result<()> {
    systemctl_ok(&["start", UNIT])
}

pub fn service_stop() -> Result<()> {
    systemctl_ok(&["stop", UNIT])
}

pub fn service_restart() -> Result<()> {
    systemctl_ok(&["restart", UNIT])
}

fn unit_text() -> Result<String> {
    let exe = exe()?;
    let mut env = String::new();
    for k in ["FISHCORD_CONFIG", "FISHCORD_DATA", "FISHCORD_LOG"] {
        if let Some(v) = std::env::var_os(k) {
            env.push_str(&format!(
                "Environment=\"{k}={}\"\n",
                v.to_string_lossy().replace('"', "\\\"")
            ));
        }
    }
    Ok(format!(
        "[Unit]\n\
         Description=Fishcord: Vencord-style plugins for Discord (local proxy)\n\
         After=network-online.target\n\
         \n\
         [Service]\n\
         ExecStart=\"{}\" run\n\
         {env}\
         Restart=on-failure\n\
         RestartSec=3\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        exe.display().to_string().replace('"', "\\\"")
    ))
}

/// Install and start the systemd user service that runs `fishcord run`. Like the Windows service:
/// `auto_start` also starts it at login, `tray_at_logon` starts the tray controller at login.
pub fn service_install(auto_start: bool, tray_at_logon: bool) -> Result<()> {
    write(&unit_path(), &unit_text()?)?;
    systemctl_ok(&["daemon-reload"])?;
    if auto_start {
        systemctl_ok(&["enable", UNIT])?;
    }
    systemctl_ok(&["restart", UNIT])?;
    println!("installed and started {}", unit_path().display());
    if auto_start {
        println!("starts at login");
    }
    if tray_at_logon {
        set_autostart(true)?;
        println!("tray starts at login: {}", autostart_path().display());
    }
    println!("logs: journalctl --user -u fishcord -f");
    println!(
        "The tray (`fishcord tray`) now controls this service instead of running its own proxy."
    );
    Ok(())
}

pub fn service_uninstall() -> Result<()> {
    if !service_installed() {
        println!("not installed");
        return Ok(());
    }
    let _ = systemctl(&["disable", "--now", UNIT]);
    remove(&unit_path())?;
    let _ = systemctl(&["daemon-reload"]);
    println!("stopped and removed {}", unit_path().display());
    Ok(())
}

pub fn service_status() -> Result<()> {
    if !service_installed() {
        println!("not installed (install it with `fishcord service install --auto-start`)");
        return Ok(());
    }
    let out = systemctl(&["status", "--no-pager", UNIT])?;
    print!("{}", String::from_utf8_lossy(&out.stdout));
    Ok(())
}

// ---- misc ------------------------------------------------------------------------------------------

/// Open a file or folder with the desktop's default app.
pub fn open(path: &Path) {
    let r = Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match r {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => tracing::warn!("xdg-open {}: {e}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_quoting() {
        assert_eq!(
            exec_quote(Path::new("/usr/bin/fishcord")),
            "/usr/bin/fishcord"
        );
        assert_eq!(
            exec_quote(Path::new("/home/a b/fishcord")),
            "\"/home/a b/fishcord\""
        );
    }
}
