# Fishcord Plugins

Fishcord changes Discord's network traffic in three places. Every host that isn't Discord's API or gateway is tunnelled through untouched, so media, voice and third-party sites never see the CA.

| Layer | What it touches | Works with |
| --- | --- | --- |
| **REST request** | API requests on their way to Discord; can be rewritten or answered locally | any client, Phoenix included |
| **REST response** | API JSON responses on their way back; body and status can be rewritten | any client, Phoenix included |
| **Gateway** | server → client dispatches (`MESSAGE_CREATE`, `TYPING_START`, …) and client → server payloads (presence, …) | any client using `HTTPS_PROXY` / `ALL_PROXY` |

Everything is decoded into one `Val` type, whether the connection uses JSON or Erlang ETF, so a plugin is written once and never depends on the client build.

## Shipped plugins

| Plugin | Does | Counterpart |
| --- | --- | --- |
| **Privacy** | | |
| `no_track` (on by default) | Block Discord's analytics and crash reports. | NoTrack |
| `silent_typing` | Hide your typing indicator from others. | SilentTyping |
| `silent_read` | Don't send read receipts when you open a channel or DM. | SilentRead |
| `strip_invisible` | Remove hidden characters that can track copied text, sent and received. | ZeroWidthSanitizer |
| `clear_urls` | Strip tracking parameters like utm_source and fbclid from links in messages. | ClearURLs |
| `anonymise_files` | Give files you upload a neutral name, keeping the extension. | AnonymiseFileNames |
| **Messages you send** | | |
| `normalize_links` | Turn canary and PTB message links into normal ones, sent and received. | NormalizeMessageLinks |
| `unindent` | Strip shared indentation from code blocks you send. | Unindent |
| `text_replace` | Replace words in messages you send, using your own list. | TextReplace, Abbreviation, ProfanityFilter |
| `polish_wording` | Fix capitals and missing apostrophes in messages you send. | PolishWording, Grammar, WriteUpperCase |
| `text_style` | Send messages in small caps, bold, fullwidth, 1337, UwU and other styles. | SmallCaps, BoldText, VaporwaveText, ClapText, SpaceOut, LeetText, TalkInReverse, Annoiler, Nyaaa |
| `embeddable_links` | Swap X, TikTok and Instagram links you send for versions that play in Discord. | EmbeddedURLs |
| `signature` | Add a line of your own under every message you send. | Signature, SentFromMyUname |
| `fake_nitro` | Send any emoji without Nitro as linked images and unlock emoji pickers. | FakeNitro |
| `silent_messages` | Send messages as @silent, so nobody gets a push notification. | SilentMessageToggle |
| `silent_mentions` | Keep @everyone, role, user and reply mentions as text without pinging anyone. | SilentMessageToggle |
| **Messages you receive** | | |
| `no_blocked_messages` | Drop new messages and typing from people you've blocked, without a trace. | NoBlockedMessages |
| `hide_typing` | Don't show other people's typing indicators. | TypingTweaks |
| `message_logger` | Keep deleted messages visible, show edit history and save both to disk. | MessageLogger |
| `block_keywords` | Hide messages that contain words you choose. | BlockKeywords |
| `hide_users` | Hide messages and typing from chosen people without blocking them. | ClientSideBlock |
| `show_spam` | Show messages Discord hides because the sender is a "likely spammer". | ILoveSpam |
| `reveal_spoilers` | Show spoiler text and files right away. | RevealAllSpoilers |
| `hide_edited` | Don't show "(edited)" after messages. | NoEditedTimestamp |
| `rickroll_warning` | Mark links that lead to well-known rickrolls. | AntiRickroll |
| `content_warning` | Put messages with words you choose behind a spoiler, files included. | ContentWarning, TriggerWarning |
| **Media** | | |
| `sticker_blocker` | Hide all stickers, or only the ones you list. | StickerBlocker |
| `no_embeds` | Remove link embeds from incoming messages and message history. | NoEmbed |
| `original_images` | Load attachments and embed media at their original quality instead of resized proxies. | FixImagesQuality |
| **Notifications** | | |
| `ghost_ping` | Notify you when someone deletes a message that pinged you. | GhostPingAlert |
| `relationship_notifier` | Notify you when you're unfriended or removed from a server or group. | RelationshipNotifier |
| `keyword_notify` | Send a desktop notification when an incoming message contains one of your keywords. | KeywordNotify |
| `ignore_calls` | Don't ring for calls from chosen DMs and groups, or from anyone. | IgnoreCalls |
| `anti_ping` | Stop @everyone, role mentions or chosen people from pinging you. | AntiPing, SilenceUsers |
| **Your status** | | |
| `auto_dnd` | Appear as Do Not Disturb while you're playing a game. | AutoDNDWhilePlaying |
| `game_activity_toggle` | While on, your status doesn't show the game you're playing. | GameActivityToggle |
| `presence_tweaks` | Force a status and hide Spotify, custom status or chosen games and apps. | IgnoreActivities, SpotifyActivityToggle |
| `custom_rpc` | Show an activity of your own on your profile. | CustomRPC |
| **Appearance** | | |
| `no_quests` | Hide Discord Quests and stop the client enrolling in or tracking them. | Questify |
| `fake_badges` | Show custom badge flags on your own profile. | ClientSideBadges |
| `declutter` | Remove other people's profile themes, decorations, nameplates, name fonts and server tags. | NoProfileThemes, Declutter, JunkCleanup |
| `clean_channel_names` | Remove emoji and decoration from channel names. Turn it off before renaming channels. | CleanChannelName |

