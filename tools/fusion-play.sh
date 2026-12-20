#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Starts Fusion with the Minecraft 26.4.1 that Igor's Box (or the official launcher) installed.
# The first run prepares the game files from that copy. Worlds and settings: ~/.local/share/fusion/game
set -euo pipefail
here=$(dirname "$(realpath "$0")")
share=${XDG_DATA_HOME:-$HOME/.local/share}
data=$share/fusion
version=26.4.1
mkdir -p "$data/game"
if ! "$here/horizon-prepare" --check --root "$here" --output "$data/resources" >/dev/null 2>&1; then
    for mc in "$share/igorsbox" "$HOME/.minecraft"; do
        [ -f "$mc/versions/$version/$version.jar" ] && break
        mc=
    done
    [ -n "$mc" ] || { echo "Install Minecraft $version in Igor's Box first, and open it once."; exit 1; }
    json=$mc/versions/$version/$version.json
    echo "First start: preparing the game files from your Minecraft $version..."
    read -r url sha < <(python3 -c 'import json,sys; s=json.load(open(sys.argv[1]))["downloads"]["server"]; print(s["url"],s["sha1"])' "$json")
    curl -fL --progress-bar -o "$data/server.jar" "$url"
    echo "$sha  $data/server.jar" | sha1sum -c --quiet
    "$here/horizon-prepare" --prepare --complete --root "$here" --output "$data/resources" \
        --server-jar "$data/server.jar" --version-json "$json" --client-jar "${json%.json}.jar" \
        --libraries-dir "$mc/libraries" --assets-dir "$mc/assets"
    rm -rf "$data/server.jar" "$here/.local"
fi
cd "$data/game"
exec "$here/fusion" --resources "$data/resources" --game-dir "$data/game" --home "$data/game" "$@"
