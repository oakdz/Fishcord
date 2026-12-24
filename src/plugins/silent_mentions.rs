// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Send mentions that don't ping anyone (Vencord: SilentMessageToggle, in part).
//!
//! Discord decides who gets pinged from `allowed_mentions`, not from the text. Rewriting that object
//! on outgoing messages keeps `@everyone`, role and user mentions visible as text while making sure
//! they never notify or highlight the other side. Reply pings are disabled through `replied_user`.

use super::{Cx, Info, Plugin, Request, is_message_write};
use crate::config::SilentMentions as Settings;
use crate::val::Val;

pub struct SilentMentions;

fn parse_list(am: &Val) -> Vec<String> {
    match am.get("parse").map(Val::as_list) {
        Some(list) => list
            .iter()
            .filter_map(Val::as_str)
            .map(str::to_string)
            .collect(),
        // Discord's default when `parse` is omitted.
        None => vec!["roles".into(), "users".into(), "everyone".into()],
    }
}

/// Rewrite `allowed_mentions` in a message create/edit body. Returns true if it changed.
pub fn apply_silent_mentions(body: &mut Val, o: &Settings) -> bool {
    if !matches!(body, Val::Map(_)) {
        return false;
    }
    let before = body.get("allowed_mentions").cloned().unwrap_or(Val::Null);
    let mut am = if matches!(before, Val::Map(_)) {
        before.clone()
    } else {
        Val::map()
    };

    let mut parse = parse_list(&am);
    if o.block_everyone {
        parse.retain(|p| p != "everyone");
    }
    if o.block_roles {
        parse.retain(|p| p != "roles");
    }
    if o.block_users {
        parse.retain(|p| p != "users");
    }
    am.set(
        "parse",
        Val::List(parse.into_iter().map(Val::Str).collect()),
    );
    if o.block_roles {
        am.set("roles", Val::List(Vec::new()));
    }
    if o.block_users {
        am.set("users", Val::List(Vec::new()));
    }
    if o.block_reply_ping {
        am.set("replied_user", Val::Bool(false));
    }

    if am == before {
        return false;
    }
    body.set("allowed_mentions", am);
    true
}

impl Plugin for SilentMentions {
    fn info(&self) -> Info {
        Info {
            id: "silent_mentions",
            name: "Silent Mentions",
            vencord: "SilentMessageToggle",
            about: "Keep @everyone, role, user and reply mentions as text without pinging anyone.",
            tags: &["sending", "privacy"],
        }
    }
    fn wants_request(&self, method: &str, route: &str) -> bool {
        is_message_write(method, route)
    }
    fn on_request(&self, cx: &mut Cx, req: &mut Request) -> Option<super::Reply> {
        if !is_message_write(&req.method, &req.route) {
            return None;
        }
        let body = req.body.as_mut()?;
        if apply_silent_mentions(body, &cx.cfg.plugins.silent_mentions) {
            req.body_changed = true;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::{World, j};

    fn all_on() -> Settings {
        Settings {
            enabled: true,
            block_everyone: true,
            block_roles: true,
            block_users: true,
            block_reply_ping: true,
        }
    }

    #[test]
    fn blocks_everything_by_default() {
        let mut body =
            j(r#"{"content":"hey @everyone <@&1> <@2>","message_reference":{"message_id":"9"}}"#);
        assert!(apply_silent_mentions(&mut body, &all_on()));
        let am = body.get("allowed_mentions").unwrap();
        assert!(am.get("parse").unwrap().as_list().is_empty());
        assert!(am.get("roles").unwrap().as_list().is_empty());
        assert!(am.get("users").unwrap().as_list().is_empty());
        assert_eq!(am.at(&["replied_user"]).and_then(Val::as_bool), Some(false));
    }

    #[test]
    fn partial_blocks_keep_the_rest() {
        let o = Settings {
            enabled: true,
            block_everyone: true,
            block_roles: false,
            block_users: true,
            block_reply_ping: false,
        };
        let mut body = j(
            r#"{"content":"hi","allowed_mentions":{"parse":["roles","users","everyone"],"roles":["5"],"replied_user":true}}"#,
        );
        assert!(apply_silent_mentions(&mut body, &o));
        let am = body.get("allowed_mentions").unwrap();
        let parse: Vec<&str> = am
            .get("parse")
            .unwrap()
            .as_list()
            .iter()
            .filter_map(Val::as_str)
            .collect();
        assert_eq!(parse, vec!["roles"]);
        assert_eq!(am.get("roles").unwrap().as_list().len(), 1);
        assert!(am.get("users").unwrap().as_list().is_empty());
        assert_eq!(am.at(&["replied_user"]).and_then(Val::as_bool), Some(true));
        // Running again changes nothing.
        assert!(!apply_silent_mentions(&mut body, &o));
    }

    #[test]
    fn applied_on_message_writes_only() {
        let mut w = World::new();
        w.cfg.plugins.silent_mentions.enabled = true;
        let (_, req) = w.request(
            &SilentMentions,
            "POST",
            "/channels/9/messages",
            r#"{"content":"@everyone hi"}"#,
        );
        assert!(req.body_changed);
        let (_, req) = w.request(
            &SilentMentions,
            "POST",
            "/channels/9/typing",
            r#"{"content":"@everyone"}"#,
        );
        assert!(!req.body_changed);
    }
}
