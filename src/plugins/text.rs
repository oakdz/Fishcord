// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! Plugins that rewrite the text of messages you send. Code blocks, links, mentions and emoji are
//! left alone unless changing them is the point.

use super::words::{self, Kind};
use super::{Cx, Info, Outgoing, Plugin};
use crate::val::Val;
use regex::Regex;
use std::sync::LazyLock;

// ---- replacements ------------------------------------------------------------------------------

/// Your own find-and-replace rules (Vencord: TextReplace; Testcord: Abbreviation, ProfanityFilter).
pub struct TextReplace;

/// `find => replacement`. Without an arrow the text is removed.
fn rule(line: &str) -> Option<(&str, &str)> {
    let (find, with) = line.split_once("=>").unwrap_or((line, ""));
    let find = find.trim();
    (!find.is_empty()).then_some((find, with.trim()))
}

impl Plugin for TextReplace {
    fn info(&self) -> Info {
        Info {
            id: "text_replace",
            name: "Text Replace",
            vencord: "TextReplace, Abbreviation, ProfanityFilter",
            about: "Replace words in messages you send, using your own list.",
            tags: &["sending", "utility"],
        }
    }
    fn edits_text(&self) -> bool {
        true
    }
    fn on_text(&self, cx: &mut Cx, out: &Outgoing) -> Option<String> {
        let o = &cx.cfg.plugins.text_replace;
        let mut text = out.text.to_string();
        for (find, with) in o.rules.iter().filter_map(|l| rule(l)) {
            let source = if o.use_regex {
                find.to_string()
            } else {
                words::literal(find, o.whole_words)
            };
            let Some(re) = words::pattern(&source, o.case_sensitive) else {
                continue;
            };
            text = words::map_kind(&text, Kind::Prose, |s| {
                if o.use_regex {
                    re.replace_all(s, with).into_owned()
                } else {
                    re.replace_all(s, regex::NoExpand(with)).into_owned()
                }
            });
        }
        Some(text)
    }
}

// ---- grammar -----------------------------------------------------------------------------------

/// Capitals, apostrophes and a closing full stop (Equicord: PolishWording, WriteUpperCase).
pub struct PolishWording;

/// Only words that mean nothing else without the apostrophe, so no "ill", "well" or "were".
const CONTRACTIONS: &[&str] = &[
    "aren't",
    "can't",
    "couldn't",
    "didn't",
    "doesn't",
    "don't",
    "hadn't",
    "hasn't",
    "haven't",
    "i'm",
    "i've",
    "isn't",
    "it'll",
    "shouldn't",
    "that's",
    "there's",
    "they'll",
    "they're",
    "they've",
    "wasn't",
    "we've",
    "what's",
    "won't",
    "wouldn't",
    "you'll",
    "you're",
    "you've",
];

static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z']+").unwrap());

fn apostrophes(text: &str) -> String {
    WORD.replace_all(text, |c: &regex::Captures| {
        let word = &c[0];
        let lower = word.to_ascii_lowercase();
        let Some(full) = CONTRACTIONS.iter().find(|f| f.replace('\'', "") == lower) else {
            return word.to_string();
        };
        let at = full.find('\'').unwrap();
        format!("{}'{}", &word[..at], &word[at..])
    })
    .into_owned()
}

