# Phase 0 report

## Update: render strategy change (docs/RUST_PORT.md)
- GeoJSON vector layers: the hand-written ear clipper and stroker (`tess.rs`) were removed. `raster.rs` rasterizes with tiny-skia (fill with even-odd so holes work; stroke with joins, caps, dashes) into a pixmap the size of the viewport. The renderer uploads it with `write_texture` and draws it as a full-screen quad over the tiles. It re-rasterizes only when center/resolution/rotation/size, style or data change.
- `tri.rs`: `triangulate_polygon` uses `rearcut` (rings with holes -> vertices + indices). `Renderer::set_triangles` uploads an indexed mesh drawn by the existing colored pipeline. Minimal; no MVT decoding.
- Dead code removed: `tess.rs`, the per-frame vertex rebuild, the old `Style` struct.
- Native tests added: raster (pixel/hole/dash checks, `to_pixel`), tri (square with hole, area 12). The old tess tests were deleted with the code.

### Risks of the new strategy
- tiny-skia is CPU-only; cost scales with viewport pixels and path complexity. Re-rasterizing per frame during pan/zoom is not yet optimized (no translate-the-old-pixmap during gestures).
- Overlay pixmap is device-pixel sized: memory is w*h*4 bytes, plus a texture upload per re-raster.
- Crate versions (tiny-skia 0.11 with `std`,`simd` features; rearcut 0.1) and the `rearcut::earcut(&verts, &holes, &mut idx)` signature are from memory and unchecked. tiny-skia `simd` on wasm32 needs verification (may need to be dropped).
- tiny-skia and rearcut add to wasm size; unmeasured.
- Overlay is composited after the triangle mesh, so GeoJSON draws on top of tile-style triangles.

## Environment
No Rust toolchain was available (`cargo`, `rustc`, `node`, `wasm-opt` all absent) and no browser. Network was not used.
Consequently **nothing in this change was compiled or run**.

## Verified
- Nothing by execution. Code was reviewed by reading only. This update was also not compiled: `cargo`, `rustc` and `rustup` are absent in this environment; the network was used only for web search, and web search returned no docs for rearcut, so its API is unconfirmed.

## Not verified (all of it)
- `cargo test` for ol-core, ol-proj, ol-geom, ol-render (raster, tri): written, never run. Test expectations were derived by hand and may contain mistakes.
- `cargo fmt` / clippy: not run; formatting is hand-written and may fail `fmt --check`.
- Crate versions in `rust/Cargo.toml` (proj4rs 0.1, geojson 0.24, wgpu 22, wasm-bindgen 0.2, web-sys 0.3) are from memory and unchecked. wgpu 22 API usage (surface target `Canvas`, `copy_external_image_to_texture`, `cache: None`, `compilation_options`) is unverified; the web-sys feature list in ol-web is likely incomplete (e.g. `Window::create_image_bitmap_with_blob`, `HtmlElement::client_width` need checking) and the `wgpu` `webgpu` feature name/behavior must be confirmed.
- wasm32 build, wasm-bindgen output, wasm-opt.
- Rendering, pan/zoom, tile loading, GeoJSON drawing in a WebGPU browser.

## Measurements
- Wasm bundle size (release, wasm-opt): not measured; nothing was compiled, so no real figure exists for the tiny-skia/rearcut version either. `examples/facade/build.sh` prints raw, wasm-opt and gzip sizes. Release profile is set to `opt-level="z"`, LTO, `panic="abort"`.
- Frame time: not measured. The GeoJSON overlay is re-rasterized on every view change, which will dominate any first measurement.

## What exists
Workspace with six crates; View with constraints, zoom-about-point, pan, clip matrix; XYZ tile grid; Web Mercator fast path; GeoJSON loading; tiny-skia raster overlay for GeoJSON; rearcut triangulation for a vector-tile-style mesh; wgpu pipelines for textured tiles and colored geometry; pointer/wheel handling; facade example page; CI draft.

## Risks found
1. Unverified code: the whole spike may need compile fixes; decision-gate data (size, frame time) is absent. Recommend running `build.sh` on a machine with a toolchain before the gate.
2. Facade: wasm-bindgen cannot make `new Map()` async; the map is not ready when the constructor returns. Layers and views are passed by reading option objects with Reflect, so facade classes are plain value holders; real fidelity (events, setters, observability) is untested.
3. wgpu bundle weight is likely the dominant size cost; unknown until built.
4. (Superseded by the update above: holes and joins now come from tiny-skia/rearcut.)
5. f32 vertices in Web Mercator meters lose precision at high zoom for the rearcut mesh path (the raster path converts to pixels in f64); need a relative-to-center transform in Phase 3.
6. Tile textures lack mip-maps, eviction, and fractional-zoom handling beyond nearest integer level; a tile cache is unbounded.
7. WebGPU-only: browsers without `navigator.gpu` get a message, per the resolved decision.
8. Frame loop closure is leaked (`mem::forget`); no `Map.dispose()`.
9. Geometry coordinates are assumed lon/lat; proj4rs is not yet wired.
