# ol-wasm port status

Facade over ol-core/ol-web, exported with wasm-bindgen. Verified by
`cargo check`/`clippy`/`build --release` for wasm32 and native unit tests of
the pure logic in `ol-web/src/logic.rs`. **Nothing here has been run in a
browser** (no wasm-bindgen CLI available); runtime behaviour is unverified.

## Surface

- `fromLonLat([lon, lat])`
- `XYZ({url, maxZoom})`
- `TileLayer({source, visible, opacity, zIndex})`, `VectorLayer({url, visible,
  opacity, zIndex})` (GeoJSON by URL): `setVisible/getVisible`,
  `setOpacity/getOpacity`, `getZIndex/setZIndex`, `getUrl/setUrl`;
  `TileLayer.getSource()` (snapshot XYZ) / `setSource({url})`. Layers may be
  in `layers` or added later; state is shared with the map.
- `View({center, zoom|resolution, rotation, minZoom, maxZoom,
  constrainResolution})`: `getCenter/setCenter`,
  `getResolution/setResolution`, `getZoom/setZoom`, `getRotation/setRotation`,
  `get/setMinZoom`, `get/setMaxZoom`, `get/setConstrainResolution`,
  `calculateExtent([w, h])` (size optional once a map shows the view),
  `getExtent()`, `fit(extent, {padding: [t, r, b, l], maxZoom, duration})`,
  `animate({center, zoom, resolution, rotation, anchor, duration, easing})`,
  `getAnimating`, `cancelAnimations`; getters `center/resolution/rotation`.
  Usable before or after attaching; `map.getView()` returns an object sharing
  the same state (live link). Changes bump a revision; the frame loop redraws.
- `Map({target, layers, view})`: `getView`, `getTarget`, `setTarget`
  (element, id, or null to detach), `getSize`, `updateSize`, `getCenter`,
  `getResolution`, `addLayer`, `removeLayer`, `getLayers()` (live
  `LayerCollection`: `getArray/getLength/length/item/push/insertAt/remove/
  removeAt/clear`), `getPixelFromCoordinate`, `getCoordinateFromPixel`,
  `on/once/un`, `dispose`.
- `on`/`once` return a key `{type, listener, key}`; `un(key)` and
  `un(type, fn)` both work.
- Events `movestart`, `moveend`, `click`, `pointermove`, `postrender`: the
  listener gets `{type, coordinate, pixel}` (coordinate/pixel on click and
  pointermove only; css pixels relative to the map element).

## Gaps / deviations

- Map initialization is async (WebGPU); `getSize` is undefined until ready.
  `on/un/getView/setTarget/addLayer` work immediately. Before the map size
  is known `getPixelFromCoordinate`, `getCoordinateFromPixel`,
  `getExtent` return undefined; `View.fit` is queued (latest wins) and
  applied when the size is known.
- Layer drawing: all vector layers are drawn (merged, in zIndex order, ties
  in list order). ol-render has one tile cache keyed by tile coordinate
  only and a single vector set/style, so: only ONE tile layer is drawn (the
  topmost visible XYZ layer at first render; it is latched once its first
  tile loads, so later `setUrl`/`setSource`, adding a higher tile layer or
  swapping visibility does not change the source; hiding/removing it just
  hides tiles); all vector layers share one style whose opacity is that of
  the topmost visible vector layer. zIndex orders vector layers among
  themselves and picks the tile layer; tiles are always below vectors.
  Multi-tile needs ol-render changes (source-keyed tiles, per-layer draws).
- `getLayers()` elements and `removeLayer` results are new JS wrappers
  sharing the layer state (no `===` identity); `remove(layer)` matches by
  state. `getLayers` has no events. Adding a layer twice throws.
- `VectorLayer.setUrl` reloads (stale responses are dropped); not-yet-added
  layers just store the url. XYZ `setSource/setUrl` see the latching above.
- `View.fit`: extents only (no geometry), padding array only, `duration`
  animates linear-in-time with in-and-out easing; constrained by min/max
  zoom. `setMinZoom/setMaxZoom/constrainResolution` replace any custom
  resolution constraint. With `constrainResolution` the wheel zooms one
  level per gesture (250 ms throttle); programmatic setZoom snaps
  (nearest). Animations clamp but snap only at their end.
