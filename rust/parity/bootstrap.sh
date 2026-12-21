#!/bin/sh
# Fetch the tools the parity run needs into rust/parity/.tools (git-ignored) and
# npm install. No root, no C compiler. Needs network access.
set -eu
cd "$(dirname "$0")"
NODE=v22.24.0
WB=0.2.130
mkdir -p .tools
if [ ! -x .tools/node-$NODE-linux-x64/bin/node ] && ! command -v node >/dev/null; then
  curl -fsSL -o .tools/node.tar.xz https://nodejs.org/dist/$NODE/node-$NODE-linux-x64.tar.xz
  curl -fsSL -o .tools/SHASUMS256.txt https://nodejs.org/dist/$NODE/SHASUMS256.txt
  (cd .tools && grep " node-$NODE-linux-x64.tar.xz\$" SHASUMS256.txt | sed 's/ node-/ node.tar.xz # /;s/ #.*//' >/dev/null; \
    exp=$(grep " node-$NODE-linux-x64.tar.xz\$" SHASUMS256.txt | cut -d' ' -f1); \
    echo "$exp  node.tar.xz" | sha256sum -c - && tar xf node.tar.xz && rm node.tar.xz)
fi
if ! command -v wasm-bindgen >/dev/null && [ ! -x .tools/wasm-bindgen-$WB-x86_64-unknown-linux-musl/wasm-bindgen ]; then
  curl -fsSL -o .tools/wb.tgz https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$WB/wasm-bindgen-$WB-x86_64-unknown-linux-musl.tar.gz
  (cd .tools && tar xzf wb.tgz && rm wb.tgz)
fi
PATH="$PWD/.tools/node-$NODE-linux-x64/bin:$PATH"
PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 npm install --no-audit --no-fund --legacy-peer-deps
echo "bootstrap done"
