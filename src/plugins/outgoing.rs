// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! Plugins that change how a message or file is sent rather than what it says.

use super::{Cx, Info, Plugin, Reply, Request, is_message_write, message_route_channel};
use crate::val::Val;
use std::hash::{BuildHasher, Hasher};

/// Discord's "suppress notifications" message flag, what `@silent` sets.
const SILENT: i64 = 1 << 12;

/// Send every message without a notification (Vencord: SilentMessageToggle).
pub struct SilentMessages;

impl Plugin for SilentMessages {
    fn info(&self) -> Info {
        Info {
            id: "silent_messages",
            name: "Silent Messages",
            vencord: "SilentMessageToggle",
            about: "Send messages as @silent, so nobody gets a push notification.",
            tags: &["sending", "privacy"],
        }
    }
    fn wants_request(&self, method: &str, route: &str) -> bool {
        method == "POST" && is_message_write(method, route)
    }
    fn on_request(&self, cx: &mut Cx, req: &mut Request) -> Option<Reply> {
        if !self.wants_request(&req.method, &req.route) {
            return None;
        }
        let channel = message_route_channel(&req.route)?;
        let o = &cx.cfg.plugins.silent_messages;
        let server = cx.account.channel_guild.contains_key(&channel);
        if !(if server { o.servers } else { o.dms }) {
            return None;
        }
        let body = req.body.as_mut()?;
        let flags = body.get("flags").and_then(Val::as_i64).unwrap_or(0);
        if flags & SILENT == 0 {
            body.set("flags", Val::Int(flags | SILENT));
            req.body_changed = true;
        }
        None
    }
}

/// Rename files before they're uploaded (Vencord: AnonymiseFileNames).
pub struct AnonymiseFiles;

pub const MODES: &[(&str, &str)] = &[
    ("random", "Random letters"),
    ("timestamp", "Upload time"),
    ("fixed", "A fixed name"),
];

fn is_upload(method: &str, route: &str) -> bool {
    let seg: Vec<&str> = route.trim_matches('/').split('/').collect();
    method == "POST" && matches!(seg.as_slice(), ["channels", _, "attachments"])
}

fn random_name() -> String {
    // The standard hasher is seeded by the system, which is random enough for a file name.
    let mut n = std::hash::RandomState::new().build_hasher().finish();
    (0..8)
        .map(|_| {
            let c = (b'a' + (n % 26) as u8) as char;
            n /= 26;
            c
        })
        .collect()
}

fn renamed(old: &str, o: &crate::config::AnonymiseFiles) -> String {
    let (spoiler, rest) = match old.strip_prefix("SPOILER_") {
        Some(rest) => ("SPOILER_", rest),
        None => ("", old),
    };
    let ext = if rest.to_ascii_lowercase().ends_with(".tar.gz") {
        &rest[rest.len() - 7..]
    } else {
        rest.rfind('.')
            .filter(|i| *i > 0)
            .map_or("", |i| &rest[i..])
    };
    let name = match o.mode.as_str() {
        "timestamp" => std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
            .to_string(),
        "fixed" if !o.fixed_name.trim().is_empty() => o.fixed_name.trim().to_string(),
        _ => random_name(),
    };
    format!("{spoiler}{name}{ext}")
}

impl Plugin for AnonymiseFiles {
    fn info(&self) -> Info {
        Info {
            id: "anonymise_files",
            name: "Anonymise File Names",
            vencord: "AnonymiseFileNames",
            about: "Give files you upload a neutral name, keeping the extension.",
            tags: &["privacy", "sending"],
        }
    }
    fn wants_request(&self, method: &str, route: &str) -> bool {
        is_upload(method, route) || (method == "POST" && is_message_write(method, route))
    }
    fn on_request(&self, cx: &mut Cx, req: &mut Request) -> Option<Reply> {
        // The name goes to Discord twice: when asking for an upload slot and with the message.
        let key = if is_upload(&req.method, &req.route) {
            "files"
        } else if req.method == "POST" && is_message_write(&req.method, &req.route) {
            "attachments"
        } else {
            return None;
        };
        let o = &cx.cfg.plugins.anonymise_files;
        for file in req.body.as_mut()?.get_mut(key)?.as_list_mut()? {
            if file.edit_str("filename", |old| renamed(old, o)) {
                req.body_changed = true;
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::World;

    #[test]
    fn silent_flag_respects_where() {
        let mut w = World::new();
        w.account.channel_guild.insert(9, 1);
        w.cfg.plugins.silent_messages.servers = false;
        let p = SilentMessages;
        let (_, req) = w.request(&p, "POST", "/channels/9/messages", r#"{"content":"x"}"#);
        assert!(!req.body_changed);
        let (_, req) = w.request(
            &p,
            "POST",
            "/channels/8/messages",
            r#"{"content":"x","flags":4}"#,
        );
        assert_eq!(req.body.unwrap().get("flags"), Some(&Val::Int(4100)));
        let (_, req) = w.request(&p, "PATCH", "/channels/8/messages/1", r#"{"content":"x"}"#);
        assert!(!req.body_changed);
    }

    #[test]
    fn renames_uploads_and_attachments() {
        let mut w = World::new();
        w.cfg.plugins.anonymise_files.mode = "fixed".into();
        let p = AnonymiseFiles;
        let (_, req) = w.request(
            &p,
            "POST",
            "/channels/9/attachments",
            r#"{"files":[{"filename":"SPOILER_me at home.PNG"},{"filename":"a.tar.gz"},{"filename":"noext"}]}"#,
        );
        let body = req.body.unwrap();
        let names: Vec<_> = body
            .get("files")
            .unwrap()
            .as_list()
            .iter()
            .filter_map(|f| f.str_at(&["filename"]))
            .collect();
        assert_eq!(names, ["SPOILER_file.PNG", "file.tar.gz", "file"]);
        w.cfg.plugins.anonymise_files.mode = "random".into();
        let (_, req) = w.request(
            &p,
            "POST",
            "/channels/9/messages",
            r#"{"content":"","attachments":[{"id":"0","filename":"home.png"}]}"#,
        );
        assert!(req.body_changed);
    }
}
