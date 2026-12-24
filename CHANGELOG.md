# Changelog

## 0.6.0 — macOS, a window, 25 new plugins, new engine

**macOS**

- `Fishcord.app` (Apple silicon and Intel), a menu bar icon, a launchd agent (`fishcord service`), notifications, and Discord lookup in Applications, including `.app` paths.
- Discord is started through LaunchServices, so it keeps its own microphone, camera and screen recording permissions.
- Certificate trust is limited to TLS. The access gate opener and in-client page remain Linux only.

**Window**

- `fishcord gui` on Linux, macOS and Windows: plugins by category with all their options, saved messages, certificate trust, launching Discord, start at login. Shows Hebrew, Arabic and CJK text correctly.
- The Linux app menu entry opens the window (login still starts the tray); run `fishcord desktop install` again to update it.

**Plugins**

- 25 new ones, most after Testcord, Equicord and Vencord: `text_replace`, `polish_wording`, `text_style`, `embeddable_links`, `normalize_links`, `signature`, `silent_messages`, `anonymise_files`, `strip_invisible`, `block_keywords`, `hide_users`, `no_blocked_messages`, `show_spam`, `content_warning`, `reveal_spoilers`, `sticker_blocker`, `hide_edited`, `rickroll_warning`, `anti_ping`, `ghost_ping`, `ignore_calls`, `auto_dnd`, `custom_rpc`, `declutter`, `clean_channel_names`. See docs/TESTCORD.md.
- `presence_tweaks` can hide games and apps by name.

**Engine**

- About 20 times less work per message: the active plugins are worked out once per config change (before, the whole config was turned into JSON for every plugin on every event), and payloads are read without an intermediate copy.
- Several accounts or clients can use one Fishcord without mixing up servers, friends and emoji.
- The first payload of very large accounts (over 16 MiB) no longer breaks the connection.
- A connection Discord closed while idle no longer fails the next request.
- `fishcord launch` uses a service or tray that is already running instead of failing. New: `fishcord stop`.

**Fixes**

- Security: the local control API refuses requests from web pages. Before this, any website you visited could switch plugins on or off.
- Presence plugins now apply while connecting. Before, a hidden game or forced status showed until the first status change.
- `setup` imports from Vencord only the first time, and importing never switches a plugin off.
- Blocking a friend yourself is no longer reported as being unfriended.
- With `ignore_self` off, `message_logger` no longer lets its own notes be sent when you edit a message.
- An outdated certificate with the same name is no longer reported as trusted, `untrust` removes every copy, and a Discord that refuses the certificate is reported.
- `clear_urls` recognises sites in links that contain a user name.
- `config.toml` is saved atomically, and a switch flipped in Discord no longer undoes a change saved elsewhere in the last two seconds.
- New `client` setting: which Discord to launch when it isn't found automatically.

## 0.5.2 — plain HTTP proxy + clean link opener

- Fishcord now forwards plain HTTP proxy requests (`GET http://discord.com/...`) over HTTP/1.1 instead of answering 405, so apps with `HTTP_PROXY` pointing at Fishcord reach sites normally (`http://discord.com` redirects to HTTPS and loads through the proxy).
- `launch` puts a small `xdg-open` wrapper first on Phoenix's PATH that strips proxy/CA/LD_PRELOAD variables before opening external links, so browsers and other apps opened from Phoenix no longer inherit Fishcord's proxy environment.

## 0.5.1 — normal Phoenix download links

- Documented where to download a normal desktop Discord Phoenix build with the access gate removed: Vendicated's Discord Phoenix Patcher web tool (Linux/macOS/Windows), its source, and the Arch AUR `discord-phoenix` package; added the same links to release notes and archive `RELEASE.txt`.
- Release workflow now publishes with `.github/RELEASE_NOTES.md`.

## 0.5.0 — cross-platform releases, normal and plugin Phoenix launchers

- Added `fishcord launch --normal` (stock Phoenix: `FISHCORD_CLIENT`, `discord-phoenix` on PATH, `~/.config/discord/phoenix-*`) and `--plugin` (plugin-enabled Phoenix: `~/.local/opt/discord-phoenix`, `--secrets file`). `Auto` keeps preferring the plugin install, then normal.
- Added a release pipeline (`scripts/build-release.sh` + `.github/workflows/release.yml`) building Linux x86_64 (glibc 2.17), Windows x86_64, FreeBSD x86_64 and NetBSD x86_64 binaries with Zig/cargo-zigbuild.
- Each platform publishes two archives: `fishcord-normal-phoenix-*` (wrapper runs `launch --normal`) and `fishcord-plugin-phoenix-*` (wrapper runs `launch --plugin`), plus `SHA256SUMS.txt`.
- Moved the proxy/launcher runtime into `src/runner.rs` so Windows service/tray builds compile; fixed Windows cross-compilation.
- Linux archives include `libfishcord_gate.so` (own access gate + in-client Fishcord UI on Phoenix 2.0.101652); Windows/FreeBSD/NetBSD archives ship the proxy and all 17 plugins.

