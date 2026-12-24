// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! Plugins about being pinged and called.

use super::{Cx, Dispatch, Info, Plugin, words};
use crate::val::Val;
use lru::LruCache;
use std::num::NonZeroUsize;
use std::sync::{Mutex, PoisonError};

/// Notify when a message that pinged you is deleted (Testcord: GhostPingAlert).
pub struct GhostPing {
    /// What to say about each recent message that pinged you.
    pings: Mutex<LruCache<u64, String>>,
}

impl Default for GhostPing {
    fn default() -> Self {
        GhostPing {
            pings: Mutex::new(LruCache::new(NonZeroUsize::new(500).unwrap())),
        }
    }
}

impl GhostPing {
    /// The alerts for an event; remembers messages that ping you.
    fn alerts(&self, cx: &Cx, event: &str, data: &Val) -> Vec<String> {
        let mut pings = self.pings.lock().unwrap_or_else(PoisonError::into_inner);
        match event {
            "MESSAGE_CREATE" => {
                let a = &cx.account;
                let author = data.id_at(&["author", "id"]);
                let named = data
                    .get("mentions")
                    .is_some_and(|l| l.as_list().iter().any(|u| a.is_me(u.id_at(&["id"]))));
                let everyone = cx.cfg.plugins.ghost_ping.everyone
                    && data.get("mention_everyone") == Some(&Val::Bool(true));
                if let (Some(id), Some(author), Some(channel), true) = (
                    data.id_at(&["id"]),
                    author.filter(|id| !a.is_me(Some(*id))),
                    data.id_at(&["channel_id"]),
                    named || everyone,
                ) {
                    let text = words::snippet(data.str_at(&["content"]).unwrap_or(""), 160);
                    let who = a.name_of(author);
                    pings.put(id, format!("{who} in {}: {text}", a.place_of(channel)));
                }
                Vec::new()
            }
            "MESSAGE_DELETE" => data
                .id_at(&["id"])
                .and_then(|id| pings.pop(&id))
                .into_iter()
                .collect(),
            "MESSAGE_DELETE_BULK" => data
                .get("ids")
                .map(Val::as_list)
                .unwrap_or_default()
                .iter()
                .filter_map(|id| pings.pop(&id.snowflake()?))
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl Plugin for GhostPing {
    fn info(&self) -> Info {
        Info {
            id: "ghost_ping",
            name: "Ghost Ping Alert",
            vencord: "GhostPingAlert",
            about: "Notify you when someone deletes a message that pinged you.",
            tags: &["notifications", "chat"],
        }
    }
    fn on_dispatch(&self, cx: &mut Cx, d: &mut Dispatch) {
        let (Some(event), Some(data)) = (d.event(), d.payload.get("d")) else {
            return;
        };
        for alert in self.alerts(cx, event, data) {
            crate::notify::desktop("Deleted ping", &alert);
        }
    }
}

/// Calls that never ring (Equicord: IgnoreCalls).
pub struct IgnoreCalls;

impl Plugin for IgnoreCalls {
    fn info(&self) -> Info {
        Info {
            id: "ignore_calls",
            name: "Ignore Calls",
            vencord: "IgnoreCalls",
            about: "Don't ring for calls from chosen DMs and groups, or from anyone.",
            tags: &["notifications", "privacy"],
        }
    }
    fn on_dispatch(&self, cx: &mut Cx, d: &mut Dispatch) {
        if !matches!(d.event(), Some("CALL_CREATE" | "CALL_UPDATE")) {
            return;
        }
        let o = &cx.cfg.plugins.ignore_calls;
        let channel = d.payload.id_at(&["d", "channel_id"]);
        let chosen = o.all || o.channels.iter().any(|c| c.trim().parse().ok() == channel);
        // The call stays visible and joinable; you're only taken off the list of people it rings.
        if chosen
            && let Some(list) = d
                .data()
                .and_then(|c| c.get_mut("ringing"))
                .and_then(Val::as_list_mut)
        {
            let before = list.len();
            list.retain(|id| !cx.account.is_me(id.snowflake()));
            d.changed |= list.len() != before;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::{World, j};

    #[test]
    fn reports_deleted_pings_once() {
        let mut w = World::new();
        w.account.user_id = Some(1);
        w.account.user_names.insert(9, "Eel".into());
        let p = GhostPing::default();
        let msg = |id: &str, to: &str| {
            j(&format!(
                r#"{{"id":"{id}","channel_id":"7","content":"hey  you","author":{{"id":"9"}},"mentions":[{{"id":"{to}"}}]}}"#
            ))
        };
        p.alerts(&w.cx(), "MESSAGE_CREATE", &msg("50", "1"));
        p.alerts(&w.cx(), "MESSAGE_CREATE", &msg("51", "2"));
        let gone = j(r#"{"id":"50"}"#);
        assert_eq!(
            p.alerts(&w.cx(), "MESSAGE_DELETE", &gone),
            ["Eel in channel 7: hey you"]
        );
        assert!(p.alerts(&w.cx(), "MESSAGE_DELETE", &gone).is_empty());
        assert!(
            p.alerts(&w.cx(), "MESSAGE_DELETE_BULK", &j(r#"{"ids":["51"]}"#))
                .is_empty()
        );
    }

    #[test]
    fn stops_the_ringing_only_where_asked() {
        let mut w = World::new();
        w.account.user_id = Some(1);
        w.cfg.plugins.ignore_calls.channels = vec!["7".into()];
        let call = |c: &str| {
            format!(
                r#"{{"op":0,"t":"CALL_CREATE","d":{{"channel_id":"{c}","ringing":["1","2"]}}}}"#
            )
        };
        let d = w.dispatch(&IgnoreCalls, &call("7"));
        assert_eq!(d.payload.at(&["d", "ringing"]).unwrap().as_list().len(), 1);
        assert!(!w.dispatch(&IgnoreCalls, &call("8")).changed);
        w.cfg.plugins.ignore_calls.all = true;
        assert!(w.dispatch(&IgnoreCalls, &call("8")).changed);
    }
}
