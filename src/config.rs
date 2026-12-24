// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! `config.toml`: listen address, which hosts to intercept and the plugin switches. Reloaded live.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Where the local proxy listens. Keep it on 127.0.0.1.
    pub listen: String,
    /// Hosts whose HTTPS traffic Fishcord opens up (`*.` and `-*` wildcards allowed). Everything else
    /// is tunnelled through untouched, e.g. the CDN, media and voice.
    pub intercept: Vec<String>,
    /// The Discord program (or macOS `.app`) to start. Empty finds it automatically.
    pub client: String,
    pub plugins: Plugins,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            listen: "127.0.0.1:18463".into(),
            intercept: vec![
                "discord.com".into(),
                "canary.discord.com".into(),
                "ptb.discord.com".into(),
                "discordapp.com".into(),
                "gateway.discord.gg".into(),
                "gateway-*.discord.gg".into(),
            ],
            client: String::new(),
            plugins: Plugins::default(),
        }
    }
}

/// Declares every plugin's section of `config.toml` in one place: the struct, its defaults, the
/// on/off lookup and the wording the window shows. Every plugin has an `enabled` switch; the value
/// after `=` is its default.
macro_rules! plugin_settings {
    ($($id:ident: $Type:ident = $on:literal {
        $($key:ident: $ty:ty = $default:expr, $label:literal $(, $hint:literal)?;)*
    })*) => {
        $(
            #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
            #[serde(default)]
            pub struct $Type {
                pub enabled: bool,
                $(#[doc = $label] pub $key: $ty,)*
            }
            impl Default for $Type {
                fn default() -> Self {
                    $Type { enabled: $on, $($key: $default,)* }
                }
            }
        )*

        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct Plugins {
            $(pub $id: $Type,)*
        }

        impl Plugins {
            /// Whether the plugin is on; None if there is no such plugin.
            pub fn enabled(&self, id: &str) -> Option<bool> {
                match id {
                    $(stringify!($id) => Some(self.$id.enabled),)*
                    _ => None,
                }
            }

            fn switch(&mut self, id: &str) -> Option<&mut bool> {
                match id {
                    $(stringify!($id) => Some(&mut self.$id.enabled),)*
                    _ => None,
                }
            }

            /// The label and hint of an option.
            pub fn describe(id: &str, key: &str) -> Option<(&'static str, &'static str)> {
                match (id, key) {
                    $($((stringify!($id), stringify!($key)) =>
                        Some(($label, concat!("" $(, $hint)?))),)*)*
                    _ => None,
                }
            }
        }
    };
}

plugin_settings! {
    // Privacy
    no_track: NoTrack = true {}
    silent_typing: SilentTyping = false {}
    silent_read: SilentRead = false {}
    anonymise_files: AnonymiseFiles = false {
        mode: String = "random".into(), "New name";
        fixed_name: String = "file".into(), "Name to use when fixed";
    }
    strip_invisible: StripInvisible = false {}
    clear_urls: ClearUrls = false {
        clean_outgoing: bool = true, "Links I send";
        clean_incoming: bool = true, "Links I receive";
        extra_params: Vec<String> = Vec::new(), "Extra parameters to strip", "One per line, for example mc_eid.";
    }

    encrypted_chat: EncryptedChat = false {
        chats: Vec<String> = Vec::new(), "Encrypted chats", "One per line: the channel or DM ID, a space, and a passphrase. Everyone in the chat needs the same line.";
    }
    send_guard: SendGuard = false {
        words: Vec<String> = Vec::new(), "Never send messages containing", "One word or phrase per line, such as your address.";
        use_regex: bool = false, "Treat them as regular expressions";
    }
    silent_calls: SilentCalls = false {}

    // Messages I send
    text_replace: TextReplace = false {
        rules: Vec<String> = Vec::new(), "Replacements", "One per line: brb => be right back";
        whole_words: bool = true, "Only replace whole words";
        case_sensitive: bool = false, "Match upper and lower case exactly";
        use_regex: bool = false, "Treat the left side as a regular expression", "Use $1, $2 for groups.";
    }
    polish_wording: PolishWording = false {
        capitalize: bool = true, "Start sentences with a capital";
        apostrophes: bool = true, "Add missing apostrophes (dont, im)";
        period: bool = false, "End with a full stop";
    }
    unindent: Unindent = false {}
    text_style: TextStyle = false {
        style: String = "smallcaps".into(), "Style";
    }
    embeddable_links: EmbeddableLinks = false {
        twitter: String = "fxtwitter.com".into(), "Host for X and Twitter links";
        tiktok: String = "tnktok.com".into(), "Host for TikTok links";
        instagram: String = "kkinstagram.com".into(), "Host for Instagram links";
        reddit: String = String::new(), "Host for Reddit links";
        bluesky: String = String::new(), "Host for Bluesky links", "Leave a host empty to keep those links. These sites are run by other people and see what is opened through them.";
    }
    normalize_links: NormalizeLinks = false {}
    send_timestamps: SendTimestamps = false {}
    invite_defaults: InviteDefaults = false {
        expires: String = "never".into(), "New invites expire after";
        max_uses: u64 = 0, "Uses before an invite stops working (0 for no limit)";
        temporary: bool = false, "Temporary membership";
    }
    signature: Signature = false {
        text: String = String::new(), "Text to add";
        small: bool = true, "Use small grey text";
    }
    silent_messages: SilentMessages = false {
        dms: bool = true, "In direct messages";
        servers: bool = true, "In servers";
    }
    silent_mentions: SilentMentions = false {
        block_everyone: bool = true, "Don't ping @everyone or @here";
        block_roles: bool = true, "Don't ping roles";
        block_users: bool = true, "Don't ping people I mention";
        block_reply_ping: bool = true, "Don't ping the person I reply to";
    }
    fake_nitro: FakeNitro = false {
        unlock_pickers: bool = true, "Offer every emoji in the picker";
        emoji_size: u32 = 48, "Emoji size in pixels";
        hyperlinks: bool = true, "Send the emoji name as the link text";
    }

    // Messages I receive
    message_logger: MessageLogger = false {
        show_deleted: bool = true, "Keep deleted messages visible in the channel", "When off, they are only saved to the log.";
        show_edits: bool = true, "Show earlier versions under edited messages";
        ignore_self: bool = true, "Skip my own messages";
        ignore_bots: bool = false, "Skip bots";
        write_log: bool = true, "Save to the message log";
        cache_size: usize = 5000, "Messages to remember", "A deleted message can only be shown if it was remembered first.";
    }
    block_keywords: BlockKeywords = false {
        keywords: Vec<String> = Vec::new(), "Hide messages containing", "One word or phrase per line.";
        use_regex: bool = false, "Treat them as regular expressions";
        case_sensitive: bool = false, "Match upper and lower case exactly";
        ignore_friends: bool = true, "Never hide messages from friends";
    }
    hide_users: HideUsers = false {
        users: Vec<String> = Vec::new(), "User IDs to hide", "One per line. They aren't blocked and can't tell.";
    }
    no_blocked_messages: NoBlockedMessages = false {}
    show_spam: ShowSpam = false {}
    content_warning: ContentWarning = false {
        words: Vec<String> = Vec::new(), "Put messages containing these behind a spoiler", "One word or phrase per line.";
    }
    reveal_spoilers: RevealSpoilers = false {}
    sticker_blocker: StickerBlocker = false {
        stickers: Vec<String> = Vec::new(), "Sticker IDs to hide", "One per line. Leave empty to hide all stickers.";
    }
    hide_edited: HideEdited = false {}
    rickroll_warning: RickrollWarning = false {}
    tone_indicators: ToneIndicators = false {}
    decode_base64: DecodeBase64 = false {}
    forward_info: ForwardInfo = false {}
    no_embeds: NoEmbeds = false {}
    original_images: OriginalImages = false {
        rewrite_gateway: bool = true, "Live messages";
        rewrite_rest: bool = true, "History, pins and search";
    }
    hide_typing: HideTyping = false {}

    // Notifications
    keyword_notify: KeywordNotify = false {
        keywords: Vec<String> = Vec::new(), "Words or phrases to watch for", "One per line.";
        users: Vec<String> = Vec::new(), "Also notify for every message from these user IDs", "One per line.";
        use_regex: bool = false, "Treat them as regular expressions";
        case_sensitive: bool = false, "Match upper and lower case exactly";
        ignore_self: bool = true, "Skip my own messages";
        ignore_bots: bool = true, "Skip bots";
        cooldown_secs: u64 = 30, "Seconds between notifications for the same word";
    }
    ghost_ping: GhostPing = false {
        everyone: bool = false, "Include @everyone and @here";
    }
    relationship_notifier: RelationshipNotifier = false {
        friends: bool = true, "When someone unfriends me";
        friend_requests: bool = true, "When a friend request is cancelled or declined";
        servers: bool = true, "When I'm removed from a server";
        groups: bool = true, "When I'm removed from a group";
    }
    anti_ping: AntiPing = false {
        everyone: bool = true, "Ignore @everyone and @here";
        roles: bool = true, "Ignore role mentions";
        replies: bool = false, "Ignore pings from replies";
        users: Vec<String> = Vec::new(), "Ignore every mention from these user IDs", "One per line.";
    }
    ignore_calls: IgnoreCalls = false {
        all: bool = false, "Ignore every call";
        channels: Vec<String> = Vec::new(), "Ignore calls in these DM or group IDs", "One per line.";
    }

    // My status and profile
    game_activity_toggle: GameActivityToggle = false {}
    auto_dnd: AutoDnd = false {
        in_voice: bool = false, "Also while I'm in a voice channel";
    }
    status_rotator: StatusRotator = false {
        texts: Vec<String> = Vec::new(), "Custom status texts", "One per line, shown in turn.";
        minutes: u64 = 5, "Minutes between changes";
    }
    presence_tweaks: PresenceTweaks = false {
        status: String = String::new(), "Force a status";
        hide_spotify: bool = true, "Hide \"Listening to Spotify\"";
        hide_custom_status: bool = false, "Hide my custom status";
        hide_watching: bool = false, "Hide \"Watching\" activities";
        hide_names: Vec<String> = Vec::new(), "Hide these games or apps", "One name per line, as Discord shows it.";
    }
    custom_rpc: CustomRpc = false {
        kind: String = "playing".into(), "Kind of activity";
        name: String = String::new(), "Name";
        details: String = String::new(), "First line";
        state: String = String::new(), "Second line";
        elapsed: bool = false, "Show elapsed time";
    }
    fake_badges: FakeBadges = false {
        flags: i64 = 0, "Badges to show", "Only you see these.";
        keep_real: bool = true, "Keep the badges I really have";
    }

    // Cleaner Discord
    declutter: Declutter = false {
        profile_themes: bool = true, "Remove profile themes and effects";
        decorations: bool = true, "Remove avatar decorations";
        nameplates: bool = true, "Remove nameplates";
        name_styles: bool = true, "Remove display name fonts and colours";
        server_tags: bool = true, "Remove server tags";
    }
    clean_channel_names: CleanChannelNames = false {}
    no_quests: NoQuests = false {
        hide_api: bool = true, "Empty the quest list";
        drop_events: bool = true, "Ignore live quest updates";
    }
}

#[derive(Clone)]
pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
}

