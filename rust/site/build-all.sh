#!/bin/sh
# Build the wasm package and the whole example site in one go.
# Needs the same tools as build-wasm.sh (wasm32 target, wasm-bindgen CLI) and python3.
set -eu
cd "$(dirname "$0")"
sh build-wasm.sh
python3 gen_shims.py
python3 build_examples.py --all-mappable
python3 make_index.py
echo "serve with: python3 -m http.server -d $(pwd)"
echo "open http://localhost:8000/dist/index.html (use localhost, not 0.0.0.0)"
