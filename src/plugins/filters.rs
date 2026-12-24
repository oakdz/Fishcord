// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! Plugins that hide, mark or tidy incoming messages. A hidden message leaves a short note in its
//! place: removing it from history would make Discord think it had reached the top of the channel.

use super::words::{self, Kind};
use super::{Cx, Dispatch, Info, Plugin};
use crate::val::Val;
use regex::Regex;
use std::sync::LazyLock;

fn author(msg: &Val) -> Option<u64> {
    msg.id_at(&["author", "id"])
}

/// Changes to your own messages would end up in the edit box, and be sent when you edit them.
fn mine(cx: &Cx, msg: &Val) -> bool {
    cx.account.is_me(author(msg))
}

fn listed(ids: &[String], id: u64) -> bool {
    ids.iter().any(|s| s.trim().parse() == Ok(id))
}

fn hide(msg: &mut Val, why: &str) -> bool {
    for key in ["embeds", "attachments", "sticker_items", "components"] {
        msg.clear_list(key);
    }
    msg.null("poll");
    msg.set("content", Val::Str(format!("-# Hidden: {why}")));
    true
}

fn is_typing_by(d: &Dispatch, who: impl Fn(u64) -> bool) -> bool {
    d.event() == Some("TYPING_START") && d.payload.id_at(&["d", "user_id"]).is_some_and(who)
}

/// Hide messages containing chosen words (Equicord: BlockKeywords).
pub struct BlockKeywords;

impl Plugin for BlockKeywords {
    fn info(&self) -> Info {
        Info {
            id: "block_keywords",
            name: "Block Keywords",
            vencord: "BlockKeywords",
            about: "Hide messages that contain words you choose.",
            tags: &["chat", "filter"],
        }
    }
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, cx: &mut Cx, msg: &mut Val) -> bool {
        let o = &cx.cfg.plugins.block_keywords;
        let who = author(msg);
        if cx.account.is_me(who)
            || (o.ignore_friends && who.is_some_and(|id| cx.account.is_friend(id)))
        {
            return false;
        }
        let hit = msg
            .str_at(&["content"])
            .and_then(|t| words::find(&o.keywords, o.use_regex, o.case_sensitive, t));
        hit.is_some() && hide(msg, "blocked keyword")
    }
}

/// Hide people without blocking them (Equicord: ClientSideBlock).
pub struct HideUsers;

impl Plugin for HideUsers {
    fn info(&self) -> Info {
        Info {
            id: "hide_users",
            name: "Hide Users",
            vencord: "ClientSideBlock",
            about: "Hide messages and typing from chosen people without blocking them.",
            tags: &["chat", "filter"],
        }
    }
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, cx: &mut Cx, msg: &mut Val) -> bool {
        author(msg).is_some_and(|id| listed(&cx.cfg.plugins.hide_users.users, id))
            && hide(msg, "hidden user")
    }
    fn on_dispatch(&self, cx: &mut Cx, d: &mut Dispatch) {
        let users = &cx.cfg.plugins.hide_users.users;
        d.drop |= is_typing_by(d, |id| listed(users, id));
    }
}

/// Never deliver new messages from people you blocked (Vencord: NoBlockedMessages).
pub struct NoBlockedMessages;

impl Plugin for NoBlockedMessages {
    fn info(&self) -> Info {
        Info {
            id: "no_blocked_messages",
            name: "No Blocked Messages",
            vencord: "NoBlockedMessages",
            about: "Drop new messages and typing from people you've blocked, without a trace.",
            tags: &["chat", "filter"],
        }
    }
    fn on_dispatch(&self, cx: &mut Cx, d: &mut Dispatch) {
        let blocked = |id| cx.account.is_blocked(id);
        let message = matches!(d.event(), Some("MESSAGE_CREATE" | "MESSAGE_UPDATE"))
            && d.payload.id_at(&["d", "author", "id"]).is_some_and(blocked);
        d.drop |= message || is_typing_by(d, blocked);
    }
}

/// Show messages Discord folds away as "likely spam" (Vencord: ILoveSpam).
pub struct ShowSpam;

impl Plugin for ShowSpam {
    fn info(&self) -> Info {
        Info {
            id: "show_spam",
            name: "Show Suspected Spam",
            vencord: "ILoveSpam",
            about: "Show messages Discord hides because the sender is a \"likely spammer\".",
            tags: &["chat", "filter"],
        }
    }
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, _cx: &mut Cx, msg: &mut Val) -> bool {
        const SPAMMER: i64 = 1 << 20;
        let Some(user) = msg.get_mut("author") else {
            return false;
        };
        let mut changed = false;
        for key in ["public_flags", "flags"] {
            if let Some(f) = user.get(key).and_then(Val::as_i64)
                && f & SPAMMER != 0
            {
                user.set(key, Val::Int(f & !SPAMMER));
                changed = true;
            }
        }
        changed
    }
}

