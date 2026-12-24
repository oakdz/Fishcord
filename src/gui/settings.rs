// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! A plugin's options, drawn from its config section. New options show up without touching this
//! file; `describe` only adds friendlier wording and `badges` a friendlier control.

use super::theme;
use crate::config::Config;
use eframe::egui::{self, Ui};
use serde_json::{Map, Value};

fn describe(plugin: &str, key: &str) -> Option<(&'static str, &'static str)> {
    Some(match (plugin, key) {
        (_, "ignore_self") => ("Skip my own messages", ""),
        (_, "ignore_bots") => ("Skip bots", ""),
        ("message_logger", "show_edits") => ("Show earlier versions under edited messages", ""),
        ("message_logger", "show_deleted") => (
            "Keep deleted messages visible in the channel",
            "When off, they are only saved to the log.",
        ),
        ("message_logger", "cache_size") => (
            "Messages to remember",
            "A deleted message can only be shown if it was remembered first.",
        ),
        ("message_logger", "write_log") => ("Save to the message log", ""),
        ("fake_nitro", "unlock_pickers") => ("Offer every emoji in the picker", ""),
        ("fake_nitro", "emoji_size") => ("Emoji size in pixels", ""),
        ("fake_nitro", "hyperlinks") => ("Send the emoji name as the link text", ""),
        ("relationship_notifier", "friends") => ("When someone unfriends me", ""),
        ("relationship_notifier", "friend_requests") => {
            ("When a friend request is cancelled or declined", "")
        }
        ("relationship_notifier", "servers") => ("When I'm removed from a server", ""),
        ("relationship_notifier", "groups") => ("When I'm removed from a group", ""),
        ("original_images", "rewrite_gateway") => ("Live messages", ""),
        ("original_images", "rewrite_rest") => ("History, pins and search", ""),
        ("clear_urls", "clean_outgoing") => ("Links I send", ""),
        ("clear_urls", "clean_incoming") => ("Links I receive", ""),
        ("clear_urls", "extra_params") => (
            "Extra parameters to strip",
            "One per line, for example mc_eid.",
        ),
        ("no_quests", "hide_api") => ("Empty the quest list", ""),
        ("no_quests", "drop_events") => ("Ignore live quest updates", ""),
        ("presence_tweaks", "status") => ("Force a status", ""),
        ("presence_tweaks", "hide_spotify") => ("Hide \"Listening to Spotify\"", ""),
        ("presence_tweaks", "hide_custom_status") => ("Hide my custom status", ""),
        ("presence_tweaks", "hide_watching") => ("Hide \"Watching\" activities", ""),
        ("keyword_notify", "keywords") => ("Words or phrases to watch for", "One per line."),
        ("keyword_notify", "use_regex") => ("Treat them as regular expressions", ""),
        ("keyword_notify", "case_sensitive") => ("Match upper and lower case exactly", ""),
        ("keyword_notify", "cooldown_secs") => {
            ("Seconds between notifications for the same word", "")
        }
        ("silent_mentions", "block_everyone") => ("Don't ping @everyone or @here", ""),
        ("silent_mentions", "block_roles") => ("Don't ping roles", ""),
        ("silent_mentions", "block_users") => ("Don't ping people I mention", ""),
        ("silent_mentions", "block_reply_ping") => ("Don't ping the person I reply to", ""),
        ("fake_badges", "flags") => ("Badges to show", "Only you see these."),
        ("fake_badges", "keep_real") => ("Keep the badges I really have", ""),
        _ => return None,
    })
}

fn humanise(key: &str) -> String {
    let mut text = key.replace('_', " ");
    if let Some(first) = text.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    text
}

fn range(key: &str) -> std::ops::RangeInclusive<i64> {
    match key {
        "cache_size" => 100..=100_000,
        "emoji_size" => 16..=256,
        "cooldown_secs" => 0..=3600,
        _ => 0..=i64::MAX,
    }
}

const BADGES: &[(i64, &str)] = &[
    (64, "HypeSquad Bravery"),
    (128, "HypeSquad Brilliance"),
    (256, "HypeSquad Balance"),
    (4, "HypeSquad Events"),
    (512, "Early Supporter"),
    (8, "Bug Hunter"),
    (16_384, "Bug Hunter Gold"),
    (131_072, "Verified Developer"),
    (4_194_304, "Active Developer"),
];

fn badges(ui: &mut Ui, flags: &mut i64) -> bool {
    let before = *flags;
    egui::Grid::new("badges").num_columns(3).show(ui, |ui| {
        for (i, (bit, name)) in BADGES.iter().enumerate() {
            let mut on = *flags & bit != 0;
            if ui.checkbox(&mut on, *name).changed() {
                *flags ^= bit;
            }
            if i % 3 == 2 {
                ui.end_row();
            }
        }
    });
    *flags != before
}