- Opacity: vector fill/stroke alpha and tile opacity (via `Renderer::set_tile_opacity`) are applied; unverified at runtime. (Old note: ol-render had no
  per-layer tile opacity, so TileLayer opacity was stored but had no
  visual effect.) Visibility works for both.
- `animate` easing is a name string, not a function; no callback argument;
  animation runs only while attached to a running map (it is advanced by the
  map's frame loop).
- `moveend` is derived from per-frame view change (no change and no drag or
  animation), not from an interaction end signal. `click` = pointer
  down/up within 5 px. `pointermove` is not emitted while dragging.
- Events are plain objects, not `MapBrowserEvent`; no `preventDefault`, no
  `map` / `frameState` fields. Only the five event types above; others
  throw. The key is a plain object, not an `EventsKey`.
- A `View` shared by two maps works at the state level but is untested; its
  recorded size is that of the last map to measure.
- `dispose()` stops the frame loop, removes the DOM listeners, canvas and map
  listeners; closures are freed on a microtask. WebGPU resources are released
  when the Rust handle drops. Using the map after dispose is a no-op.
- Controls and overlays: see `ol-controls/PORT_STATUS.md` (`addControl`,
  `addOverlay`, default Zoom/Rotate/Attribution, `XYZ({attributions})`).
- Not implemented: layer events, `getSource` on VectorLayer, other
  interaction classes (Draw, Select, ...; see ol-core INTERACTIONS_STATUS.md).
- Interactions (phase 5): the map's input runs through ol-core's
  `Interactions` (`default_interactions()` unless `interactions: [...]` is
  given, which is then used exactly). `map.getInteractions()` (live
  `InteractionCollection`: `getArray/getLength/length/item/push/insertAt/
  remove/removeAt/clear`), `addInteraction`, `removeInteraction`,
  `defaults({dragPan, mouseWheelZoom, doubleClickZoom, pinchZoom,
  pinchRotate, keyboard, altShiftDragRotate, shiftDragZoom, zoomDelta,
  zoomDuration})` (returns an array). Classes `DragPan({kinetic|null,
  active})`, `MouseWheelZoom({duration, timeout, maxDelta, useAnchor,
  constrainResolution})`, `DoubleClickZoom({delta, duration})`,
  `PinchZoom`, `PinchRotate({threshold})`, `KeyboardPan({pixelDelta})`,
  `KeyboardZoom({delta})`, `DragRotate`, `DragZoom({out, minArea})`; all take
  `duration` and `active` and have `setActive/getActive`. Dispatch runs last
  to first, so later-pushed interactions see events first. Wrappers share
  state with the map (no `===` identity; remove by any wrapper). `condition`
  functions, `Collection` events and DragZoom's box overlay are not exposed.
  Wheel zoom with `constrainResolution` now follows ol-core's
  MouseWheelZoom (the old 250 ms one-level throttle is gone). The canvas
  has `tabindex=0` and is focused on pointerdown so key interactions work;
  key events are only seen while the canvas is focused. The wheel and
  consumed key/dblclick events call `preventDefault`. Event times use
  `event.timeStamp` (performance.now timeline), the frame loop ticks the
  interactions with the rAF timestamp, which is on the same timeline.
  Click = single primary press/release within 5 px; `pointermove` is not
  emitted while any pointer is pressed. Unverified at runtime: all of
  this (no browser); only the pure translation (modifiers, button,
  deltaMode, coordinates, time) and the interaction set are native tested.
- An unattached `View` cannot animate until a map uses it.

## Verification

Native tests cover: View zoom limits/snapping, `coordinate_to_pixel`,
layer set order/active tile choice, listener keys/once, fit (pending,
immediate, animated). wasm32 `check`/`clippy` cover the facade and web glue.
Unverified at runtime (no browser): all JS-facing behaviour, GeoJSON
reload, layer add/remove redraw, wheel snapping, `fit` end to end, the
example page.
