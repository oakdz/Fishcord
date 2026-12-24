# Fishcord

**Vencord-style Discord plugins, ported to Rust and built for Discord Phoenix.**

Discord Phoenix is Discord's Rust/GPUI rewrite of the desktop client: a ~460 MB native binary that draws its own UI with GPUI and embeds CEF only for a few web views. There is no JavaScript bundle to patch and no Asar to inject, which retires the whole Vencord/Testcord approach for Phoenix.

Fishcord ports that plugin model to Rust and moves it down a layer: every Discord client, native or not, still has to talk to `discord.com` and `gateway.discord.gg`. Fishcord runs a small local HTTPS proxy between the client and Discord and lets plugins rewrite API requests, API responses and live gateway events. Plugins are Rust types compiled into the binary, live-reloaded from `config.toml`, and work against Phoenix and the classic Electron client alike.

## Status

- **Proxy core:** HTTPS `CONNECT` interception for Discord API + gateway hosts, local name-constrained CA (only `discord.com`, `discordapp.com`, `discord.gg`), JSON and Erlang ETF gateway codecs, `zlib-stream` and `zstd-stream` compression. The gateway is always decoded and bridged, so account state (user, guilds, emoji, channels) stays current and gateway plugins can be toggled live without reconnecting. All six gateway encoding/compression combinations round-trip against the live Discord gateway in `fishcord selftest`.
- **Phoenix:** verified signed-in on the Sunbird-installed Phoenix `2.0.101652` (opt layout); the stock `2.0.101989` build is also supported by the gate locator. Phoenix reads `HTTPS_PROXY` / `ALL_PROXY` and `SSL_CERT_FILE`; Fishcord's launcher sets all of them and generates a PEM bundle of public roots + the local CA. Phoenix's native stack (rustls-platform-verifier 0.7.1 → rustls-native-certs 0.8.5) trusts the bundle without root. Phoenix's CEF module uses the NSS database, which `fishcord trust` updates with `certutil`. A live signed-in run through Fishcord logged `gateway connected (Json, Zstd)` and `signed in: READY`, and `no_track` answered its `/science` calls locally.
- **Own access gate:** Fishcord locates Phoenix's client-access read function in the binary (`fishcord gate` shows the RVA and literal) and preloads a tiny Rust shim (`libfishcord_gate.so`) that rewrites it in memory to `mov al, 2; ret` before the client draws. Both installed builds are located (`0xff88684` on `2.0.101652`, `0xfdf235e` on `2.0.101989`). No Sunbird loader is needed; nothing on disk is modified; helper child processes are left alone via `FISHCORD_GATE_EXE`.
- **In-client settings:** Phoenix User Settings now has a **Fishcord UI** page (under *Other*, where the flag-gated Phoenix Dev page was) listing every Fishcord plugin with native Mana switches: title, description and on/off state live from the proxy. Toggling a switch calls Fishcord's local control API and saves `config.toml` immediately. Implemented in `gate-lib/src/ui.rs` by hooking Phoenix's `host::section` render, verified byte-for-byte against Phoenix `2.0.101652`; other builds keep their original page and log `[fishcord-ui] unsupported Phoenix build`.
- **Local control API:** on the proxy port for loopback: `GET /fishcord/plugins` (tab-separated id, name, description, enabled) and `POST /fishcord/toggle?id=<plugin>&enabled=0|1` (updates the live config and saves it). Requests from web pages are refused. The settings page uses these; curl works too.
- **Plugin API:** 17 plugins (below), mutable REST responses, local API replies, gateway event rewriting/dropping, outbound presence and message rewriting, live config reload, per-plugin typed settings.
- **Not covered:** UI-only tweaks (custom CSS, extra panels, custom context-menu entries inside GPUI). Those would need per-build binary hooking and are not part of this network-layer port.

## Install

### Prebuilt releases

