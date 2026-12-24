// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! Plugins that remove decoration from profiles and channel lists.

use super::{Cx, Dispatch, Info, Plugin, Request, Response, walk_val};
use crate::config::Declutter as Settings;
use crate::state::Account;
use crate::val::Val;
use regex::Regex;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

/// Plain profiles for everyone but you (Vencord: NoProfileThemes; Equicord: Declutter;
/// Testcord: JunkCleanup).
pub struct Declutter;

fn plain_profiles(root: &mut Val, me: &Account, o: &Settings) -> bool {
    // Leave your own profile alone, or the editor would show it empty and save it that way.
    if me.is_me(root.id_at(&["user", "id"])) || me.is_me(root.id_at(&["id"])) {
        return false;
    }
    let mut changed = false;
    walk_val(root, &mut |v| {
        if !matches!(v, Val::Map(_))
            || me.is_me(v.id_at(&["id"]))
            || me.is_me(v.id_at(&["user", "id"]))
        {
            return;
        }
        for (on, keys) in [
            (
                o.profile_themes,
                &["theme_colors", "profile_effect"] as &[&str],
            ),
            (o.decorations, &["avatar_decoration_data"]),
            (o.nameplates, &["collectibles"]),
            (o.name_styles, &["display_name_styles"]),
            (o.server_tags, &["primary_guild", "clan"]),
        ] {
            if on {
                for key in keys {
                    changed |= v.null(key);
                }
            }
        }
    });
    changed
}

impl Plugin for Declutter {
    fn info(&self) -> Info {
        Info {
            id: "declutter",
            name: "Declutter Profiles",
            vencord: "NoProfileThemes, Declutter, JunkCleanup",
            about: "Remove other people's profile themes, decorations, nameplates, name fonts and server tags.",
            tags: &["appearance", "chat"],
        }
    }
    fn needs_reload(&self) -> bool {
        true
    }
    fn wants_response(&self, method: &str, route: &str) -> bool {
        method == "GET"
            && (super::returns_messages(method, route)
                || route.starts_with("/users/")
                || route.contains("/members"))
    }
    fn on_response(&self, cx: &mut Cx, req: &Request, res: &mut Response) {
        if self.wants_response(&req.method, &req.route) {
            res.changed |= plain_profiles(&mut res.body, cx.account, &cx.cfg.plugins.declutter);
        }
    }
    fn on_dispatch(&self, cx: &mut Cx, d: &mut Dispatch) {
        let relevant = matches!(
            d.event(),
            Some(
                "READY"
                    | "READY_SUPPLEMENTAL"
                    | "MESSAGE_CREATE"
                    | "MESSAGE_UPDATE"
                    | "GUILD_CREATE"
                    | "GUILD_MEMBERS_CHUNK"
                    | "GUILD_MEMBER_LIST_UPDATE"
                    | "GUILD_MEMBER_UPDATE"
                    | "PRESENCE_UPDATE"
            )
        );
        if !relevant {
            return;
        }
        // READY holds your own user under "user", so look at its parts one by one.
        let ready = d.event() == Some("READY");
        let Some(data) = d.data() else { return };
        let o = &cx.cfg.plugins.declutter;
        let mut changed = false;
        if ready {
            for key in [
                "users",
                "relationships",
                "guilds",
                "merged_members",
                "private_channels",
            ] {
                if let Some(part) = data.get_mut(key) {
                    changed |= plain_profiles(part, cx.account, o);
                }
            }
        } else {
            changed = plain_profiles(data, cx.account, o);
        }
        d.changed |= changed;
    }
}

/// Channel names without emoji and dividers (Equicord: CleanChannelName).
pub struct CleanChannelNames;

const SMALL_CAPS: &str = "ᴀʙᴄᴅᴇꜰɢʜɪᴊᴋʟᴍɴᴏᴘǫʀꜱᴛᴜᴠᴡxʏᴢ";

pub fn clean_name(name: &str, spaces: bool) -> String {
    static JUNK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[^\p{L}\p{M}\p{N}_&+'().,!?#/ -]+").unwrap());
    static GAPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\s-]*-[\s-]*|\s+").unwrap());
    let plain: String = name
        .nfkc()
        .map(|c| match SMALL_CAPS.chars().position(|s| s == c) {
            Some(i) => (b'a' + i as u8) as char,
            None => c,
        })
        .collect();
    let separator = if spaces { " " } else { "-" };
    let spaced = JUNK.replace_all(&plain, separator);
    // Voice channels and categories may hold real spaces around a dash; only tidy repeats there.
    let tidy = if spaces {
        spaced.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        GAPS.replace_all(&spaced, "-").into_owned()
    };
    let tidy = tidy.trim_matches(|c| matches!(c, '-' | ' ' | '_'));
    if tidy.is_empty() {
        name.to_string()
    } else {
        tidy.to_string()
    }
}

