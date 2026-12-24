// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Show badge flags on your own profile that your account does not own (Vencord: BadgeSpoofer, flags part).
//!
//! Discord sends your `public_flags` bitmask in READY, USER_UPDATE and `/users/@me` responses, and
//! the client renders badges straight from it. Replacing that mask changes what your own profile
//! shows; it is local to your client and changes nothing on Discord's side.

use super::{Cx, Dispatch, Info, Plugin, Request, Response};
use crate::val::Val;

pub struct FakeBadges;

pub fn apply_flags(user: &mut Val, flags: i64, keep_real: bool) -> bool {
    if !matches!(user, Val::Map(_)) {
        return false;
    }
    let has = user.get("public_flags").is_some();
    let current = user.get("public_flags").and_then(Val::as_i64).unwrap_or(0);
    let desired = if keep_real { current | flags } else { flags };
    if desired == current && (has || desired == 0) {
        return false;
    }
    user.set("public_flags", Val::Int(desired));
    true
}

impl FakeBadges {
    fn tweak_user(&self, cx: &Cx, user: &mut Val) -> bool {
        let o = &cx.cfg.plugins.fake_badges;
        apply_flags(user, o.flags, o.keep_real)
    }
}

impl Plugin for FakeBadges {
    fn info(&self) -> Info {
        Info {
            id: "fake_badges",
            name: "Fake Badges",
            vencord: "BadgeSpoofer",
            about: "Show custom badge flags on your own profile.",
            tags: &["appearance", "fun"],
        }
    }
    fn needs_reload(&self) -> bool {
        true
    }
    fn wants_response(&self, method: &str, route: &str) -> bool {
        method == "GET" && route.trim_matches('/').starts_with("users/")
    }
    fn on_response(&self, cx: &mut Cx, _req: &Request, res: &mut Response) {
        let route = res
            .body
            .id_at(&["id"])
            .is_some_and(|id| cx.account.is_me(Some(id)));
        if route && self.tweak_user(cx, &mut res.body) {
            res.changed = true;
        }
    }
    fn on_dispatch(&self, cx: &mut Cx, d: &mut Dispatch) {
        match d.event() {
            Some("READY") => {
                if let Some(user) = d.payload.get_mut("d").and_then(|data| data.get_mut("user"))
                    && self.tweak_user(cx, user)
                {
                    d.changed = true;
                }
            }
            Some("USER_UPDATE") if cx.account.is_me(d.payload.id_at(&["d", "id"])) => {
                if let Some(data) = d.data()
                    && self.tweak_user(cx, data)
                {
                    d.changed = true;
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

    #[test]
    fn or_and_replace() {
        let mut u = crate::plugins::testing::j(r#"{"id":"1","public_flags":64}"#);
        assert!(apply_flags(&mut u, 512, true));
        assert_eq!(u.at(&["public_flags"]).and_then(Val::as_i64), Some(576));
        assert!(!apply_flags(&mut u, 512, true));
        assert!(apply_flags(&mut u, 256, false));
        assert_eq!(u.at(&["public_flags"]).and_then(Val::as_i64), Some(256));
    }

    #[test]
    fn applies_to_ready_and_self_profile() {
        let mut w = World::new();
        w.cfg.plugins.fake_badges.enabled = true;
        w.cfg.plugins.fake_badges.flags = 131072;
        let d = w.dispatch(
            &FakeBadges,
            r#"{"op":0,"t":"READY","d":{"user":{"id":"1","public_flags":0}}}"#,
        );
        assert!(d.changed);
        assert_eq!(
            d.payload
                .at(&["d", "user", "public_flags"])
                .and_then(Val::as_i64),
            Some(131072)
        );
        let res = w.response(
            &FakeBadges,
            "GET",
            "/users/@me",
            r#"{"id":"1","public_flags":64}"#,
        );
        assert!(res.changed);
        assert_eq!(
            res.body.at(&["public_flags"]).and_then(Val::as_i64),
            Some(131136)
        );
        // Someone else's profile is untouched.
        let res = w.response(
            &FakeBadges,
            "GET",
            "/users/2",
            r#"{"id":"2","public_flags":0}"#,
        );
        assert!(!res.changed);
    }
}