fn capitalize(text: &str) -> String {
    static LONE_I: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(^|[\s(])i($|[\s,.!?;:)']|’)").unwrap());
    let mut start = true;
    let mut ended = false;
    let mut out = String::with_capacity(text.len());
    for (kind, s) in words::segments(text) {
        if kind != Kind::Prose {
            out.push_str(s);
            start = false;
            ended = false;
            continue;
        }
        let mut piece = String::with_capacity(s.len());
        for c in s.chars() {
            if c == '\n' || (ended && c.is_whitespace()) {
                start = true;
            }
            if c.is_alphanumeric() {
                if start {
                    piece.extend(c.to_uppercase());
                } else {
                    piece.push(c);
                }
                start = false;
            } else {
                piece.push(c);
            }
            ended = matches!(c, '.' | '!' | '?');
        }
        // Twice, because neighbouring matches ("i i") share the space between them.
        for _ in 0..2 {
            piece = LONE_I.replace_all(&piece, "${1}I${2}").into_owned();
        }
        out.push_str(&piece);
    }
    out
}

fn full_stop(text: &str) -> String {
    let prose_last = matches!(words::segments(text).last(), Some((Kind::Prose, _)));
    let trimmed = text.trim_end();
    if prose_last
        && trimmed.contains(char::is_whitespace)
        && trimmed.ends_with(char::is_alphanumeric)
    {
        format!("{trimmed}.")
    } else {
        text.to_string()
    }
}

impl Plugin for PolishWording {
    fn info(&self) -> Info {
        Info {
            id: "polish_wording",
            name: "Polish Wording",
            vencord: "PolishWording, Grammar, WriteUpperCase",
            about: "Fix capitals and missing apostrophes in messages you send.",
            tags: &["sending", "utility"],
        }
    }
    fn edits_text(&self) -> bool {
        true
    }
    fn on_text(&self, cx: &mut Cx, out: &Outgoing) -> Option<String> {
        let o = &cx.cfg.plugins.polish_wording;
        let mut text = out.text.to_string();
        if o.apostrophes {
            text = words::map_kind(&text, Kind::Prose, apostrophes);
        }
        if o.capitalize {
            text = capitalize(&text);
        }
        if o.period {
            text = full_stop(&text);
        }
        Some(text)
    }
}

// ---- styles ------------------------------------------------------------------------------------

/// Send everything in one of several silly styles (Testcord: SmallCaps, BoldText, VaporwaveText,
/// ClapText, SpaceOut, LeetText, Annoiler, Nyaaa; Equicord: TalkInReverse).
pub struct TextStyle;

pub const STYLES: &[(&str, &str)] = &[
    ("smallcaps", "ꜱᴍᴀʟʟ ᴄᴀᴘꜱ"),
    ("bold", "Unicode bold"),
    ("fullwidth", "Fullwidth"),
    ("spaced", "S p a c e d"),
    ("clap", "Clap between words"),
    ("leet", "1337"),
    ("reverse", "Reversed"),
    ("spoiler", "Every letter a spoiler"),
    ("uwu", "UwU"),
    ("sparkles", "｡ﾟ☆ Sparkles ☆ﾟ｡"),
];

const SMALL_CAPS: [char; 26] = [
    'ᴀ', 'ʙ', 'ᴄ', 'ᴅ', 'ᴇ', 'ꜰ', 'ɢ', 'ʜ', 'ɪ', 'ᴊ', 'ᴋ', 'ʟ', 'ᴍ', 'ɴ', 'ᴏ', 'ᴘ', 'ǫ', 'ʀ', 'ꜱ',
    'ᴛ', 'ᴜ', 'ᴠ', 'ᴡ', 'x', 'ʏ', 'ᴢ',
];

fn shift(c: char, from: char, to: u32) -> char {
    char::from_u32(to + (c as u32 - from as u32)).unwrap_or(c)
}

fn styled(style: &str, s: &str) -> String {
    let each = |f: fn(char) -> char| s.chars().map(f).collect::<String>();
    match style {
        "smallcaps" => each(|c| match c {
            'a'..='z' => SMALL_CAPS[(c as u8 - b'a') as usize],
            _ => c,
        }),
        "bold" => each(|c| match c {
            'A'..='Z' => shift(c, 'A', 0x1D5D4),
            'a'..='z' => shift(c, 'a', 0x1D5EE),
            '0'..='9' => shift(c, '0', 0x1D7EC),
            _ => c,
        }),
        "fullwidth" => each(|c| match c {
            '!'..='~' => shift(c, '!', 0xFF01),
            ' ' => '\u{3000}',
            _ => c,
        }),
        "leet" => each(|c| match c.to_ascii_lowercase() {
            'a' => '4',
            'e' => '3',
            'i' | 'l' => '1',
            'o' => '0',
            's' => '5',
            't' => '7',
            _ => c,
        }),
        "spaced" => {
            let mut out = String::new();
            for c in s.chars() {
                out.push(c);
                if c != '\n' {
                    out.push(' ');
                }
            }
            out
        }
        "clap" => s.replace(' ', " 👏 "),
        "reverse" => s.chars().rev().collect(),
        "spoiler" => s
            .chars()
            .map(|c| {
                if c.is_whitespace() {
                    c.to_string()
                } else {
                    format!("||{c}||")
                }
            })
            .collect(),
        "uwu" => s
            .replace("na", "nya")
            .replace("no", "nyo")
            .replace("Na", "Nya")
            .replace("No", "Nyo")
            .replace(['r', 'l'], "w")
            .replace(['R', 'L'], "W"),
        _ => s.to_string(),
    }
}

impl Plugin for TextStyle {
    fn info(&self) -> Info {
        Info {
            id: "text_style",
            name: "Text Style",
            vencord: "SmallCaps, BoldText, VaporwaveText, AutoVaporwave, ClapText, SpaceOut, LeetText, TalkInReverse, Annoiler, Nyaaa, Silly Kitten, Starify",
            about: "Send messages in small caps, bold, fullwidth, 1337, UwU and other styles.",
            tags: &["sending", "fun"],
        }
    }
    fn edits_text(&self) -> bool {
        true
    }
    fn on_text(&self, cx: &mut Cx, out: &Outgoing) -> Option<String> {
        // An edited message is styled already; doing it again would reverse or space it twice.
        if !out.new {
            return None;
        }
        Some(match cx.cfg.plugins.text_style.style.as_str() {
            "sparkles" => format!("｡ﾟ☆ {} ☆ﾟ｡", out.text),
            style => words::map_kind(out.text, Kind::Prose, |s| styled(style, s)),
        })
    }
}

// ---- links -------------------------------------------------------------------------------------

/// Point social links at sites that embed properly (Testcord: EmbeddedURLs).
pub struct EmbeddableLinks;

fn embeddable(link: &str, o: &crate::config::EmbeddableLinks) -> String {
    let Some((host, path)) = link
        .strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .filter(|(_, path)| !path.is_empty())
    else {
        return link.to_string();
    };
    let host = host.to_ascii_lowercase();
    let to = match host.strip_prefix("www.").unwrap_or(&host) {
        "x.com" | "twitter.com" | "mobile.twitter.com" if path.contains("/status/") => &o.twitter,
        "tiktok.com" | "vt.tiktok.com" | "vm.tiktok.com" => &o.tiktok,
        "instagram.com" => &o.instagram,
        "reddit.com" | "old.reddit.com" | "m.reddit.com" => &o.reddit,
        "bsky.app" => &o.bluesky,
        _ => return link.to_string(),
    }
    .trim();
    static HOST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+$").unwrap());
    if HOST.is_match(to) {
        format!("https://{to}/{path}")
    } else {
        link.to_string()
    }
}

impl Plugin for EmbeddableLinks {
    fn info(&self) -> Info {
        Info {
            id: "embeddable_links",
            name: "Embeddable Links",
            vencord: "EmbeddedURLs",
            about: "Swap X, TikTok and Instagram links you send for versions that play in Discord.",
            tags: &["sending", "media"],
        }
    }
    fn edits_text(&self) -> bool {
        true
    }
    fn on_text(&self, cx: &mut Cx, out: &Outgoing) -> Option<String> {
        let o = &cx.cfg.plugins.embeddable_links;
        Some(words::map_kind(out.text, Kind::Link, |l| embeddable(l, o)))
    }
}

/// Make canary and PTB message links open everywhere (Equicord: NormalizeMessageLinks).
pub struct NormalizeLinks;

fn normalize(text: &str) -> String {
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"https://(?:(?:canary|ptb)\.discord(?:app)?|discordapp)\.com/channels/")
            .unwrap()
    });
    LINK.replace_all(text, "https://discord.com/channels/")
        .into_owned()
}

