// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! A plugin's options, drawn from its config section. New options show up without touching this
//! file: their wording comes from `config.rs`, fixed lists of values from `plugins::choices`.

use super::theme;
use crate::config::{Config, Plugins};
use crate::plugins::choices;
use eframe::egui::{self, Ui};
use serde_json::{Map, Value};

fn range(key: &str) -> std::ops::RangeInclusive<i64> {
    match key {
        "cache_size" => 100..=100_000,
        "emoji_size" => 16..=256,
        "cooldown_secs" => 0..=3600,
        "minutes" => 1..=1440,
        "max_uses" => 0..=100,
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
        let (label, hint) = Plugins::describe(plugin, &key).unwrap_or_default();
        if edit(ui, plugin, &key, label, &mut value) {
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
        Value::String(s) => match choices(plugin, key) {
            Some(list) => {
                let shown = list.iter().find(|(id, _)| id == s).map_or("Other", |c| c.1);
                let mut changed = false;
                ui.horizontal(|ui| {
                    let combo = egui::ComboBox::from_id_salt((plugin, key))
                        .selected_text(shown)
                        .height(400.0)
                        .show_ui(ui, |ui| {
                            for (id, name) in list {
                                changed |= ui.selectable_value(s, id.to_string(), *name).changed();
                            }
                        });
                    let text = ui.label(label);
                    combo.response.labelled_by(text.id);
                });
                changed
            }
            None => {
                let text = ui.label(label);
                ui.add(egui::TextEdit::singleline(s).desired_width(360.0))
                    .labelled_by(text.id)
                    .changed()
            }
        },
        Value::Array(items) => {
            let title = ui.label(label);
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
            let r = r.labelled_by(title.id);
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
                let (label, _) = Plugins::describe(id, &key).unwrap();
                assert!(!label.is_empty(), "{id}.{key} has no label");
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