impl Paths {
    pub fn resolve() -> Paths {
        let config = std::env::var_os("FISHCORD_CONFIG")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                dirs::config_dir()
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("fishcord")
                    .join("config.toml")
            });
        let data = std::env::var_os("FISHCORD_DATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                dirs::data_dir()
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("fishcord")
            });
        Paths { config, data }
    }

    pub fn message_log(&self) -> PathBuf {
        self.data.join("logs").join("messages.jsonl")
    }

    /// PEM bundle containing the system roots plus Fishcord's local CA. Launched clients get
    /// `SSL_CERT_FILE` pointed at this file, so the Phoenix Rust client trusts the proxy without
    /// needing the CA in a system-wide store.
    pub fn ca_bundle(&self) -> PathBuf {
        self.data.join("ca-bundle.pem")
    }
}

impl Config {
    /// Load the config, writing the defaults first if there is none.
    pub fn load_or_init(path: &Path) -> Result<Config> {
        if !path.exists() {
            let c = Config::default();
            c.save(path)?;
            return Ok(c);
        }
        Config::load(path)
    }

    pub fn load(path: &Path) -> Result<Config> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let body = toml::to_string_pretty(self)?;
        let text = format!(
            "# Fishcord config. Changes apply live (no restart), except `listen`.\n\
             # Plugins: `fishcord plugins`; switch with `fishcord enable NAME` / `fishcord disable NAME`.\n\
             # Settings: `fishcord config get PATH` / `fishcord config set PATH VALUE`.\n\n{body}"
        );
        // Write beside it and rename, so the live reloader never reads half a file. Follow a symlinked
        // config (dotfile managers) instead of replacing the link.
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let tmp = path.with_extension(format!("toml.{}.tmp", std::process::id()));
        // It can hold passphrases (encrypted_chat), so it is for this user only.
        crate::ca::write_private(&tmp, text.as_bytes())?;
        if let Err(e) = std::fs::rename(&tmp, &path) {
            std::fs::remove_file(&tmp).ok();
            return Err(e).with_context(|| format!("saving {}", path.display()));
        }
        Ok(())
    }

    pub fn plugin_enabled(&self, name: &str) -> Option<bool> {
        self.plugins.enabled(name)
    }

    pub fn set_plugin(&mut self, name: &str, on: bool) -> Result<()> {
        *self
            .plugins
            .switch(name)
            .with_context(|| format!("no plugin named {name} (see `fishcord plugins`)"))? = on;
        Ok(())
    }

    /// Read any dotted setting path, e.g. `plugins.message_logger.cache_size`.
    pub fn get_value(&self, path: &str) -> Result<String> {
        let v = toml::Value::try_from(self)?;
        let found = dotted_get(&v, path).with_context(|| format!("no setting named {path}"))?;
        Ok(match found {
            toml::Value::String(s) => s.clone(),
            other => other.to_string().trim().to_string(),
        })
    }

    /// Change any dotted setting path. `raw` is parsed as TOML, falling back to a plain string, so
    /// `true`, `42`, `["a", "b"]` and `hello world` all do what you expect.
    pub fn set_value(&mut self, path: &str, raw: &str) -> Result<String> {
        let mut tree = toml::Value::try_from(&*self)?;
        let new_value = parse_raw_value(raw);
        let prev = dotted_set(&mut tree, path, new_value)
            .with_context(|| format!("no setting named {path}"))?;
        let next: Config = tree
            .try_into()
            .context("value not valid for that setting")?;
        *self = next;
        let now = self.get_value(path)?;
        Ok(match prev {
            Some(old) => format!("{path}: {} -> {now}", render(&old)),
            None => format!("{path}: {now}"),
        })
    }

    pub fn intercepts(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.intercept.iter().any(|p| host_matches(p, &host))
    }
}

