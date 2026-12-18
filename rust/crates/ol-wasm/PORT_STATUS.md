# ol-wasm port status

Facade over ol-core/ol-web, exported with wasm-bindgen. Verified by
`cargo check`/`clippy`/`build --release` for wasm32 and native unit tests of
the pure logic in `ol-web/src/logic.rs`. **Nothing here has been run in a
browser** (no wasm-bindgen CLI available); runtime behaviour is unverified.

## Surface

- `fromLonLat([lon, lat])`
- `XYZ({url, maxZoom})`
- `TileLayer({source, visible, opacity})`, `VectorLayer({url, visible, opacity})`
  (GeoJSON by URL): `setVisible/getVisible`, `setOpacity/getOpacity`.
  Pass the layer objects in `layers`; state is shared with the map.
- `View({center, zoom|resolution, rotation})`: `getCenter/setCenter`,
  `getResolution/setResolution`, `getZoom/setZoom`, `getRotation/setRotation`,
  `animate({center, zoom, resolution, rotation, anchor, duration, easing})`,
  `getAnimating`, `cancelAnimations`; getters `center/resolution/rotation`.
  Usable before or after attaching; `map.getView()` returns an object sharing
  the same state (live link). Changes bump a revision; the frame loop redraws.
- `Map({target, layers, view})`: `getView`, `getTarget`, `setTarget`
  (element, id, or null to detach), `getSize`, `updateSize`, `getCenter`,
  `getResolution`, `on/un`, `dispose`.
- Events `movestart`, `moveend`, `click`, `pointermove`, `postrender`: the
  listener gets `{type, coordinate, pixel}` (coordinate/pixel on click and
  pointermove only; css pixels relative to the map element).

## Gaps / deviations

- Map initialization is async (WebGPU); `getSize` is undefined until ready.
  `on/un/getView/setTarget` work immediately.
- Opacity: applied to vector fill/stroke alpha only. ol-render has no
  per-layer opacity for tiles yet, so TileLayer opacity is stored but has no
  visual effect. Visibility works for both (hidden tiles are not drawn or
  requested; hidden vector gets an empty shape set).
- `animate` easing is a name string, not a function; no callback argument;
  animation runs only while attached to a running map (it is advanced by the
  map's frame loop).
- `moveend` is derived from per-frame view change (no change and no drag or
  animation), not from an interaction end signal. `click` = pointer
  down/up within 5 px. `pointermove` is not emitted while dragging.
- Events are plain objects, not `MapBrowserEvent`; no `preventDefault`, no
  `map` / `frameState` fields. `on` returns undefined (no event key); `once`
  is missing. Only the five event types above; others throw.
- A `View` shared by two maps works at the state level but is untested.
- `dispose()` stops the frame loop, removes the DOM listeners, canvas and map
  listeners; closures are freed on a microtask. WebGPU resources are released
  when the Rust handle drops. Using the map after dispose is a no-op.
- Not implemented: Map `addLayer/getLayers`, `getPixelFromCoordinate`,
  `getCoordinateFromPixel`, View `fit`, `getExtent`, `setConstrainResolution`,
  min/maxZoom options, interactions, controls, overlays.
- An unattached `View` cannot animate until a map uses it.