impl Plugin for NormalizeLinks {
    fn info(&self) -> Info {
        Info {
            id: "normalize_links",
            name: "Normalize Message Links",
            vencord: "NormalizeMessageLinks",
            about: "Turn canary and PTB message links into normal ones, sent and received.",
            tags: &["sending", "utility"],
        }
    }
    fn edits_text(&self) -> bool {
        true
    }
    fn on_text(&self, _cx: &mut Cx, out: &Outgoing) -> Option<String> {
        Some(normalize(out.text))
    }
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, _cx: &mut Cx, msg: &mut Val) -> bool {
        msg.edit_str("content", normalize)
    }
}

// ---- times -------------------------------------------------------------------------------------

/// Turn `10:30` in backticks into a time everyone sees in their own zone (Vencord: SendTimestamps).
pub struct SendTimestamps;

fn timestamp(code: &str) -> Option<String> {
    static TIME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^`(\d{1,2}):(\d{2})(?:\s?([AaPp])[Mm])?`$").unwrap());
    let c = TIME.captures(code)?;
    let (mut hour, minute): (u32, u32) = (c[1].parse().ok()?, c[2].parse().ok()?);
    if let Some(half) = c.get(3) {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12
            + if half.as_str().eq_ignore_ascii_case("p") {
                12
            } else {
                0
            };
    }
    let time = chrono::Local::now()
        .date_naive()
        .and_hms_opt(hour, minute, 0)?
        .and_local_timezone(chrono::Local)
        .earliest()?;
    Some(format!("<t:{}:t>", time.timestamp()))
}

