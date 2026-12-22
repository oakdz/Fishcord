# Fishcord Plugins

Fishcord changes Discord's network traffic in three places. Every host that isn't Discord's API or gateway is tunnelled through untouched, so media, voice and third-party sites never see the CA.

| Layer | What it touches | Works with |
| --- | --- | --- |
| **REST request** | API requests on their way to Discord; can be rewritten or answered locally | any client, Phoenix included |
| **REST response** | API JSON responses on their way back; body and status can be rewritten | any client, Phoenix included |
| **Gateway** | server → client dispatches (`MESSAGE_CREATE`, `TYPING_START`, …) and client → server payloads (presence, …) | any client using `HTTPS_PROXY` / `ALL_PROXY` |

Everything is decoded into one `Val` type, whether the connection uses JSON or Erlang ETF, so a plugin is written once and never depends on the client build.

## Shipped plugins

| Id | Upstream | Default | Hooks | Notes |
| --- | --- | --- | --- | --- |
| `no_track` | NoTrack | on | request | `POST /science`, `/track`, `/metrics`, `/metrics/v2`, `/error-reporting-proxy/*` → `204`. |
| `silent_typing` | SilentTyping | off | request | `POST /channels/*/typing` → `204`. |
| `unindent` | Unindent | off | request | Removes shared indentation inside fenced code blocks of `POST/PATCH /channels/*/messages*`. |
| `message_logger` | MessageLogger | off | response, dispatch | Caches recent messages (history + live events). `MESSAGE_DELETE` becomes a `MESSAGE_UPDATE` with a `-# 🗑 deleted` line; edits get `-# ✏ was: …` history. Bulk deletes keep every known message. Appends JSONL to `logs/messages.jsonl` (mode `0600`). |
| `fake_nitro` | FakeNitro | off | request, response, dispatch | Rewrites `<:name:id>` emoji the account can't use in that server into markdown image links; spoofs `premium_type = 2` on READY, USER_UPDATE and `GET /users/@me` when `unlock_pickers` is on and the real tier is 0. |
| `relationship_notifier` | RelationshipNotifier | off | dispatch | Notifications for unfriend, cancelled/declined friend request, server removal (`GUILD_DELETE`, not `unavailable` outages), group removal. Ignores your own requests. |
| `game_activity_toggle` | GameActivityToggle | off | send | Strips `type = 0` (Playing) from outbound presence (op 3). |
| `silent_read` | SilentRead | off | request | Swallows `POST /channels/*/messages/*/ack`, `/read-states/ack-bulk`, `/channels/*/messages/ack` with `204`. |
| `original_images` | FixImagesQuality | off | response, dispatch | Walks JSON trees and sets `proxy_url = url` whenever `url` is on `cdn.discordapp.com`, `media.discordapp.net` or `images-ext-*.discordapp.net`. Covers attachments and embed media in live messages and REST history. |
| `clear_urls` | ClearURLs | off | request, response, dispatch | Cleans URLs in sent/edited messages and in received messages/history. Built-in list: `utm_*`, `fbclid`, `gclid`, `dclid`, `gbraid`, `wbraid`, `msclkid`, `twclid`, `ttclid`, `yclid`, `igshid`, `igsh`, `mc_cid`, `mc_eid`, `_hsenc`, `_hsmi`, `hsCtaTracking`, `vero_id`, `vero_conv`, `srsltid`, `mkt_tok`, `oly_anon_id`, `oly_enc_id`, `_openstat`, `rb_clickid`, `s_cid`, `spm`, `scm`, `ref_src`, `ref_url`; YouTube: `si`, `feature`, `pp`, `ab_channel`; Spotify: `si`. Extend with `plugins.clear_urls.extra_params`. |
| `no_quests` | Questify | off | request, dispatch | `GET /quests/@me` → `{"quests":[]}`; quest writes → `204`; drops `QUEST_*` / `QUESTS_*` gateway events. |
| `presence_tweaks` | GameActivityToggle / CustomIdle | off | send | `status` overrides online/idle/dnd/invisible; `hide_spotify` (type 2), `hide_watching` (type 3), `hide_custom_status` (type 4). |
| `keyword_notify` | KeywordNotify | off | dispatch | Substring or regex matching on incoming `MESSAGE_CREATE`, own/bot filtering, per-keyword cooldown, desktop notification with author, place and snippet. |
| `silent_mentions` | SilentMessageToggle | off | request | Rewrites `allowed_mentions` on message create/edit: removes blocked entries from `parse`, clears `roles`/`users`, sets `replied_user = false`. |
| `fake_badges` | BadgeSpoofer | off | response, dispatch | Applies a `public_flags` bitmask (OR with real flags by default, or replace) to your own user in READY, USER_UPDATE, `GET /users/@me` and `GET /users/{me}`. |
| `no_embeds` | NoEmbed | off | response, dispatch | Empties `embeds` arrays in live messages, referenced messages and REST history/pins/search. |
| `hide_typing` | TypingTweaks | off | dispatch | Drops incoming `TYPING_START`. |

## Settings reference

All settings live in `config.toml` under `[plugins.<id>]` and can be changed with `fishcord config set`. Changes reload every 2 seconds. Presence-affecting plugins (`game_activity_toggle`, `presence_tweaks`) re-send your last presence immediately if the result changed; other gateway plugins apply on the next event or after a reconnect (Ctrl+R in Discord).

Most useful fields:

