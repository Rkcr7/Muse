#!/usr/bin/env bash
# Stage the AppLoad bundle into dist/muse/, ready for `remagic publish`.
# Prereq: ./build-takeover.sh has produced the takeover binary.
set -euo pipefail
cd "$(dirname "$0")/.."

BIN=target/aarch64-unknown-linux-gnu/release/muse-takeover
[ -f "$BIN" ] || { echo "build first: ./build-takeover.sh" >&2; exit 1; }
[ -f ../quill/build/libquill.so ] || { echo "missing ../quill/build/libquill.so" >&2; exit 1; }

rm -rf dist/muse
mkdir -p dist/muse
install -m 755 "$BIN" dist/muse/muse
install -m 755 ../quill/build/libquill.so dist/muse/
install -m 755 scripts/appload-launch.sh scripts/muse-takeover.sh dist/muse/
# The dev host is Windows (Git Bash); a CRLF-terminated shebang (`#!/bin/sh\r`)
# is rejected by the device kernel. Strip any CR the checkout introduced.
sed -i 's/\r$//' dist/muse/*.sh 2>/dev/null || true
install -m 644 external.manifest.json icon.png oracle.env.example settings.schema.json dist/muse/
# GPLv3 license text + epfb-re attribution must ship with the binary (it links libquill/epfb-re).
install -m 644 ../LICENSE dist/muse/LICENSE
install -m 644 ../quill/NOTICE dist/muse/NOTICE
# Selectable reply fonts (MUSE_REPLY_FONT); the built-in default is embedded in
# the binary, these are the extra choices the config UI offers.
mkdir -p dist/muse/fonts
install -m 644 fonts/*.ttf dist/muse/fonts/

echo "staged: $(du -sh dist/muse | cut -f1) in dist/muse/"
echo "publish with: remagic publish dist/muse -catalog-dir <remagic checkout>"
