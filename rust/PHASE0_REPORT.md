# Phase 0 report

## Update: render strategy change (docs/RUST_PORT.md)
- GeoJSON vector layers: the hand-written ear clipper and stroker (`tess.rs`) were removed. `raster.rs` rasterizes with tiny-skia (fill with even-odd so holes work; stroke with joins, caps, dashes) into a pixmap the size of the viewport. The renderer uploads it with `write_texture` and draws it as a full-screen quad over the tiles. It re-rasterizes only when center/resolution/rotation/size, style or data change.
- `tri.rs`: `triangulate_polygon` uses `rearcut` (rings with holes -> vertices + indices). `Renderer::set_triangles` uploads an indexed mesh drawn by the existing colored pipeline. Minimal; no MVT decoding.
- Dead code removed: `tess.rs`, the per-frame vertex rebuild, the old `Style` struct.
- Native tests added: raster (pixel/hole/dash checks, `to_pixel`), tri (square with hole, area 12). The old tess tests were deleted with the code.

### Risks of the new strategy
- tiny-skia is CPU-only; cost scales with viewport pixels and path complexity. Re-rasterizing per frame during pan/zoom is not yet optimized (no translate-the-old-pixmap during gestures).
- Overlay pixmap is device-pixel sized: memory is w*h*4 bytes, plus a texture upload per re-raster.
- (Resolved: versions and rearcut signature verified by compiling; see Results.)
- tiny-skia and rearcut add to wasm size; not separated out from the total.
- Overlay is composited after the triangle mesh, so GeoJSON draws on top of tile-style triangles.

## Results (compiled and measured)
Toolchain: rustc 1.100, wasm32-unknown-unknown. No browser, no C compiler, no wasm-opt, no wasm-bindgen CLI.

### Compiles
- `cargo check --target wasm32-unknown-unknown` passes for the whole workspace (ol-render, ol-web, ol-wasm included). Versions unchanged: wgpu 22.1, tiny-skia 0.11.4 (`simd` feature kept; it compiles on wasm32), rearcut 1.0.2, geojson 0.24.2, proj4rs 0.1.10, wasm-bindgen 0.2.130.
- `cargo test --workspace` (native): 94 ol-core, 2 ol-proj, 11 + 5 others passed, ol-render 5 passed (raster, tri). No test expectation had to change.
- `cargo fmt --all --check` clean (a `cargo fmt` pass also reformatted some ol-core files; whitespace only).
- `cargo clippy` on ol-render, ol-web, ol-wasm is clean for the code in those crates. Remaining warnings (not fixed, ol-core/ol-proj untouched by request): ol-core 4 lib warnings (needless_range_loop x3, chunks_exact, plus test-only field-assign and range-contains), ol-proj 1 (`matches!`).

### Fixes made
- `rearcut` 1.x API: `earcut(&[f64] flat, &[usize] hole_vertex_indices, dim) -> Vec<N>`; tri.rs now flattens f32 vertices to f64.
- Borrow error in `Renderer::render`: `update_overlay` moved before the tile-draw borrows.
- wgpu 22: `SurfaceTarget::Canvas`, `copy_external_image_to_texture` and `ExternalImageSource` exist only on wasm32 with the `webgpu` feature, so the renderer was moved to `ol-render/src/gpu.rs`, compiled only on `target_arch = "wasm32"`. ol-web and ol-wasm are likewise wasm32-only (empty on native) so `cargo test --workspace` works natively. Workspace wgpu dependency now sets `default-features = false` (silences a manifest warning).
- clippy cleanups in gpu.rs and ol-web (type alias, auto-deref).

### Size (release, opt-level z, LTO, panic=abort)
- `ol_wasm.wasm` straight from cargo: 2,226,166 bytes raw, 526,030 bytes gzip -9.
- This is before wasm-bindgen and wasm-opt, so it is an upper-ish estimate of the final figure. `cargo install wasm-bindgen-cli 0.2.130` fails here: the `ring` dependency needs a C compiler (`cc` missing). wasm-opt is not available. Run `examples/facade/build.sh` on a machine with these tools for final numbers.

### Frame time
Unmeasured numerically. Reported by the project owner: the example runs in Chrome 159 on Linux (wgpu 31) and "works nicely" (tiles, GeoJSON overlay and pan/zoom render). No frame-time figures were taken.

### Runtime findings (first browser run)
- Page must be served from a secure context: `http://localhost:8000/` works; `http://0.0.0.0:8000/` is not secure, so Chrome hides `navigator.gpu`.
- wgpu 22 sent the removed `maxInterStageShaderComponents` limit and Chrome rejected `requestDevice`. Fixed by moving to wgpu 31 (24 also works). Pin a current wgpu and re-test on each major browser release.
- The JS `Map` wrapper must be kept referenced (`window.map`), or the Rust side is freed.
- `wasm-bindgen` CLI must match the crate version exactly (0.2.130).

## What exists
Workspace with six crates; View with constraints, zoom-about-point, pan, clip matrix; XYZ tile grid; Web Mercator fast path; GeoJSON loading; tiny-skia raster overlay for GeoJSON; rearcut triangulation for a vector-tile-style mesh; wgpu pipelines for textured tiles and colored geometry; pointer/wheel handling; facade example page; CI draft.

## Risks found
1. Compiles now, but never run in a browser; frame time is absent and final size needs wasm-bindgen/wasm-opt.
2. Facade: wasm-bindgen cannot make `new Map()` async; the map is not ready when the constructor returns. Layers and views are passed by reading option objects with Reflect, so facade classes are plain value holders; real fidelity (events, setters, observability) is untested.
3. wgpu bundle weight is likely the dominant size cost; unknown until built.
4. (Superseded by the update above: holes and joins now come from tiny-skia/rearcut.)
5. f32 vertices in Web Mercator meters lose precision at high zoom for the rearcut mesh path (the raster path converts to pixels in f64); need a relative-to-center transform in Phase 3.
6. Tile textures lack mip-maps, eviction, and fractional-zoom handling beyond nearest integer level; a tile cache is unbounded.
7. WebGPU-only: browsers without `navigator.gpu` get a message, per the resolved decision.
8. Frame loop closure is leaked (`mem::forget`); no `Map.dispose()`.
9. Geometry coordinates are assumed lon/lat; proj4rs is not yet wired.
