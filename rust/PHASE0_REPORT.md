# Phase 0 report

## Environment
No Rust toolchain was available (`cargo`, `rustc`, `node`, `wasm-opt` all absent) and no browser. Network was not used.
Consequently **nothing in this change was compiled or run**.

## Verified
- Nothing by execution. Code was reviewed by reading only.

## Not verified (all of it)
- `cargo test` for ol-core, ol-proj, ol-geom, ol-render tess: written, never run. Test expectations were derived by hand and may contain mistakes.
- `cargo fmt` / clippy: not run; formatting is hand-written and may fail `fmt --check`.
- Crate versions in `rust/Cargo.toml` (proj4rs 0.1, geojson 0.24, wgpu 22, wasm-bindgen 0.2, web-sys 0.3) are from memory and unchecked. wgpu 22 API usage (surface target `Canvas`, `copy_external_image_to_texture`, `cache: None`, `compilation_options`) is unverified; the web-sys feature list in ol-web is likely incomplete (e.g. `Window::create_image_bitmap_with_blob`, `HtmlElement::client_width` need checking) and the `wgpu` `webgpu` feature name/behavior must be confirmed.
- wasm32 build, wasm-bindgen output, wasm-opt.
- Rendering, pan/zoom, tile loading, GeoJSON drawing in a WebGPU browser.

## Measurements
- Wasm bundle size (release, wasm-opt): not measured. `examples/facade/build.sh` prints raw, wasm-opt and gzip sizes. Release profile is set to `opt-level="z"`, LTO, `panic="abort"`.
- Frame time: not measured. The renderer rebuilds vertex buffers every dirty frame (no caching); this is a known inefficiency and will distort any first measurement.

## What exists
Workspace with six crates; View with constraints, zoom-about-point, pan, clip matrix; XYZ tile grid; Web Mercator fast path; GeoJSON loading; ear-clipping fill and butt-cap stroke tessellation; wgpu pipelines for textured tiles and colored geometry; pointer/wheel handling; facade example page; CI draft.

## Risks found
1. Unverified code: the whole spike may need compile fixes; decision-gate data (size, frame time) is absent. Recommend running `build.sh` on a machine with a toolchain before the gate.
2. Facade: wasm-bindgen cannot make `new Map()` async; the map is not ready when the constructor returns. Layers and views are passed by reading option objects with Reflect, so facade classes are plain value holders; real fidelity (events, setters, observability) is untested.
3. wgpu bundle weight is likely the dominant size cost; unknown until built.
4. Ear clipping is O(n^2) and has no hole support; a real tessellator (lyon/earcut) is needed. Stroke has no joins, so thick polylines show gaps.
5. f32 vertices in Web Mercator meters lose precision at high zoom; need a relative-to-center transform in Phase 3.
6. Tile textures lack mip-maps, eviction, and fractional-zoom handling beyond nearest integer level; a tile cache is unbounded.
7. WebGPU-only: browsers without `navigator.gpu` get a message, per the resolved decision.
8. Frame loop closure is leaked (`mem::forget`); no `Map.dispose()`.
9. Geometry coordinates are assumed lon/lat; proj4rs is not yet wired.