Details that aren't obvious:

- **Order.** Plugins run in the order of `plugins::all()`. Alerts and blocking come before `message_logger`, which turns a deletion into an edit; everything that changes how a message looks comes after it. For what you send, `signature` and `fake_nitro` run last so nothing restyles them.
- **Length.** If an edit by a plugin would push a message over Discord's limit (2000 characters, 4000 with Nitro), that edit is skipped, so the message still goes out.
- **Prose only.** `text_replace`, `polish_wording` and `text_style` leave code, links, mentions and emoji alone.
- **Your own messages** are left alone by `content_warning`, `reveal_spoilers`, `rickroll_warning` and `block_keywords`. A change to them would show up in the edit box and be sent when you edit.
- **Status.** Presence plugins also change the status sent while connecting, so a hidden game doesn't flash up on every start.
- `message_logger` appends to `logs/messages.jsonl` (mode `0600`). Bulk deletes keep every known message.
- `relationship_notifier` ignores things you did yourself, blocking a friend included, and server outages.
- `embeddable_links` sends your links to sites run by other people. Empty a host to keep those links.
- `clean_channel_names` changes what you see, not the server. Turn it off before renaming channels, or you may save the cleaned name.
- `strip_invisible` keeps single joiners and direction marks, which emoji, Hebrew, Arabic, Persian and Hindi need.

## Settings reference

All settings live in `config.toml` under `[plugins.<id>]`. Change them in the window, or with `fishcord config set plugins.<id>.<option> <value>`. Every plugin also has `enabled`.