- `message_logger`: `ignore_self`, `ignore_bots`, `show_edits`, `show_deleted`, `cache_size`, `write_log`.
- `fake_nitro`: `unlock_pickers`, `emoji_size`, `hyperlinks`.
- `relationship_notifier`: `friends`, `friend_requests`, `servers`, `groups`.
- `original_images`: `rewrite_gateway`, `rewrite_rest`.
- `clear_urls`: `clean_outgoing`, `clean_incoming`, `extra_params` (array of names).
- `no_quests`: `hide_api`, `drop_events`.
- `presence_tweaks`: `status` (`""`, `online`, `idle`, `dnd`, `invisible`), `hide_spotify`, `hide_watching`, `hide_custom_status`.
- `keyword_notify`: `keywords` (array), `use_regex`, `case_sensitive`, `ignore_self`, `ignore_bots`, `cooldown_secs`. Invalid regexes are skipped.
- `silent_mentions`: `block_everyone` (covers `@here`), `block_roles`, `block_users`, `block_reply_ping`.
- `fake_badges`: `flags` (integer), `keep_real` (OR with the real mask when true; replace when false).

### `fake_badges` flag values

| Bit | Value | Badge |
| --- | --- | --- |
| `1 << 0` | 1 | Discord Staff |
| `1 << 1` | 2 | Partner |
| `1 << 2` | 4 | HypeSquad Events |
| `1 << 3` | 8 | Bug Hunter Level 1 |
| `1 << 6` | 64 | HypeSquad Bravery |
| `1 << 7` | 128 | HypeSquad Brilliance |
| `1 << 8` | 256 | HypeSquad Balance |
| `1 << 9` | 512 | Early Supporter |
| `1 << 14` | 16384 | Bug Hunter Level 2 |
| `1 << 17` | 131072 | Verified Bot / Verified Developer |
| `1 << 22` | 4194304 | Active Developer |

Combine with OR: `fishcord config set plugins.fake_badges.flags 576` (Bravery + Early Supporter).

## Writing a plugin

1. Add a settings struct to `src/config.rs` (with `#[serde(default)]` and a manual `Default`), and a field to `Plugins`.
2. Add `src/plugins/<id>.rs` with `impl Plugin for MyPlugin`.
3. Register `Box::new(my_plugin::MyPlugin)` in `plugins::all()`.
4. Add unit tests next to the plugin using `plugins::testing::World` (`dispatch`, `request`, `response`, `observe_response`).

Minimal example:

```rust
use super::{Cx, Info, Plugin, Request};
use crate::val::Val;

pub struct Shout;

impl Plugin for Shout {
    fn info(&self) -> Info {
        Info {
            id: "shout",
            name: "Shout",
            vencord: "-",
            about: "Uppercases everything you send.",
            tags: &["chat", "fun"],
        }
    }
    fn wants_request(&self, method: &str, route: &str) -> bool {
        super::is_message_write(method, route)
    }
    fn on_request(&self, _cx: &mut Cx, req: &mut Request) -> Option<super::Reply> {
        let body = req.body.as_mut()?;
        let text = body.str_at(&["content"])?.to_uppercase();
        body.set("content", Val::Str(text));
        req.body_changed = true;
        None
    }
}
```

Notes:

- `wants_request` / `wants_response` / `uses_gateway` decide whether the proxy parses a body at all; keep them narrow.
- `on_request` returns `Some(Reply)` to answer locally (`Reply::no_content()` or `Reply::json(val)`).
- `on_response` takes `&mut Response`; set `res.changed = true` after editing `res.body` (or use `res.replace(status, body)`).
- `on_dispatch` can set `d.changed`, call `d.rewrite(event, data)`, push follow-up payloads via `d.extra`, or drop the event with `d.drop = true`.
- `on_send` gets every client → server gateway payload; return `true` only if you changed it.
- `walks`: `plugins::walk_val` visits every JSON value in a tree, used by `original_images`, `clear_urls` and `no_embeds`.
- Never log message content, tokens or auth headers.

## Testing

```sh
cargo test            # 56 unit tests: codecs, CA constraints, config, every plugin
cargo clippy --all-targets
fishcord selftest     # live proxy test against discord.com + gateway.discord.gg (no login)
```

`selftest` runs a proxy on a spare port, trusts only Fishcord's CA, fetches `/api/v10/gateway` through it, and round-trips HELLO over every gateway combination: JSON/ETF × zlib-stream/zstd-stream/none.

## Access gate

Phoenix's client access gate is a read function that returns `2` for "no gate" (and `1` for blocked). Fishcord locates it ahead of launch and opens it without touching the binary on disk:

1. `src/gate.rs` parses the ELF64 program headers, finds the gate diagnostic literal (`desktop_access_gate_blocked` or `access gate shown blocked`), finds the RIP-relative load of that literal, and scans around it for a `call` whose return is compared with `2`.
2. `launch` sets `LD_PRELOAD=<data dir>/libfishcord_gate.so`, `FISHCORD_GATE_RVA=<rva>` and `FISHCORD_GATE_EXE=<client>`.
3. `libfishcord_gate.so`'s constructor checks `/proc/self/exe` against `FISHCORD_GATE_EXE` (so helper processes are ignored), maps the RVA through the main executable's load bias, makes the page writable and writes `B0 02 C3` (`mov al, 2; ret`).

Run `fishcord gate` to see the located RVA, literal, call site and original bytes. `FISHCORD_GATE_QUIET=1` silences the `[fishcord-gate] access gate open` line; `FISHCORD_GATE_LIB` overrides the shim path. Only Linux x86-64 ELF Phoenix builds are supported; unsupported builds log a warning and launch with their shipped gate.
