#!/usr/bin/env bash
# Build Fishcord release archives for Linux, Windows, FreeBSD and NetBSD, in two flavours:
#   normal-phoenix  -> launches the stock Phoenix install (fishcord launch --normal)
#   plugin-phoenix  -> launches the plugin-enabled Phoenix install (fishcord launch --plugin)
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
DIST="$PWD/dist"
rm -rf "$DIST"
mkdir -p "$DIST"

echo "==> Building Linux x86_64 (glibc 2.17)"
cargo zigbuild --release --workspace --target x86_64-unknown-linux-gnu.2.17
echo "==> Building Windows x86_64"
cargo zigbuild --release -p fishcord --target x86_64-pc-windows-gnu
echo "==> Building FreeBSD x86_64"
cargo zigbuild --release -p fishcord --target x86_64-unknown-freebsd
echo "==> Building NetBSD x86_64"
cargo zigbuild --release -p fishcord --target x86_64-unknown-netbsd

stage_common() {
    local dir="$1"
    mkdir -p "$dir"
    cp README.md LICENSE THIRD_PARTY_LICENSES.md "$dir/"
    cat > "$dir/RELEASE.txt" <<'TXT'
Fishcord release archive
========================

Two launchers are provided for the two Phoenix install layouts:

  fishcord-normal-phoenix   run the stock / normal Phoenix install
                            (fishcord launch --normal)
  fishcord-plugin-phoenix   run the plugin-enabled Phoenix install
                            (fishcord launch --plugin)

On Linux x86_64 the archive also contains libfishcord_gate.so, which opens the
Phoenix access gate in memory and injects the in-client Fishcord UI settings
page on supported Phoenix builds. Linux/other platforms keep the network proxy
and all 42 plugins.

First run:  ./fishcord setup     (writes config + CA bundle, trusts the CA)
Window:     ./fishcord gui       (plugins, settings, setup; Linux and Windows)
Then:       ./fishcord-normal-phoenix   or   ./fishcord-plugin-phoenix
Or pick a binary directly:   FISHCORD_CLIENT=/path/to/discord-phoenix ./fishcord launch

Need a normal Phoenix without the access gate?
  Web (Linux/macOS/Windows): https://discord-phoenix-patcher.vendicated.workers.dev/
  Source:                    https://github.com/Vendicated/DiscordPhoenixPatcher
  Arch Linux (AUR):          https://aur.archlinux.org/packages/discord-phoenix
After unpacking:  FISHCORD_CLIENT=/path/to/DiscordDevelopment ./fishcord-normal-phoenix
TXT
}

# Unix archive: tar.gz with wrapper scripts.
unix_archive() {
    local platform="$1" variant="$2" binary="$3" extra="${4:-}"
    local name="fishcord-${variant}-phoenix-${platform}"
    local stage="$DIST/$name"
    stage_common "$stage"
    cp "$binary" "$stage/fishcord"
    chmod +x "$stage/fishcord"
    if [ -n "$extra" ]; then
        cp "$extra" "$stage/"
        chmod +x "$stage/$(basename "$extra")"
    fi
    cat > "$stage/fishcord-normal-phoenix" <<'SH'
#!/bin/sh
HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec "$HERE/fishcord" launch --normal "$@"
SH
    cat > "$stage/fishcord-plugin-phoenix" <<'SH'
#!/bin/sh
HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec "$HERE/fishcord" launch --plugin "$@"
SH
    chmod +x "$stage/fishcord-normal-phoenix" "$stage/fishcord-plugin-phoenix"
    tar -C "$DIST" -czf "$DIST/$name.tar.gz" "$name"
    rm -rf "$stage"
}

for variant in normal plugin; do
    unix_archive linux-x86_64 "$variant" \
        "target/x86_64-unknown-linux-gnu/release/fishcord" \
        "target/x86_64-unknown-linux-gnu/release/libfishcord_gate.so"
    unix_archive freebsd-x86_64 "$variant" \
        "target/x86_64-unknown-freebsd/release/fishcord"
    unix_archive netbsd-x86_64 "$variant" \
        "target/x86_64-unknown-netbsd/release/fishcord"

    name="fishcord-${variant}-phoenix-windows-x86_64"
    stage="$DIST/$name"
    stage_common "$stage"
    cp "target/x86_64-pc-windows-gnu/release/fishcord.exe" "$stage/"
    printf '@echo off\r\n"%%~dp0fishcord.exe" launch --normal %%*\r\n' > "$stage/fishcord-normal-phoenix.cmd"
    printf '@echo off\r\n"%%~dp0fishcord.exe" launch --plugin %%*\r\n' > "$stage/fishcord-plugin-phoenix.cmd"
    python3 - "$DIST/$name" "$DIST/$name.zip" <<'PY'
import os, sys, zipfile
src, out = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    for root, _, files in os.walk(src):
        for f in files:
            p = os.path.join(root, f)
            z.write(p, os.path.join(os.path.basename(src), os.path.relpath(p, src)))
PY
    rm -rf "$stage"
done

( cd "$DIST" && sha256sum fishcord-* > SHA256SUMS.txt )
echo "==> Release assets in $DIST:"
ls -lh "$DIST"
