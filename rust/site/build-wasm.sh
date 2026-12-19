#!/bin/sh
# Build the wasm package into rust/site/pkg (same steps as
# rust/examples/facade/build.sh, other output dir). Needs the wasm32 target and a
# wasm-bindgen CLI matching the wasm-bindgen crate version.
set -eu
cd "$(dirname "$0")/.."
cargo build -p ol-wasm --release --target wasm32-unknown-unknown
W="${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/ol_wasm.wasm"
wasm-bindgen --target web --out-dir site/pkg "$W"
if command -v wasm-opt >/dev/null; then
  wasm-opt -Oz site/pkg/ol_wasm_bg.wasm -o site/pkg/ol_wasm_bg.wasm.opt && mv site/pkg/ol_wasm_bg.wasm.opt site/pkg/ol_wasm_bg.wasm
fi
