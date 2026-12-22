#!/bin/sh
# SPDX-License-Identifier: MIT
# The bootloader as WebAssembly, for a page (rust/web.rs): tools/web.sh [OUT]   -> build/mboot.wasm
# It needs a stock Rust with the wasm32-unknown-unknown target (rustup target add wasm32-unknown-unknown), or leaves with 3.
set -e
cd "$(dirname "$0")/.."
OUT="${1:-build/mboot.wasm}"
RUSTC="${WEB_RUSTC:-rustc}"
[ -d "$("$RUSTC" --print sysroot 2>/dev/null)/lib/rustlib/wasm32-unknown-unknown" ] || { echo "web.sh: no Rust for wasm32" >&2; exit 3; }
mkdir -p "$(dirname "$OUT")"
VERSION="${MBOOT_VERSION:-$(git describe --tags --always 2>/dev/null | sed 's/^v//')-tug}"
MBOOT_VERSION="$VERSION" "$RUSTC" --edition 2024 --crate-name mboot --crate-type cdylib --target wasm32-unknown-unknown \
    -C opt-level=2 -C panic=abort -C lto=fat -C codegen-units=1 -C strip=symbols -C link-arg=--initial-memory=34603008 \
    --cfg boot_sim --cfg platform_sim --cfg midi_mode --cfg tugboat --cfg web rust/src/lib.rs -o "$OUT"
echo "web: $(wc -c < "$OUT" | tr -d ' ') B -> $OUT ($VERSION)"
