// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! `config.toml`: listen address, which hosts to intercept and the plugin switches. Reloaded live.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Plugins {
    pub no_track: Toggle<On>,
    pub silent_typing: Toggle,
    pub unindent: Toggle,
    pub message_logger: MessageLogger,
    pub fake_nitro: FakeNitro,
    pub relationship_notifier: RelationshipNotifier,
    pub game_activity_toggle: Toggle,
    pub silent_read: Toggle,
    pub original_images: OriginalImages,
    pub clear_urls: ClearUrls,
    pub no_quests: NoQuests,
    pub presence_tweaks: PresenceTweaks,
    pub keyword_notify: KeywordNotify,
    pub silent_mentions: SilentMentions,
    pub fake_badges: FakeBadges,
    pub no_embeds: Toggle,
    pub hide_typing: Toggle,
}

/// A plugin with no options. `Toggle<On>` defaults to enabled.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Toggle<D: DefaultOn = Off> {
    pub enabled: bool,
    #[serde(skip)]
    _d: std::marker::PhantomData<D>,
}

pub trait DefaultOn: Clone + std::fmt::Debug {
    const ON: bool;
}
#[derive(Clone, Debug, Default)]
pub struct On;
#[derive(Clone, Debug, Default)]
pub struct Off;
impl DefaultOn for On {
    const ON: bool = true;
}
impl DefaultOn for Off {
    const ON: bool = false;
}