impl Plugin for SendTimestamps {
    fn info(&self) -> Info {
        Info {
            id: "send_timestamps",
            name: "Send Timestamps",
            vencord: "SendTimestamps",
            about: "Write `10:30` or `6:15 PM` in backticks and everyone sees it in their own time zone.",
            tags: &["sending", "utility"],
        }
    }
    fn edits_text(&self) -> bool {
        true
    }
    fn on_text(&self, _cx: &mut Cx, out: &Outgoing) -> Option<String> {
        Some(words::map_kind(out.text, Kind::Fixed, |s| {
            timestamp(s).unwrap_or_else(|| s.to_string())
        }))
    }
}

// ---- invisible characters ----------------------------------------------------------------------

/// Remove invisible characters used to fingerprint copied text (Testcord: ZeroWidthSanitizer).
pub struct StripInvisible;

/// Joiners and direction marks are normal in emoji, Hebrew, Arabic, Persian and Hindi, so single
/// ones stay. Several in a row carry hidden data.
fn strip_invisible(text: &str) -> String {
    static HIDDEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"[\u{200B}\u{2060}-\u{2064}\u{206A}-\u{206F}\u{FEFF}\u{00AD}\u{202A}-\u{202E}]|[\u{200C}-\u{200F}]{2,}",
        )
        .unwrap()
    });
    HIDDEN.replace_all(text, "").into_owned()
}

impl Plugin for StripInvisible {
    fn info(&self) -> Info {
        Info {
            id: "strip_invisible",
            name: "Strip Invisible Characters",
            vencord: "ZeroWidthSanitizer",
            about: "Remove hidden characters that can track copied text, sent and received.",
            tags: &["privacy", "utility"],
        }
    }
    fn edits_text(&self) -> bool {
        true
    }
    fn on_text(&self, _cx: &mut Cx, out: &Outgoing) -> Option<String> {
        Some(strip_invisible(out.text))
    }
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, _cx: &mut Cx, msg: &mut Val) -> bool {
        msg.edit_str("content", strip_invisible)
    }
}

// ---- signature ---------------------------------------------------------------------------------

/// Add a line under every message (Equicord: Signature; Testcord: SentFromMyUname).
pub struct Signature;

