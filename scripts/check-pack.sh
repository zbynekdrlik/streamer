#!/usr/bin/env bash
# Installs the archive of `pack.sh` in a home folder of its own, as docs/INSTALL.md says, and sees that it is whole:
# every program starts and says the version, the units fit the programs, the server has its page, and PRE and POST are
# drawn.
#   CEF_PATH=<where Chromium is kept> scripts/check-pack.sh <folder with the archive>
set -euo pipefail
: "${CEF_PATH:?the folder in which Chromium is kept between the builds}"
from=$(realpath "${1:?the folder with the archive}")
cd "$(dirname "$0")/.."
(cd "$from" && sha256sum --check --strict SHA256SUMS)
archive=$(ls "$from"/streamer-v*-linux-amd64.tar.zst)
name=$(basename "$archive" -linux-amd64.tar.zst)
version=${name#streamer-v}

home=$(mktemp -d)
server=
trap '[ -z "$server" ] || kill "$server"; rm -r "${home:?}"' EXIT
lib=$home/.local/lib
units=$home/.config/systemd/user
mkdir -p "$lib" "$units"
tar --extract --file "$archive" --directory "$lib"
ln -s "$name" "$lib/streamer"
cp "$lib"/streamer/systemd/* "$units/"
(cd "$lib/streamer" && sha256sum --check --strict --quiet SHA256SUMS)

for program in "$lib"/streamer/bin/* "$lib/streamer/pages/streamer-pages"; do
    said=$("$program" --version)
    echo "$said"
    [ "$said" = "$(basename "$program") $version" ] || { echo "$program is not of version $version" >&2; exit 1; }
done

# It names a line that systemd does not understand, and ends well with it. The user of this home is asked for: `%h` in
# the units.
mkdir -m 700 "$home/run"
found=$(HOME=$home XDG_RUNTIME_DIR=$home/run systemd-analyze --user --man=no verify "$units"/streamer* 2>&1) \
    || { echo "$found" >&2; exit 1; }
found=$(grep -E '(^|/)streamer[a-z-]*\.(service|slice|target):' <<< "$found" || true)
[ -z "$found" ] || { echo "$found" >&2; exit 1; }
for unit in "$units"/*.service; do
    program=$(sed -n 's/^ExecStart=%h\([^ ]*\).*/\1/p' "$unit")
    [ -x "$home${program:?$unit starts nothing}" ] || { echo "$unit starts $program, which is not there" >&2; exit 1; }
    # An option that the program does not have ends it at every start. Behind `--help` nothing else is done.
    options=$(sed -n 's/^ExecStart=%h[^ ]* //p' "$unit" | grep -oE -- '--[a-z-]+' || true)
    help=$("$home$program" --help)
    for option in $options; do
        grep -qE -- "(^| )$option( |$)" <<< "$help" || { echo "$program does not know $option" >&2; exit 1; }
    done
    # One that it needs is in the unit, or INSTALL.md says that it belongs to the computer.
    for option in $(sed -n 's/^Usage: //p' <<< "$help" | sed 's/\[[^]]*\]//g' | grep -oE -- '--[a-z-]+' || true); do
        grep -qE -- "(^|[^a-z-])$option([^a-z-]|\$)" "$unit" docs/INSTALL.md || { echo "nothing says $option of $program" >&2; exit 1; }
    done
done
# Who makes a socket and who looks for it name the same one.
alone=$(grep -ohE '%t/[a-z/-]+\.sock' "$units"/*.service | sort | uniq --unique)
[ -z "$alone" ] || { echo "only one unit knows $alone" >&2; exit 1; }
# systemd removes a folder with the program that it belongs to, so a socket has to be in one of those who use it.
for socket in $(grep -ohE '%t/[a-z/-]+\.sock' "$units"/*.service | sort --unique); do
    folder=$(basename "$(dirname "$socket")")
    grep -lF -- "$socket" "$units"/*.service | xargs grep -qx "RuntimeDirectory=$folder" \
        || { echo "$socket is in the folder of another program" >&2; exit 1; }
done

"$lib/streamer/bin/streamer-server" --listen 127.0.0.1:0 --link "$home/none" --sounds "$home/none" --back "$home/none" \
    --machine "$home/none" \
    > "$home/log" &
server=$!
for _ in $(seq 50); do
    at=$(grep -oE '127\.0\.0\.1:[0-9]+' "$home/log" | head -n 1) && break
    sleep 0.1
done
status=$(curl --silent --show-error "http://${at:?the server does not say where it listens}/api/status")
grep -qF "\"version\":\"$version\"" <<< "$status" || { echo "$status" >&2; exit 1; }
page=$(curl --silent --show-error --fail "http://$at/")
wasm=$(grep -oE '/[^"]*\.wasm' <<< "$page" | head -n 1)
curl --silent --show-error --fail --output "$home/page.wasm" "http://$at${wasm:?the server has no page}"

STREAMER_PAGES=$lib/streamer/pages/streamer-pages cargo test --release --locked -p st-pages --features chromium --test chromium
echo "$name is whole"
