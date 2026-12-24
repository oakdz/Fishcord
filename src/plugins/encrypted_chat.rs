// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! End-to-end encrypted text in chosen chats (Equicord: InvisibleChat; Testcord: EncryptedMessage,
//! SecurecordOpossum). Discord stores and delivers only the encrypted form.
//!
//! Everyone in the chat shares a passphrase. The key is PBKDF2-HMAC-SHA256 over it, salted with the
//! channel ID; each message is sealed with ChaCha20-Poly1305, a random nonce and the channel ID as
//! associated data, so it can't be read, changed or moved to another chat without the passphrase.
//! There is no forward secrecy: whoever learns the passphrase can read earlier messages too.
//!
//! It fails closed. A message in an encrypted chat that can't be encrypted is refused, never sent
//! as it is.

use super::{Cx, Info, Plugin, Reply, Request, message_limit, message_route_channel, refuse};
use crate::val::Val;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use lru::LruCache;
use regex::Regex;
use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use std::num::{NonZeroU32, NonZeroUsize};
use std::sync::{LazyLock, Mutex, PoisonError};

pub struct EncryptedChat;

const MARK: char = '🔒';
const VERSION: u8 = 1;
/// OWASP's recommendation for PBKDF2-HMAC-SHA256.
const ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();

/// The passphrase of a chat. `Some("")` means the line has none, which must not be ignored.
fn passphrase(chats: &[String], channel: u64) -> Option<&str> {
    chats.iter().find_map(|line| {
        let line = line.trim();
        let (id, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        (id.parse() == Ok(channel)).then(|| rest.trim())
    })
}

/// Channel and passphrase → key.
type Keys = LruCache<(u64, String), [u8; 32]>;

/// Deriving a key takes a noticeable moment on purpose, so each is worked out once.
static KEYS: LazyLock<Mutex<Keys>> =
    LazyLock::new(|| Mutex::new(LruCache::new(NonZeroUsize::new(64).unwrap())));

fn key(channel: u64, passphrase: &str) -> LessSafeKey {
    let bytes = *KEYS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert((channel, passphrase.to_string()), || {
            let mut out = [0; 32];
            ring::pbkdf2::derive(
                ring::pbkdf2::PBKDF2_HMAC_SHA256,
                ROUNDS,
                format!("fishcord encrypted chat {channel}").as_bytes(),
                passphrase.as_bytes(),
                &mut out,
            );
            out
        });
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &bytes).expect("a 32 byte key"))
}

fn seal(channel: u64, passphrase: &str, text: &str) -> Option<String> {
    let mut nonce = [0; NONCE_LEN];
    SystemRandom::new().fill(&mut nonce).ok()?;
    let mut data = text.as_bytes().to_vec();
    key(channel, passphrase)
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(channel.to_be_bytes()),
            &mut data,
        )
        .ok()?;
    let mut message = vec![VERSION];
    message.extend_from_slice(&nonce);
    message.extend_from_slice(&data);
    Some(format!("{MARK}{}", URL_SAFE_NO_PAD.encode(message)))
}

fn open(channel: u64, passphrase: &str, token: &str) -> Option<String> {
    let mut message = URL_SAFE_NO_PAD.decode(token.strip_prefix(MARK)?).ok()?;
    if message.first() != Some(&VERSION) || message.len() <= 1 + NONCE_LEN {
        return None;
    }
    let (head, data) = message.split_at_mut(1 + NONCE_LEN);
    let nonce = Nonce::try_assume_unique_for_key(&head[1..]).ok()?;
    let plain = key(channel, passphrase)
        .open_in_place(nonce, Aad::from(channel.to_be_bytes()), data)
        .ok()?;
    String::from_utf8(plain.to_vec()).ok()
}

/// An encrypted message. The shortest one holds a version, a nonce, one byte and a tag.
static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"🔒[A-Za-z0-9_-]{40,}").unwrap());

