# OpenLayers Rust port (Phase 0 spike)

See `../docs/RUST_PORT.md`. Nothing here touches the JS code.

## Layout
- `crates/ol-core`: extent, View (center/resolution/rotation, constraints), XYZ tile grid. No web deps; native tests.
- `crates/ol-proj`: EPSG:4326/3857 fast path; `proj4rs` declared but not wired yet.
- `crates/ol-geom`: GeoJSON (geojson + geo-types) to projected shapes.
- `crates/ol-render`: wgpu renderer, WebGPU only (no `webgl` feature). Tiles are textured quads. GeoJSON vector layers are rasterized on the CPU by `raster.rs` (tiny-skia: fill, stroke with joins/caps/dashes) into a viewport-sized pixmap, uploaded as a texture and composited over the tiles; it is re-rasterized only when the view, size, style or data change. `tri.rs` triangulates polygon rings with holes via `rearcut` for a GPU-drawn colored triangle pipeline (vector-tile-style path, `Renderer::set_triangles`; no MVT decoding, not used by GeoJSON).
- `crates/ol-web`: web-sys glue: canvas, pointer/wheel, fetch, rAF loop.
- `crates/ol-wasm`: wasm-bindgen facade (`new Map({target, layers, view})`).
- `examples/facade`: HTML+JS page using the facade. `build.sh` builds and prints sizes.
- `ci/rust.yml`: CI workflow draft (fmt, clippy, test, wasm32 build). Copy to `.github/workflows/` to enable.

## Commands
- Native tests: `cargo test -p ol-core -p ol-proj -p ol-geom` (and `-p ol-render` for raster/tri tests if wgpu builds natively).
- Wasm build and example: `examples/facade/build.sh`, then serve `examples/facade` (`python3 -m http.server -d examples/facade`) and open `http://localhost:8000/` in a WebGPU browser. Use `localhost` or `127.0.0.1`: other hosts over plain HTTP are not a secure context, so `navigator.gpu` is hidden. The `wasm-bindgen` CLI version must equal the crate version in `Cargo.lock`.

## Facade limitations (Phase 0)
- `new Map(opts)` returns before the WebGPU device is ready; getters return `undefined` until then.
- Layers: `TileLayer({source: new XYZ({url})})`, `VectorLayer({url})` (GeoJSON by URL, fixed style). One XYZ layer used.
- Points are not drawn; the vector style is fixed (the raster Style supports joins/caps/dashes but the facade does not expose them).
- The vector overlay is re-rasterized on every pan/zoom frame (no cached-pixmap translate during gestures).