/// Put chosen topics behind a spoiler (Equicord: ContentWarning; Testcord: TriggerWarning).
pub struct ContentWarning;

impl Plugin for ContentWarning {
    fn info(&self) -> Info {
        Info {
            id: "content_warning",
            name: "Content Warning",
            vencord: "ContentWarning, TriggerWarning",
            about: "Put messages with words you choose behind a spoiler, files included.",
            tags: &["chat", "filter"],
        }
    }
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, cx: &mut Cx, msg: &mut Val) -> bool {
        if mine(cx, msg) {
            return false;
        }
        let list = &cx.cfg.plugins.content_warning.words;
        let Some(word) = msg
            .str_at(&["content"])
            .and_then(|t| words::find(list, false, false, t))
        else {
            return false;
        };
        msg.edit_str("content", |t| {
            format!("-# Content warning: {word}\n||{}||", t.replace("||", ""))
        });
        if let Some(files) = msg.get_mut("attachments").and_then(Val::as_list_mut) {
            for f in files {
                f.edit_str("filename", |n| {
                    if n.starts_with("SPOILER_") {
                        n.to_string()
                    } else {
                        format!("SPOILER_{n}")
                    }
                });
            }
        }
        msg.clear_list("embeds");
        true
    }
}

/// Show spoilers without clicking (Vencord: RevealAllSpoilers).
pub struct RevealSpoilers;