fn section(cfg: &Config, plugin: &str) -> Option<Map<String, Value>> {
    match serde_json::to_value(&cfg.plugins).ok()?.get_mut(plugin)? {
        Value::Object(m) => {
            // Not `remove`: that would move the last option to the front.
            m.shift_remove("enabled");
            Some(std::mem::take(m))
        }
        _ => None,
    }
}

pub fn has_options(cfg: &Config, plugin: &str) -> bool {
    section(cfg, plugin).is_some_and(|m| !m.is_empty())
}

fn store(cfg: &mut Config, plugin: &str, key: &str, value: &Value) -> bool {
    let Ok(mut all) = serde_json::to_value(&cfg.plugins) else {
        return false;
    };
    all[plugin][key] = value.clone();
    match serde_json::from_value(all) {
        Ok(plugins) => {
            cfg.plugins = plugins;
            true
        }
        Err(e) => {
            tracing::warn!("{plugin}.{key}: {e}");
            false
        }
    }
}

/// Draw the options of `plugin`. Returns true if one changed.
pub fn show(ui: &mut Ui, cfg: &mut Config, plugin: &str) -> bool {
    let Some(options) = section(cfg, plugin) else {
        return false;
    };
    let mut changed = false;
    for (key, mut value) in options {
        let (label, hint) = describe(plugin, &key)
            .map(|(l, h)| (l.to_string(), h))
            .unwrap_or_else(|| (humanise(&key), ""));
        if edit(ui, plugin, &key, &label, &mut value) {
            changed |= store(cfg, plugin, &key, &value);
        }
        if !hint.is_empty() {
            ui.add(egui::Label::new(theme::small(hint)).wrap());
        }
    }
    changed
}

fn edit(ui: &mut Ui, plugin: &str, key: &str, label: &str, value: &mut Value) -> bool {
    match value {
        Value::Bool(on) => ui.checkbox(on, label).changed(),
        Value::Number(n) => {
            let mut v = n.as_i64().unwrap_or(0);
            let changed = if key == "flags" {
                ui.label(label);
                badges(ui, &mut v)
            } else {
                ui.horizontal(|ui| {
                    let r = ui.add(egui::DragValue::new(&mut v).range(range(key)));
                    let text = ui.label(label);
                    r.labelled_by(text.id).changed()
                })
                .inner
            };
            *value = v.into();
            changed
        }
        Value::String(s) if key == "status" => {
            let names = [
                ("", "Don't force"),
                ("online", "Online"),
                ("idle", "Idle"),
                ("dnd", "Do Not Disturb"),
                ("invisible", "Invisible"),
            ];
            let shown = names
                .iter()
                .find(|(id, _)| id == s)
                .map_or("Other", |n| n.1);
            let mut changed = false;
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt((plugin, key))
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        for (id, name) in names {
                            changed |= ui.selectable_value(s, id.to_string(), name).changed();
                        }
                    });
                ui.label(label);
            });
            changed
        }
        Value::String(s) => {
            ui.label(label);
            ui.text_edit_singleline(s).changed()
        }
        Value::Array(items) => {
            ui.label(label);
            // Keep what is being typed (a new empty line, say) until the box loses focus.
            let id = ui.scope_id().with((plugin, key));
            let saved = items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n");
            let draft: Option<String> = ui.data(|d| d.get_temp(id));
            let mut text = draft.unwrap_or(saved);
            let r = ui.add(
                egui::TextEdit::multiline(&mut text)
                    .id(id.with("edit"))
                    .desired_rows(3)
                    .desired_width(360.0),
            );
            if r.has_focus() {
                ui.data_mut(|d| d.insert_temp(id, text.clone()));
            } else {
                ui.data_mut(|d| d.remove::<String>(id));
            }
            if r.changed() {
                *items = lines(&text);
            }
            r.changed()
        }
        _ => false,
    }
}

fn lines(text: &str) -> Vec<Value> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(Value::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_option_has_a_written_label_and_can_be_stored() {
        let mut cfg = Config::default();
        for p in crate::plugins::all() {
            let id = p.info().id;
            for (key, value) in section(&cfg, id).unwrap() {
                assert!(describe(id, &key).is_some(), "{id}.{key} has no label");
                assert!(store(&mut cfg, id, &key, &value), "{id}.{key}");
            }
        }
        assert!(!has_options(&cfg, "no_track"));
        assert!(has_options(&cfg, "keyword_notify"));
    }

    #[test]
    fn stores_only_valid_values() {
        let mut cfg = Config::default();
        assert!(store(
            &mut cfg,
            "keyword_notify",
            "keywords",
            &Value::from(lines("rust\n\n  phoenix "))
        ));
        assert_eq!(cfg.plugins.keyword_notify.keywords, ["rust", "phoenix"]);
        assert!(!store(
            &mut cfg,
            "message_logger",
            "cache_size",
            &Value::from("many")
        ));
        assert_eq!(cfg.plugins.message_logger.cache_size, 5000);
    }
}