impl<D: DefaultOn> Default for Toggle<D> {
    fn default() -> Self {
        Toggle {
            enabled: D::ON,
            _d: std::marker::PhantomData,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageLogger {
    pub enabled: bool,
    /// Keep your own deleted and edited messages as they are.
    pub ignore_self: bool,
    pub ignore_bots: bool,
    /// Show earlier versions under edited messages.
    pub show_edits: bool,
    /// Keep deleted messages visible in the channel (as a marked edit). When off, they are only logged.
    pub show_deleted: bool,
    /// How many recent messages to remember (needed to show a message after it's deleted).
    pub cache_size: usize,
    /// Also append deleted and edited messages to logs/messages.jsonl (`fishcord log` shows them).
    pub write_log: bool,
}

impl Default for MessageLogger {
    fn default() -> Self {
        MessageLogger {
            enabled: false,
            ignore_self: true,
            ignore_bots: false,
            show_edits: true,
            show_deleted: true,
            cache_size: 5000,
            write_log: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct FakeNitro {
    pub enabled: bool,
    /// Tell the client you have Nitro so its pickers offer every emoji.
    pub unlock_pickers: bool,
    /// Emoji size in pixels for the links that replace emoji you can't use.
    pub emoji_size: u32,
    /// Send `[name](link)` instead of the bare link.
    pub hyperlinks: bool,
}

impl Default for FakeNitro {
    fn default() -> Self {
        FakeNitro {
            enabled: false,
            unlock_pickers: true,
            emoji_size: 48,
            hyperlinks: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RelationshipNotifier {
    pub enabled: bool,
    pub friends: bool,
    pub friend_requests: bool,
    pub servers: bool,
    pub groups: bool,
}

impl Default for RelationshipNotifier {
    fn default() -> Self {
        RelationshipNotifier {
            enabled: false,
            friends: true,
            friend_requests: true,
            servers: true,
            groups: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct OriginalImages {
    pub enabled: bool,
    /// Rewrite attachments and embeds in the gateway (live messages).
    pub rewrite_gateway: bool,
    /// Rewrite attachments and embeds in REST bodies (history, pins, search).
    pub rewrite_rest: bool,
}

impl Default for OriginalImages {
    fn default() -> Self {
        OriginalImages {
            enabled: false,
            rewrite_gateway: true,
            rewrite_rest: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ClearUrls {
    pub enabled: bool,
    /// Strip tracking parameters from links you send and edit.
    pub clean_outgoing: bool,
    /// Strip tracking parameters from links you receive.
    pub clean_incoming: bool,
    /// Extra query parameter names to strip (case-insensitive).
    pub extra_params: Vec<String>,
}

impl Default for ClearUrls {
    fn default() -> Self {
        ClearUrls {
            enabled: false,
            clean_outgoing: true,
            clean_incoming: true,
            extra_params: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct NoQuests {
    pub enabled: bool,
    /// Answer quest API calls locally with an empty quest list.
    pub hide_api: bool,
    /// Drop quest-related gateway events.
    pub drop_events: bool,
}

impl Default for NoQuests {
    fn default() -> Self {
        NoQuests {
            enabled: false,
            hide_api: true,
            drop_events: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PresenceTweaks {
    pub enabled: bool,
    /// Force a status: "", "online", "idle", "dnd" or "invisible".
    pub status: String,
    /// Hide "Listening to Spotify" from your status.
    pub hide_spotify: bool,
    /// Hide custom status activities.
    pub hide_custom_status: bool,
    /// Hide "Watching ..." activities.
    pub hide_watching: bool,
}

impl Default for PresenceTweaks {
    fn default() -> Self {
        PresenceTweaks {
            enabled: false,
            status: String::new(),
            hide_spotify: true,
            hide_custom_status: false,
            hide_watching: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct KeywordNotify {
    pub enabled: bool,
    /// Words or phrases to watch for in incoming messages.
    pub keywords: Vec<String>,
    /// Treat keywords as regular expressions instead of substrings.
    pub use_regex: bool,
    pub case_sensitive: bool,
    pub ignore_self: bool,
    pub ignore_bots: bool,
    /// Minimum seconds between notifications for the same keyword.
    pub cooldown_secs: u64,
}

impl Default for KeywordNotify {
    fn default() -> Self {
        KeywordNotify {
            enabled: false,
            keywords: Vec::new(),
            use_regex: false,
            case_sensitive: false,
            ignore_self: true,
            ignore_bots: true,
            cooldown_secs: 30,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SilentMentions {
    pub enabled: bool,
    /// Don't ping @everyone or @here.
    pub block_everyone: bool,
    /// Don't ping roles.
    pub block_roles: bool,
    /// Don't ping users by mention.
    pub block_users: bool,
    /// Don't ping the author of a replied-to message.
    pub block_reply_ping: bool,
}

impl Default for SilentMentions {
    fn default() -> Self {
        SilentMentions {
            enabled: false,
            block_everyone: true,
            block_roles: true,
            block_users: true,
            block_reply_ping: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct FakeBadges {
    pub enabled: bool,
    /// Badge bitmask to show on your own profile (e.g. 64 = HypeSquad Bravery, 128 = Brilliance,
    /// 256 = Balance, 512 = Early Supporter, 131072 = Verified Developer, 4194304 = Active Developer).
    pub flags: i64,
    /// Keep the badges your account really has (bitwise OR with `flags`).
    pub keep_real: bool,
}

impl Default for FakeBadges {
    fn default() -> Self {
        FakeBadges {
            enabled: false,
            flags: 0,
            keep_real: true,
        }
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
        std::fs::write(&tmp, text)?;
        if let Err(e) = std::fs::rename(&tmp, &path) {
            std::fs::remove_file(&tmp).ok();
            return Err(e).with_context(|| format!("saving {}", path.display()));
        }
        Ok(())
    }

    /// Plugin switches as plain JSON, for the `enable`/`disable`/`plugins` commands.
    pub fn plugin_enabled(&self, name: &str) -> Option<bool> {
        let v = serde_json::to_value(&self.plugins).ok()?;
        v.get(name)?.get("enabled")?.as_bool()
    }

    pub fn set_plugin(&mut self, name: &str, on: bool) -> Result<()> {
        let mut v = serde_json::to_value(&self.plugins)?;
        let p = v
            .get_mut(name)
            .with_context(|| format!("no plugin named {name} (see `fishcord plugins`)"))?;
        p["enabled"] = serde_json::Value::Bool(on);
        self.plugins = serde_json::from_value(v)?;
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
