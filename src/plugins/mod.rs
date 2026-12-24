// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Plugins. Each one hooks REST calls (requests and responses) and/or gateway traffic (server events
//! and what the client sends), through the same [`Val`] type whatever the encoding.
//!
//! The network layer is deliberately the whole modding surface: Discord Phoenix is a native Rust/GPUI
//! client with no JavaScript to patch, and every client still has to talk to `discord.com` and the
//! gateway. A plugin here is therefore version independent; it only depends on Discord's HTTP API and
//! gateway schema, both of which change far more slowly than any client build.

use crate::config::{Config, Paths};
use crate::state::Account;
use crate::val::Val;

mod alerts;
mod cleanup;
mod clear_urls;
mod encrypted_chat;
mod fake_badges;
mod fake_nitro;
mod filters;
mod hide_typing;
mod keyword_notify;
mod message_logger;
mod no_embeds;
mod no_quests;
mod no_track;
mod original_images;
mod outgoing;
mod presence;
mod relationship_notifier;
mod silent_mentions;
mod silent_read;
mod silent_typing;
mod text;
mod unindent;
mod words;

pub struct Cx<'a> {
    pub cfg: &'a Config,
    pub account: &'a mut Account,
    pub paths: &'a Paths,
}

/// A REST request on its way to Discord. `route` is the path without the `/api/vN` prefix.
pub struct Request {
    pub method: String,
    pub route: String,
    pub body: Option<Val>,
    pub body_changed: bool,
}

/// What a plugin can send back instead of letting a request reach Discord.
pub struct Reply {
    pub status: u16,
    pub body: Option<Val>,
}

impl Reply {
    /// Empty `204 No Content`: the request is swallowed and the client sees success.
    pub fn no_content() -> Reply {
        Reply {
            status: 204,
            body: None,
        }
    }

    pub fn json(body: Val) -> Reply {
        Reply {
            status: 200,
            body: Some(body),
        }
    }
}

/// A JSON response from Discord. A plugin can change the body or the status; `changed` must be set
/// for either to be sent back to the client.
pub struct Response {
    pub status: u16,
    pub body: Val,
    pub changed: bool,
}

impl Response {
    pub fn replace(&mut self, status: u16, body: Val) {
        self.status = status;
        self.body = body;
        self.changed = true;
    }
}

/// One server → client gateway payload. Plugins may change it, add payloads after it, or drop it.
pub struct Dispatch {
    pub payload: Val,
    pub extra: Vec<Val>,
    pub changed: bool,
    pub drop: bool,
}

impl Dispatch {
    pub fn event(&self) -> Option<&str> {
        self.payload.str_at(&["t"])
    }
    pub fn data(&mut self) -> Option<&mut Val> {
        self.payload.get_mut("d")
    }
    /// Replace this event with another event type and data, keeping the sequence number.
    pub fn rewrite(&mut self, t: &str, d: Val) {
        let tv = self
            .payload
            .get("t")
            .map(|v| v.str_like(t))
            .unwrap_or(Val::Str(t.into()));
        self.payload.set("t", tv);
        self.payload.set("d", d);
        self.changed = true;
    }
}

pub struct Info {
    pub id: &'static str,
    /// Display name.
    pub name: &'static str,
    /// Closest Vencord / Equicord / Testcord plugins, or "-" when there is no counterpart.
    pub vencord: &'static str,
    pub about: &'static str,
    /// The first tag is the plugin's category.
    pub tags: &'static [&'static str],
}

/// The text of a message on its way out.
pub struct Outgoing<'a> {
    pub text: &'a str,
    pub channel: u64,
    /// False when an existing message is being edited.
    pub new: bool,
}

/// A plugin implements the hooks it needs. `edits_text` / `on_text` and `reads_messages` /
/// `on_message` cover the common cases wherever messages occur; the others see raw traffic.
pub trait Plugin: Send + Sync {
    fn info(&self) -> Info;

    /// The plugin changes something Discord only sends while connecting, so switching it needs a
    /// reload (Ctrl+R / Cmd+R) to show fully.
    fn needs_reload(&self) -> bool {
        false
    }

    /// Whether `on_text` should see messages you send or edit.
    fn edits_text(&self) -> bool {
        false
    }
    /// Replacement text for a message you send or edit. None leaves it alone.
    fn on_text(&self, _cx: &mut Cx, _out: &Outgoing) -> Option<String> {
        None
    }