impl Plugin for RevealSpoilers {
    fn info(&self) -> Info {
        Info {
            id: "reveal_spoilers",
            name: "Reveal Spoilers",
            vencord: "RevealAllSpoilers",
            about: "Show spoiler text and files right away.",
            tags: &["chat", "utility"],
        }
    }
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, cx: &mut Cx, msg: &mut Val) -> bool {
        if mine(cx, msg) {
            return false;
        }
        const FILE_IS_SPOILER: i64 = 1 << 3;
        static CODE_OR_SPOILER: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?s)(?P<code>```.*?```|`[^`]+`)|\|\|(?P<in>.+?)\|\|").unwrap()
        });
        let mut changed = msg.edit_str("content", |t| {
            CODE_OR_SPOILER.replace_all(t, "$code$in").into_owned()
        });
        for f in msg
            .get_mut("attachments")
            .and_then(Val::as_list_mut)
            .into_iter()
            .flatten()
        {
            changed |= f.edit_str("filename", |n| {
                n.strip_prefix("SPOILER_").unwrap_or(n).to_string()
            });
            if let Some(flags) = f.get("flags").and_then(Val::as_i64)
                && flags & FILE_IS_SPOILER != 0
            {
                f.set("flags", Val::Int(flags & !FILE_IS_SPOILER));
                changed = true;
            }
        }
        changed
    }
}

/// Hide stickers (Equicord: StickerBlocker).
pub struct StickerBlocker;

impl Plugin for StickerBlocker {
    fn info(&self) -> Info {
        Info {
            id: "sticker_blocker",
            name: "Sticker Blocker",
            vencord: "StickerBlocker",
            about: "Hide all stickers, or only the ones you list.",
            tags: &["media", "filter"],
        }
    }
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, cx: &mut Cx, msg: &mut Val) -> bool {
        let ids = &cx.cfg.plugins.sticker_blocker.stickers;
        let all = ids.iter().all(|s| s.trim().is_empty());
        let mut changed = false;
        for key in ["sticker_items", "stickers"] {
            if let Some(list) = msg.get_mut(key).and_then(Val::as_list_mut) {
                let before = list.len();
                list.retain(|s| !all && !s.id_at(&["id"]).is_some_and(|id| listed(ids, id)));
                changed |= list.len() != before;
            }
        }
        // A message that was only a sticker would show up as nothing at all.
        if changed && msg.str_at(&["content"]) == Some("") {
            msg.set("content", Val::Str("-# Sticker hidden".into()));
        }
        changed
    }
}

/// Drop the "(edited)" label (Testcord: NoEditedTimestamp).
pub struct HideEdited;

impl Plugin for HideEdited {
    fn info(&self) -> Info {
        Info {
            id: "hide_edited",
            name: "Hide Edited Label",
            vencord: "NoEditedTimestamp",
            about: "Don't show \"(edited)\" after messages.",
            tags: &["chat", "appearance"],
        }
    }
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, _cx: &mut Cx, msg: &mut Val) -> bool {
        msg.null("edited_timestamp")
    }
}

/// Say so when a link is a rickroll (Testcord: AntiRickroll).
pub struct RickrollWarning;

const RICKROLLS: &[&str] = &[
    "dQw4w9WgXcQ",
    "oHg5SJYRHA0",
    "6_b7RDuLwcI",
    "G8iEMVr7GFg",
    "AyOqGRjVtls",
    "xaazUgEKuVA",
    "TzXXHVhGXTQ",
    "rickroll.link",
    "rickrolled.fr",
];

impl Plugin for RickrollWarning {
    fn info(&self) -> Info {
        Info {
            id: "rickroll_warning",
            name: "Rickroll Warning",
            vencord: "AntiRickroll",
            about: "Mark links that lead to well-known rickrolls.",
            tags: &["chat", "fun"],
        }
    }
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, cx: &mut Cx, msg: &mut Val) -> bool {
        let trap = !mine(cx, msg)
            && msg.str_at(&["content"]).is_some_and(|t| {
                words::segments(t).iter().any(|(kind, s)| {
                    (*kind == Kind::Link || s.starts_with("<http"))
                        && RICKROLLS.iter().any(|r| s.contains(r))
                })
            });
        trap && msg.edit_str("content", |t| format!("{t}\n-# ⚠ That link is a rickroll"))
    }
}

/// Take the ping out of mass mentions (Testcord: AntiPing; Equicord: SilenceUsers).
pub struct AntiPing;

impl Plugin for AntiPing {
    fn info(&self) -> Info {
        Info {
            id: "anti_ping",
            name: "Anti Ping",
            vencord: "AntiPing, SilenceUsers",
            about: "Stop @everyone, role mentions or chosen people from pinging you.",
            tags: &["notifications", "filter"],
        }
    }
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, cx: &mut Cx, msg: &mut Val) -> bool {
        let o = &cx.cfg.plugins.anti_ping;
        let silenced = author(msg).is_some_and(|id| listed(&o.users, id));
        let mut changed = false;
        if (o.everyone || silenced) && msg.get("mention_everyone") == Some(&Val::Bool(true)) {
            msg.set("mention_everyone", Val::Bool(false));
            changed = true;
        }
        if o.roles || silenced {
            changed |= msg.clear_list("mention_roles");
        }
        if silenced && let Some(list) = msg.get_mut("mentions").and_then(Val::as_list_mut) {
            let before = list.len();
            list.retain(|u| !cx.account.is_me(u.id_at(&["id"])));
            changed |= list.len() != before;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::{World, j};

    fn receive(w: &mut World, p: &dyn Plugin, msg: &str) -> Dispatch {
        w.dispatch(p, &format!(r#"{{"op":0,"t":"MESSAGE_CREATE","d":{msg}}}"#))
    }
    fn text(d: &Dispatch) -> &str {
        d.payload.str_at(&["d", "content"]).unwrap()
    }
    fn world() -> World {
        let mut w = World::new();
        w.account.track(
            "READY",
            &j(r#"{"user":{"id":"1","username":"me"},"relationships":[{"id":"2","type":1},{"id":"3","type":2}]}"#),
        );
        w
    }

    #[test]
    fn keywords_hide_strangers_quotes_and_history_not_friends() {
        let mut w = world();
        w.cfg.plugins.block_keywords.keywords = vec!["crypto".into()];
        let p = BlockKeywords;
        let d = receive(
            &mut w,
            &p,
            r#"{"content":"Free CRYPTO","author":{"id":"9"},"embeds":[{}],"attachments":[]}"#,
        );
        assert_eq!(text(&d), "-# Hidden: blocked keyword");
        assert!(d.payload.at(&["d", "embeds"]).unwrap().as_list().is_empty());
        let d = receive(&mut w, &p, r#"{"content":"crypto","author":{"id":"2"}}"#);
        assert!(!d.changed);
        let d = receive(
            &mut w,
            &p,
            r#"{"content":"lol","author":{"id":"2"},"referenced_message":{"content":"crypto","author":{"id":"9"}}}"#,
        );
        assert_eq!(text(&d), "lol");
        assert!(d.changed);
        let r = w.response(
            &p,
            "GET",
            "/channels/9/messages",
            r#"[{"content":"crypto","author":{"id":"9"}},{"content":"ok","author":{"id":"9"}}]"#,
        );
        assert!(r.changed);
        assert_eq!(r.body.as_list().len(), 2, "history keeps its length");
    }

    #[test]
    fn hidden_and_blocked_people() {
        let mut w = world();
        w.cfg.plugins.hide_users.users = vec![" 9 ".into(), "junk".into()];
        let d = receive(&mut w, &HideUsers, r#"{"content":"x","author":{"id":"9"}}"#);
        assert_eq!(text(&d), "-# Hidden: hidden user");
        let typing = r#"{"op":0,"t":"TYPING_START","d":{"user_id":"9"}}"#;
        assert!(w.dispatch(&HideUsers, typing).drop);
        assert!(!w.dispatch(&NoBlockedMessages, typing).drop);
        assert!(
            receive(
                &mut w,
                &NoBlockedMessages,
                r#"{"content":"x","author":{"id":"3"}}"#
            )
            .drop
        );
        assert!(
            !receive(
                &mut w,
                &NoBlockedMessages,
                r#"{"content":"x","author":{"id":"2"}}"#
            )
            .drop
        );
        // Unblocking takes effect at once.
        w.dispatch(
            &NoBlockedMessages,
            r#"{"op":0,"t":"RELATIONSHIP_REMOVE","d":{"id":"3","type":2}}"#,
        );
        assert!(
            !receive(
                &mut w,
                &NoBlockedMessages,
                r#"{"content":"x","author":{"id":"3"}}"#
            )
            .drop
        );
    }

    #[test]
    fn spoilers_both_ways() {
        let mut w = world();
        let msg = r#"{"content":"a ||b|| `||c||`","author":{"id":"9"},"attachments":[{"filename":"SPOILER_x.png","flags":8}]}"#;
        let d = receive(&mut w, &RevealSpoilers, msg);
        assert_eq!(text(&d), "a b `||c||`");
        let own = msg.replace(r#""id":"9""#, r#""id":"1""#);
        assert!(!receive(&mut w, &RevealSpoilers, &own).changed);
        let file = &d.payload.at(&["d", "attachments"]).unwrap().as_list()[0];
        assert_eq!(file.str_at(&["filename"]), Some("x.png"));
        assert_eq!(file.get("flags"), Some(&Val::Int(0)));

        w.cfg.plugins.content_warning.words = vec!["spider".into()];
        let d = receive(
            &mut w,
            &ContentWarning,
            r#"{"content":"a ||big|| Spider","author":{"id":"9"},"attachments":[{"filename":"x.png"}]}"#,
        );
        assert_eq!(text(&d), "-# Content warning: spider\n||a big Spider||");
    }

    #[test]
    fn small_ones() {
        let mut w = world();
        let d = receive(
            &mut w,
            &ShowSpam,
            r#"{"content":"x","author":{"id":"9","public_flags":1048640}}"#,
        );
        assert_eq!(
            d.payload.at(&["d", "author", "public_flags"]),
            Some(&Val::Int(64))
        );

        let d = receive(
            &mut w,
            &HideEdited,
            r#"{"content":"x","author":{"id":"9"},"edited_timestamp":"2026"}"#,
        );
        assert_eq!(d.payload.at(&["d", "edited_timestamp"]), Some(&Val::Null));

        let sticker = r#"{"content":"","author":{"id":"9"},"sticker_items":[{"id":"5"}]}"#;
        assert_eq!(
            text(&receive(&mut w, &StickerBlocker, sticker)),
            "-# Sticker hidden"
        );
        w.cfg.plugins.sticker_blocker.stickers = vec!["6".into()];
        assert!(!receive(&mut w, &StickerBlocker, sticker).changed);

        let d = receive(
            &mut w,
            &RickrollWarning,
            r#"{"content":"see https://youtu.be/dQw4w9WgXcQ","author":{"id":"9"}}"#,
        );
        assert!(text(&d).ends_with("is a rickroll"));

        w.cfg.plugins.anti_ping.users = vec!["9".into()];
        let d = receive(
            &mut w,
            &AntiPing,
            r#"{"content":"@everyone","author":{"id":"9"},"mention_everyone":true,"mention_roles":["4"],"mentions":[{"id":"1"},{"id":"2"}]}"#,
        );
        assert_eq!(d.payload.at(&["d", "mentions"]).unwrap().as_list().len(), 1);
        assert_eq!(
            d.payload.at(&["d", "mention_everyone"]),
            Some(&Val::Bool(false))
        );
    }
}
