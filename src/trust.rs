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

/// The certificates in some PEM text, without line breaks so they can be compared.
#[cfg(unix)]
fn certificates(pem: &str) -> Vec<String> {
    pem.split("-----BEGIN CERTIFICATE-----")
        .skip(1)
        .filter_map(|c| c.split("-----END CERTIFICATE-----").next())
        .map(|c| c.split_whitespace().collect())
        .collect()
}

/// Whether the store Discord reads on this system trusts this CA. An older one with the same name
/// doesn't count: Discord would refuse the connection.
pub fn is_trusted(ca: &Path) -> bool {
    #[cfg(unix)]
    let listed = |cmd: &mut Command| {
        let (Ok(out), Ok(ours)) = (cmd.output(), std::fs::read_to_string(ca)) else {
            return false;
        };
        let ours = certificates(&ours);
        let theirs = certificates(&String::from_utf8_lossy(&out.stdout));
        !ours.is_empty() && ours.iter().all(|c| theirs.contains(c))
    };
    #[cfg(target_os = "macos")]
    {
        // Being in the keychain isn't enough: it must also be among the user's trust settings.
        listed(
            Command::new("/usr/bin/security")
                .args(["find-certificate", "-a", "-p", "-c", CA_NAME])
                .arg(login_keychain()),
        ) && Command::new("/usr/bin/security")
            .arg("dump-trust-settings")
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(CA_NAME))
    }
    #[cfg(windows)]
    {
        let _ = ca;
        Command::new("certutil")
            .args(["-user", "-verifystore", "Root", CA_NAME])
            .output()
            .is_ok_and(|o| o.status.success())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let db = dirs::home_dir().unwrap_or_default().join(".pki/nssdb");
        listed(
            Command::new("certutil")
                .arg("-d")
                .arg(format!("sql:{}", db.display()))
                .args(["-L", "-a", "-n", CA_NAME]),
        )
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
            // One at a time: an earlier CA may still be there under the same name.
            for _ in 0..10 {
                let deleted = run(Command::new("certutil")
                    .arg("-d")
                    .arg(format!("sql:{}", db.display()))
                    .args(["-D", "-n", CA_NAME]));
                if deleted.is_err() {
                    break;
                }
            }
            println!("removed from {}", db.display());
        }
    }
    #[cfg(windows)]
    run(Command::new("certutil").args(["-user", "-delstore", "Root", CA_NAME]))?;
    #[cfg(target_os = "macos")]
    {
        // By hash, because deleting by name fails when an earlier CA is still there too. `-t`
        // removes the trust settings along with the certificate.
        let found = Command::new("/usr/bin/security")
            .args(["find-certificate", "-a", "-Z", "-c", CA_NAME])
            .arg(login_keychain())
            .output()?;
        for hash in String::from_utf8_lossy(&found.stdout)
            .lines()
            .filter_map(|l| l.strip_prefix("SHA-1 hash: "))
        {
            run(Command::new("/usr/bin/security")
                .args(["delete-certificate", "-Z", hash.trim(), "-t"])
                .arg(login_keychain()))?;
        }
        println!("removed from your login keychain");
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn compares_certificates_whatever_the_line_breaks() {
        let a = "junk\n-----BEGIN CERTIFICATE-----\nAB\nCD\n-----END CERTIFICATE-----\n";
        let b = "-----BEGIN CERTIFICATE-----\r\nABCD\r\n-----END CERTIFICATE-----";
        assert_eq!(certificates(a), certificates(b));
        assert_eq!(certificates(&format!("{a}{b}")).len(), 2);
        assert!(certificates("nothing").is_empty());
    }
}
