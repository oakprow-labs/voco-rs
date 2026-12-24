#!/bin/sh
# Builds the C ABI crate, checks the header, compiles the C test with the
# system cc and runs it against the golden log.
set -eu

root=$(cd "$(dirname "$0")/../../../.." && pwd)
crate=$root/crates/voco-capi
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT

cargo build -p voco-capi --manifest-path "$root/Cargo.toml"
target=$(cargo metadata --no-deps --format-version 1 --manifest-path "$root/Cargo.toml" |
    sed 's/.*"target_directory":"\([^"]*\)".*/\1/')
lib=$target/debug

declared=$(grep -oE '\bvoco_[a-z_]+\(' "$crate/include/voco.h" | tr -d '(' | sort -u)
case $(uname) in
Darwin) exported=$(nm -gU "$lib/libvoco_capi.dylib" | sed -n 's/.* _\(voco_[a-z_]*\)$/\1/p' | sort -u) ;;
*) exported=$(nm -D --defined-only "$lib/libvoco_capi.so" | sed -n 's/.* \(voco_[a-z_]*\)$/\1/p' | sort -u) ;;
esac
if [ "$declared" != "$exported" ]; then
    echo "header and exported symbols differ" >&2
    echo "header:   $declared" >&2
    echo "exported: $exported" >&2
    exit 1
fi

cc -std=c99 -Wall -Wextra -Wpedantic -Werror -I"$crate/include" \
    "$crate/tests/c/scripted.c" -L"$lib" -lvoco_capi -Wl,-rpath,"$lib" -o "$out/scripted"
"$out/scripted" "$root/crates/voco-wire/tests/golden/fake_conversation.jsonl"