/// Clean one channel object. DMs and threads keep the names people gave them.
fn clean_channel(c: &mut Val) -> bool {
    let kind = c.get("type").and_then(Val::as_i64);
    // text, voice, category, announcement, stage, forum, media
    let Some(kind @ (0 | 2 | 4 | 5 | 13 | 15 | 16)) = kind else {
        return false;
    };
    c.edit_str("name", |n| clean_name(n, matches!(kind, 2 | 4 | 13)))
}

impl Plugin for CleanChannelNames {
    fn info(&self) -> Info {
        Info {
            id: "clean_channel_names",
            name: "Clean Channel Names",
            vencord: "CleanChannelName",
            about: "Remove emoji and decoration from channel names. Turn it off before renaming channels.",
            tags: &["appearance", "servers"],
        }
    }
    fn needs_reload(&self) -> bool {
        true
    }
    fn on_dispatch(&self, _cx: &mut Cx, d: &mut Dispatch) {
        fn guild(g: &mut Val) -> bool {
            let mut changed = false;
            for c in g
                .get_mut("channels")
                .and_then(Val::as_list_mut)
                .into_iter()
                .flatten()
            {
                changed |= clean_channel(c);
            }
            changed
        }
        let event = d.event().map(str::to_string);
        let Some(data) = d.data() else { return };
        let changed = match event.as_deref() {
            Some("READY") => {
                let mut changed = false;
                for g in data
                    .get_mut("guilds")
                    .and_then(Val::as_list_mut)
                    .into_iter()
                    .flatten()
                {
                    changed |= guild(g);
                }
                changed
            }
            Some("GUILD_CREATE") => guild(data),
            Some("CHANNEL_CREATE" | "CHANNEL_UPDATE") => clean_channel(data),
            _ => false,
        };
        d.changed |= changed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::World;

    #[test]
    fn names() {
        for (from, want) in [
            ("💬┃general-chat", "general-chat"),
            ("『📢』announcements", "announcements"),
            ("ɢᴇɴᴇʀᴀʟ", "general"),
            ("𝗿𝘂𝗹𝗲𝘀", "rules"),
            ("צ'אט-כללי", "צ'אט-כללי"),
            ("🔥🔥", "🔥🔥"),
            ("a--b", "a-b"),
        ] {
            assert_eq!(clean_name(from, false), want);
        }
        assert_eq!(clean_name("🎮 | Game Room 1", true), "Game Room 1");
    }

    #[test]
    fn cleans_channels_but_not_dms() {
        let mut w = World::new();
        let p = CleanChannelNames;
        let d = w.dispatch(&p, r#"{"op":0,"t":"READY","d":{"user":{"id":"1"},"guilds":[{"id":"5","channels":[{"id":"6","type":0,"name":"🎉party"}]}]}}"#);
        assert!(d.changed);
        let d = w.dispatch(
            &p,
            r#"{"op":0,"t":"CHANNEL_CREATE","d":{"id":"7","type":3,"name":"🎉party"}}"#,
        );
        assert!(!d.changed);
    }

    #[test]
    fn declutters_others_only() {
        let mut w = World::new();
        w.account.user_id = Some(1);
        let p = Declutter;
        let profile = |id: &str| {
            format!(
                r#"{{"user":{{"id":"{id}","username":"x","avatar_decoration_data":{{"a":1}}}},"user_profile":{{"theme_colors":[1,2],"bio":"hi"}}}}"#
            )
        };
        let r = w.response(&p, "GET", "/users/2/profile", &profile("2"));
        assert!(r.changed);
        assert_eq!(
            r.body.at(&["user_profile", "theme_colors"]),
            Some(&Val::Null)
        );
        assert_eq!(r.body.str_at(&["user_profile", "bio"]), Some("hi"));
        assert!(
            !w.response(&p, "GET", "/users/1/profile", &profile("1"))
                .changed
        );

        let d = w.dispatch(&p, r#"{"op":0,"t":"READY","d":{"user":{"id":"1","collectibles":{"a":1}},"users":[{"id":"1","clan":{"t":1}},{"id":"2","clan":{"t":1}}]}}"#);
        assert!(d.payload.at(&["d", "user", "collectibles", "a"]).is_some());
        let users = d.payload.at(&["d", "users"]).unwrap().as_list();
        assert!(users[0].at(&["clan", "t"]).is_some());
        assert_eq!(users[1].get("clan"), Some(&Val::Null));
    }
}
