# Spec and plan: OpenLayers to Rust/wasm

Status: proposal. Baseline at 2af3c8d8: 362 JS modules in src (about 111k lines), 270 examples, 464 test files.

## Decisions made
| Area | Choice |
|---|---|
| API | Rust core compiled to wasm, with a JS-compatible facade via wasm-bindgen |
| Rendering | wgpu (WebGPU with WebGL2 fallback), web-sys for DOM and events |
| Projections | proj4rs |
| Geometry and formats | geo-types, geo, geojson, wkt, quick-xml, prost (MVT) |
| Examples and site | Small HTML+JS pages against the facade; Rust is for the library only |

## Crate layout (Cargo workspace)
- ol-core: observables, events, Collection, extent, coordinate, math, easing, View model and constraints, tile grid, tile queue, expression engine, style and color types. No web dependencies.
- ol-proj: proj4rs wrapper, registry, transforms, EPSG:3857/4326 fast paths.
- ol-geom: geo-types wrapper, layouts (XY/XYZ/XYM/XYZM), simplification, flat-coordinate ops, ops missing from geo.
- ol-format: GeoJSON, WKT, WKB, GML, KML, GPX, TopoJSON, MVT, EsriJSON, IGC, OSMXML, polyline.
- ol-render: wgpu renderer for vector, text, icons, tiles, image layers, heatmap, WebGL points.
- ol-web: web-sys glue for map target, pointer and keyboard events, overlays, controls, interactions.
- ol-wasm: wasm-bindgen facade mirroring the JS API; emits .d.ts.
- site/: JS bundle, example pages, docs.

## Risks
1. Text and canvas features (text layout, declutter, line labels, pattern and gradient fills) need a glyph atlas and a tessellator (lyon). Output will differ pixel-wise.
2. Facade fidelity: option objects, callbacks and JS subclassing are hard in wasm-bindgen. The facade supports an explicit subset.
3. Wasm-JS boundary cost for style callbacks on the render hot path.
4. WebGPU availability; WebGL2 fallback has limits.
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
7. Phase 6: facade, typings, migrate 270 examples in batches, site build, docs, npm packaging.
8. Phase 7: pixel-diff review, benchmarks, size budgets, release, migration guide.

Phases 4 and 5 can partly overlap once Phase 3 stabilizes. Do not commit beyond Phase 0 until the spike is reviewed.

## Resolved decisions
1. Location: new top-level rust/ directory alongside the JS until parity. JS is not modified.
2. JS subclassing of core classes: dropped for now; re-evaluate after the first pre-release.
3. Text stack: rendered inside wgpu (glyph atlas, cosmic-text/glyphon). No Canvas2D text.
4. No fallback renderer: no Canvas2D backend. Interpretation to confirm: wgpu WebGL2 backend is also not a supported target (WebGPU only).
5. Initial pre-release drops: GeoTIFF/DataTile, rare formats (IGC, OSMXML, EsriJSON, and other XML/niche formats beyond what the first release needs), and style-integration packages. Remaining formats for pre-release: GeoJSON, WKT, MVT (others deferred).

## Open decisions
1. Confirm item 4 interpretation (WebGPU only vs. wgpu WebGL2 allowed).
2. Approve delegating the Phase 0 spike (in rust/).
