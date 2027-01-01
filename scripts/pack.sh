#!/usr/bin/env bash
# Makes the archive of a release: every program that runs on a stream computer, the page in the server, Chromium for PRE
# and POST, the units of systemd. What is in it, and how it is installed: docs/INSTALL.md.
#   CEF_PATH=<where Chromium is kept> scripts/pack.sh <folder for the archive>
set -euo pipefail
: "${CEF_PATH:?the folder in which Chromium is kept between the builds}"
out=$(realpath -m "${1:?the folder for the archive}")
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\([0-9.]*\)"$/\1/p' Cargo.toml | head -n 1)
name=streamer-v${version:?there is no version in Cargo.toml}
to=$out/$name
if [ -e "$to" ]; then
    echo "$to is there already" >&2
    exit 1
fi

scripts/build-ui.sh
cargo build --release --locked -p st-engine -p st-final -p st-ndi -p st-out -p st-view
cargo build --release --locked -p st-server --features ui
cargo build --release --locked -p st-tray --features gtk
mkdir -p "$to"/{bin,systemd}
install -m 755 "${CARGO_TARGET_DIR:-target}"/release/streamer-{engine,final,ndi,out,server,tray,view} "$to/bin/"
scripts/pack-pages.sh "$to/pages"
# The simulator is not for a stream computer.
find systemd -type f ! -name '*-sim.service' -exec install -m 644 -t "$to/systemd" {} +

cd "$to"
find . -type f -printf '%P\0' | sort -z | xargs -0 sha256sum > ../sums
mv ../sums SHA256SUMS
cd "$out"
tar --create --zstd --file "$name-linux-amd64.tar.zst" --sort=name --owner=0 --group=0 --numeric-owner "$name"
rm -r "${to:?}"
sha256sum "$name-linux-amd64.tar.zst" > SHA256SUMS
ls -l "$name-linux-amd64.tar.zst"
