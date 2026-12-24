// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Keep deleted messages on screen and show what edited messages used to say (Vencord: MessageLogger).
//!
//! Fishcord remembers recent messages. When Discord says one was deleted, the client gets an edit
//! instead, with a "deleted" line on top; edits get their earlier versions underneath. Like Vencord,
//! this only lasts until the client reloads the channel. With `write_log` they're also saved to disk.

use super::{
    Cx, Dispatch, Info, Outgoing, Plugin, Request, Response, message_route_channel, words,
};
use crate::val::Val;
use lru::LruCache;
use std::io::Write;
use std::num::NonZeroUsize;
use std::sync::{Mutex, PoisonError};

struct Entry {
    msg: Val,
    history: Vec<String>,
}

pub struct MessageLogger {
    cache: Mutex<Option<LruCache<u64, Entry>>>,
}

impl Default for MessageLogger {
    fn default() -> Self {
        MessageLogger {
            cache: Mutex::new(None),
        }
    }
}

const DELETED: &str = "-# 🗑 deleted";
const WAS: &str = "-# ✏ was: ";
const MAX_HISTORY: usize = 5;

fn annotate(content: &str, history: &[String]) -> String {
    let mut out = content.to_string();
    for old in history.iter().rev() {
        out.push_str(&format!("\n{WAS}{}", words::snippet(old, 300)));
    }
    out
}

impl MessageLogger {
    fn with_cache<R>(&self, size: usize, f: impl FnOnce(&mut LruCache<u64, Entry>) -> R) -> R {
        let mut guard = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let size = NonZeroUsize::new(size.max(100)).unwrap();
        let cache = guard.get_or_insert_with(|| LruCache::new(size));
        if cache.cap() != size {
            cache.resize(size);
        }
        f(cache)
    }

    fn skip(&self, cx: &Cx, msg: &Val) -> bool {
        let o = &cx.cfg.plugins.message_logger;
        (o.ignore_self && cx.account.is_me(msg.id_at(&["author", "id"])))
            || (o.ignore_bots && msg.at(&["author", "bot"]).and_then(Val::as_bool) == Some(true))
    }

    fn remember(&self, cx: &Cx, msg: &Val) {
        let Some(id) = msg.id_at(&["id"]) else { return };
        self.with_cache(cx.cfg.plugins.message_logger.cache_size, |c| {
            match c.get_mut(&id) {
                Some(e) => e.msg = msg.clone(),
                None => {
                    c.put(
                        id,
                        Entry {
                            msg: msg.clone(),
                            history: Vec::new(),
                        },
                    );
                }
            }
        });
    }

    fn log(&self, cx: &Cx, kind: &str, msg: &Val, old: Option<&str>) {
        if !cx.cfg.plugins.message_logger.write_log {
            return;
        }
        let line = serde_json::json!({
            "time": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "kind": kind,
            "channel": msg.id_at(&["channel_id"]).map(|v| v.to_string()),
            "guild": msg.id_at(&["guild_id"]).and_then(|g| cx.account.guild_names.get(&g).cloned()),
            "author": msg.str_at(&["author", "global_name"]).or_else(|| msg.str_at(&["author", "username"])),
            "content": msg.str_at(&["content"]),
            "was": old,
            "attachments": msg.get("attachments").map(Val::as_list).unwrap_or_default().iter()
                .filter_map(|a| a.str_at(&["url"])).collect::<Vec<_>>(),
        });
        let path = cx.paths.message_log();
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(path.parent().unwrap())?;
            let mut o = std::fs::OpenOptions::new();
            o.create(true).append(true);
            // Other people's (deleted) messages, DMs included: for this user only.
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
            let mut f = o.open(&path)?;
            writeln!(f, "{line}")
        };
        if let Err(e) = write() {
            tracing::warn!("message log: {e}");
        }
    }

    fn deleted(&self, cx: &Cx, id: u64) -> Option<Val> {
        let size = cx.cfg.plugins.message_logger.cache_size;
        let (msg, history) = self.with_cache(size, |c| c.pop(&id).map(|e| (e.msg, e.history)))?;
        if self.skip(cx, &msg) {
            return None;
        }
        self.log(cx, "deleted", &msg, None);
        if !cx.cfg.plugins.message_logger.show_deleted {
            return None;
        }
        let mut shown = msg.clone();
        let text = msg.str_at(&["content"]).unwrap_or("");
        let body = if text.is_empty() {
            DELETED.to_string()
        } else {
            format!("{DELETED}\n{text}")
        };
        shown.set(
            "content",
            msg.get("content")
                .map(|c| c.str_like(&annotate(&body, &history)))
                .unwrap_or(Val::Str(body)),
        );
        Some(shown)
    }
}