impl Plugin for EncryptedChat {
    fn info(&self) -> Info {
        Info {
            id: "encrypted_chat",
            name: "Encrypted Chat",
            vencord: "InvisibleChat, EncryptedMessage, SecurecordOpossum",
            about: "Encrypt message text in chosen chats, so only people with the passphrase can read it.",
            tags: &["privacy", "chat"],
        }
    }
    fn checks_final(&self) -> bool {
        true
    }
    fn on_final(&self, cx: &mut Cx, req: &mut Request) -> Option<Reply> {
        let channel = message_route_channel(&req.route)?;
        let pass = passphrase(&cx.cfg.plugins.encrypted_chat.chats, channel)?;
        if pass.is_empty() {
            return Some(refuse("this encrypted chat has no passphrase yet."));
        }
        let Some(body) = req.body.as_mut().filter(|b| matches!(b, Val::Map(_))) else {
            return Some(refuse("it was sent in a form Fishcord can't encrypt."));
        };
        let text = match body.get("content") {
            // Only files or a sticker: there is no text to protect.
            None | Some(Val::Null) => return None,
            Some(v) => match v.as_str() {
                Some("") => return None,
                Some(text) => text,
                None => return Some(refuse("it was sent in a form Fishcord can't encrypt.")),
            },
        };
        let Some(sealed) = seal(channel, pass, text) else {
            return Some(refuse("encryption failed."));
        };
        if sealed.chars().count() > message_limit(cx.account) {
            return Some(refuse("it is too long once encrypted. Send it in parts."));
        }
        body.set("content", Val::Str(sealed));
        req.body_changed = true;
        None
    }
    fn reads_messages(&self) -> bool {
        true
    }
    fn on_message(&self, cx: &mut Cx, msg: &mut Val) -> bool {
        let Some(channel) = msg.id_at(&["channel_id"]) else {
            return false;
        };
        let pass = match passphrase(&cx.cfg.plugins.encrypted_chat.chats, channel) {
            None | Some("") => return false,
            Some(pass) => pass,
        };
        let own = cx.account.is_me(msg.id_at(&["author", "id"]));
        msg.edit_str("content", |text| {
            if TOKEN.is_match(text) {
                return TOKEN
                    .replace_all(text, |c: &regex::Captures| {
                        open(channel, pass, &c[0]).unwrap_or_else(|| {
                            format!("{MARK} *can't be decrypted with your passphrase*")
                        })
                    })
                    .into_owned();
            }
            // Someone without Fishcord, or with it switched off. Better to know.
            if text.is_empty() || own {
                text.to_string()
            } else {
                format!("{text}\n-# ⚠ not encrypted")
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::World;

    fn world(chats: &[&str]) -> World {
        let mut w = World::new();
        w.account.user_id = Some(1);
        w.cfg.plugins.encrypted_chat.chats = chats.iter().map(|c| c.to_string()).collect();
        w
    }

    fn send(w: &mut World, method: &str, channel: u64, body: &str) -> (Option<Reply>, String) {
        let route = match method {
            "POST" => format!("/channels/{channel}/messages"),
            _ => format!("/channels/{channel}/messages/1"),
        };
        let (reply, req) = w.request(&EncryptedChat, method, &route, body);
        let text = req
            .body
            .unwrap()
            .str_at(&["content"])
            .unwrap_or("")
            .to_string();
        (reply, text)
    }

    fn receive(w: &mut World, channel: u64, author: u64, text: &str) -> String {
        let msg = serde_json::json!({"op":0,"t":"MESSAGE_CREATE","d":{
            "id":"5","channel_id":channel.to_string(),"content":text,"author":{"id":author.to_string()}}});
        let d = w.dispatch(&EncryptedChat, &msg.to_string());
        d.payload.str_at(&["d", "content"]).unwrap().to_string()
    }

    #[test]
    fn only_the_right_passphrase_in_the_right_chat_opens_it() {
        let mut me = world(&["7 correct horse"]);
        let (reply, sealed) = send(&mut me, "POST", 7, r#"{"content":"שלום 🐟"}"#);
        assert!(reply.is_none());
        assert!(sealed.starts_with(MARK) && !sealed.contains("שלום"));
        let (_, again) = send(&mut me, "POST", 7, r#"{"content":"שלום 🐟"}"#);
        assert_ne!(sealed, again, "every message has its own nonce");

        assert_eq!(receive(&mut me, 7, 9, &sealed), "שלום 🐟");
        assert_eq!(
            receive(&mut me, 7, 1, &sealed),
            "שלום 🐟",
            "your own as well"
        );
        let mut stranger = world(&["7 wrong horse"]);
        assert!(receive(&mut stranger, 7, 9, &sealed).contains("can't be decrypted"));
        // Copied into another chat with the same passphrase, it doesn't open.
        assert_eq!(open(8, "correct horse", &sealed), None);
        // Nor after a single character changed.
        let mut bent: Vec<char> = sealed.chars().collect();
        let last = bent.len() - 3;
        bent[last] = if bent[last] == 'A' { 'B' } else { 'A' };
        assert_eq!(
            open(7, "correct horse", &bent.iter().collect::<String>()),
            None
        );
        // Other chats are not touched.
        assert_eq!(send(&mut me, "POST", 8, r#"{"content":"x"}"#).1, "x");
        assert_eq!(receive(&mut me, 8, 9, &sealed), sealed);
    }

    #[test]
    fn edits_are_encrypted_and_plain_messages_marked() {
        let mut w = world(&["7 correct horse"]);
        let (_, sealed) = send(&mut w, "PATCH", 7, r#"{"content":"v2"}"#);
        assert_eq!(open(7, "correct horse", &sealed).as_deref(), Some("v2"));
        assert_eq!(receive(&mut w, 7, 9, "hi"), "hi\n-# ⚠ not encrypted");
        assert_eq!(receive(&mut w, 7, 1, "hi"), "hi");
        assert_eq!(receive(&mut w, 7, 9, ""), "");
    }

    #[test]
    fn refuses_what_it_cannot_encrypt() {
        let mut w = world(&["7 correct horse", "8"]);
        let long = serde_json::json!({ "content": "x".repeat(1900) }).to_string();
        for (channel, body) in [
            (7, long.as_str()),
            (7, r#"{"content":5}"#),
            (7, "[]"),
            (8, r#"{"content":"x"}"#),
        ] {
            let (reply, req) = w.request(
                &EncryptedChat,
                "POST",
                &format!("/channels/{channel}/messages"),
                body,
            );
            assert_eq!(reply.map(|r| r.status), Some(400), "{body:.20}");
            assert!(!req.body_changed);
        }
        // Bodies that aren't JSON (old-style uploads) arrive here as None.
        let mut req = Request {
            method: "POST".into(),
            route: "/channels/7/messages".into(),
            body: None,
            body_changed: false,
        };
        assert!(super::super::before_sending(&EncryptedChat, &mut w.cx(), &mut req).is_some());
        // A file without text is fine.
        assert!(
            send(
                &mut w,
                "POST",
                7,
                r#"{"content":"","attachments":[{"id":"0"}]}"#
            )
            .0
            .is_none()
        );
    }
}
