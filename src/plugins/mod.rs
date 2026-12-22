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

mod clear_urls;
mod fake_badges;
mod fake_nitro;
mod game_activity;
mod hide_typing;
mod keyword_notify;
mod message_logger;
mod no_embeds;
mod no_quests;
mod no_track;
mod original_images;
mod presence_tweaks;
mod relationship_notifier;
mod silent_mentions;
mod silent_read;
mod silent_typing;
mod unindent;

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
    /// Closest Vencord / Testcord plugin, or "-" when Fishcord has no upstream counterpart.
    pub vencord: &'static str,
    pub about: &'static str,
    pub tags: &'static [&'static str],
}

pub trait Plugin: Send + Sync {
    fn info(&self) -> Info;
    fn enabled(&self, cfg: &Config) -> bool {
        cfg.plugin_enabled(self.info().id).unwrap_or(false)
    }
    /// Whether this plugin needs the gateway decoded at all (decoding costs a little CPU).
    fn uses_gateway(&self) -> bool {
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

pub fn all() -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(no_track::NoTrack),
        Box::new(silent_typing::SilentTyping),
        Box::new(unindent::Unindent),
        Box::new(message_logger::MessageLogger::default()),
        Box::new(fake_nitro::FakeNitro),
        Box::new(relationship_notifier::RelationshipNotifier),
        Box::new(game_activity::GameActivityToggle),
        Box::new(silent_read::SilentRead),
        Box::new(original_images::OriginalImages),
        Box::new(clear_urls::ClearUrls),
        Box::new(no_quests::NoQuests),
        Box::new(presence_tweaks::PresenceTweaks),
        Box::new(keyword_notify::KeywordNotify::default()),
        Box::new(silent_mentions::SilentMentions),
        Box::new(fake_badges::FakeBadges),
        Box::new(no_embeds::NoEmbeds),
        Box::new(hide_typing::HideTyping),
    ]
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
        Val::from_json(serde_json::from_str(s).unwrap())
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
            p.on_dispatch(&mut self.cx(), &mut d);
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
            let reply = p.on_request(&mut self.cx(), &mut req);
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
            p.on_response(&mut self.cx(), &req, &mut res);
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
            p.on_response(&mut self.cx(), &req, &mut res);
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
    fn ids_are_unique() {
        let mut ids: Vec<_> = all().iter().map(|p| p.info().id).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
        let cfg = Config::default();
        for p in all() {
            assert!(
                cfg.plugin_enabled(p.info().id).is_some(),
                "{} has no config section",
                p.info().id
            );
        }
    }

    #[test]
    fn info_fields_are_filled() {
        for p in all() {
            let i = p.info();
            assert!(!i.name.is_empty(), "{} has no name", i.id);
            assert!(!i.about.is_empty(), "{} has no description", i.id);
            assert!(!i.tags.is_empty(), "{} has no tags", i.id);
            assert!(
                i.about.ends_with('.'),
                "{} description should end with a period",
                i.id
            );
        }
    }
}
