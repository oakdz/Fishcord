# Changelog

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