| Option | Default | Meaning |
| --- | --- | --- |
| `anonymise_files.mode` | `"random"` | New name |
| `anonymise_files.fixed_name` | `"file"` | Name to use when fixed |
| `clear_urls.clean_outgoing` | `true` | Links I send |
| `clear_urls.clean_incoming` | `true` | Links I receive |
| `clear_urls.extra_params` | `[]` | Extra parameters to strip. One per line, for example mc_eid. |
| `text_replace.rules` | `[]` | Replacements. One per line: brb => be right back |
| `text_replace.whole_words` | `true` | Only replace whole words |
| `text_replace.case_sensitive` | `false` | Match upper and lower case exactly |
| `text_replace.use_regex` | `false` | Treat the left side as a regular expression. Use $1, $2 for groups. |
| `polish_wording.capitalize` | `true` | Start sentences with a capital |
| `polish_wording.apostrophes` | `true` | Add missing apostrophes (dont, im) |
| `polish_wording.period` | `false` | End with a full stop |
| `text_style.style` | `"smallcaps"` | Style |
| `embeddable_links.twitter` | `"fxtwitter.com"` | Host for X and Twitter links |
| `embeddable_links.tiktok` | `"tnktok.com"` | Host for TikTok links |
| `embeddable_links.instagram` | `"kkinstagram.com"` | Host for Instagram links |
| `embeddable_links.reddit` | `""` | Host for Reddit links |
| `embeddable_links.bluesky` | `""` | Host for Bluesky links. Leave a host empty to keep those links. These sites are run by other people and see what is opened through them. |
| `signature.text` | `""` | Text to add |
| `signature.small` | `true` | Use small grey text |
| `silent_messages.dms` | `true` | In direct messages |
| `silent_messages.servers` | `true` | In servers |
| `silent_mentions.block_everyone` | `true` | Don't ping @everyone or @here |
| `silent_mentions.block_roles` | `true` | Don't ping roles |
| `silent_mentions.block_users` | `true` | Don't ping people I mention |
| `silent_mentions.block_reply_ping` | `true` | Don't ping the person I reply to |
| `fake_nitro.unlock_pickers` | `true` | Offer every emoji in the picker |
| `fake_nitro.emoji_size` | `48` | Emoji size in pixels |
| `fake_nitro.hyperlinks` | `true` | Send the emoji name as the link text |
| `message_logger.show_deleted` | `true` | Keep deleted messages visible in the channel. When off, they are only saved to the log. |
| `message_logger.show_edits` | `true` | Show earlier versions under edited messages |
| `message_logger.ignore_self` | `true` | Skip my own messages |
| `message_logger.ignore_bots` | `false` | Skip bots |
| `message_logger.write_log` | `true` | Save to the message log |
| `message_logger.cache_size` | `5000` | Messages to remember. A deleted message can only be shown if it was remembered first. |
| `block_keywords.keywords` | `[]` | Hide messages containing. One word or phrase per line. |
| `block_keywords.use_regex` | `false` | Treat them as regular expressions |
| `block_keywords.case_sensitive` | `false` | Match upper and lower case exactly |
| `block_keywords.ignore_friends` | `true` | Never hide messages from friends |
| `hide_users.users` | `[]` | User IDs to hide. One per line. They aren't blocked and can't tell. |
| `content_warning.words` | `[]` | Put messages containing these behind a spoiler. One word or phrase per line. |
| `sticker_blocker.stickers` | `[]` | Sticker IDs to hide. One per line. Leave empty to hide all stickers. |
| `original_images.rewrite_gateway` | `true` | Live messages |
| `original_images.rewrite_rest` | `true` | History, pins and search |
| `keyword_notify.keywords` | `[]` | Words or phrases to watch for. One per line. |
| `keyword_notify.use_regex` | `false` | Treat them as regular expressions |
| `keyword_notify.case_sensitive` | `false` | Match upper and lower case exactly |
| `keyword_notify.ignore_self` | `true` | Skip my own messages |
| `keyword_notify.ignore_bots` | `true` | Skip bots |
| `keyword_notify.cooldown_secs` | `30` | Seconds between notifications for the same word |
| `ghost_ping.everyone` | `false` | Include @everyone and @here |
| `relationship_notifier.friends` | `true` | When someone unfriends me |
| `relationship_notifier.friend_requests` | `true` | When a friend request is cancelled or declined |
| `relationship_notifier.servers` | `true` | When I'm removed from a server |
| `relationship_notifier.groups` | `true` | When I'm removed from a group |
| `anti_ping.everyone` | `true` | Ignore @everyone and @here |
| `anti_ping.roles` | `true` | Ignore role mentions |
| `anti_ping.users` | `[]` | Ignore every mention from these user IDs. One per line. |
| `ignore_calls.all` | `false` | Ignore every call |
| `ignore_calls.channels` | `[]` | Ignore calls in these DM or group IDs. One per line. |
| `presence_tweaks.status` | `""` | Force a status |
| `presence_tweaks.hide_spotify` | `true` | Hide "Listening to Spotify" |
| `presence_tweaks.hide_custom_status` | `false` | Hide my custom status |
| `presence_tweaks.hide_watching` | `false` | Hide "Watching" activities |
| `presence_tweaks.hide_names` | `[]` | Hide these games or apps. One name per line, as Discord shows it. |
| `custom_rpc.kind` | `"playing"` | Kind of activity |
| `custom_rpc.name` | `""` | Name |
| `custom_rpc.details` | `""` | First line |
| `custom_rpc.state` | `""` | Second line |
| `custom_rpc.elapsed` | `false` | Show elapsed time |
| `fake_badges.flags` | `0` | Badges to show. Only you see these. |
| `fake_badges.keep_real` | `true` | Keep the badges I really have |
| `declutter.profile_themes` | `true` | Remove profile themes and effects |
| `declutter.decorations` | `true` | Remove avatar decorations |
| `declutter.nameplates` | `true` | Remove nameplates |
| `declutter.name_styles` | `true` | Remove display name fonts and colours |
| `declutter.server_tags` | `true` | Remove server tags |
| `no_quests.hide_api` | `true` | Empty the quest list |
| `no_quests.drop_events` | `true` | Ignore live quest updates |

Options with a fixed list of values:

