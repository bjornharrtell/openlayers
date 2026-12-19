# Vendored proj4rs 0.1.10 (patched)

Source: crates.io proj4rs 0.1.10 (MIT OR Apache-2.0, https://github.com/3liz/proj4rs/).

Only change: `src/lib.rs` no longer includes `mod wasm;` (the crate's own
wasm-bindgen entry point). It exported `Projection`, `Point` and `transform`
to JS, which collided with the ol-wasm `Point` class. Nothing in ol-proj uses
that module. Remove this directory and the `[patch.crates-io]` entry in
`rust/Cargo.toml` if upstream gains a feature to disable the module.