Every [release](https://github.com/oakdz/Fishcord/releases) ships two flavours per platform:

| Platform | Archives |
| --- | --- |
| Linux x86_64 (glibc 2.17+) | `fishcord-normal-phoenix-linux-x86_64.tar.gz`, `fishcord-plugin-phoenix-linux-x86_64.tar.gz` |
| Windows x86_64 | `fishcord-normal-phoenix-windows-x86_64.zip`, `fishcord-plugin-phoenix-windows-x86_64.zip` |
| FreeBSD x86_64 | `fishcord-normal-phoenix-freebsd-x86_64.tar.gz`, `fishcord-plugin-phoenix-freebsd-x86_64.tar.gz` |
| NetBSD x86_64 | `fishcord-normal-phoenix-netbsd-x86_64.tar.gz`, `fishcord-plugin-phoenix-netbsd-x86_64.tar.gz` |

Each archive contains `fishcord-normal-phoenix` / `fishcord-plugin-phoenix` launchers (`.cmd` on Windows):

- **normal-phoenix** runs the stock Phoenix install (`fishcord launch --normal`: `FISHCORD_CLIENT`, `discord-phoenix` on PATH, or `~/.config/discord/phoenix-*`).
- **plugin-phoenix** runs the plugin-enabled Phoenix install (`fishcord launch --plugin`: `FISHCORD_CLIENT` or `~/.local/opt/discord-phoenix`), passing `--secrets file`.

Unpack, run `./fishcord setup` once, then start `./fishcord-normal-phoenix` or `./fishcord-plugin-phoenix`. On Linux x86_64 the archive includes `libfishcord_gate.so` for the access gate and in-client Fishcord UI (supported Phoenix builds); Windows, FreeBSD and NetBSD builds provide the proxy and all 17 plugins. Linux needs `certutil` (`nss` / `libnss3-tools` / `nss-tools`) for `setup`.

### Getting Discord Phoenix without the access gate

Discord Phoenix ships with an account access gate. If you don't have Nitro early access, use one of these mirrors/tools to get a **normal (unmodded) desktop Phoenix build with the gate removed**, for Linux, macOS or Windows:

- **Discord Phoenix Patcher (web, recommended):** https://discord-phoenix-patcher.vendicated.workers.dev/ — downloads Phoenix from Discord's server and patches out the access gate in the browser, producing a normal desktop ZIP. Source: https://github.com/Vendicated/DiscordPhoenixPatcher
- **Arch Linux (AUR):** `discord-phoenix` — https://aur.archlinux.org/packages/discord-phoenix (gate-patched Phoenix package built with the patcher above).
- **Direct official `full.distro` files** (unpatched, gate still enforced by Discord): `https://stable.dl2.discordapp.net/distro/phoenix/stable/linux/x64/2.0.101652/full.distro` (replace `linux/x64` and the version for other platforms).

After unpacking the patched Phoenix folder, point Fishcord at its binary:

```sh
FISHCORD_CLIENT=/path/to/DiscordDevelopment ./fishcord-normal-phoenix
# or
./fishcord launch --normal -- /path/to/DiscordDevelopment
```

### macOS

Releases include `Fishcord-macos-universal.zip` (Apple silicon and Intel, macOS 11+). Unzip it, drag **Fishcord** to Applications and open it. The app isn't notarized, so the first time macOS blocks it: go to System Settings > Privacy & Security and click **Open Anyway**.

In Fishcord, open **Setup** and click **Trust certificate** (macOS asks for your password), then click **Launch Discord**. Discord is looked for in `/Applications` and `~/Applications`; for any other location, drop the Discord app onto the Fishcord window.

Good to know:

- Trusting the certificate is required on macOS. Clients that verify through the system read the keychain and ignore `SSL_CERT_FILE`. It is added to your login keychain for TLS only.
- **Start in the menu bar at login** (under Setup) keeps the proxy running without the window. `fishcord service install --auto-start` does the same without an icon, as a launchd agent.
- The access gate opener and the in-client settings page are Linux only. The Mac app launches Discord as it is and uses its own window for settings.
- The command line works too: `/Applications/Fishcord.app/Contents/MacOS/fishcord plugins`.
- To remove everything: turn off the login switch, click **Remove certificate**, then delete the app, `~/Library/Application Support/fishcord` and, if you installed it, the service (`fishcord service uninstall`).

To build the app yourself on a Mac: `bash scripts/build-macos.sh`.

### From source

Requirements: Rust (edition 2024, 1.85+), and on Linux `certutil` (Arch: `nss`, Debian/Ubuntu: `libnss3-tools`, Fedora: `nss-tools`).

```sh
cargo build --release
./target/release/fishcord setup
```

`setup` writes `~/.config/fishcord/config.toml`, creates the local CA under `~/.local/share/fishcord/`, imports plugin choices from Vencord / Testcord / Equicord / Vesktop settings if present, writes `ca-bundle.pem`, copies `libfishcord_gate.so` into the data directory, and trusts the CA in your NSS database. It also prints the detected Phoenix path and the located access-gate RVA.

Then quit Discord fully and start it through Fishcord:

```sh
./target/release/fishcord launch
```

`launch` finds Phoenix in this order: `FISHCORD_CLIENT`, `~/.local/opt/discord-phoenix/bin/discord-phoenix` (the installer / Sunbird layout), newest `~/.config/discord/phoenix-*/bin/discord-phoenix`, then the classic Electron launcher. It starts the binary directly with:

- `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` (and lowercase variants) pointed at `http://127.0.0.1:18463`
- `NO_PROXY=localhost,127.0.0.1,::1`
- `SSL_CERT_FILE=<data dir>/ca-bundle.pem`
- `--proxy-server=<url>` for the embedded CEF views
- `LD_PRELOAD=<data dir>/libfishcord_gate.so`, `FISHCORD_GATE_RVA=<rva>`, `FISHCORD_GATE_EXE=<client>` so the access gate opens in memory
- `--secrets file` so the login comes from Phoenix's file secret store when no D-Bus keyring is running

`fishcord gate [client]` prints the detected gate RVA, literal, call site and shim path without launching anything. For another client or binary: `fishcord launch -- /path/to/client` (an ELF Phoenix binary still gets the gate shim; scripts and non-Phoenix clients are launched as-is).

## Window

`fishcord gui` (or the Fishcord app on macOS and in the Linux app menu after `fishcord desktop install`) opens a window with:

- **Plugins:** search, switches and every plugin's options. Changes are saved to `config.toml` and apply live.
- **Messages:** what Message Logger saved.
- **Setup:** certificate trust, which Discord to launch, start at login, and import from Vencord.

The window runs the proxy itself unless a service, tray icon or `fishcord run` already does. To build without it: `cargo build --release --no-default-features`.

## CLI

```
fishcord gui                 Open the window
fishcord run                 Run the proxy in the foreground
fishcord launch [--normal|--plugin] [-- cmd...]
                             Run the proxy and launch Phoenix (stock or plugin-enabled install)
fishcord setup               First-time setup (config, CA, bundle, trust, import)
fishcord trust | untrust     Add / remove the local CA (NSS store, login keychain, Windows store)
fishcord plugins             List plugins, states, tags and upstream names
fishcord enable|disable|toggle NAME
fishcord config get PATH     Read any setting, e.g. plugins.keyword_notify.keywords
fishcord config set PATH VAL Change any setting (TOML values; strings fallback)
fishcord log [-n N]          Show deletions and edits saved by message_logger
fishcord import-vencord FILE Import choices from Vencord/Testcord/Equicord settings
fishcord selftest            Live check against real Discord (no login)
fishcord paths               Show config, CA, bundle, log and detected Phoenix
fishcord gate [client]       Show the located Phoenix access-gate RVA and shim path
fishcord service ...         Windows service / systemd user service / launchd agent
fishcord tray                Tray controller (menu bar on macOS)
fishcord desktop ...         Linux app-menu entry + tray autostart
```

Environment: `FISHCORD_CONFIG`, `FISHCORD_DATA` move config/data, `FISHCORD_LOG=fishcord=debug` for verbose logs, `FISHCORD_NO_NOTIFY=1` disables desktop notifications.

## Plugins

| Plugin | Upstream | What it does |
| --- | --- | --- |
| `no_track` (on by default) | NoTrack | Blocks analytics and crash-report endpoints (`/science`, `/metrics`, `/error-reporting-proxy`). |
| `silent_typing` | SilentTyping | Never sends typing indicators. |
| `unindent` | Unindent | Strips shared indentation from code blocks you send or edit. |
| `message_logger` | MessageLogger | Keeps deleted messages visible, shows edit history, saves everything to `logs/messages.jsonl`. |
| `fake_nitro` | FakeNitro | Sends unusable emoji as linked images; unlocks emoji pickers by spoofing `premium_type`. |
| `relationship_notifier` | RelationshipNotifier | Desktop notification when unfriended, cancelled/declined request, or removed from a server/group. |
| `game_activity_toggle` | GameActivityToggle | Hides "Playing …" from your presence while enabled. |
| `silent_read` | SilentRead | Swallows read acknowledgements, so DMs don't show "Seen". |
| `original_images` | FixImagesQuality | Rewrites attachment/embed `proxy_url` back to the original CDN URL (gateway + REST). |
| `clear_urls` | ClearURLs | Strips `utm_*`, `fbclid`, `gclid` and friends from sent and received links. |
| `no_quests` | Questify | Answers `/quests/@me` with an empty list, swallows quest writes, drops quest events. |
| `presence_tweaks` | GameActivityToggle / CustomIdle | Force online/idle/dnd/invisible; hide Spotify, custom status or watching activities. |
| `keyword_notify` | KeywordNotify | Desktop notification when an incoming message matches your keywords or regexes, with per-keyword cooldown. |
| `silent_mentions` | SilentMessageToggle | Rewrites `allowed_mentions` so `@everyone`, roles, users and replies show as text without pinging. |
| `fake_badges` | BadgeSpoofer | Overrides your own `public_flags` bitmask in READY, USER_UPDATE and `/users/@me`. |
| `no_embeds` | NoEmbed | Removes embeds from incoming messages and history. |
| `hide_typing` | TypingTweaks | Drops incoming `TYPING_START` events. |

```sh
fishcord enable message_logger
fishcord config set plugins.message_logger.cache_size 10000
fishcord config set plugins.keyword_notify.keywords '["rust", "phoenix", "release\\s+[0-9]+"]'
fishcord config set plugins.keyword_notify.use_regex true
fishcord enable keyword_notify
fishcord config set plugins.presence_tweaks.status "invisible"
fishcord enable presence_tweaks
```

Config changes apply live (re-read every 2 s); presence changes are re-sent to the gateway immediately when the status differs. Message-logger edits appear on new events; gateway plugins take effect on reconnect (Ctrl+R).

**In the client:** open User Settings (Ctrl+,) and pick **Fishcord UI** at the bottom of the sidebar (under *Other*). Every plugin is a native switch row; flipping one updates `config.toml` and the running proxy immediately. The page title/header reads "Fishcord UI", with a "Fishcord" card at the top.

## How it works

```
Phoenix / Electron
      │  HTTPS_PROXY / --proxy-server
      ▼
Fishcord proxy (127.0.0.1:18463)
      ├─ CONNECT discord.com / gateway.discord.gg  → TLS terminated with local CA
      │     ├─ REST  → Request hooks → upstream → Response hooks → client
      │     └─ WS    → gateway decode (JSON/ETF + zlib/zstd) → dispatch hooks
      │                → outbound hooks → re-encode → client
      └─ everything else (CDN, media, voice, other sites) → byte tunnel, untouched
```

Plugins implement `plugins::Plugin`:

- `on_request` — inspect or rewrite an outgoing request body, or answer locally (`Reply::json`, `Reply::no_content`).
- `on_response` — rewrite a REST JSON response (body or status).
- `on_dispatch` — rewrite, replace, extend or drop a server → client gateway payload.
- `on_send` — rewrite what the client sends to the gateway (presence, etc.).
- `uses_gateway` / `wants_request` / `wants_response` gate which traffic is decoded, so disabled plugins cost nothing.

See [docs/PLUGINS.md](docs/PLUGINS.md) for the plugin guide, settings reference and flag bit values.

## License and attribution

Fishcord is free software: you can redistribute it and/or modify it under the terms of the GNU
General Public License as published by the Free Software Foundation, version 3 of the License
(GPL-3.0-only). See [LICENSE](LICENSE).

The network proxy architecture, gateway codec and the original seven plugin implementations were
ported from [Ashcord](https://github.com/Tjabooo/ashcord) (Copyright (c) 2026 Tjabooo, MIT); those
portions remain available under MIT and are included here under GPL-3.0-only. See
[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md). Fishcord's additions — additional plugins,
extended plugin API, own access gate, in-client Fishcord UI and local control API — are
GPL-3.0-only. Not affiliated with Discord, Vencord, Equicord, Testcord or Ashcord.
