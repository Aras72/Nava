#!/usr/bin/env bash
# Build Nava's two local engines (tinyasr + tinytranslate) to WebAssembly and install
# them into web/wasm/. Requires Rust with the wasm32-unknown-unknown target:
#   rustup target add wasm32-unknown-unknown
set -euo pipefail

cd "$(dirname "$0")"

export RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+simd128"
cargo build --release --target wasm32-unknown-unknown

mkdir -p ../web/wasm
cp target/wasm32-unknown-unknown/release/nava_asr.wasm ../web/wasm/tinyasr.wasm
cp target/wasm32-unknown-unknown/release/nava_translate.wasm ../web/wasm/tinytranslate.wasm

ls -l ../web/wasm/tinyasr.wasm ../web/wasm/tinytranslate.wasm
