#!/usr/bin/env bash
# Puts streamer-pages and the files of Chromium into a folder. It runs from there, wherever that is.
#   CEF_PATH=<where Chromium is kept> scripts/pack-pages.sh <folder>
set -euo pipefail
: "${CEF_PATH:?the folder in which Chromium is kept between the builds}"
to=$(realpath -m "${1:?the folder to fill}")
cd "$(dirname "$0")/.."
cargo build --release --locked -p st-pages --features chromium
from=${CARGO_TARGET_DIR:-target}/release
mkdir -p "$to/locales"
install -m 755 "$from/streamer-pages" "$to/"
# With what it needs to find errors in Chromium itself, the library is five times as large.
strip --strip-unneeded -o "$to/libcef.so" "$from/libcef.so"
install -m 644 "$from"/{icudtl.dat,v8_context_snapshot.bin,CREDITS.html} "$from"/*.pak "$to/"
install -m 644 "$from/locales/en-US.pak" "$to/locales/"
du -sh "$to"
