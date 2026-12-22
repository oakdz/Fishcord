// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Rewrite what you broadcast in your presence (Vencord: GameActivityToggle / CustomIdle, in part).
//!
//! Presence updates (gateway op 3) carry your status and every activity: games, Spotify, "Watching",
//! custom status. This plugin can force a status and hide individual activity kinds before the
//! update leaves the client. Live config changes re-send the last presence right away.

use super::{Cx, Info, Plugin};
use crate::config::PresenceTweaks as Settings;
use crate::val::Val;

pub struct PresenceTweaks;

const STATUSES: &[&str] = &["online", "idle", "dnd", "invisible"];

/// Apply presence tweaks to a gateway payload. Returns true if it changed.
pub fn tweak_presence(payload: &mut Val, o: &Settings) -> bool {
    if payload.get("op").and_then(Val::as_i64) != Some(3) {
        return false;
    }
    let Some(d) = payload.get_mut("d") else {
        return false;
    };
    let mut changed = false;

    if STATUSES.contains(&o.status.as_str()) && d.str_at(&["status"]) != Some(o.status.as_str()) {
        d.set("status", Val::Str(o.status.clone()));
        changed = true;
    }

    if let Some(activities) = d.get_mut("activities").and_then(Val::as_list_mut) {
        let before = activities.len();
        activities.retain(|a| {
            let kind = a.get("type").and_then(Val::as_i64);
            match kind {
                Some(2) if o.hide_spotify => false,
                Some(3) if o.hide_watching => false,
                Some(4) if o.hide_custom_status => false,
                _ => true,
            }
        });
        if activities.len() != before {
            changed = true;
        }
    }
    changed
}

impl Plugin for PresenceTweaks {
    fn info(&self) -> Info {
        Info {
            id: "presence_tweaks",
            name: "Presence Tweaks",
            vencord: "GameActivityToggle",
            about: "Force a status and hide Spotify, custom status or watching activities from your presence.",
            tags: &["presence", "privacy"],
        }
    }
    fn uses_gateway(&self) -> bool {
        true
    }
    fn on_send(&self, cx: &mut Cx, payload: &mut Val) -> bool {
        tweak_presence(payload, &cx.cfg.plugins.presence_tweaks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::{World, j};

    #[test]
    fn hides_activities_and_forces_status() {
        let o = Settings {
            enabled: true,
            status: "invisible".into(),
            hide_spotify: true,
            hide_custom_status: true,
            hide_watching: false,
        };
        let mut p = j(r#"{"op":3,"d":{"status":"online","activities":[
            {"type":0,"name":"CS2"},
            {"type":2,"name":"Spotify"},
            {"type":3,"name":"YouTube"},
            {"type":4,"name":"Custom Status","state":"hi"}
        ]}}"#);
        assert!(tweak_presence(&mut p, &o));
        assert_eq!(p.str_at(&["d", "status"]), Some("invisible"));
        let kinds: Vec<i64> = p
            .at(&["d", "activities"])
            .unwrap()
            .as_list()
            .iter()
            .filter_map(|a| a.at(&["type"]).and_then(Val::as_i64))
            .collect();
        assert_eq!(kinds, vec![0, 3]);
        assert!(!tweak_presence(&mut p, &o), "already tweaked");
        let mut hb = j(r#"{"op":1,"d":null}"#);
        assert!(!tweak_presence(&mut hb, &o));
    }

    #[test]
    fn empty_status_leaves_it_alone() {
        let mut w = World::new();
        w.cfg.plugins.presence_tweaks.enabled = true;
        let mut p = j(
            r#"{"op":3,"d":{"status":"dnd","activities":[{"type":2,"name":"Spotify"},{"type":0,"name":"Game"}]}}"#,
        );
        assert!(PresenceTweaks.on_send(&mut w.cx(), &mut p));
        assert_eq!(p.str_at(&["d", "status"]), Some("dnd"));
        assert_eq!(p.at(&["d", "activities"]).unwrap().as_list().len(), 1);
    }
}
