// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! Plugins that change the status and activities you broadcast. The client sends them when it
//! connects (IDENTIFY, op 2) and again on every change (op 3); both pass through here, so a hidden
//! game or forced status doesn't show for a moment after each connect.

use super::{Cx, Info, Plugin};
use crate::config::{CustomRpc as RpcSettings, PresenceTweaks as Settings};
use crate::val::Val;
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// The presence inside a payload the client sends, if there is one.
fn presence(payload: &mut Val) -> Option<&mut Val> {
    match payload.get("op").and_then(Val::as_i64)? {
        2 => payload.get_mut("d")?.get_mut("presence"),
        3 => payload.get_mut("d"),
        _ => None,
    }
    .filter(|p| matches!(p, Val::Map(_)))
}

fn kind(activity: &Val) -> Option<i64> {
    activity.get("type").and_then(Val::as_i64)
}

/// Remove activities. Returns true if there were any.
fn drop_activities(presence: &mut Val, unwanted: impl Fn(&Val) -> bool) -> bool {
    let Some(list) = presence.get_mut("activities").and_then(Val::as_list_mut) else {
        return false;
    };
    let before = list.len();
    list.retain(|a| !unwanted(a));
    list.len() != before
}

fn add_activity(presence: &mut Val, activity: Val) {
    match presence.get_mut("activities").and_then(Val::as_list_mut) {
        Some(list) => list.push(activity),
        None => presence.set("activities", Val::List(vec![activity])),
    }
}

fn set_status(presence: &mut Val, status: &str) -> bool {
    if presence.str_at(&["status"]) == Some(status) {
        return false;
    }
    presence.set("status", Val::Str(status.into()));
    true
}

/// Hide the game you're playing (Vencord: GameActivityToggle).
pub struct GameActivityToggle;

impl Plugin for GameActivityToggle {
    fn info(&self) -> Info {
        Info {
            id: "game_activity_toggle",
            name: "Hide Game Activity",
            vencord: "GameActivityToggle",
            about: "While on, your status doesn't show the game you're playing.",
            tags: &["status", "privacy"],
        }
    }
    fn on_send(&self, _cx: &mut Cx, payload: &mut Val) -> bool {
        presence(payload).is_some_and(|p| drop_activities(p, |a| kind(a) == Some(0)))
    }
}

/// Do Not Disturb while a game runs or in voice (Vencord: AutoDNDWhilePlaying; Equicord:
/// StatusWhileActive).
pub struct AutoDnd;

impl Plugin for AutoDnd {
    fn info(&self) -> Info {
        Info {
            id: "auto_dnd",
            name: "Auto Do Not Disturb",
            vencord: "AutoDNDWhilePlaying, StatusWhileActive",
            about: "Appear as Do Not Disturb while you're playing a game, or in voice.",
            tags: &["status", "utility"],
        }
    }
    fn on_send(&self, cx: &mut Cx, payload: &mut Val) -> bool {
        let talking = cx.cfg.plugins.auto_dnd.in_voice && cx.account.in_voice;
        presence(payload).is_some_and(|p| {
            let playing = p
                .get("activities")
                .is_some_and(|l| l.as_list().iter().any(|a| kind(a) == Some(0)));
            (playing || talking)
                && p.str_at(&["status"]) != Some("invisible")
                && set_status(p, "dnd")
        })
    }
}

/// Force a status and hide chosen activities (Vencord: CustomIdle in part, IgnoreActivities;
/// Equicord: SpotifyActivityToggle).
pub struct PresenceTweaks;

pub const STATUSES: &[(&str, &str)] = &[
    ("", "Don't force"),
    ("online", "Online"),
    ("idle", "Idle"),
    ("dnd", "Do Not Disturb"),
    ("invisible", "Invisible"),
];

fn tweak(presence: &mut Val, o: &Settings) -> bool {
    let forced = !o.status.is_empty()
        && STATUSES.iter().any(|(id, _)| *id == o.status)
        && set_status(presence, &o.status);
    let hidden = drop_activities(presence, |a| {
        let name = a.str_at(&["name"]).unwrap_or("");
        match kind(a) {
            Some(2) if o.hide_spotify => true,
            Some(3) if o.hide_watching => true,
            Some(4) if o.hide_custom_status => true,
            _ => o
                .hide_names
                .iter()
                .any(|n| !n.trim().is_empty() && n.trim().eq_ignore_ascii_case(name)),
        }
    });
    forced | hidden
}

