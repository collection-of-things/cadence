#!/usr/bin/env bash
# Build target/music-bridge, the helper that plays Apple Music through Apple's Music app.
# The Command Line Tools are enough; Xcode is not needed.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p target
out=target/music-bridge
# For checks: the same helper with a made-up Music in place of the Music app.
if [ "${1:-}" = --fake-music ]; then
  fake=target/music-bridge-fake
  [ "$fake" -nt helpers/music-bridge/main.swift ] && [ "$fake" -nt helpers/music-bridge/fake-music.swift ] && exit 0
  exec swiftc -O -D FAKE_MUSIC -target "$(uname -m)-apple-macos26.0" helpers/music-bridge/main.swift helpers/music-bridge/fake-music.swift -o "$fake"
fi
[ "$out" -nt helpers/music-bridge/main.swift ] && exit 0
swiftc -O -target "$(uname -m)-apple-macos26.0" helpers/music-bridge/main.swift -o "$out"
