// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Bring over your Vencord / Testcord / Equicord / Vesktop plugin choices.

use crate::config::Config;
use anyhow::{Context, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub fn find() -> Option<PathBuf> {
    let base = dirs::config_dir()?;
    [
        "Fishcord",
        "Testcord",
        "TestCord",
        "Testcord-dev",
        "Equicord",
        "Vencord",
        "vesktop",
        "equibop",
    ]
    .iter()
    .flat_map(|d| {
        [
            base.join(d).join("settings").join("settings.json"),
            base.join(d).join("settings.json"),
        ]
    })
    .find(|p| p.is_file())
}

/// Fishcord plugins that do the same job as one there, so having it on there means wanting it here.
/// Upstream plugins that only add a button (SilentMessageToggle, GameActivityToggle) are left out:
/// being installed doesn't mean being in use.
const SAME: &[(&str, &[&str])] = &[
    ("no_track", &["NoTrack"]),
    ("silent_typing", &["SilentTyping"]),
    ("silent_read", &["SilentRead"]),
    ("anonymise_files", &["AnonymiseFileNames"]),
    ("strip_invisible", &["ZeroWidthSanitizer"]),
    ("clear_urls", &["ClearURLs"]),
    ("text_replace", &["TextReplace"]),
    ("polish_wording", &["PolishWording"]),
    ("unindent", &["Unindent"]),
    ("embeddable_links", &["EmbeddedURLs"]),
    ("normalize_links", &["NormalizeMessageLinks"]),
    ("fake_nitro", &["FakeNitro"]),
    (
        "message_logger",
        &[
            "MessageLogger",
            "MessageLoggerEnhanced",
            "MessageLoggerTestcord",
        ],
    ),
    ("no_blocked_messages", &["NoBlockedMessages"]),
    ("show_spam", &["ILoveSpam", "iLoveSpam"]),
    ("hide_edited", &["NoEditedTimestamp"]),
    ("rickroll_warning", &["AntiRickroll"]),
    ("original_images", &["FixImagesQuality"]),
    ("ghost_ping", &["GhostPingAlert"]),
    ("relationship_notifier", &["RelationshipNotifier"]),
    ("auto_dnd", &["AutoDNDWhilePlaying"]),
    ("send_timestamps", &["SendTimestamps"]),
    ("tone_indicators", &["ToneIndicators"]),
    ("forward_info", &["BetterForwardMeta"]),
    ("declutter", &["NoProfileThemes"]),
    ("clean_channel_names", &["CleanChannelName"]),
];

/// Switch on what is on in a Vencord-family settings.json and copy the options that match. Nothing
/// is switched off. Returns what changed, for printing.
pub fn import(path: &Path, cfg: &mut Config) -> Result<Vec<String>> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path)?)
        .with_context(|| format!("parsing {}", path.display()))?;
    let theirs = v.get("plugins").context("no plugins in that file")?;
    let on = |name: &str| theirs[name]["enabled"].as_bool() == Some(true);
    let mut changes = Vec::new();
    for (id, names) in SAME {
        if names.iter().any(|n| on(n)) && cfg.plugin_enabled(id) == Some(false) {
            cfg.set_plugin(id, true)?;
            changes.push(format!("{id}: on"));
        }
    }

    // Options, only from plugins in use there: the others hold defaults nobody chose.
    let flag = |plugin: &str, key: &str, slot: &mut bool| {
        if on(plugin)
            && let Some(b) = theirs[plugin][key].as_bool()
        {
            *slot = b;
        }
    };
    let p = &mut cfg.plugins;
    let ml = &mut p.message_logger;
    flag("MessageLogger", "ignoreSelf", &mut ml.ignore_self);
    flag("MessageLogger", "ignoreBots", &mut ml.ignore_bots);
    flag("FakeNitro", "useHyperLinks", &mut p.fake_nitro.hyperlinks);
    if on("FakeNitro")
        && let Some(n) = theirs["FakeNitro"]["emojiSize"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
    {
        p.fake_nitro.emoji_size = n;
    }
    let rn = &mut p.relationship_notifier;
    flag("RelationshipNotifier", "friends", &mut rn.friends);
    flag(
        "RelationshipNotifier",
        "friendRequestCancels",
        &mut rn.friend_requests,
    );
    flag("RelationshipNotifier", "servers", &mut rn.servers);
    flag("RelationshipNotifier", "groups", &mut rn.groups);

    // TextReplace keeps plain and regex rules in two lists; ours is one or the other.
    let rules: Vec<String> = theirs["TextReplace"]["stringRules"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let find = r["find"].as_str().filter(|f| !f.trim().is_empty())?;
            Some(format!("{find} => {}", r["replace"].as_str()?))
        })
        .collect();
    if on("TextReplace") && !rules.is_empty() && p.text_replace.rules.is_empty() {
        changes.push(format!("text_replace: {} rules", rules.len()));
        let t = &mut p.text_replace;
        (t.rules, t.whole_words, t.case_sensitive, t.use_regex) = (rules, false, true, false);
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_matching_plugins() {
        let p = std::env::temp_dir().join(format!("fishcord-vencord-{}.json", std::process::id()));
        std::fs::write(&p, r#"{"plugins":{"NoTrack":{"enabled":true},"MessageLogger":{"enabled":true,"ignoreSelf":false},
            "FakeNitro":{"enabled":true,"emojiSize":64},"FixImagesQuality":{"enabled":true},
            "RelationshipNotifier":{"enabled":false,"friends":false},"SilentTyping":{"enabled":false},
            "TextReplace":{"enabled":true,"stringRules":[{"find":"brb","replace":"be right back"},{"find":"","replace":"x"}]},
            "ClearURLs":{"enabled":true},"ShikiCodeblocks":{"enabled":true}}}"#).unwrap();
        let mut c = Config::default();
        c.set_plugin("silent_typing", true).unwrap();
        let changes = import(&p, &mut c).unwrap();
        assert!(c.plugins.message_logger.enabled && !c.plugins.message_logger.ignore_self);
        assert_eq!(c.plugins.fake_nitro.emoji_size, 64);
        assert!(c.plugins.original_images.enabled && c.plugins.clear_urls.enabled);
        assert_eq!(c.plugins.text_replace.rules, ["brb => be right back"]);
        assert!(changes.contains(&"message_logger: on".to_string()));
        assert!(!changes.contains(&"no_track: on".to_string()), "already on");
        // What is off there changes nothing here, options included.
        assert!(c.plugins.silent_typing.enabled);
        assert!(c.plugins.relationship_notifier.friends);
        assert!(
            import(&p, &mut c).unwrap().is_empty(),
            "nothing new the second time"
        );
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn every_target_exists() {
        for (id, _) in SAME {
            assert!(Config::default().plugin_enabled(id).is_some(), "{id}");
        }
    }
}
