# OpenLayers Rust port (Phase 0 spike)

See `../docs/RUST_PORT.md`. Nothing here touches the JS code.

## Layout
- `crates/ol-core`: extent, View (center/resolution/rotation, constraints), XYZ tile grid. No web deps; native tests.
- `crates/ol-proj`: EPSG:4326/3857 fast path; `proj4rs` declared but not wired yet.
- `crates/ol-geom`: GeoJSON (geojson + geo-types) to projected shapes.
- `crates/ol-render`: wgpu renderer, WebGPU only (no `webgl` feature); tiles + fill/stroke. `tess.rs` is pure and unit-tested.
- `crates/ol-web`: web-sys glue: canvas, pointer/wheel, fetch, rAF loop.
- `crates/ol-wasm`: wasm-bindgen facade (`new Map({target, layers, view})`).
- `examples/facade`: HTML+JS page using the facade. `build.sh` builds and prints sizes.
- `ci/rust.yml`: CI workflow draft (fmt, clippy, test, wasm32 build). Copy to `.github/workflows/` to enable.

## Commands
- Native tests: `cargo test -p ol-core -p ol-proj -p ol-geom` (and `-p ol-render` for tess tests if wgpu builds natively).
- Wasm build and example: `examples/facade/build.sh`, then serve `examples/facade` over HTTP and open in a WebGPU browser.

## Facade limitations (Phase 0)
- `new Map(opts)` returns before the WebGPU device is ready; getters return `undefined` until then.
- Layers: `TileLayer({source: new XYZ({url})})`, `VectorLayer({url})` (GeoJSON by URL, fixed style). One XYZ layer used.
- Polygon holes are not filled; strokes have no joins/caps; points are not drawn.