impl Plugin for PresenceTweaks {
    fn info(&self) -> Info {
        Info {
            id: "presence_tweaks",
            name: "Presence Tweaks",
            vencord: "IgnoreActivities, SpotifyActivityToggle",
            about: "Force a status and hide Spotify, custom status or chosen games and apps.",
            tags: &["status", "privacy"],
        }
    }
    fn on_send(&self, cx: &mut Cx, payload: &mut Val) -> bool {
        presence(payload).is_some_and(|p| tweak(p, &cx.cfg.plugins.presence_tweaks))
    }
}

/// Custom statuses that take turns (Testcord: AnimatedStatus). The gateway asks for the status
/// again every half minute, so it changes without the client doing anything.
pub struct StatusRotator;

fn turn(texts: &[String], minutes: u64, now: u64) -> Option<&str> {
    let texts: Vec<&str> = texts
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .collect();
    let i = (now / (minutes.max(1) * 60)) as usize % texts.len().max(1);
    texts.get(i).copied()
}

impl Plugin for StatusRotator {
    fn info(&self) -> Info {
        Info {
            id: "status_rotator",
            name: "Status Rotator",
            vencord: "AnimatedStatus",
            about: "Show several custom statuses in turn.",
            tags: &["status", "fun"],
        }
    }
    fn on_send(&self, cx: &mut Cx, payload: &mut Val) -> bool {
        let o = &cx.cfg.plugins.status_rotator;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let (Some(text), Some(p)) = (turn(&o.texts, o.minutes, now), presence(payload)) else {
            return false;
        };
        drop_activities(p, |a| kind(a) == Some(4));
        let mut a = Val::map();
        a.set("name", Val::Str("Custom Status".into()));
        a.set("type", Val::Int(4));
        a.set("state", Val::Str(text.into()));
        add_activity(p, a);
        true
    }
}

/// An activity of your own (Vencord: CustomRPC).
pub struct CustomRpc;

pub const KINDS: &[(&str, &str)] = &[
    ("playing", "Playing"),
    ("listening", "Listening to"),
    ("watching", "Watching"),
    ("competing", "Competing in"),
];

static STARTED: LazyLock<i64> = LazyLock::new(|| {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
});

fn activity(o: &RpcSettings) -> Option<Val> {
    let name = o.name.trim();
    if name.is_empty() {
        return None;
    }
    let number = match o.kind.as_str() {
        "listening" => 2,
        "watching" => 3,
        "competing" => 5,
        _ => 0,
    };
    let mut a = Val::map();
    a.set("name", Val::Str(name.into()));
    a.set("type", Val::Int(number));
    for (key, text) in [("details", &o.details), ("state", &o.state)] {
        // Discord ignores activities whose lines are shorter than two characters.
        if text.trim().chars().count() >= 2 {
            a.set(key, Val::Str(text.trim().into()));
        }
    }
    if o.elapsed {
        let mut t = Val::map();
        t.set("start", Val::Int(*STARTED));
        a.set("timestamps", t);
    }
    Some(a)
}

