#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# fusion-package.sh BIN OUT : puts what a player needs in the folder OUT, from the programs in BIN.
# Needs Minecraft's files imported once here (horizon-prepare --prepare --root .): the small Java
# exporters compile against them. No Minecraft file goes in OUT.
set -euo pipefail
cd "$(dirname "$0")/.."
bin=$(realpath "$1"); out=$2
rm -rf "$out"; mkdir -p "$out/exporters" "$out/licenses"
cp "$bin/fusion" tools/fusion-play.sh research-lock.json THIRD_PARTY_NOTICES.md README.md LICENSE "$out/"
cp "$bin/horizon-prepare" "$out/fusion-prepare"
cp LICENSES/* "$out/licenses/"
bundle=$("$bin/horizon-prepare" compile-exporters --root "$PWD" | tail -1)
cp -R "$bundle/server" "$bundle/client" "$bundle/manifest.json" "$out/exporters/"
# Their sources are the key that says the compiled ones are current.
parity=mods/horizon/src/test/java/dev/horizonlab/parity
mkdir -p "$out/$parity"; cp -R "$parity/." "$out/$parity/"
stray=$(find "$out/exporters" -type f ! -name manifest.json ! -path '*/dev/horizonlab/parity/*.class')
[ -z "$stray" ] || { echo "not ours: $stray"; exit 1; }
strip "$out/fusion" "$out/fusion-prepare"
