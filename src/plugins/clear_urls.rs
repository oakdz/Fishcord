// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Strip tracking parameters from links in messages (Vencord: ClearURLs).
//!
//! Works on both sides: links you send or edit are cleaned before they leave, and links you receive
//! are cleaned in gateway events and REST responses, so hidden trackers are removed before you click.

use super::{Cx, Info, Outgoing, Plugin};
use crate::val::Val;
use regex::Regex;
use std::sync::LazyLock;

pub struct ClearUrls;

static URL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"https?://[^\s<>"'`]+"#).unwrap());

/// Query parameters that are unambiguously tracking and safe to remove on any site.
const TRACKING: &[&str] = &[
    "fbclid",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "twclid",
    "ttclid",
    "yclid",
    "igshid",
    "igsh",
    "mc_cid",
    "mc_eid",
    "_hsenc",
    "_hsmi",
    "hsctatracking",
    "vero_id",
    "vero_conv",
    "srsltid",
    "mkt_tok",
    "oly_anon_id",
    "oly_enc_id",
    "_openstat",
    "rb_clickid",
    "s_cid",
    "spm",
    "scm",
    "ref_src",
    "ref_url",
];

fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    host.split_once(':').map_or(host, |(h, _)| h)
}

fn should_strip(name: &str, host: &str, extra: &[String]) -> bool {
    let n = name.to_ascii_lowercase();
    if n.starts_with("utm_") || TRACKING.contains(&n.as_str()) {
        return true;
    }
    if extra.iter().any(|e| e.eq_ignore_ascii_case(&n)) {
        return true;
    }
    let youtube = host == "youtu.be" || host.ends_with(".youtube.com") || host == "youtube.com";
    let spotify = host == "open.spotify.com" || host.ends_with(".spotify.com");
    if youtube && matches!(n.as_str(), "si" | "feature" | "pp" | "ab_channel") {
        return true;
    }
    if spotify && n == "si" {
        return true;
    }
    false
}

/// Remove tracking query parameters from a single URL. Non-URLs come back untouched.
pub fn clean_url(url: &str, extra: &[String]) -> String {
    let Some((base, rest)) = url.split_once('?') else {
        return url.to_string();
    };
    let (query, fragment) = match rest.split_once('#') {
        Some((q, f)) => (q, Some(f)),
        None => (rest, None),
    };
    let host = host_of(base).to_ascii_lowercase();
    let kept: Vec<&str> = query
        .split('&')
        .filter(|part| {
            if part.is_empty() {
                return false;
            }
            let name = part.split_once('=').map(|(n, _)| n).unwrap_or(part);
            !should_strip(name, &host, extra)
        })
        .collect();
    let mut out = base.to_string();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// Split trailing punctuation that belongs to the sentence/markdown, not the URL.
fn split_trailing(raw: &str) -> (&str, &str) {
    let mut end = raw.len();
    while let Some(ch) = raw[..end].chars().next_back() {
        let cut = match ch {
            '.' | ',' | ';' | ':' | '!' | '?' => true,
            ')' => raw[..end].matches(')').count() > raw[..end].matches('(').count(),
            ']' => raw[..end].matches(']').count() > raw[..end].matches('[').count(),
            '}' => raw[..end].matches('}').count() > raw[..end].matches('{').count(),
            _ => false,
        };
        if !cut {
            break;
        }
        end -= ch.len_utf8();
    }
    (&raw[..end], &raw[end..])
}

/// Clean every URL in a message body, leaving markdown and punctuation intact.
pub fn clean_text(text: &str, extra: &[String]) -> String {
    URL_RE
        .replace_all(text, |caps: &regex::Captures| {
            let raw = &caps[0];
            let (url, suffix) = split_trailing(raw);
            format!("{}{}", clean_url(url, extra), suffix)
        })
        .into_owned()
}

impl Plugin for ClearUrls {
    fn info(&self) -> Info {
        Info {
            id: "clear_urls",
            name: "Clear URLs",
            vencord: "ClearURLs",
            about: "Strip tracking parameters like utm_source and fbclid from links in messages.",
            tags: &["privacy", "utility"],
        }
    }
    fn edits_text(&self) -> bool {
        true
    }
    fn on_text(&self, cx: &mut Cx, out: &Outgoing) -> Option<String> {
        let o = &cx.cfg.plugins.clear_urls;
        o.clean_outgoing
            .then(|| clean_text(out.text, &o.extra_params))
    }
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, cx: &mut Cx, msg: &mut Val) -> bool {
        let o = &cx.cfg.plugins.clear_urls;
        o.clean_incoming && msg.edit_str("content", |t| clean_text(t, &o.extra_params))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::World;

    #[test]
    fn strips_tracking_keeps_the_rest() {
        let extra = vec![];
        assert_eq!(
            clean_url(
                "https://example.com/page?id=42&utm_source=x&utm_medium=y#top",
                &extra
            ),
            "https://example.com/page?id=42#top"
        );
        assert_eq!(
            clean_url("https://example.com/page?fbclid=abc", &extra),
            "https://example.com/page"
        );
        assert_eq!(
            clean_url("https://example.com/page?q=a%20b&gclid=1&lang=en", &extra),
            "https://example.com/page?q=a%20b&lang=en"
        );
        assert_eq!(
            clean_url(
                "https://www.youtube.com/watch?v=abc&si=track&feature=share&t=30",
                &extra
            ),
            "https://www.youtube.com/watch?v=abc&t=30"
        );
        assert_eq!(
            clean_url(
                "https://example.com/path?custom=1&keep=2",
                &["custom".into()]
            ),
            "https://example.com/path?keep=2"
        );
        // No query: unchanged.
        assert_eq!(
            clean_url("https://example.com/path#frag", &extra),
            "https://example.com/path#frag"
        );
    }

    #[test]
    fn cleans_markdown_and_punctuation() {
        let extra = vec![];
        assert_eq!(
            clean_text(
                "see [docs](https://example.com/a?utm_source=x) and https://example.com/b?fbclid=1.",
                &extra
            ),
            "see [docs](https://example.com/a) and https://example.com/b."
        );
        assert_eq!(
            clean_text("no links here (1 < 2)", &extra),
            "no links here (1 < 2)"
        );
    }

    #[test]
    fn both_directions() {
        let mut w = World::new();
        w.cfg.plugins.clear_urls.enabled = true;
        let (_, req) = w.request(
            &ClearUrls,
            "POST",
            "/channels/9/messages",
            r#"{"content":"look https://example.com/x?utm_campaign=c&id=7"}"#,
        );
        assert_eq!(
            req.body.unwrap().str_at(&["content"]),
            Some("look https://example.com/x?id=7")
        );
        assert!(req.body_changed);

        let d = w.dispatch(
            &ClearUrls,
            r#"{"op":0,"t":"MESSAGE_CREATE","d":{"id":"1","content":"https://example.com/a?fbclid=z&k=1","referenced_message":{"content":"https://example.com/b?gclid=2"}}}"#,
        );
        assert!(d.changed);
        assert_eq!(
            d.payload.str_at(&["d", "content"]),
            Some("https://example.com/a?k=1")
        );
        assert_eq!(
            d.payload.str_at(&["d", "referenced_message", "content"]),
            Some("https://example.com/b")
        );

        let res = w.response(
            &ClearUrls,
            "GET",
            "/channels/9/messages",
            r#"[{"id":"1","content":"https://example.com/a?utm_term=t&k=1"}]"#,
        );
        assert!(res.changed);
        assert_eq!(
            res.body.as_list()[0].str_at(&["content"]),
            Some("https://example.com/a?k=1")
        );
    }
}