    /// Whether `on_final` should see messages you send or edit.
    fn checks_final(&self) -> bool {
        false
    }
    /// A message you send or edit, after every other plugin changed it. The body is None if it
    /// couldn't be read. Answer with `refuse` to keep the message from being sent.
    fn on_final(&self, _cx: &mut Cx, _req: &mut Request) -> Option<Reply> {
        None
    }

    /// Whether `on_message` should see incoming messages.
    fn reads_messages(&self) -> bool {
        false
    }
    /// One incoming message: live, from history, pins or search, or quoted inside another one.
    /// Returns true if it was changed.
    fn on_message(&self, _cx: &mut Cx, _msg: &mut Val) -> bool {
        false
    }

    /// Whether the request body (JSON) is needed for this route.
    fn wants_request(&self, _method: &str, _route: &str) -> bool {
        false
    }
    /// Answer locally (`Some(reply)`) instead of sending the request to Discord.
    fn on_request(&self, _cx: &mut Cx, _req: &mut Request) -> Option<Reply> {
        None
    }
    fn wants_response(&self, _method: &str, _route: &str) -> bool {
        false
    }
    fn on_response(&self, _cx: &mut Cx, _req: &Request, _res: &mut Response) {}
    fn on_dispatch(&self, _cx: &mut Cx, _d: &mut Dispatch) {}
    /// A payload the client sends (op + data). Return true if it was changed.
    fn on_send(&self, _cx: &mut Cx, _payload: &mut Val) -> bool {
        false
    }
}

/// Plugin categories, in the order lists show them. A plugin's first tag is its category.
pub const CATEGORIES: &[(&str, &str)] = &[
    ("privacy", "Privacy"),
    ("sending", "Messages you send"),
    ("chat", "Messages you receive"),
    ("media", "Media"),
    ("notifications", "Notifications"),
    ("status", "Your status"),
    ("appearance", "Appearance"),
];

/// How to reload Discord, for plugins with `needs_reload`.
pub const RELOAD_KEYS: &str = if cfg!(target_os = "macos") {
    "Cmd+R"
} else {
    "Ctrl+R"
};

/// The values an option can have, with their names, if it is a fixed list.
pub fn choices(id: &str, key: &str) -> Option<&'static [(&'static str, &'static str)]> {
    Some(match (id, key) {
        ("text_style", "style") => text::STYLES,
        ("anonymise_files", "mode") => outgoing::MODES,
        ("presence_tweaks", "status") => presence::STATUSES,
        ("custom_rpc", "kind") => presence::KINDS,
        ("invite_defaults", "expires") => outgoing::EXPIRY,
        _ => return None,
    })
}

/// Every plugin, in the order they run. Alerts and blocking come before the message logger, which
/// turns deletions into edits; everything that changes how a message looks comes after it.
pub fn all() -> Vec<Box<dyn Plugin>> {
    vec![
        // Answer or observe first.
        Box::new(no_track::NoTrack),
        Box::new(silent_typing::SilentTyping),
        Box::new(silent_read::SilentRead),
        Box::new(no_quests::NoQuests),
        Box::new(outgoing::SilentCalls),
        // Checks the finished message, so it must come before encryption does the same.
        Box::new(outgoing::SendGuard),
        Box::new(filters::NoBlockedMessages),
        // Before anything that looks at the text of incoming messages.
        Box::new(encrypted_chat::EncryptedChat),
        Box::new(alerts::GhostPing::default()),
        Box::new(relationship_notifier::RelationshipNotifier),
        Box::new(keyword_notify::KeywordNotify::default()),
        Box::new(alerts::IgnoreCalls),
        Box::new(hide_typing::HideTyping),
        // Incoming messages.
        Box::new(message_logger::MessageLogger::default()),
        Box::new(filters::BlockKeywords),
        Box::new(filters::HideUsers),
        Box::new(filters::AntiPing),
        Box::new(filters::ShowSpam),
        Box::new(filters::RevealSpoilers),
        Box::new(filters::StickerBlocker),
        Box::new(filters::HideEdited),
        Box::new(filters::RickrollWarning),
        Box::new(filters::ToneIndicators),
        Box::new(filters::DecodeBase64),
        Box::new(filters::ForwardInfo),
        Box::new(no_embeds::NoEmbeds),
        Box::new(original_images::OriginalImages),
        // Both directions, then outgoing text. The signature and emoji links go last so nothing
        // restyles them.
        Box::new(text::StripInvisible),
        Box::new(clear_urls::ClearUrls),
        Box::new(text::NormalizeLinks),
        Box::new(filters::ContentWarning),
        Box::new(unindent::Unindent),
        Box::new(text::SendTimestamps),
        Box::new(text::TextReplace),
        Box::new(text::PolishWording),
        Box::new(text::TextStyle),
        Box::new(text::EmbeddableLinks),
        Box::new(text::Signature),
        Box::new(fake_nitro::FakeNitro),
        Box::new(outgoing::SilentMessages),
        Box::new(silent_mentions::SilentMentions),
        Box::new(outgoing::AnonymiseFiles),
        Box::new(outgoing::InviteDefaults),
        // Presence: see the game before hiding it, then add the custom activity.
        Box::new(presence::AutoDnd),
        Box::new(presence::GameActivityToggle),
        Box::new(presence::PresenceTweaks),
        Box::new(presence::StatusRotator),
        Box::new(presence::CustomRpc),
        // Profiles and lists.
        Box::new(fake_badges::FakeBadges),
        Box::new(cleanup::Declutter),
        Box::new(cleanup::CleanChannelNames),
    ]
}