fn parse_raw_value(raw: &str) -> toml::Value {
    let trimmed = raw.trim();
    if let Ok(v) = toml::from_str::<toml::Value>(&format!("v = {trimmed}"))
        && let Some(v) = v.get("v")
    {
        return v.clone();
    }
    toml::Value::String(raw.to_string())
}

fn render(v: &toml::Value) -> String {
    match v {
        toml::Value::String(s) => s.clone(),
        other => other.to_string().trim().to_string(),
    }
}

fn dotted_get<'a>(v: &'a toml::Value, path: &str) -> Option<&'a toml::Value> {
    let mut cur = v;
    for key in path.split('.') {
        cur = cur.get(key)?;
    }
    Some(cur)
}

fn dotted_set(
    v: &mut toml::Value,
    path: &str,
    new_value: toml::Value,
) -> Option<Option<toml::Value>> {
    let keys: Vec<&str> = path.split('.').collect();
    let (last, parents) = keys.split_last()?;
    let mut cur = v;
    for key in parents {
        cur = cur.get_mut(*key)?;
    }
    let table = cur.as_table_mut()?;
    let prev = table.insert((*last).to_string(), new_value);
    Some(prev)
}

/// `discord.com`, `*.discord.com` (subdomains only) or `gateway-*.discord.gg` (one label wildcard).
pub fn host_matches(pattern: &str, host: &str) -> bool {
    let p = pattern.to_ascii_lowercase();
    if let Some(suffix) = p.strip_prefix("*.") {
        return host.ends_with(&format!(".{suffix}"));
    }
    if let Some((pre, post)) = p.split_once('*') {
        return host.len() > pre.len() + post.len()
            && host.starts_with(pre)
            && host.ends_with(post)
            && !host[pre.len()..host.len() - post.len()].contains('.');
    }
    p == host
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_patterns() {
        assert!(host_matches("discord.com", "discord.com"));
        assert!(!host_matches("discord.com", "cdn.discord.com"));
        assert!(host_matches("*.discord.com", "canary.discord.com"));
        assert!(!host_matches("*.discord.com", "discord.com"));
        assert!(host_matches(
            "gateway-*.discord.gg",
            "gateway-us-east1-c.discord.gg"
        ));
        assert!(!host_matches(
            "gateway-*.discord.gg",
            "gateway-x.evil.discord.gg"
        ));
        let c = Config::default();
        assert!(c.intercepts("Gateway.Discord.gg."));
        assert!(!c.intercepts("cdn.discordapp.com"));
        assert!(!c.intercepts("media.discordapp.net"));
    }

    #[test]
    fn defaults_and_toggles_roundtrip() {
        let mut c = Config::default();
        assert_eq!(c.plugin_enabled("no_track"), Some(true));
        assert_eq!(c.plugin_enabled("message_logger"), Some(false));
        c.set_plugin("message_logger", true).unwrap();
        assert!(c.plugins.message_logger.enabled);
        assert!(c.set_plugin("nope", true).is_err());
        let text = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert!(back.plugins.message_logger.enabled);
        assert!(back.plugins.no_track.enabled);
        // A config that leaves things out gets the defaults.
        let sparse: Config = toml::from_str("[plugins.unindent]\nenabled = true\n").unwrap();
        assert!(sparse.plugins.no_track.enabled && sparse.plugins.unindent.enabled);
    }

    #[test]
    fn settings_are_editable_by_path() {
        let mut c = Config::default();
        c.set_value("plugins.message_logger.cache_size", "1234")
            .unwrap();
        assert_eq!(c.plugins.message_logger.cache_size, 1234);
        c.set_value("plugins.clear_urls.extra_params", r#"["mc_eid", "si"]"#)
            .unwrap();
        assert_eq!(c.plugins.clear_urls.extra_params, vec!["mc_eid", "si"]);
        c.set_value("plugins.presence_tweaks.status", "invisible")
            .unwrap();
        assert_eq!(c.plugins.presence_tweaks.status, "invisible");
        assert_eq!(
            c.get_value("plugins.message_logger.cache_size").unwrap(),
            "1234"
        );
        assert!(
            c.set_value("plugins.message_logger.cache_size", "not-a-number")
                .is_err()
        );
        assert!(c.set_value("plugins.nope.enabled", "true").is_err());
        assert!(c.set_value("plugins.message_logger.nope", "true").is_err());
    }
}
