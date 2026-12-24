// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Add the local CA to the certificate stores Discord reads (and remove it again).

use crate::ca::CA_NAME;
use anyhow::{Context, Result, bail};
use std::path::Path;
#[cfg(all(unix, not(target_os = "macos")))]
use std::path::PathBuf;
use std::process::Command;

fn run(cmd: &mut Command) -> Result<()> {
    let what = format!("{cmd:?}");
    let out = cmd.output().with_context(|| format!("running {what}"))?;
    if !out.status.success() {
        bail!(
            "{what} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// NSS databases browsers and Chromium/Electron builds of Discord read on Linux (native, Flatpak,
/// Snap, Firefox/LibreWolf profiles). External browsers can inherit Phoenix's proxy environment
/// when opened from the client, so they need to trust Fishcord's CA too.
#[cfg(all(unix, not(target_os = "macos")))]
fn nss_dbs() -> Vec<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    let mut v = vec![home.join(".pki/nssdb")];
    for root in [
        home.join(".mozilla/firefox"),
        home.join(".config/mozilla/firefox"),
        home.join("snap/firefox/common/.mozilla/firefox"),
        home.join(".var/app/org.mozilla.firefox/.mozilla/firefox"),
        home.join(".librewolf"),
        home.join(".config/librewolf"),
        home.join(".waterfox"),
        home.join(".config/waterfox"),
    ] {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let db = entry.path();
            if db.join("cert9.db").is_file() {
                v.push(db);
            }
        }
    }
    for app in [
        "com.discordapp.Discord",
        "com.discordapp.DiscordCanary",
        "dev.vencord.Vesktop",
    ] {
        let base = home.join(".var/app").join(app);
        if base.exists() {
            v.push(base.join(".pki/nssdb"));
        }
    }
    let snap = home.join("snap/discord/current");
    if snap.exists() {
        v.push(snap.join(".pki/nssdb"));
    }
    v
}

#[cfg(target_os = "macos")]
fn login_keychain() -> std::path::PathBuf {
    dirs::home_dir()
        .unwrap_or_default()
        .join("Library/Keychains/login.keychain-db")
}

/// Whether the store Discord reads on this system already trusts a Fishcord CA.
pub fn is_trusted() -> bool {
    #[cfg(target_os = "macos")]
    {
        // Being in the keychain isn't enough: look for it among the user's trust settings.
        Command::new("/usr/bin/security")
            .arg("dump-trust-settings")
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(CA_NAME))
    }
    #[cfg(windows)]
    {
        Command::new("certutil")
            .args(["-user", "-verifystore", "Root", CA_NAME])
            .output()
            .is_ok_and(|o| o.status.success())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let db = dirs::home_dir().unwrap_or_default().join(".pki/nssdb");
        Command::new("certutil")
            .arg("-d")
            .arg(format!("sql:{}", db.display()))
            .args(["-L", "-n", CA_NAME])
            .output()
            .is_ok_and(|o| o.status.success())
    }
}

pub fn install(ca: &Path) -> Result<()> {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if Command::new("certutil").arg("-H").output().is_err() {
            bail!(
                "`certutil` is missing: install NSS tools (Arch: nss, Debian/Ubuntu: libnss3-tools, Fedora: nss-tools)"
            );
        }
        for db in nss_dbs() {
            if !db.join("cert9.db").exists() {
                std::fs::create_dir_all(&db)?;
                run(Command::new("certutil")
                    .arg("-d")
                    .arg(format!("sql:{}", db.display()))
                    .args(["-N", "--empty-password"]))?;
            }
            run(Command::new("certutil")
                .arg("-d")
                .arg(format!("sql:{}", db.display()))
                .args(["-A", "-t", "C,,", "-n", CA_NAME, "-i"])
                .arg(ca))?;
            println!("trusted in {}", db.display());
        }
        println!(
            "\nApps that use the system store instead (possibly Discord's native client) need it there too;\n\
             that takes root, so run it yourself:\n  Arch/Fedora:   sudo trust anchor --store {0}\n  \
             Debian/Ubuntu: sudo cp {0} /usr/local/share/ca-certificates/fishcord.crt && sudo update-ca-certificates",
            ca.display()
        );
    }
    #[cfg(windows)]
    {
        // Current-user store: no admin needed; Windows asks you to confirm once.
        run(Command::new("certutil")
            .args(["-user", "-addstore", "Root"])
            .arg(ca))?;
        println!("trusted in your Windows certificate store (Current User > Trusted Root)");
    }
    #[cfg(target_os = "macos")]
    {
        // `-p ssl` limits the trust to TLS server certificates. macOS asks for your password.
        run(Command::new("/usr/bin/security")
            .args(["add-trusted-cert", "-r", "trustRoot", "-p", "ssl", "-k"])
            .arg(login_keychain())
            .arg(ca))?;
        println!("trusted in your login keychain");
    }
    Ok(())
}

pub fn uninstall() -> Result<()> {
    #[cfg(all(unix, not(target_os = "macos")))]
    for db in nss_dbs() {
        if db.join("cert9.db").exists() {
            let _ = run(Command::new("certutil")
                .arg("-d")
                .arg(format!("sql:{}", db.display()))
                .args(["-D", "-n", CA_NAME]));
            println!("removed from {}", db.display());
        }
    }
    #[cfg(windows)]
    run(Command::new("certutil").args(["-user", "-delstore", "Root", CA_NAME]))?;
    #[cfg(target_os = "macos")]
    {
        // `-t` removes the trust settings along with the certificate.
        run(Command::new("/usr/bin/security")
            .args(["delete-certificate", "-c", CA_NAME, "-t"])
            .arg(login_keychain()))?;
        println!("removed from your login keychain");
    }
    Ok(())
}
