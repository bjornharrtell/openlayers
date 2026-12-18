# ol-render port status (Phase 3, step 1)

## Done
- `overlay.rs`: pure `overlay_matrix(raster_view, current_view, w, h)`
  (column-major 4x4 mapping the cached quad to the current view; handles
  pan, zoom, rotation) and `Settle` debounce (`SETTLE_MS` = 120 ms;
  immediate re-raster on first draw, size change or data/style change).
  Native unit tests cover both, including a check against `to_pixel`.
- `gpu.rs`: overlay texture is kept with its `ViewState` and drawn with a
  per-frame transform; re-rasterized only when `Settle` says so.
- Points: `Shapes.points` (Point, MultiPoint) drawn as circles by
  `raster::rasterize` using `Style::point_radius`, fill and stroke.
- `Style` gained `point_radius` (default 5 px). Fill, stroke color/width,
  dash, cap, join already existed; defaults unit-tested, pixel tests added.

## API notes for ol-web
- No existing function names changed. `Renderer::render` keeps its
  signature (reads `performance.now()` itself). Added `render_at(.., now_ms)`
  and `overlay_pending()`.
- `Shapes` and `Style` have a new public field; struct-literal constructors
  need `..Default::default()`. ol-web only uses `set_vector` (checked by grep).
- ol-web must keep requesting animation frames while `overlay_pending()` is
  true, otherwise the overlay will not re-sharpen after a gesture ends.
  Not wired (outside this task).
- Cargo.toml: web-sys features `Window`, `Performance` added.

## Unverified (no browser / GPU)
- Everything in `gpu.rs` is only compile-checked for wasm32: the quad
  transform on screen, texture reuse, and the 120 ms settle behaviour.
- Matrix orientation is verified only mathematically in native tests.
- While zoomed far out/in the stale overlay is scaled bilinearly; edges of
  the viewport show no content until re-rasterization (no oversized buffer).
- Native clippy reports unused-dependency warnings for wgpu/web-sys
  (wasm-only deps); pre-existing.
