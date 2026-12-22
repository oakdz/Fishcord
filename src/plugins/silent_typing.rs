// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Don't tell others you're typing (Vencord: SilentTyping).

use super::{Cx, Info, Plugin, Reply, Request};
use crate::config::Config;

pub struct SilentTyping;

impl Plugin for SilentTyping {
    fn info(&self) -> Info {
        Info {
            id: "silent_typing",
            name: "Silent Typing",
            vencord: "SilentTyping",
            about: "Hide your typing indicator from others.",
            tags: &["privacy", "chat"],
        }
    }
    fn enabled(&self, cfg: &Config) -> bool {
        cfg.plugins.silent_typing.enabled
    }
    fn on_request(&self, _cx: &mut Cx, req: &mut Request) -> Option<Reply> {
        let seg: Vec<&str> = req.route.trim_matches('/').split('/').collect();
        (req.method == "POST" && matches!(seg.as_slice(), ["channels", _, "typing"]))
            .then(Reply::no_content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::World;
    #[test]
    fn blocks_typing() {
        let mut w = World::new();
        let mut r = Request {
            method: "POST".into(),
            route: "/channels/9/typing".into(),
            body: None,
            body_changed: false,
        };
        assert_eq!(
            SilentTyping
                .on_request(&mut w.cx(), &mut r)
                .map(|r| r.status),
            Some(204)
        );
        r.route = "/channels/9/messages".into();
        assert!(SilentTyping.on_request(&mut w.cx(), &mut r).is_none());
    }
}
