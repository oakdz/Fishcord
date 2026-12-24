// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Strip link embeds from incoming messages (Vencord: NoEmbed / ShowMessageEmbeds inverse).
//!
//! Embeds often load remote images and trackers before you click anything. Clearing the `embeds`
//! array in gateway events and message history leaves the message text, attachments and reply
//! reference intact. Nothing is sent back to Discord.

use super::{Cx, Info, Plugin};
use crate::val::Val;

pub struct NoEmbeds;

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
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, _cx: &mut Cx, msg: &mut Val) -> bool {
        msg.clear_list("embeds")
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