// ---- running a plugin's hooks ----------------------------------------------------------------------

pub fn wants_request(p: &dyn Plugin, method: &str, route: &str) -> bool {
    (p.edits_text() && is_message_write(method, route)) || p.wants_request(method, route)
}

pub fn wants_response(p: &dyn Plugin, method: &str, route: &str) -> bool {
    (p.reads_messages() && returns_messages(method, route)) || p.wants_response(method, route)
}

pub fn request(p: &dyn Plugin, cx: &mut Cx, req: &mut Request) -> Option<Reply> {
    if p.edits_text() && is_message_write(&req.method, &req.route) {
        edit_text(p, cx, req);
    }
    p.on_request(cx, req)
}

/// The last look at a message before it leaves, when every plugin has had its turn.
pub fn before_sending(p: &dyn Plugin, cx: &mut Cx, req: &mut Request) -> Option<Reply> {
    is_message_write(&req.method, &req.route)
        .then(|| p.on_final(cx, req))
        .flatten()
}

fn edit_text(p: &dyn Plugin, cx: &mut Cx, req: &mut Request) -> Option<()> {
    let channel = message_route_channel(&req.route)?;
    let body = req.body.as_mut()?;
    let text = body.str_at(&["content"]).filter(|t| !t.trim().is_empty())?;
    let out = Outgoing {
        text,
        channel,
        new: req.method == "POST",
    };
    let edited = p.on_text(cx, &out)?;
    // Discord refuses messages over the limit; sending yours unedited beats losing it.
    let limit = message_limit(cx.account);
    let len = edited.chars().count();
    if edited == text || edited.trim().is_empty() || len > limit.max(text.chars().count()) {
        return None;
    }
    body.set("content", Val::Str(edited));
    req.body_changed = true;
    Some(())
}

pub fn response(p: &dyn Plugin, cx: &mut Cx, req: &Request, res: &mut Response) {
    if p.reads_messages() && returns_messages(&req.method, &req.route) {
        res.changed |= each_message(&mut res.body, &mut |m| p.on_message(cx, m));
    }
    p.on_response(cx, req, res);
}

pub fn dispatch(p: &dyn Plugin, cx: &mut Cx, d: &mut Dispatch) {
    if p.reads_messages() && matches!(d.event(), Some("MESSAGE_CREATE" | "MESSAGE_UPDATE")) {
        let extra = std::mem::take(&mut d.extra);
        if let Some(data) = d.data() {
            d.changed |= each_message(data, &mut |m| p.on_message(cx, m));
        }
        // Payloads an earlier plugin added are messages too.
        d.extra = extra;
        for payload in &mut d.extra {
            if payload.str_at(&["t"]) == Some("MESSAGE_UPDATE")
                && let Some(data) = payload.get_mut("d")
            {
                each_message(data, &mut |m| p.on_message(cx, m));
            }
        }
    }
    p.on_dispatch(cx, d);
}

/// Call `f` for every message object in a tree, innermost (quoted, forwarded) first.
pub fn each_message(root: &mut Val, f: &mut impl FnMut(&mut Val) -> bool) -> bool {
    let mut changed = false;
    walk_val(root, &mut |v| {
        let message = v.str_at(&["content"]).is_some()
            || v.get("attachments").is_some()
            || v.get("embeds").is_some();
        if message && f(v) {
            changed = true;
        }
    });
    changed
}

/// `/api/v9/channels/1/messages` → `/channels/1/messages`; other paths stay as they are.
pub fn route_of(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("/api/") {
        if let Some((ver, tail)) = rest.split_once('/')
            && ver.len() > 1
            && ver.starts_with('v')
            && ver[1..].chars().all(|c| c.is_ascii_digit())
        {
            return format!("/{tail}");
        }
        return format!("/{rest}");
    }
    path.to_string()
}

