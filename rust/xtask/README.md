# xtask: developer tasks for rust/

Only cargo is needed (no shell, no python). From `rust/`:

    cargo xtask wasm  [--debug|--release] [--out-dir DIR]
    cargo xtask serve [--dir examples/facade] [--port 8000]
    cargo xtask watch [--serve] [--test] [--check] [--debug|--release]
                      [--dir D] [--port N] [--out-dir DIR]

- `wasm`: builds `ol-wasm` (release by default, `--debug` for speed), finds the
  .wasm through cargo's JSON messages, runs `wasm-bindgen --target web`, runs
  `wasm-opt -Oz` if installed, copies `crates/ol-controls/ol.css`, prints raw
  and gzip sizes. Default out dir `examples/facade/pkg`. Fails with the exact
  `cargo install wasm-bindgen-cli --version X` command if the CLI is missing or
  differs from the wasm-bindgen version in Cargo.lock.
- `serve`: static server on 127.0.0.1 (use the printed localhost URL; WebGPU
  needs a secure context), correct content types, `Cache-Control: no-store`.
- `watch`: watches crates/, examples/, Cargo.toml, Cargo.lock (ignores target,
  pkg, .git), 300 ms debounce, kills an in-flight build on a new change, keeps
  watching after failures. Default step is `wasm --debug`-style (debug unless
  `--release`); `--check` runs `cargo check --workspace --target
  wasm32-unknown-unknown` only; `--test` runs `cargo test --workspace` first and
  skips the rest on failure; `--serve` adds the server plus live reload (SSE at
  `/__reload`, script injected into served .html).

xtask is its own workspace (not a member of rust/), with its own Cargo.lock.
Tests: `cd rust/xtask && cargo test`.

## wasm-bindgen-cli-support

It builds here with pure-Rust dependencies (no cc), so it could replace the CLI
in-process and remove version matching. Not adopted: output equality with the
CLI was not verifiable here and it adds a heavy compile; the CLI is kept.

## Unverified

- `wasm` past the wasm-bindgen step (CLI not installable here), wasm-opt path.
- Live reload in a real browser (SSE and injection checked with curl only).
- `--test` flow, macOS/Windows file watching.
- Note: watch with `--check`/default shares cargo's target-dir lock with other cargo runs.