## 0.4.1 — gateway plugins apply live

- The gateway is now always decoded/bridged (instead of only when a gateway plugin was enabled at connect time). This keeps the proxy's account picture (user id, emoji, channels, Nitro tier) current and lets `message_logger`, `fake_nitro`, `fake_badges`, `original_images`, `clear_urls`, `silent_read`, `no_quests`, `presence_tweaks`, `keyword_notify`, `no_embeds` and `hide_typing` be toggled in Fishcord UI and take effect on the next gateway event without reconnecting.
- Verified live: `gateway connected (Json, Zstd)` through the signed-in Phoenix session; `silent_typing` off → Discord 401, toggled on via `/fishcord/toggle` → proxy answers 204, toggled off → 401 again; `no_track` continues answering `/science` locally.

## 0.4.0 — Fishcord plugins in Phoenix settings

- Added a native in-client settings page: **Fishcord UI** under *Other* in Phoenix User Settings, with a Fishcord header and native Mana switch rows for all 17 plugins (name, description, live on/off state).
- `gate-lib/src/ui.rs`: takes over the flag-gated Phoenix Dev page (page 25) on Phoenix 2.0.101652 — lowers the visibility guard (`cmp edx, 16` → 15), renames `Phoenix Dev` / `DESKTOP_PHOENIX_DEV` to `Fishcord UI` / `DESKTOP_FISHCORD_DEV`, hooks `host::section` with a generated trampoline so page 25 renders the Fishcord page via Phoenix's own GPUI/Mana builders (`Div`, `TextBlock`, `Switch`), and wires switch callbacks to the local control API. Bytes are verified before patching; unsupported builds keep their shipped page.
- Added Fishcord's local control API on the proxy port: `GET /fishcord/plugins`, `GET /fishcord/health`, `POST /fishcord/toggle?id=&enabled=`; toggles update the live config, save `config.toml`, and notify gateway connections.
- Verified live: opened Settings → Fishcord UI in Phoenix 2.0.101652, saw all plugin rows, and toggled Silent Typing and Fake Nitro switches (config + API state updated immediately, then restored).

## 0.3.0 — own access gate

- Added Fishcord's own Phoenix access-gate opener: `src/gate.rs` locates the client-access read function in the ELF binary (literal + call/cmp-2 pattern, no disassembler dependency) and `gate-lib` (`libfishcord_gate.so`) patches it in memory to `mov al, 2; ret` from an LD_PRELOAD constructor.
- Locates both known builds: `2.0.101652` at RVA `0xff88684` (`desktop_access_gate_blocked`) and `2.0.101989` at RVA `0xfdf235e` (`access gate shown blocked`).
- `launch` now starts Phoenix directly with the gate shim, `--secrets file`, the proxy env and the CA bundle; it no longer needs Sunbird's loader. Helper child processes are skipped via `FISHCORD_GATE_EXE`.
- New `fishcord gate [client]` diagnostic command; `setup` copies the shim to the data directory and prints the located gate; `paths` and `find_phoenix` detect the `~/.local/opt/discord-phoenix` layout and `FISHCORD_CLIENT`.
- Verified live: signed-in Phoenix `2.0.101652` through Fishcord with `[fishcord-gate] access gate open`, `gateway connected (Json, Zstd)`, `signed in: READY`, and `no_track` answering `/science`.

## 0.2.0 — Rust port for Discord Phoenix

- Ported Fishcord (Testcord plugin model) to Rust as a network-layer client mod for Discord Phoenix.
- Proxy core derived from Ashcord (MIT): local name-constrained CA, HTTPS CONNECT interception, JSON/ETF gateway codec with zlib/zstd streams.
- Plugin API: mutable REST responses, local REST replies with JSON bodies, gateway dispatch rewrite/drop/extra, outbound gateway hooks, live config reload with presence re-send.
- Added 10 plugins: `silent_read`, `original_images`, `clear_urls`, `no_quests`, `presence_tweaks`, `keyword_notify`, `silent_mentions`, `fake_badges`, `no_embeds`, `hide_typing`.
- `fake_nitro` now also rewrites `GET /users/@me`; `message_logger` gained `show_deleted`; `unindent` uses `is_message_write`.
- Phoenix support: detects `~/.config/discord/phoenix-*/Discord`, launches with `HTTPS_PROXY`/`ALL_PROXY`, `SSL_CERT_FILE` bundle (public roots + local CA), and `--proxy-server` for CEF.
- New CLI: `config get/set` with dotted paths, richer `plugins` output, `paths` shows bundle and detected Phoenix.
- Extended `import-vencord` to Fishcord JS / Testcord / Equicord / Vencord / Vesktop settings and mapped `FixImagesQuality` and `ClearURLs`.
- Fixed the Windows tray launch helper to pass paths; 56 unit tests; live `selftest` passes all six gateway encoding/compression combinations.

## 0.1.0

- Initial Ashcord-derived proxy with seven plugins (NoTrack, SilentTyping, MessageLogger, FakeNitro, RelationshipNotifier, GameActivityToggle, Unindent).
