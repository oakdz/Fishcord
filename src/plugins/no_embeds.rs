// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Strip link embeds from incoming messages (Vencord: NoEmbed / ShowMessageEmbeds inverse).
//!
//! Embeds often load remote images and trackers before you click anything. Clearing the `embeds`
//! array in gateway events and message history leaves the message text, attachments and reply
//! reference intact. Nothing is sent back to Discord.

use super::{Cx, Dispatch, Info, Plugin, Request, Response, walk_val};
use crate::val::Val;

pub struct NoEmbeds;

fn strip_embeds_in(node: &mut Val) -> bool {
    let mut changed = false;
    walk_val(node, &mut |v| {
        let Val::Map(_) = v else { return };
        let Some(embeds) = v.get("embeds").map(Val::as_list) else {
            return;
        };
        if !embeds.is_empty() {
            v.set("embeds", Val::List(Vec::new()));
            changed = true;
        }
    });
    changed
}

impl Plugin for NoEmbeds {
    fn info(&self) -> Info {
        Info {
            id: "no_embeds",
            name: "No Embeds",
            vencord: "NoEmbed",
            about: "Remove link embeds from incoming messages and message history.",
            tags: &["media", "privacy"],
        }
    }
    fn uses_gateway(&self) -> bool {
        true
    }
    fn wants_response(&self, method: &str, route: &str) -> bool {
        method == "GET"
            && (route.contains("/messages")
                || route.ends_with("/pins")
                || route.contains("/search"))
    }
    fn on_response(&self, _cx: &mut Cx, _req: &Request, res: &mut Response) {
        if strip_embeds_in(&mut res.body) {
            res.changed = true;
        }
    }
    fn on_dispatch(&self, cx: &mut Cx, d: &mut Dispatch) {
        if !cx.cfg.plugins.no_embeds.enabled {
            return;
        }
        if !matches!(d.event(), Some("MESSAGE_CREATE" | "MESSAGE_UPDATE")) {
            return;
        }
        if let Some(data) = d.data()
            && strip_embeds_in(data)
        {
            d.changed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::World;

    #[test]
    fn strips_embeds_live_and_from_history() {
        let mut w = World::new();
        w.cfg.plugins.no_embeds.enabled = true;
        let d = w.dispatch(
            &NoEmbeds,
            r#"{"op":0,"t":"MESSAGE_CREATE","d":{"id":"1","content":"https://example.com","embeds":[{"title":"Example"}]}}"#,
        );
        assert!(d.changed);
        assert!(d.payload.at(&["d", "embeds"]).unwrap().as_list().is_empty());

        let res = w.response(
            &NoEmbeds,
            "GET",
            "/channels/9/messages",
            r#"[{"id":"1","embeds":[{"title":"x"}],"referenced_message":{"id":"2","embeds":[{"title":"y"}]}}]"#,
        );
        assert!(res.changed);
        let first = &res.body.as_list()[0];
        assert!(first.at(&["embeds"]).unwrap().as_list().is_empty());
        assert!(
            first
                .at(&["referenced_message", "embeds"])
                .unwrap()
                .as_list()
                .is_empty()
        );
    }
}