impl Plugin for Signature {
    fn info(&self) -> Info {
        Info {
            id: "signature",
            name: "Signature",
            vencord: "Signature, SentFromMyUname",
            about: "Add a line of your own under every message you send.",
            tags: &["sending", "fun"],
        }
    }
    fn edits_text(&self) -> bool {
        true
    }
    fn on_text(&self, cx: &mut Cx, out: &Outgoing) -> Option<String> {
        let o = &cx.cfg.plugins.signature;
        let line = o.text.trim();
        if !out.new || line.is_empty() {
            return None;
        }
        let small = if o.small { "-# " } else { "" };
        Some(format!("{}\n{small}{line}", out.text.trim_end()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::World;

    fn send(w: &mut World, p: &dyn Plugin, method: &str, text: &str) -> String {
        let route = if method == "POST" {
            "/channels/9/messages"
        } else {
            "/channels/9/messages/1"
        };
        let body = serde_json::json!({ "content": text }).to_string();
        let (_, req) = w.request(p, method, route, &body);
        req.body.unwrap().str_at(&["content"]).unwrap().to_string()
    }

    #[test]
    fn replaces_words_but_not_code_or_links() {
        let mut w = World::new();
        w.cfg.plugins.text_replace.rules = vec!["brb => be right back".into(), "darn".into()];
        let out = send(
            &mut w,
            &TextReplace,
            "POST",
            "BRB darn `brb` https://x.y/brb brbx",
        );
        assert_eq!(out, "be right back  `brb` https://x.y/brb brbx");
        let o = &mut w.cfg.plugins.text_replace;
        o.use_regex = true;
        o.rules = vec![r"(\d+)eur => €$1".into()];
        assert_eq!(send(&mut w, &TextReplace, "PATCH", "20eur"), "€20");
    }

    #[test]
    fn polishes_prose() {
        let mut w = World::new();
        w.cfg.plugins.polish_wording.period = true;
        let p = PolishWording;
        assert_eq!(
            send(
                &mut w,
                &p,
                "POST",
                "dont worry. i think im fine\nok `i dont`, well"
            ),
            "Don't worry. I think I'm fine\nOk `i dont`, well."
        );
        assert_eq!(send(&mut w, &p, "POST", "https://a.b/c"), "https://a.b/c");
        assert_eq!(send(&mut w, &p, "POST", "v1.2 is out"), "V1.2 is out.");
        assert_eq!(send(&mut w, &p, "POST", "DONT"), "DON'T");
    }

    #[test]
    fn styles_new_messages_only() {
        let mut w = World::new();
        for (style, want) in [
            ("smallcaps", "ʜɪ <@1>"),
            ("bold", "𝗵𝗶 <@1>"),
            ("reverse", " ih<@1>"),
            ("clap", "hi 👏 <@1>"),
        ] {
            w.cfg.plugins.text_style.style = style.into();
            assert_eq!(send(&mut w, &TextStyle, "POST", "hi <@1>"), want);
            assert_eq!(send(&mut w, &TextStyle, "PATCH", "hi <@1>"), "hi <@1>");
        }
        w.cfg.plugins.text_style.style = "sparkles".into();
        assert_eq!(send(&mut w, &TextStyle, "POST", "hi"), "｡ﾟ☆ hi ☆ﾟ｡");
        for (id, _) in STYLES.iter().filter(|s| s.0 != "sparkles") {
            assert_ne!(styled(id, "all aeros no"), "all aeros no", "{id}");
        }
    }

    #[test]
    fn too_long_results_are_not_sent() {
        let mut w = World::new();
        w.cfg.plugins.text_style.style = "spoiler".into();
        let long = "a".repeat(500);
        assert_eq!(send(&mut w, &TextStyle, "POST", &long), long);
    }

    #[test]
    fn links() {
        let mut w = World::new();
        let p = EmbeddableLinks;
        assert_eq!(
            send(
                &mut w,
                &p,
                "POST",
                "see https://x.com/a/status/1?s=20 <https://x.com/a/status/2> https://x.com/a https://reddit.com/r/x"
            ),
            "see https://fxtwitter.com/a/status/1?s=20 <https://x.com/a/status/2> https://x.com/a https://reddit.com/r/x"
        );
        w.cfg.plugins.embeddable_links.twitter = "evil/..".into();
        assert_eq!(
            send(&mut w, &p, "POST", "https://x.com/a/status/1"),
            "https://x.com/a/status/1"
        );
        assert_eq!(
            normalize("https://canary.discord.com/channels/1/2/3 https://ptb.discord.com/x"),
            "https://discord.com/channels/1/2/3 https://ptb.discord.com/x"
        );
    }

    #[test]
    fn invisible_characters_go_but_scripts_and_emoji_stay() {
        assert_eq!(strip_invisible("a\u{200B}b\u{200D}\u{200C}c"), "abc");
        for keep in ["👩\u{200D}💻", "שלום\u{200F}!", "می\u{200C}خواهم"] {
            assert_eq!(strip_invisible(keep), keep);
        }
    }

    #[test]
    fn signs_once() {
        let mut w = World::new();
        assert_eq!(send(&mut w, &Signature, "POST", "hi"), "hi");
        w.cfg.plugins.signature.text = "sent from a fish".into();
        assert_eq!(
            send(&mut w, &Signature, "POST", "hi"),
            "hi\n-# sent from a fish"
        );
        assert_eq!(send(&mut w, &Signature, "PATCH", "hi"), "hi");
    }

    #[test]
    fn times_in_backticks_become_timestamps() {
        let mut w = World::new();
        let out = send(
            &mut w,
            &SendTimestamps,
            "POST",
            "at `18:15` or `6:15 PM`, not `99:99` or 18:15",
        );
        let stamps: Vec<&str> = out
            .split_whitespace()
            .filter(|s| s.starts_with("<t:"))
            .collect();
        assert_eq!(stamps.len(), 2, "{out}");
        assert_eq!(stamps[0], stamps[1].trim_end_matches(','));
        assert!(out.ends_with("not `99:99` or 18:15"));
        assert_eq!(timestamp("`13:00 pm`"), None);
        assert!(timestamp("`12:00 am`").is_some());
    }
}
