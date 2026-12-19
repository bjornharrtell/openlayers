#!/bin/sh
# Build the wasm package and report size. Requires rustup (wasm32 target),
# wasm-bindgen-cli matching the wasm-bindgen crate version; wasm-opt optional.
# Development: `cargo xtask wasm` and `cargo xtask watch --serve` (from rust/)
# do the same without shell; see xtask/README.md.
set -eu
cd "$(dirname "$0")/../.."
cargo build -p ol-wasm --release --target wasm32-unknown-unknown
W=target/wasm32-unknown-unknown/release/ol_wasm.wasm
wasm-bindgen --target web --out-dir examples/facade/pkg "$W"
# The page links ./pkg/ol.css so it works when examples/facade is the web root.
cp crates/ol-controls/ol.css examples/facade/pkg/ol.css
P=examples/facade/pkg/ol_wasm_bg.wasm
echo "raw: $(wc -c < "$P") bytes"
if command -v wasm-opt >/dev/null; then
  wasm-opt -Oz "$P" -o "$P.opt" && mv "$P.opt" "$P"
  echo "wasm-opt: $(wc -c < "$P") bytes"
fi
gzip -9 -c "$P" | wc -c | sed 's/$/ bytes gzip/'
echo "serve with: python3 -m http.server -d examples/facade  (open http://localhost:8000/, not 0.0.0.0)"