impl Plugin for CustomRpc {
    fn info(&self) -> Info {
        Info {
            id: "custom_rpc",
            name: "Custom Activity",
            vencord: "CustomRPC",
            about: "Show an activity of your own on your profile.",
            tags: &["status", "fun"],
        }
    }
    fn on_send(&self, cx: &mut Cx, payload: &mut Val) -> bool {
        let Some(a) = activity(&cx.cfg.plugins.custom_rpc) else {
            return false;
        };
        let Some(p) = presence(payload) else {
            return false;
        };
        add_activity(p, a);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::{World, j};

    const UPDATE: &str = r#"{"op":3,"d":{"status":"online","activities":[
        {"type":0,"name":"CS2"},{"type":2,"name":"Spotify"},
        {"type":3,"name":"YouTube"},{"type":4,"name":"Custom Status"}]}}"#;

    fn kinds(presence: &Val) -> Vec<i64> {
        presence
            .get("activities")
            .unwrap()
            .as_list()
            .iter()
            .filter_map(kind)
            .collect()
    }

    #[test]
    fn hides_games_in_updates_and_at_connect() {
        let mut w = World::new();
        let mut p = j(UPDATE);
        assert!(GameActivityToggle.on_send(&mut w.cx(), &mut p));
        assert_eq!(kinds(p.get("d").unwrap()), [2, 3, 4]);
        assert!(!GameActivityToggle.on_send(&mut w.cx(), &mut p));

        let mut identify = j(
            r#"{"op":2,"d":{"token":"t","presence":{"status":"online","activities":[{"type":0,"name":"CS2"}]}}}"#,
        );
        assert!(GameActivityToggle.on_send(&mut w.cx(), &mut identify));
        assert!(kinds(identify.at(&["d", "presence"]).unwrap()).is_empty());
        for other in [r#"{"op":1,"d":5}"#, r#"{"op":2,"d":{"token":"t"}}"#] {
            assert!(!GameActivityToggle.on_send(&mut w.cx(), &mut j(other)));
        }
    }

    #[test]
    fn tweaks_status_and_named_activities() {
        let mut w = World::new();
        let o = &mut w.cfg.plugins.presence_tweaks;
        o.status = "invisible".into();
        o.hide_names = vec!["youtube".into(), "".into()];
        let mut p = j(UPDATE);
        assert!(PresenceTweaks.on_send(&mut w.cx(), &mut p));
        assert_eq!(p.str_at(&["d", "status"]), Some("invisible"));
        assert_eq!(kinds(p.get("d").unwrap()), [0, 4]);
        assert!(!PresenceTweaks.on_send(&mut w.cx(), &mut p));

        w.cfg.plugins.presence_tweaks.status = "bogus".into();
        let mut p = j(r#"{"op":3,"d":{"status":"idle","activities":[]}}"#);
        assert!(!PresenceTweaks.on_send(&mut w.cx(), &mut p));
    }

    #[test]
    fn dnd_only_while_playing() {
        let mut w = World::new();
        let mut p = j(UPDATE);
        assert!(AutoDnd.on_send(&mut w.cx(), &mut p));
        assert_eq!(p.str_at(&["d", "status"]), Some("dnd"));
        let mut idle = j(r#"{"op":3,"d":{"status":"online","activities":[{"type":2}]}}"#);
        assert!(!AutoDnd.on_send(&mut w.cx(), &mut idle));
        w.account.in_voice = true;
        assert!(!AutoDnd.on_send(&mut w.cx(), &mut idle));
        w.cfg.plugins.auto_dnd.in_voice = true;
        assert!(AutoDnd.on_send(&mut w.cx(), &mut idle));
    }

    #[test]
    fn adds_an_activity_once_it_has_a_name() {
        let mut w = World::new();
        let mut p = j(UPDATE);
        assert!(!CustomRpc.on_send(&mut w.cx(), &mut p));
        let o = &mut w.cfg.plugins.custom_rpc;
        o.name = "with fish".into();
        o.kind = "competing".into();
        o.state = "x".into();
        o.elapsed = true;
        assert!(CustomRpc.on_send(&mut w.cx(), &mut p));
        let a = p
            .at(&["d", "activities"])
            .unwrap()
            .as_list()
            .last()
            .unwrap();
        assert_eq!(kind(a), Some(5));
        assert!(a.get("state").is_none());
        assert!(a.at(&["timestamps", "start"]).is_some());
    }

    #[test]
    fn statuses_take_turns() {
        let texts: Vec<String> = ["one", " ", "two"].map(String::from).into();
        assert_eq!(turn(&texts, 5, 0), Some("one"));
        assert_eq!(turn(&texts, 5, 299), Some("one"));
        assert_eq!(turn(&texts, 5, 300), Some("two"));
        assert_eq!(turn(&texts, 0, 120), Some("one"));
        assert_eq!(turn(&[], 5, 0), None);

        let mut w = World::new();
        w.cfg.plugins.status_rotator.texts = vec!["blub".into()];
        let mut p = j(UPDATE);
        assert!(StatusRotator.on_send(&mut w.cx(), &mut p));
        let list = p.at(&["d", "activities"]).unwrap().as_list();
        assert_eq!(list.len(), 4, "replaces your own custom status");
        assert_eq!(list[3].str_at(&["state"]), Some("blub"));
    }
}