/// Channel id from `/channels/{id}/messages` (and `/channels/{id}/messages/{mid}`).
pub fn message_route_channel(route: &str) -> Option<u64> {
    let seg: Vec<&str> = route.trim_matches('/').split('/').collect();
    match seg.as_slice() {
        ["channels", id, "messages"] | ["channels", id, "messages", _] => id.parse().ok(),
        _ => None,
    }
}

/// A create (`POST /channels/{id}/messages`) or edit (`PATCH /channels/{id}/messages/{mid}`) of a
/// message, which is where outgoing-content plugins hook in.
pub fn is_message_write(method: &str, route: &str) -> bool {
    let seg: Vec<&str> = route.trim_matches('/').split('/').collect();
    matches!(
        (method, seg.as_slice()),
        ("POST", ["channels", _, "messages"]) | ("PATCH", ["channels", _, "messages", _])
    )
}

/// Routes whose answers hold messages: history, pins, search, single messages, and the copy of a
/// message Discord sends back when you post or edit it.
pub fn returns_messages(method: &str, route: &str) -> bool {
    match method {
        "GET" => {
            route.contains("/messages") || route.ends_with("/pins") || route.contains("/search")
        }
        _ => is_message_write(method, route),
    }
}

/// Refuse to send something, and say why: Discord itself only shows that sending failed.
pub fn refuse(why: &str) -> Reply {
    if !cfg!(test) {
        crate::notify::desktop("Message not sent", why);
    }
    let mut body = Val::map();
    body.set("code", Val::Int(0));
    body.set("message", Val::Str(format!("Fishcord: {why}")));
    Reply {
        status: 400,
        body: Some(body),
    }
}

/// The most characters a message can have.
fn message_limit(account: &Account) -> usize {
    if account.premium_type == 2 {
        4000
    } else {
        2000
    }
}

/// Pass every JSON value in a tree to `f`, bottom-up free: `f` can replace or edit each value.
pub fn walk_val(v: &mut Val, f: &mut impl FnMut(&mut Val)) {
    match v {
        Val::List(items) | Val::Tuple(items) => {
            for item in items {
                walk_val(item, f);
            }
        }
        Val::Map(entries) => {
            for (_, value) in entries {
                walk_val(value, f);
            }
        }
        _ => {}
    }
    f(v);
}

#[cfg(test)]
pub mod testing {
    use super::*;

    pub fn j(s: &str) -> Val {
        serde_json::from_str(s).unwrap()
    }

    pub struct World {
        pub cfg: Config,
        pub account: Account,
        pub paths: Paths,
    }

    impl Default for World {
        fn default() -> Self {
            Self::new()
        }
    }

