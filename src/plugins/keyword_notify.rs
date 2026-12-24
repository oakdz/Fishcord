// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Desktop notifications when a message contains one of your keywords (Vencord: KeywordNotify).
//!
//! The proxy sees every incoming `MESSAGE_CREATE` before the client does, so it can watch for words
//! or regular expressions even in busy servers where the client would not notify you. Each keyword
//! has its own cooldown so one conversation does not turn into a notification storm.

use super::{Cx, Dispatch, Info, Plugin, words};
use crate::config::KeywordNotify as Settings;
use crate::val::Val;
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

pub struct KeywordNotify {
    last: Mutex<HashMap<String, Instant>>,
}

impl Default for KeywordNotify {
    fn default() -> Self {
        KeywordNotify {
            last: Mutex::new(HashMap::new()),
        }
    }
}

/// The first keyword found in `content`, if any.
pub fn matching_keyword(content: &str, o: &Settings) -> Option<String> {
    words::find(&o.keywords, o.use_regex, o.case_sensitive, content).map(str::to_string)
}

impl KeywordNotify {
    /// Check a message and apply the cooldown. Returns the notification's (title, body).
    fn notice_for(&self, cx: &Cx, data: &Val) -> Option<(String, String)> {
        let o = &cx.cfg.plugins.keyword_notify;
        let author = data.get("author");
        let author_id = data.id_at(&["author", "id"]);
        if o.ignore_self && cx.account.is_me(author_id) {
            return None;
        }
        if o.ignore_bots && author.and_then(|a| a.at(&["bot"])).and_then(Val::as_bool) == Some(true)
        {
            return None;
        }
        let content = data.str_at(&["content"])?;
        let watched =
            author_id.is_some_and(|id| o.users.iter().any(|u| u.trim().parse() == Ok(id)));
        let kw = match matching_keyword(content, o) {
            Some(kw) => Some(kw),
            None if watched => None,
            None => return None,
        };
        let who = author_id
            .map(|id| cx.account.name_of(id))
            .unwrap_or_else(|| "someone".into());
        let place = data
            .id_at(&["channel_id"])
            .map(|c| cx.account.place_of(c))
            .unwrap_or_else(|| "a channel".into());
        let body = format!("{who} in {place}: {}", words::snippet(content, 160));
        // The cooldown keeps a word from flooding you, not someone you asked to hear from.
        let Some(kw) = kw.filter(|_| !watched) else {
            return Some((format!("Message from {who}"), body));
        };
        let now = Instant::now();
        let cooldown = Duration::from_secs(o.cooldown_secs);
        {
            let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(prev) = last.get(&kw.to_lowercase())
                && now.duration_since(*prev) < cooldown
            {
                return None;
            }
            last.insert(kw.to_lowercase(), now);
            last.retain(|_, t| now.duration_since(*t) < Duration::from_secs(3600));
        }
        Some((format!("Keyword: {kw}"), body))
    }
}

impl Plugin for KeywordNotify {
    fn info(&self) -> Info {
        Info {
            id: "keyword_notify",
            name: "Keyword Notify",
            vencord: "KeywordNotify, MessageNotifier",
            about: "Notify you about messages with your keywords, or from people you choose.",
            tags: &["notifications", "chat"],
        }
    }
    fn on_dispatch(&self, cx: &mut Cx, d: &mut Dispatch) {
        if d.event() != Some("MESSAGE_CREATE") {
            return;
        }
        let Some(data) = d.payload.get("d").cloned() else {
            return;
        };
        if let Some((title, body)) = self.notice_for(cx, &data) {
            crate::notify::desktop(&title, &body);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::{World, j};

    fn settings() -> Settings {
        Settings {
            enabled: true,
            keywords: vec!["fish".into(), "release\\s+\\d+".into()],
            use_regex: false,
            case_sensitive: false,
            ignore_self: true,
            ignore_bots: true,
            cooldown_secs: 60,
            users: Vec::new(),
        }
    }

    #[test]
    fn matches_substrings_and_regex() {
        let mut o = settings();
        assert_eq!(
            matching_keyword("hello FISH there", &o).as_deref(),
            Some("fish")
        );
        assert!(matching_keyword("nothing", &o).is_none());
        o.use_regex = true;
        assert_eq!(
            matching_keyword("release 42 is out", &o).as_deref(),
            Some("release\\s+\\d+")
        );
        assert!(matching_keyword("release soon", &o).is_none());
    }

    #[test]
    fn ignores_self_bots_and_respects_cooldown() {
        let mut w = World::new();
        w.cfg.plugins.keyword_notify = settings();
        w.account
            .track("READY", &j(r#"{"user":{"id":"1","username":"me"}}"#));
        let p = KeywordNotify::default();
        let msg = |author: &str, bot: bool, text: &str| {
            let bot = if bot { r#","bot":true"# } else { "" };
            j(&format!(
                r#"{{"id":"9","channel_id":"5","content":"{text}","author":{{"id":"{author}","username":"u{author}"{bot}}}}}"#
            ))
        };
        // Own message: ignored.
        assert!(p.notice_for(&w.cx(), &msg("1", false, "fish")).is_none());
        // Bot message: ignored.
        assert!(p.notice_for(&w.cx(), &msg("2", true, "fish")).is_none());
        // Normal message matches and fires once.
        let n = p
            .notice_for(&w.cx(), &msg("2", false, "I caught a fish"))
            .unwrap();
        assert!(n.0.contains("fish"));
        assert!(n.1.contains("I caught a fish"));
        // Cooldown blocks a second one immediately.
        assert!(
            p.notice_for(&w.cx(), &msg("2", false, "another fish"))
                .is_none()
        );
    }

    #[test]
    fn people_you_watch_always_get_through() {
        let mut w = World::new();
        w.cfg.plugins.keyword_notify = settings();
        w.cfg.plugins.keyword_notify.users = vec!["2".into()];
        w.account.user_id = Some(1);
        w.account.user_names.insert(2, "Eel".into());
        let p = KeywordNotify::default();
        let msg = |author: &str, text: &str| {
            j(&format!(
                r#"{{"id":"9","channel_id":"5","content":"{text}","author":{{"id":"{author}"}}}}"#
            ))
        };
        for text in ["no match", "fish", "fish"] {
            let n = p.notice_for(&w.cx(), &msg("2", text)).unwrap();
            assert_eq!(n.0, "Message from Eel");
        }
        assert!(p.notice_for(&w.cx(), &msg("3", "no match")).is_none());
        // They didn't use up the cooldown of the word.
        assert!(p.notice_for(&w.cx(), &msg("3", "fish")).is_some());
    }
}
