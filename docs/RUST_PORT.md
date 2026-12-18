# Spec and plan: OpenLayers to Rust/wasm

Status: proposal. Baseline at 055d5fde6: 374 JS modules in src (about 123k lines), 286 examples, 496 test files.

## Decisions made
| Area | Choice |
|---|---|
| API | Rust core compiled to wasm, with a JS-compatible facade via wasm-bindgen |
| Rendering | wgpu (WebGPU only) for compositing tiles, images and rasterized layers; tiny-skia for all vector layers; rearcut for vector tiles only; web-sys for DOM and events |
| Projections | proj4rs |
| Geometry and formats | geo-types, geo, geojson, wkt, quick-xml, prost (MVT) |
| Examples and site | Small HTML+JS pages against the facade; Rust is for the library only |

## Crate layout (Cargo workspace)
- ol-core: observables, events, Collection, extent, coordinate, math, easing, View model and constraints, tile grid, tile queue, expression engine, style and color types. No web dependencies.
- ol-proj: proj4rs wrapper, registry, transforms, EPSG:3857/4326 fast paths.
- ol-geom: geo-types wrapper, layouts (XY/XYZ/XYM/XYZM), simplification, flat-coordinate ops, ops missing from geo.
- ol-format: GeoJSON, WKT, WKB, GML, KML, GPX, TopoJSON, MVT, EsriJSON, IGC, OSMXML, polyline.
- ol-render: wgpu compositor for tiles, images and vector textures. Vector layers (all geometry types, dashes, joins/caps, patterns, gradients, icons, text) are rasterized on the CPU with tiny-skia and uploaded as wgpu textures. Vector tiles (MVT) use rearcut to triangulate polygons for GPU drawing. Heatmap and WebGL-points layers are deferred.
- ol-web: web-sys glue for map target, pointer and keyboard events, overlays, controls, interactions.
- ol-wasm: wasm-bindgen facade mirroring the JS API; emits .d.ts.
- site/: JS bundle, example pages, docs.

## Risks
1. Text (layout, declutter, line labels) needs a shaping and glyph-path stack (cosmic-text) feeding tiny-skia. tiny-skia is CPU-only, so large or frequently changing vector layers cost CPU time and texture uploads; wasm is single-threaded unless threads or workers are used. Output will differ pixel-wise from Canvas2D.
2. Facade fidelity: option objects, callbacks and JS subclassing are hard in wasm-bindgen. The facade supports an explicit subset.
3. Wasm-JS boundary cost for style callbacks on the render hot path.
4. WebGPU availability: no fallback by decision.
5. Async and network: fetch and image loading via web-sys and wasm-bindgen-futures.
6. Tests: 464 JS tests become native cargo tests, wasm-bindgen-test, and screenshot tests.

## Parity definition
- Facade passes the ported test suite except tests on a written exceptions list.
- Every example loads and renders; pixel-diff against current output within tolerance.

## Plan
1. Phase 0 (decision gate): workspace, CI, spike with View, tile layer, one vector layer in wgpu, one facade example. Measure bundle size and frame time.
2. Phase 1: ol-core and ol-proj.
3. Phase 2: ol-geom and ol-format (GeoJSON, WKT, MVT first, then XML formats).
4. Phase 3: ol-render (largest, riskiest).
5. Phase 4: sources and layers.
6. Phase 5: ol-web controls, interactions, overlays.
7. Phase 6: facade, typings, migrate 286 examples in batches, site build, docs, npm packaging.
8. Phase 7: pixel-diff review, benchmarks, size budgets, release, migration guide.

Phases 4 and 5 can partly overlap once Phase 3 stabilizes. Do not commit beyond Phase 0 until the spike is reviewed.

## Resolved decisions
1. Location: new top-level rust/ directory alongside the JS until parity. JS is not modified.
2. JS subclassing of core classes: dropped for now; re-evaluate after the first pre-release.
3. Text stack: rendered inside wgpu (glyph atlas, cosmic-text/glyphon). No Canvas2D text.
4. No fallback renderer: no Canvas2D and no WebGL2 backend. Target is WebGPU only (confirmed).
5. Initial pre-release drops: GeoTIFF/DataTile, rare formats (IGC, OSMXML, EsriJSON, and other XML/niche formats beyond what the first release needs), and style-integration packages. Remaining formats for pre-release: GeoJSON, WKT, MVT (others deferred).

6. Vector rendering: tiny-skia for all vector layers (CPU raster to texture). rearcut (earcut port, crates.io) only for vector tiles. Supersedes the spike hand-written ear clipping and stroker in ol-render, which are to be replaced.

## Open decisions
1. Approve delegating the Phase 0 spike (in rust/).
