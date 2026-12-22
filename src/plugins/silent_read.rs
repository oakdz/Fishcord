// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Read channels without sending read receipts (Vencord: SilentRead / DM read receipts).
//!
//! The client still marks channels read locally, but the acknowledgement never reaches Discord, so
//! other people never see "Seen" and your read state only catches up the next time Discord syncs it.

use super::{Cx, Info, Plugin, Reply, Request};

pub struct SilentRead;

/// Read-acknowledgement endpoints that tell Discord (and other users) you've seen messages.
pub fn is_read_ack(method: &str, route: &str) -> bool {
    if method != "POST" {
        return false;
    }
    let seg: Vec<&str> = route.trim_matches('/').split('/').collect();
    matches!(
        seg.as_slice(),
        ["channels", _, "messages", _, "ack"]
            | ["channels", _, "messages", "ack"]
            | ["read-states", "ack-bulk"]
            | ["channels", _, "read-states", "ack-bulk"]
    )
}

impl Plugin for SilentRead {
    fn info(&self) -> Info {
        Info {
            id: "silent_read",
            name: "Silent Read",
            vencord: "SilentRead",
            about: "Don't send read receipts when you open a channel or DM.",
            tags: &["privacy", "chat"],
        }
    }
    fn on_request(&self, _cx: &mut Cx, req: &mut Request) -> Option<Reply> {
        is_read_ack(&req.method, &req.route).then(Reply::no_content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::World;

    #[test]
    fn blocks_read_acks_only() {
        assert!(is_read_ack("POST", "/channels/9/messages/50/ack"));
        assert!(is_read_ack("POST", "/read-states/ack-bulk"));
        assert!(!is_read_ack("POST", "/channels/9/messages"));
        assert!(!is_read_ack("GET", "/channels/9/messages/50/ack"));
        let mut w = World::new();
        let mut req = Request {
            method: "POST".into(),
            route: "/channels/9/messages/50/ack".into(),
            body: None,
            body_changed: false,
        };
        let reply = SilentRead.on_request(&mut w.cx(), &mut req).unwrap();
        assert_eq!(reply.status, 204);
    }
}