    impl World {
        pub fn new() -> World {
            let dir = std::env::temp_dir().join(format!(
                "fishcord-test-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            World {
                cfg: Config::default(),
                account: Account::default(),
                paths: Paths {
                    config: dir.join("config.toml"),
                    data: dir,
                },
            }
        }
        pub fn cx(&mut self) -> Cx<'_> {
            Cx {
                cfg: &self.cfg,
                account: &mut self.account,
                paths: &self.paths,
            }
        }
        pub fn dispatch(&mut self, p: &dyn Plugin, payload: &str) -> Dispatch {
            let mut d = Dispatch {
                payload: j(payload),
                extra: vec![],
                changed: false,
                drop: false,
            };
            if let (Some(t), Some(data)) =
                (d.event().map(str::to_string), d.payload.get("d").cloned())
            {
                self.account.track(&t, &data);
            }
            super::dispatch(p, &mut self.cx(), &mut d);
            d
        }
        pub fn request(
            &mut self,
            p: &dyn Plugin,
            method: &str,
            route: &str,
            body: &str,
        ) -> (Option<Reply>, Request) {
            let mut req = Request {
                method: method.into(),
                route: route.into(),
                body: Some(j(body)),
                body_changed: false,
            };
            let reply = super::request(p, &mut self.cx(), &mut req)
                .or_else(|| super::before_sending(p, &mut self.cx(), &mut req));
            (reply, req)
        }
        pub fn response(
            &mut self,
            p: &dyn Plugin,
            method: &str,
            route: &str,
            body: &str,
        ) -> Response {
            let req = Request {
                method: method.into(),
                route: route.into(),
                body: None,
                body_changed: false,
            };
            let mut res = Response {
                status: 200,
                body: j(body),
                changed: false,
            };
            super::response(p, &mut self.cx(), &req, &mut res);
            res
        }
        /// Deliver a GET response whose body plugins may read but not need to change.
        pub fn observe_response(&mut self, p: &dyn Plugin, method: &str, route: &str, body: &Val) {
            let req = Request {
                method: method.into(),
                route: route.into(),
                body: None,
                body_changed: false,
            };
            let mut res = Response {
                status: 200,
                body: body.clone(),
                changed: false,
            };
            super::response(p, &mut self.cx(), &req, &mut res);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes() {
        assert_eq!(
            route_of("/api/v9/channels/1/messages"),
            "/channels/1/messages"
        );
        assert_eq!(route_of("/api/science"), "/science");
        assert_eq!(route_of("/assets/app.js"), "/assets/app.js");
        assert_eq!(message_route_channel("/channels/42/messages"), Some(42));
        assert_eq!(message_route_channel("/channels/42/messages/7"), Some(42));
        assert_eq!(message_route_channel("/channels/42/typing"), None);
        assert!(is_message_write("POST", "/channels/42/messages"));
        assert!(is_message_write("PATCH", "/channels/42/messages/7"));
        assert!(!is_message_write("DELETE", "/channels/42/messages/7"));
        assert!(!is_message_write("POST", "/channels/42/typing"));
    }

    #[test]
    fn every_plugin_is_complete() {
        let cfg = Config::default();
        let settings = serde_json::to_value(&cfg.plugins).unwrap();
        let settings = settings.as_object().unwrap();
        let mut seen = std::collections::HashSet::new();
        for p in all() {
            let i = p.info();
            assert!(seen.insert(i.id), "{} is listed twice", i.id);
            assert!(settings.contains_key(i.id), "{} has no settings", i.id);
            assert!(!i.name.is_empty() && i.about.ends_with('.'), "{}", i.id);
            assert!(
                !i.about.contains('\t'),
                "{}: the control API is tab-separated",
                i.id
            );
            assert!(
                CATEGORIES.iter().any(|(c, _)| i.tags.first() == Some(c)),
                "{} has no category",
                i.id
            );
        }
        assert_eq!(seen.len(), settings.len(), "settings without a plugin");
    }

    #[test]
    fn defaults_are_valid_choices() {
        let settings = serde_json::to_value(Config::default().plugins).unwrap();
        for (id, section) in settings.as_object().unwrap() {
            for (key, value) in section.as_object().unwrap() {
                if let Some(list) = choices(id, key) {
                    let value = value.as_str().unwrap();
                    assert!(list.iter().any(|(v, _)| *v == value), "{id}.{key}");
                }
            }
        }
    }

    /// With everything on at once, plugins must not trip over odd or partial payloads.
    #[test]
    fn all_plugins_survive_odd_traffic() {
        let mut w = testing::World::new();
        w.cfg.plugins.message_logger.write_log = false;
        w.account.user_id = Some(1);
        for (t, d) in [
            ("MESSAGE_CREATE", "null"),
            ("MESSAGE_CREATE", "[]"),
            (
                "MESSAGE_CREATE",
                r#"{"id":1,"content":null,"author":null,"attachments":null,"embeds":{}}"#,
            ),
            ("MESSAGE_UPDATE", r#"{"id":"1","embeds":[{}],"poll":5}"#),
            ("MESSAGE_DELETE", "{}"),
            ("MESSAGE_DELETE_BULK", r#"{"ids":[null,"x",3]}"#),
            ("CALL_CREATE", r#"{"channel_id":"1","ringing":null}"#),
            ("CHANNEL_UPDATE", r#"{"type":0,"name":""}"#),
            ("TYPING_START", "5"),
            ("USER_UPDATE", r#"{"id":"1"}"#),
        ] {
            for p in all() {
                w.dispatch(p.as_ref(), &format!(r#"{{"op":0,"t":"{t}","d":{d}}}"#));
            }
        }
        for body in [
            "null",
            "[]",
            "{}",
            r#"{"content":5}"#,
            r#"{"content":"","attachments":[null]}"#,
        ] {
            for p in all() {
                w.request(p.as_ref(), "POST", "/channels/1/messages", body);
                w.request(p.as_ref(), "POST", "/channels/1/attachments", body);
                w.response(p.as_ref(), "GET", "/channels/1/messages", body);
                w.response(p.as_ref(), "GET", "/users/1/profile", body);
                for op in [2, 3] {
                    let mut v = testing::j(&format!(r#"{{"op":{op},"d":{body}}}"#));
                    p.on_send(&mut w.cx(), &mut v);
                }
            }
        }
    }
}
