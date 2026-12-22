// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Don't see other people's typing indicators (Vencord: TypingTweaks "no typing" / HideTyping).
//!
//! The gateway sends a `TYPING_START` event for every keystroke burst. Dropping it keeps the typing
//! row out of the chat, which saves a little rendering and cuts the noise in busy channels.

use super::{Cx, Dispatch, Info, Plugin};

pub struct HideTyping;

impl Plugin for HideTyping {
    fn info(&self) -> Info {
        Info {
            id: "hide_typing",
            name: "Hide Typing",
            vencord: "TypingTweaks",
            about: "Don't show other people's typing indicators.",
            tags: &["chat", "privacy"],
        }
    }
    fn uses_gateway(&self) -> bool {
        true
    }
    fn on_dispatch(&self, _cx: &mut Cx, d: &mut Dispatch) {
        if d.event() == Some("TYPING_START") {
            d.drop = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::World;

    #[test]
    fn drops_only_typing_start() {
        let mut w = World::new();
        w.cfg.plugins.hide_typing.enabled = true;
        let d = w.dispatch(
            &HideTyping,
            r#"{"op":0,"t":"TYPING_START","d":{"channel_id":"1","user_id":"2"}}"#,
        );
        assert!(d.drop);
        let d = w.dispatch(
            &HideTyping,
            r#"{"op":0,"t":"MESSAGE_CREATE","d":{"id":"1"}}"#,
        );
        assert!(!d.drop);
    }
}
