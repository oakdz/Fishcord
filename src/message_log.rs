// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! Reads what the message logger saved, for `fishcord log` and the Messages page.

use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::SystemTime;

/// How much of a big log the window reads; the newest entries are at the end.
const TAIL: u64 = 512 * 1024;

pub struct Entry {
    /// Local time.
    pub time: String,
    pub author: String,
    pub place: String,
    pub edited: bool,
    pub content: String,
    pub was: String,
    pub attachments: usize,
}

#[derive(Default)]
pub struct Log {
    pub entries: Vec<Entry>,
    seen: Option<(SystemTime, u64)>,
}

impl Log {
    /// Read the file again if it changed.
    pub fn refresh(&mut self, path: &Path) {
        let stamp = std::fs::metadata(path)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        if stamp == self.seen {
            return;
        }
        self.seen = stamp;
        self.entries = tail(path, TAIL).map(|t| parse(&t)).unwrap_or_default();
    }
}

/// Every entry, newest first.
pub fn read(path: &Path) -> std::io::Result<Vec<Entry>> {
    match tail(path, u64::MAX) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        r => r.map(|t| parse(&t)),
    }
}

fn tail(path: &Path, max: u64) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let skip = len.saturating_sub(max);
    file.seek(SeekFrom::Start(skip))?;
    let mut bytes = Vec::new();
    file.take(max).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // The first line is most likely cut in half.
    Ok(match (skip, text.split_once('\n')) {
        (1.., Some((_, rest))) => rest.to_string(),
        _ => text,
    })
}

/// `2026-12-24T10:00:00Z` as a local date and time.
fn local(utc: &str) -> String {
    match chrono::DateTime::parse_from_rfc3339(utc) {
        Ok(t) => t
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
        Err(_) => utc.to_string(),
    }
}

/// Newest first.
fn parse(text: &str) -> Vec<Entry> {
    text.lines()
        .rev()
        .filter_map(|line| {
            let v: Value = serde_json::from_str(line).ok()?;
            let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
            Some(Entry {
                time: local(&s("time")),
                author: Some(s("author"))
                    .filter(|a| !a.is_empty())
                    .unwrap_or_else(|| "Unknown".into()),
                place: Some(s("guild"))
                    .filter(|g| !g.is_empty())
                    .unwrap_or_else(|| "Direct message".into()),
                edited: s("kind") == "edited",
                content: s("content"),
                was: s("was"),
                attachments: v["attachments"].as_array().map_or(0, Vec::len),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_first_and_broken_lines_skipped() {
        let e = parse(concat!(
            r#"{"time":"2026-12-24T10:00:00Z","kind":"deleted","guild":"Reef","author":"Coral","content":"hi","was":null,"attachments":["x"]}"#,
            "\n{broken\n",
            r#"{"time":"2026-12-24T11:00:00Z","kind":"edited","guild":null,"author":"Kelp","content":"new","was":"old","attachments":[]}"#,
            "\n"
        ));
        assert_eq!(e.len(), 2);
        assert!(e[0].edited && e[0].was == "old" && e[0].place == "Direct message");
        assert!(!e[1].edited && e[1].attachments == 1);
        // Whatever the time zone, it is a date and a time to the minute.
        assert_eq!(e[1].time.len(), "2026-12-24 10:00".len());
        assert_eq!(local("yesterday"), "yesterday");
    }
}
