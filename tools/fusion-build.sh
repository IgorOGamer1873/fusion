#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# fusion-build.sh RESOURCES : builds Fusion twice, with a benchmark in between that tells the
# compiler which code the game runs (profile-guided optimization). RESOURCES is a folder made by
# horizon-prepare. The game opens by itself and closes when the benchmark ends; FUSION_RUN can name
# a command to run it through (a hidden screen).
set -euo pipefail
cd "$(dirname "$0")/.."
resources=$(realpath "${1:?usage: fusion-build.sh RESOURCES}")
target=${CARGO_TARGET_DIR:-$PWD/target}
work=$target/fusion-pgo
# x86-64-v3 is every PC since about 2013 to 2015 (AVX2). FUSION_CPU=x86-64-v2 for older ones.
flags="-C target-cpu=${FUSION_CPU:-x86-64-v3}"
# LLVM overflows rustc's default stack while it links the instrumented game.
export RUST_MIN_STACK=268435456
rm -rf "$work"; mkdir -p "$work/raw" "$work/game"
echo "1/3 the build that takes notes"
CARGO_TARGET_DIR=$target/pgo-gen RUSTFLAGS="$flags -C profile-generate=$work/raw" cargo build --locked --release -p fusion
echo "2/3 playing the benchmark"
for scene in standard travel; do
    HORIZON_NO_AUDIO=1 ${FUSION_RUN:-} "$target/pgo-gen/release/fusion" --resources "$resources" \
        --game-dir "$work/game" --home "$work/game" --width 1920 --height 1080 --benchmark "$scene"
done
llvm-profdata merge -o "$work/fusion.profdata" "$work/raw"
echo "3/3 the final build"
CARGO_TARGET_DIR=$target/pgo-use RUSTFLAGS="$flags -C profile-use=$work/fusion.profdata" \
    cargo build --locked --release -p fusion -p horizon-prepare
echo "ready: $target/pgo-use/release/fusion"