- `anonymise_files.mode`: `random`, `timestamp`, `fixed`
- `text_style.style`: `smallcaps`, `bold`, `fullwidth`, `spaced`, `clap`, `leet`, `reverse`, `spoiler`, `uwu`
- `presence_tweaks.status`: `""`, `online`, `idle`, `dnd`, `invisible`
- `custom_rpc.kind`: `playing`, `listening`, `watching`, `competing`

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

1. Add its options to `plugin_settings!` in `src/config.rs`: a line each with type, default and label. The window and `config set` pick them up from there.
2. Write `impl Plugin for MyPlugin` in a file under `src/plugins/`.
3. Add it to `plugins::all()`, in the right place of the order.
4. Add tests next to it using `plugins::testing::World` (`dispatch`, `request`, `response`).

`src/config.rs`:

```rust
    shout: Shout = false {
        only_short: bool = true, "Only messages under 50 characters";
    }
```

The plugin:

```rust
use super::{Cx, Info, Outgoing, Plugin};

pub struct Shout;

impl Plugin for Shout {
    fn info(&self) -> Info {
        Info {
            id: "shout",
            name: "Shout",
            vencord: "-",
            about: "Uppercases everything you send.",
            tags: &["sending", "fun"],
        }
    }
    fn edits_text(&self) -> bool {
        true
    }
    fn on_text(&self, cx: &mut Cx, out: &Outgoing) -> Option<String> {
        let long = out.text.chars().count() >= 50;
        if long && cx.cfg.plugins.shout.only_short {
            return None;
        }
        Some(out.text.to_uppercase())
    }
}
```

The hooks:

| Hook | Runs for | Return |
| --- | --- | --- |
| `on_text` (with `edits_text`) | text of messages you send or edit | the new text, or `None` |
| `on_message` (with `reads_messages`) | every incoming message, live or loaded, quoted ones included | `true` if you changed it |
| `on_request` | API requests; with a body if `wants_request` says so | `Some(Reply)` to answer without asking Discord |
| `on_response` | API answers `wants_response` asks for | set `res.changed` after editing `res.body` |
| `on_dispatch` | gateway events | set `d.changed`, call `d.rewrite`, push to `d.extra`, or set `d.drop` |
| `on_send` | what the client sends to the gateway | `true` if you changed it |

Notes:

- The first tag is the category (`plugins::CATEGORIES`). `about` ends with a full stop.
- `needs_reload` marks plugins that change what Discord only loads at startup.
- Keep `wants_request` / `wants_response` narrow: they decide whether a body is read and parsed at all.
- `Val` helpers: `edit_str`, `clear_list`, `null` change a field and report whether they did. `words::map_kind` rewrites prose without touching code or links. `words::find` matches keyword lists.
- Payloads can be partial or odd. A test runs every plugin over broken ones; don't `unwrap`.
- Never log message content, tokens or auth headers.

## Testing

```sh
cargo test            # unit tests for every part, plus end-to-end tests through the real proxy
cargo clippy --all-targets
fishcord selftest     # live proxy test against discord.com + gateway.discord.gg (no login)
```

The end-to-end tests (`src/e2e.rs`) put a stand-in Discord with its own TLS, API and gateway behind the proxy and talk to it as a client would, in every encoding.

`selftest` runs a proxy on a spare port, trusts only Fishcord's CA, fetches `/api/v10/gateway` through it, and round-trips HELLO over every gateway combination: JSON/ETF × zlib-stream/zstd-stream/none.

## Access gate

Phoenix's client access gate is a read function that returns `2` for "no gate" (and `1` for blocked). Fishcord locates it ahead of launch and opens it without touching the binary on disk:

1. `src/gate.rs` parses the ELF64 program headers, finds the gate diagnostic literal (`desktop_access_gate_blocked` or `access gate shown blocked`), finds the RIP-relative load of that literal, and scans around it for a `call` whose return is compared with `2`.
2. `launch` sets `LD_PRELOAD=<data dir>/libfishcord_gate.so`, `FISHCORD_GATE_RVA=<rva>` and `FISHCORD_GATE_EXE=<client>`.
3. `libfishcord_gate.so`'s constructor checks `/proc/self/exe` against `FISHCORD_GATE_EXE` (so helper processes are ignored), maps the RVA through the main executable's load bias, makes the page writable and writes `B0 02 C3` (`mov al, 2; ret`).

Run `fishcord gate` to see the located RVA, literal, call site and original bytes. `FISHCORD_GATE_QUIET=1` silences the `[fishcord-gate] access gate open` line; `FISHCORD_GATE_LIB` overrides the shim path. Only Linux x86-64 ELF Phoenix builds are supported; unsupported builds log a warning and launch with their shipped gate.
