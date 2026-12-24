## Fishcord release

New in 0.6.0: a Mac app, a window for plugins and settings, 25 new plugins (42 in all) and a much faster engine. Full list in the [changelog](https://github.com/oakdz/Fishcord/blob/main/CHANGELOG.md).

Archives are provided for **normal Phoenix** and **plugin Phoenix** on four platforms:

- `fishcord-normal-phoenix-linux-x86_64.tar.gz` / `fishcord-plugin-phoenix-linux-x86_64.tar.gz`
- `fishcord-normal-phoenix-windows-x86_64.zip` / `fishcord-plugin-phoenix-windows-x86_64.zip`
- `fishcord-normal-phoenix-freebsd-x86_64.tar.gz` / `fishcord-plugin-phoenix-freebsd-x86_64.tar.gz`
- `fishcord-normal-phoenix-netbsd-x86_64.tar.gz` / `fishcord-plugin-phoenix-netbsd-x86_64.tar.gz`

**macOS:** `Fishcord-macos-universal.zip` (Apple silicon and Intel). Drag Fishcord to Applications; if macOS blocks it, allow it under System Settings > Privacy & Security. It launches the Discord you have installed.

**normal-phoenix** launches the stock Phoenix install (`fishcord launch --normal`); **plugin-phoenix** launches the plugin-enabled Phoenix install (`fishcord launch --plugin`). Linux archives include `libfishcord_gate.so` (own access gate + in-client Fishcord UI on supported Phoenix builds).

### Need Discord Phoenix without the access gate?

- **Discord Phoenix Patcher (web, Linux/macOS/Windows):** https://discord-phoenix-patcher.vendicated.workers.dev/
- **Source:** https://github.com/Vendicated/DiscordPhoenixPatcher
- **Arch Linux (AUR):** https://aur.archlinux.org/packages/discord-phoenix

Then run `FISHCORD_CLIENT=/path/to/DiscordDevelopment ./fishcord-normal-phoenix`.

License: GPL-3.0-only. Source: https://github.com/oakdz/Fishcord
