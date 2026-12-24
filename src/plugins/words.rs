// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! Text helpers shared by plugins: keyword matching, and splitting a message into prose and the
//! parts that must not be touched (code, links, mentions, emoji).

use lru::LruCache;
use regex::{Regex, RegexBuilder};
use std::num::NonZeroUsize;
use std::sync::{LazyLock, Mutex, PoisonError};

/// Pattern source and case sensitivity → the compiled pattern.
type Patterns = LruCache<(String, bool), Option<Regex>>;

/// Compiled patterns, so watching for keywords doesn't recompile them for every message. A broken
/// pattern is remembered as None and reported once.
static PATTERNS: LazyLock<Mutex<Patterns>> =
    LazyLock::new(|| Mutex::new(LruCache::new(NonZeroUsize::new(512).unwrap())));

pub fn pattern(source: &str, case_sensitive: bool) -> Option<Regex> {
    PATTERNS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert((source.to_string(), case_sensitive), || {
            RegexBuilder::new(source)
                .case_insensitive(!case_sensitive)
                .build()
                .inspect_err(|e| tracing::warn!("ignoring the pattern {source:?}: {e}"))
                .ok()
        })
        .clone()
}

/// A pattern for `text` itself, optionally only as a whole word.
pub fn literal(text: &str, whole_word: bool) -> String {
    let edge = |c: Option<char>| {
        if whole_word && c.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            r"\b"
        } else {
            ""
        }
    };
    format!(
        "{}{}{}",
        edge(text.chars().next()),
        regex::escape(text),
        edge(text.chars().next_back())
    )
}

/// The first entry of `list` that occurs in `text`.
pub fn find<'a>(list: &'a [String], regex: bool, case: bool, text: &str) -> Option<&'a str> {
    list.iter()
        .map(|w| w.trim())
        .filter(|w| !w.is_empty())
        .find(|w| {
            let source = if regex {
                w.to_string()
            } else {
                literal(w, false)
            };
            pattern(&source, case).is_some_and(|re| re.is_match(text))
        })
}

/// One line of at most `max` characters.
pub fn snippet(s: &str, max: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &flat[..cut]),
        None => flat,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Prose,
    Link,
    /// Code, mentions, emoji, timestamps and `<links without embeds>`.
    Fixed,
}

static FIXED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?s)```.*?```|`[^`]+`|(?P<link>https?://[^\s<>)\]]+)|<[^<>\s]+>|@everyone|@here|:[A-Za-z0-9_~]{2,}:",
    )
    .unwrap()
});

pub fn segments(text: &str) -> Vec<(Kind, &str)> {
    let mut out = Vec::new();
    let mut end = 0;
    for c in FIXED.captures_iter(text) {
        let m = c.get(0).unwrap();
        if m.start() > end {
            out.push((Kind::Prose, &text[end..m.start()]));
        }
        let kind = if c.name("link").is_some() {
            Kind::Link
        } else {
            Kind::Fixed
        };
        out.push((kind, m.as_str()));
        end = m.end();
    }
    if end < text.len() {
        out.push((Kind::Prose, &text[end..]));
    }
    out
}

/// Rewrite only the segments of one kind.
pub fn map_kind(text: &str, kind: Kind, mut f: impl FnMut(&str) -> String) -> String {
    segments(text)
        .into_iter()
        .map(|(k, s)| if k == kind { f(s) } else { s.to_string() })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_out_what_must_not_change() {
        let text = "hi `x y` <@123> https://a.b/c?d=1 :fish: <:fish:12345> ok";
        let s = segments(text);
        assert_eq!(s.iter().map(|x| x.1).collect::<String>(), text);
        let fixed: Vec<_> = s
            .iter()
            .filter(|x| x.0 == Kind::Fixed)
            .map(|x| x.1)
            .collect();
        assert_eq!(fixed, ["`x y`", "<@123>", ":fish:", "<:fish:12345>"]);
        assert_eq!(
            map_kind(text, Kind::Link, |_| "L".into()),
            "hi `x y` <@123> L :fish: <:fish:12345> ok"
        );
    }

    #[test]
    fn finds_words_and_survives_bad_patterns() {
        let list = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            find(&list(&["", "RUST"]), false, false, "i like rust"),
            Some("RUST")
        );
        assert_eq!(find(&list(&["RUST"]), false, true, "i like rust"), None);
        assert_eq!(
            find(&list(&["(", "v\\d+"]), true, false, "now v12"),
            Some("v\\d+")
        );
        assert_eq!(find(&list(&["a.c"]), false, false, "abc"), None);
        assert_eq!(snippet("a  b\nčd", 5), "a b č…");
    }
}