impl Plugin for MessageLogger {
    fn info(&self) -> Info {
        Info {
            id: "message_logger",
            name: "Message Logger",
            vencord: "MessageLogger",
            about: "Keep deleted messages visible, show edit history and save both to disk.",
            tags: &["chat", "utility"],
        }
    }
    fn edits_text(&self) -> bool {
        true
    }
    /// With `ignore_self` off, the edit box holds the lines Fishcord added. Keep them out of the
    /// edited message.
    fn on_text(&self, _cx: &mut Cx, out: &Outgoing) -> Option<String> {
        if out.new || !(out.text.contains(WAS) || out.text.contains(DELETED)) {
            return None;
        }
        let kept: Vec<&str> = out
            .text
            .lines()
            .filter(|l| !l.starts_with(WAS) && *l != DELETED)
            .collect();
        Some(kept.join("\n"))
    }
    fn wants_response(&self, method: &str, route: &str) -> bool {
        method == "GET" && route.ends_with("/messages") && message_route_channel(route).is_some()
    }
    fn on_response(&self, cx: &mut Cx, req: &Request, res: &mut Response) {
        if self.wants_response(&req.method, &req.route) {
            for m in res.body.as_list() {
                self.remember(cx, m);
            }
        }
    }
    fn on_dispatch(&self, cx: &mut Cx, d: &mut Dispatch) {
        let Some(t) = d.event().map(str::to_string) else {
            return;
        };
        match t.as_str() {
            "MESSAGE_CREATE" => {
                if let Some(m) = d.payload.get("d") {
                    self.remember(cx, m);
                }
            }
            "MESSAGE_UPDATE" => {
                let Some(m) = d.payload.get("d").cloned() else {
                    return;
                };
                let Some(id) = m.id_at(&["id"]) else { return };
                let Some(new) = m.str_at(&["content"]).map(str::to_string) else {
                    return;
                };
                let o = cx.cfg.plugins.message_logger.clone();
                let size = o.cache_size;
                let skip = self.skip(cx, &m);
                let edit = self.with_cache(size, |c| {
                    let e = c.get_mut(&id)?;
                    let old = e.msg.str_at(&["content"]).unwrap_or("").to_string();
                    e.msg = m.clone();
                    if old == new || skip {
                        return None;
                    }
                    e.history.push(old.clone());
                    if e.history.len() > MAX_HISTORY {
                        e.history.remove(0);
                    }
                    Some((old, e.history.clone()))
                });
                let Some((old, history)) = edit else { return };
                self.log(cx, "edited", &m, Some(&old));
                if o.show_edits
                    && let Some(data) = d.data()
                {
                    let shown = annotate(&new, &history);
                    let v = data
                        .get("content")
                        .map(|c| c.str_like(&shown))
                        .unwrap_or(Val::Str(shown));
                    data.set("content", v);
                    d.changed = true;
                }
            }
            "MESSAGE_DELETE" => {
                let Some(id) = d.payload.id_at(&["d", "id"]) else {
                    return;
                };
                if let Some(shown) = self.deleted(cx, id) {
                    d.rewrite("MESSAGE_UPDATE", shown);
                }
            }
            "MESSAGE_DELETE_BULK" => {
                let ids: Vec<Val> = d
                    .payload
                    .at(&["d", "ids"])
                    .map(|l| l.as_list().to_vec())
                    .unwrap_or_default();
                let template = d.payload.clone();
                let mut shown = Vec::new();
                let mut gone = Vec::new();
                for v in ids {
                    match v.snowflake().and_then(|id| self.deleted(cx, id)) {
                        Some(m) => shown.push(m),
                        None => gone.push(v),
                    }
                }
                let mut shown = shown.into_iter();
                let Some(first) = shown.next() else { return };
                let event = |t: &str, data: Val| {
                    let mut p = template.clone();
                    let tv = p
                        .get("t")
                        .map(|v| v.str_like(t))
                        .unwrap_or(Val::Str(t.into()));
                    p.set("t", tv);
                    p.set("d", data);
                    p
                };
                d.rewrite("MESSAGE_UPDATE", first);
                d.extra.extend(shown.map(|m| event("MESSAGE_UPDATE", m)));
                // Messages Fishcord didn't have (or that you deleted yourself) are still deleted.
                if !gone.is_empty() {
                    let mut data = template.get("d").cloned().unwrap_or_else(Val::map);
                    data.set("ids", Val::List(gone));
                    d.extra.push(event("MESSAGE_DELETE_BULK", data));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::World;

    fn world() -> World {
        let mut w = World::new();
        w.cfg.plugins.message_logger.enabled = true;
        w.cfg.plugins.message_logger.write_log = false;
        w.account.user_id = Some(1);
        w
    }

    #[cfg(unix)]
    #[test]
    fn message_log_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let mut w = world();
        w.cfg.plugins.message_logger.write_log = true;
        w.paths.data = std::env::temp_dir().join(format!("fishcord-log-{}", std::process::id()));
        let p = MessageLogger::default();
        w.dispatch(&p, r#"{"op":0,"t":"MESSAGE_CREATE","d":{"id":"50","channel_id":"9","content":"hej","author":{"id":"2"}}}"#);
        w.dispatch(
            &p,
            r#"{"op":0,"t":"MESSAGE_DELETE","d":{"id":"50","channel_id":"9"}}"#,
        );
        let mode = std::fs::metadata(w.paths.message_log())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        std::fs::remove_dir_all(&w.paths.data).ok();
        assert_eq!(mode, 0o600, "messages.jsonl is readable by other users");
    }

    #[test]
    fn delete_becomes_marked_edit() {
        let mut w = world();
        let p = MessageLogger::default();
        w.dispatch(&p, r#"{"op":0,"s":5,"t":"MESSAGE_CREATE","d":{"id":"50","channel_id":"9","content":"hej","author":{"id":"2"}}}"#);
        let d = w.dispatch(
            &p,
            r#"{"op":0,"s":6,"t":"MESSAGE_DELETE","d":{"id":"50","channel_id":"9"}}"#,
        );
        assert!(d.changed);
        assert_eq!(d.event(), Some("MESSAGE_UPDATE"));
        assert_eq!(
            d.payload.str_at(&["d", "content"]),
            Some("-# 🗑 deleted\nhej")
        );
        assert_eq!(d.payload.get("s").and_then(Val::as_i64), Some(6));
        // Unknown messages are left alone.
        let d = w.dispatch(
            &p,
            r#"{"op":0,"t":"MESSAGE_DELETE","d":{"id":"51","channel_id":"9"}}"#,
        );
        assert!(!d.changed);
    }

    #[test]
    fn edits_show_history_and_own_messages_are_ignored() {
        let mut w = world();
        let p = MessageLogger::default();
        w.dispatch(&p, r#"{"op":0,"t":"MESSAGE_CREATE","d":{"id":"60","channel_id":"9","content":"v1","author":{"id":"2"}}}"#);
        let d = w.dispatch(&p, r#"{"op":0,"t":"MESSAGE_UPDATE","d":{"id":"60","channel_id":"9","content":"v2","author":{"id":"2"}}}"#);
        assert_eq!(
            d.payload.str_at(&["d", "content"]),
            Some("v2\n-# ✏ was: v1")
        );
        // Embed-only updates (no content) don't count as edits.
        let d = w.dispatch(
            &p,
            r#"{"op":0,"t":"MESSAGE_UPDATE","d":{"id":"60","channel_id":"9","embeds":[]}}"#,
        );
        assert!(!d.changed);

        w.dispatch(&p, r#"{"op":0,"t":"MESSAGE_CREATE","d":{"id":"61","channel_id":"9","content":"mine","author":{"id":"1"}}}"#);
        let d = w.dispatch(
            &p,
            r#"{"op":0,"t":"MESSAGE_DELETE","d":{"id":"61","channel_id":"9"}}"#,
        );
        assert!(!d.changed, "own deletions stay deleted with ignore_self");
    }

    #[test]
    fn annotations_are_not_sent_back() {
        let mut w = world();
        let p = MessageLogger::default();
        let body = serde_json::json!({ "content": "v3\n-# ✏ was: v2\n-# ✏ was: v1" }).to_string();
        let (_, req) = w.request(&p, "PATCH", "/channels/9/messages/60", &body);
        assert_eq!(req.body.unwrap().str_at(&["content"]), Some("v3"));
        let (_, req) = w.request(&p, "POST", "/channels/9/messages", &body);
        assert!(!req.body_changed, "new messages may quote them");
    }

    #[test]
    fn bulk_delete_keeps_every_known_message() {
        let mut w = world();
        let p = MessageLogger::default();
        for id in ["70", "71"] {
            w.dispatch(&p, &format!(r#"{{"op":0,"t":"MESSAGE_CREATE","d":{{"id":"{id}","channel_id":"9","content":"m{id}","author":{{"id":"2"}}}}}}"#));
        }
        let d = w.dispatch(
            &p,
            r#"{"op":0,"t":"MESSAGE_DELETE_BULK","d":{"ids":["70","71","72"],"channel_id":"9"}}"#,
        );
        assert_eq!(d.event(), Some("MESSAGE_UPDATE"));
        assert_eq!(d.extra.len(), 2);
        assert_eq!(
            d.extra[0].str_at(&["d", "content"]),
            Some("-# 🗑 deleted\nm71")
        );
        assert_eq!(d.extra[1].str_at(&["t"]), Some("MESSAGE_DELETE_BULK"));
        assert_eq!(d.extra[1].at(&["d", "ids"]).unwrap().as_list().len(), 1);
    }

    #[test]
    fn learns_from_fetched_history() {
        let mut w = world();
        let p = MessageLogger::default();
        let body = crate::plugins::testing::j(
            r#"[{"id":"80","channel_id":"9","content":"old","author":{"id":"2"}}]"#,
        );
        w.observe_response(&p, "GET", "/channels/9/messages", &body);
        let d = w.dispatch(
            &p,
            r#"{"op":0,"t":"MESSAGE_DELETE","d":{"id":"80","channel_id":"9"}}"#,
        );
        assert!(d.changed);
    }
}
