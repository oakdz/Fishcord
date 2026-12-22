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
        if let Err(e) = notify_rust::Notification::new()
            .appname("Fishcord")
            .summary(&title)
            .body(&body)
            .show()
        {
            tracing::warn!("notification failed: {e}");
        }
    });
}
