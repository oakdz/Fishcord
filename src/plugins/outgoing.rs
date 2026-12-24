// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! Plugins that change how a message or file is sent rather than what it says.

use super::{
    Cx, Info, Plugin, Reply, Request, is_message_write, message_route_channel, refuse, words,
};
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

/// Never send certain words (Testcord: CustomSendWarnings).
pub struct SendGuard;

impl Plugin for SendGuard {
    fn info(&self) -> Info {
        Info {
            id: "send_guard",
            name: "Send Guard",
            vencord: "CustomSendWarnings",
            about: "Stop messages that contain things you never want to send, like your address.",
            tags: &["privacy", "sending"],
        }
    }
    fn checks_final(&self) -> bool {
        true
    }
    fn on_final(&self, cx: &mut Cx, req: &mut Request) -> Option<Reply> {
        let o = &cx.cfg.plugins.send_guard;
        let text = req.body.as_ref()?.str_at(&["content"])?;
        let word = words::find(&o.words, o.use_regex, false, text)?;
        Some(refuse(&format!(
            "it contains {word:?}, which is on your Send Guard list."
        )))
    }
}

/// Start calls without ringing anyone (Testcord: SilentCall).
pub struct SilentCalls;

impl Plugin for SilentCalls {
    fn info(&self) -> Info {
        Info {
            id: "silent_calls",
            name: "Silent Calls",
            vencord: "SilentCall",
            about: "Start calls in DMs and groups without ringing anyone.",
            tags: &["privacy", "utility"],
        }
    }
    fn on_request(&self, _cx: &mut Cx, req: &mut Request) -> Option<Reply> {
        let seg: Vec<&str> = req.route.trim_matches('/').split('/').collect();
        (req.method == "POST" && matches!(seg.as_slice(), ["channels", _, "call", "ring"]))
            .then(Reply::no_content)
    }
}

/// Your own defaults for new invites (Equicord: InviteDefaults).
pub struct InviteDefaults;

pub const EXPIRY: &[(&str, &str)] = &[
    ("never", "Never"),
    ("30m", "30 minutes"),
    ("1h", "1 hour"),
    ("6h", "6 hours"),
    ("12h", "12 hours"),
    ("1d", "1 day"),
    ("7d", "7 days"),
];

fn seconds(expires: &str) -> i64 {
    match expires {
        "30m" => 1800,
        "1h" => 3600,
        "6h" => 6 * 3600,
        "12h" => 12 * 3600,
        "1d" => 86_400,
        "7d" => 7 * 86_400,
        _ => 0,
    }
}

fn makes_invite(method: &str, route: &str) -> bool {
    let seg: Vec<&str> = route.trim_matches('/').split('/').collect();
    method == "POST" && matches!(seg.as_slice(), ["channels", _, "invites"])
}

impl Plugin for InviteDefaults {
    fn info(&self) -> Info {
        Info {
            id: "invite_defaults",
            name: "Invite Defaults",
            vencord: "InviteDefaults",
            about: "Choose how long new server invites last, instead of Discord's 7 days.",
            tags: &["sending", "servers"],
        }
    }
    fn wants_request(&self, method: &str, route: &str) -> bool {
        makes_invite(method, route)
    }
    fn on_request(&self, cx: &mut Cx, req: &mut Request) -> Option<Reply> {
        if !makes_invite(&req.method, &req.route) {
            return None;
        }
        let o = &cx.cfg.plugins.invite_defaults;
        let body = req.body.as_mut().filter(|b| matches!(b, Val::Map(_)))?;
        let number = |key: &str| body.get(key).and_then(Val::as_i64);
        // Anything else was picked in the invite dialog, and that wins.
        let untouched = matches!(number("max_age"), None | Some(604_800))
            && matches!(number("max_uses"), None | Some(0))
            && body.get("temporary") != Some(&Val::Bool(true));
        if untouched {
            body.set("max_age", Val::Int(seconds(&o.expires)));
            body.set("max_uses", Val::Int(o.max_uses.min(100) as i64));
            body.set("temporary", Val::Bool(o.temporary));
            req.body_changed = true;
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

    #[test]
    fn guard_stops_messages() {
        let mut w = World::new();
        w.cfg.plugins.send_guard.words = vec!["Coral Street 5".into()];
        let bad = r#"{"content":"come to coral street 5"}"#;
        for (method, route) in [
            ("POST", "/channels/9/messages"),
            ("PATCH", "/channels/9/messages/1"),
        ] {
            let (reply, _) = w.request(&SendGuard, method, route, bad);
            assert_eq!(reply.unwrap().status, 400);
        }
        let (reply, _) = w.request(
            &SendGuard,
            "POST",
            "/channels/9/messages",
            r#"{"content":"hi"}"#,
        );
        assert!(reply.is_none());
    }

    #[test]
    fn calls_do_not_ring() {
        let mut w = World::new();
        let (reply, _) = w.request(&SilentCalls, "POST", "/channels/9/call/ring", "{}");
        assert_eq!(reply.unwrap().status, 204);
        let (reply, _) = w.request(&SilentCalls, "POST", "/channels/9/call/stop-ringing", "{}");
        assert!(reply.is_none());
    }

    #[test]
    fn invites_use_your_defaults_unless_you_picked_something() {
        let mut w = World::new();
        w.cfg.plugins.invite_defaults.expires = "1d".into();
        w.cfg.plugins.invite_defaults.max_uses = 5;
        let age = |body: &str, w: &mut World| {
            let (_, req) = w.request(&InviteDefaults, "POST", "/channels/9/invites", body);
            req.body.unwrap().get("max_age").and_then(Val::as_i64)
        };
        assert_eq!(
            age(r#"{"max_age":604800,"max_uses":0}"#, &mut w),
            Some(86_400)
        );
        assert_eq!(age("{}", &mut w), Some(86_400));
        assert_eq!(age(r#"{"max_age":1800,"max_uses":0}"#, &mut w), Some(1800));
        for (id, _) in EXPIRY {
            assert_eq!(seconds(id) == 0, *id == "never");
        }
    }
}
