// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Desktop notifications (D-Bus on Linux, toasts on Windows, Notification Center on macOS).

pub fn desktop(title: &str, body: &str) {
    tracing::info!("notify: {title}: {body}");
    if std::env::var_os("FISHCORD_NO_NOTIFY").is_some() {
        return;
    }
    let (title, body) = (title.to_string(), body.to_string());
    std::thread::spawn(move || {
        if let Err(e) = show(&title, &body) {
            tracing::warn!("notification failed: {e}");
        }
    });
}

#[cfg(not(target_os = "macos"))]
fn show(title: &str, body: &str) -> Result<(), String> {
    notify_rust::Notification::new()
        .appname("Fishcord")
        .summary(title)
        .body(body)
        .show()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// The text comes from other people's messages, so it is passed as script arguments and never
/// becomes part of the AppleScript source.
#[cfg(target_os = "macos")]
fn show(title: &str, body: &str) -> Result<(), String> {
    let out = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", "on run argv"])
        .args([
            "-e",
            "display notification (item 2 of argv) with title (item 1 of argv)",
        ])
        .args(["-e", "end run", "--", title, body])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}
