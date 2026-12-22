// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Hide Discord Quests and their upsells (Vencord: Questify / Testcord NoQuests).
//!
//! Quests are delivered through a handful of REST routes and gateway events. Answering the list
//! endpoint with an empty list and dropping quest events makes the client show no quests at all.

use super::{Cx, Dispatch, Info, Plugin, Reply, Request};
use crate::val::Val;

pub struct NoQuests;

fn is_quest_event(event: &str) -> bool {
    event.starts_with("QUEST_") || event.starts_with("QUESTS_")
}

fn is_quest_list(method: &str, route: &str) -> bool {
    method == "GET" && route.trim_end_matches('/') == "/quests/@me"
}

fn is_quest_write(method: &str, route: &str) -> bool {
    matches!(method, "POST" | "PUT" | "DELETE") && route.trim_matches('/').starts_with("quests/")
}

impl Plugin for NoQuests {
    fn info(&self) -> Info {
        Info {
            id: "no_quests",
            name: "No Quests",
            vencord: "Questify",
            about: "Hide Discord Quests and stop the client enrolling in or tracking them.",
            tags: &["privacy", "utility"],
        }
    }
    fn uses_gateway(&self) -> bool {
        true
    }
    fn wants_request(&self, method: &str, route: &str) -> bool {
        is_quest_list(method, route) || is_quest_write(method, route)
    }
    fn on_request(&self, cx: &mut Cx, req: &mut Request) -> Option<Reply> {
        if !cx.cfg.plugins.no_quests.hide_api {
            return None;
        }
        if is_quest_list(&req.method, &req.route) {
            let mut body = Val::map();
            body.set("quests", Val::List(Vec::new()));
            return Some(Reply::json(body));
        }
        if is_quest_write(&req.method, &req.route) {
            return Some(Reply::no_content());
        }
        None
    }
    fn on_dispatch(&self, cx: &mut Cx, d: &mut Dispatch) {
        if cx.cfg.plugins.no_quests.drop_events && d.event().is_some_and(is_quest_event) {
            d.drop = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::World;

    #[test]
    fn hides_quests_and_drops_events() {
        let mut w = World::new();
        w.cfg.plugins.no_quests.enabled = true;
        let mut req = Request {
            method: "GET".into(),
            route: "/quests/@me".into(),
            body: None,
            body_changed: false,
        };
        let reply = NoQuests.on_request(&mut w.cx(), &mut req).unwrap();
        assert_eq!(reply.status, 200);
        assert!(
            reply
                .body
                .unwrap()
                .get("quests")
                .unwrap()
                .as_list()
                .is_empty()
        );

        let mut req = Request {
            method: "POST".into(),
            route: "/quests/123/progress".into(),
            body: None,
            body_changed: false,
        };
        assert_eq!(
            NoQuests.on_request(&mut w.cx(), &mut req).unwrap().status,
            204
        );

        let d = w.dispatch(
            &NoQuests,
            r#"{"op":0,"t":"QUEST_USER_ENROLLMENT","d":{"quest_id":"1"}}"#,
        );
        assert!(d.drop);
        let d = w.dispatch(&NoQuests, r#"{"op":0,"t":"MESSAGE_CREATE","d":{"id":"1"}}"#);
        assert!(!d.drop);
    }
}
