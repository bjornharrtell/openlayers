# ol-wasm port status

Facade over ol-core/ol-web, exported with wasm-bindgen. Verified by
`cargo check`/`clippy`/`build --release` for wasm32 and native unit tests of
the pure logic in `ol-web/src/logic.rs`. **Nothing here has been run in a
browser** (no wasm-bindgen CLI available); runtime behaviour is unverified.

## Surface

- `fromLonLat([lon, lat])`
- `XYZ({url, maxZoom})`
- `TileLayer({source, visible, opacity, zIndex})`, `VectorLayer({source, style,
  url, visible, opacity, zIndex})`: see "Vector layers" below (`VectorLayer({url})`
  still works as sugar). Common: `setVisible/getVisible`,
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
- Events `movestart`, `moveend`, `click`, `pointermove`, `postrender` (more in the last section): the
  listener gets `{type, coordinate, pixel}` (coordinate/pixel on click and
  pointermove only; css pixels relative to the map element).

## Gaps / deviations

- Map initialization is async (WebGPU); `getSize` is undefined until ready.
  `on/un/getView/setTarget/addLayer` work immediately. Before the map size
  is known `getPixelFromCoordinate`, `getCoordinateFromPixel`,
  `getExtent` return undefined; `View.fit` is queued (latest wins) and
  applied when the size is known.
- Layer drawing: each vector layer is its own renderer slot (own opacity,
  zIndex order, ties in list order; see "Vector layers"). ol-render has one tile cache keyed by tile coordinate
  only, so: only ONE tile layer is drawn (the
  topmost visible XYZ layer at first render; it is latched once its first
  tile loads, so later `setUrl`/`setSource`, adding a higher tile layer or
  swapping visibility does not change the source; hiding/removing it just
  hides tiles). Tiles are always below vectors.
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
- `animate` easing is a name or a function; no callback argument;
  animation runs only while attached to a running map (it is advanced by the
  map's frame loop).
- `moveend` is derived from per-frame view change (no change and no drag or
  animation), not from an interaction end signal. `click` = pointer
  down/up within 5 px. `pointermove` is not emitted while dragging.
- Events are plain objects, not `MapBrowserEvent`; no `preventDefault`, no
  `map` / `frameState` fields. Only the event types listed here; others
  throw. The key is a plain object, not an `EventsKey`.
- A `View` shared by two maps works at the state level but is untested; its
  recorded size is that of the last map to measure.
- `dispose()` stops the frame loop, removes the DOM listeners, canvas and map
  listeners; closures are freed on a microtask. WebGPU resources are released
  when the Rust handle drops. Using the map after dispose is a no-op.
- Controls and overlays: see `ol-controls/PORT_STATUS.md` (`addControl`,
  `addOverlay`, default Zoom/Rotate/Attribution, `XYZ({attributions})`).
- Not implemented: layer events. Edit interactions: see "Edit interactions".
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

## Vector layers, features, styles, hit detection (phase 4, step 4)

State lives in `ol-web/src/vector.rs` (`SourceCell`, `FeatureCell`,
`LayerRender`), `style_spec.rs`, `geomjson.rs` (all native tested); the
JS classes are in `ol-wasm/src/vector.rs`.

- `Feature({geometry, ...props})` or `Feature(geometry)`: `getId/setId`,
  `get/set/unset`, `getProperties/setProperties`, `getGeometry/setGeometry`,
  `setStyle` (Style, Style[], function or null; overrides the layer style).
  `get('geometry')`/`set('geometry', g)` work. Geometry is a class
  instance or a GeoJSON-like `{type, coordinates}` in map coordinates
  (EPSG:3857). Properties are JSON values (functions, DOM objects are not
  kept; `undefined` becomes null).
- `Point, LineString, Polygon, MultiPoint, MultiLineString, MultiPolygon`
  (`new Point(coords)`): `getType`, `getCoordinates`, `setCoordinates`,
  `getExtent`. `feature.getGeometry()` returns a new wrapper linked to the
  feature: `setCoordinates` on it updates the feature (re-index + redraw).
  Mutating the array returned by `getCoordinates` does nothing.
  GeometryCollection is not exposed (`getGeometry` returns undefined).
- `VectorSource({features, url, format})`: `addFeature(s)`, `removeFeature`,
  `clear`, `getFeatures`, `getFeatureById`, `getFeaturesInExtent`,
  `getClosestFeatureToCoordinate(coord, filter)`, `getExtent`, `getUrl`,
  `setUrl`, `on/once/un` for `addfeature`, `removefeature`, `changefeature`,
  `clear`, `change` (listener gets `{type, feature}`; events are delivered
  after the operation, not during it). `url` loads GeoJSON with
  `fetch` (in ol-web) when a map renders a layer using the source; data
  projection EPSG:4326 to EPSG:3857 via ol-proj unless
  `format: {dataProjection, featureProjection}` (or those keys directly)
  say otherwise. Features are shared with the source by cell, so
  `feature.set/setGeometry` goes through `update_feature` (re-index, source
  revision, `changefeature`) and the layer restyles that feature. Wrappers
  returned by queries are new JS objects for the same feature (no `===`).
  An added `Feature` object is the live feature; removing/clearing detaches
  it with its data. A reload (`setUrl`) detaches the old features.
  Adding a feature whose id exists is silently rejected (as in the source).
- `Style({fill, stroke, image, zIndex})`, `Fill({color})`,
  `Stroke({color, width, lineCap, lineJoin, lineDash, lineDashOffset,
  miterLimit})`, `Circle({radius, fill, stroke})`, `RegularShape({points,
  radius, radius2, angle, rotation, fill, stroke})`. Colors: CSS string or
  `[r,g,b,a]`. Sizes are in css px (not multiplied by devicePixelRatio
  here). Not implemented: Text, Icon, `geometry` option, `renderer`.
- `VectorLayer({source, style, opacity, visible, zIndex})`; `style` is a
  Style, an array, or a function `(feature, resolution) -> Style | Style[] |
  null` (null = not drawn); default = OpenLayers default style.
  `setStyle/getStyle` (returns what was set), `getSource/setSource`.
  `VectorLayer({url})` builds a source with that url (and `setUrl` sets it).
- Rendering: `Renderer::set_vector_layers` with one slot per visible vector
  layer in z order. Features are converted from the source directly
  (already EPSG:3857) to `RenderFeature`s and cached per feature by
  source revision. Style functions run again only for features whose
  revision changed, when the layer style changes, or when the resolution
  changed (never on a plain pan frame). A style function that reads other
  state (e.g. a hover set) is not re-run by itself: touch the feature
  (`feature.set(...)`) or call `layer.setStyle` to refresh. Whole-layer
  re-push recreates the renderer slots (all layer textures).
- Hit detection: `map.forEachFeatureAtPixel(pixel, cb(feature, layer),
  {layerFilter, hitTolerance})` (stops at a truthy return and returns it),
  `getFeaturesAtPixel`, `hasFeatureAtPixel`. Layers topmost first, within
  a layer by reverse style z-order (feature z, style z, source order). Uses
  the source R-tree, then `ol_geom` distance queries in map units with
  `(symbol radius | half stroke width + hitTolerance) * resolution`. Points
  need an `image`; lines need a stroke; polygons hit inside when filled,
  and on the outline when stroked (or only the outline when not filled).
  This is geometric, not pixel-exact (no alpha test, no rotation of the
  map is needed since the pixel is unprojected first); a polygon whose
  style has fill hits its whole interior even with a transparent fill.
  Click events: unchanged (`{type, coordinate, pixel}`); call the hit
  methods with `e.pixel`. Style functions may be evaluated by a hit test
  if the layer is stale.
- Small additive changes in other crates: ol-source
  `get_closest_feature_with_uid`, `get_uids`, `feature_revision`;
  ol-render `shapes::flatten_with/flatten_map` (Rect/Triangle/Line now
  flattened too) and re-exports of `LineCap/LineJoin`.
- Unverified at runtime (no browser): everything JS-facing in this
  section, the GeoJSON fetch + load path, the per-layer compositing of
  several slots, hover behaviour in the example, and JS style function
  re-entrancy (a style function that mutates features or the source
  during evaluation).

## Edit interactions (phase 5, step 5)

Adapters and shared state: `ol-web/src/edit/` (`mod.rs`, `interactions.rs`,
`hit.rs`, `cond.rs`; native tested); JS classes: `ol-wasm/src/edit.rs`.

- `Select({condition, multi, layers, filter, hitTolerance, style,
  toggleCondition, addCondition, removeCondition, active})`: `getFeatures()`
  (live `SelectionCollection`: `getArray/getLength/length/item/push/remove/
  clear`; changes made through it fire no `select` event), `on('select')`
  with `{selected, deselected, mapBrowserEvent: {type, pixel, coordinate}}`.
  Default `style` = OpenLayers-like highlight; `null` = no highlight; Style,
  array or function accepted. The style is applied at render time through
  `LayerCell::set_highlights` (feature and layer styles are not touched);
  the per-feature cache is invalidated by the selection revision and a
  style generation.
- `Translate({features, layers, filter, hitTolerance, condition})`:
  `features` = a Select's `getFeatures()` (or the Select; kept live through
  the Select revision) or an array of Features. Events `translatestart`,
  `translating`, `translateend`: `{features, coordinate, startCoordinate,
  delta, pixel}`. Pointer cancel and Escape restore the geometry
  (`translateend`, delta 0).
- `Draw({source, type, minPoints, maxPoints, freehand, style,
  snapTolerance, finishCondition, condition, freehandCondition})`: types
  Point, LineString, Polygon, Circle (32-gon), MultiPoint. `drawstart`,
  `drawend`, `drawabort` with `{feature}` (the feature on drawend is the
  live feature of the source, added through the source so `addfeature`
  fires). `abortDrawing`, `removeLastPoint`, `finishDrawing`. Escape and
  pointer cancel abort. `features` option is not supported (throws).
- `Modify({source|features, deleteCondition, condition, pixelTolerance,
  style})`: `modifystart`/`modifyend` `{features}`. With `features` only
  those features of one source are edited (the first feature's source
  unless `source` is given).
- `Snap({source|features, edge, vertex, pixelTolerance})`: Draw and Modify
  of the same map query active Snap interactions (any position in the
  list). Without `source`/`features` all visible vector layers are used.
  Snap has no events.
- All: `setActive/getActive`, `map.addInteraction/removeInteraction`,
  `getInteractions()`; later-added interactions get events first. `on/once/
  un` with keys. Select ticks every frame for the singleClick delay.
- `layers`: array of layers or `(layer) => boolean`; `filter(feature,
  layer)`. Hit testing is the style-aware layer hit (topmost layer first,
  tolerance in px), layer ids are `LayerCell::uid`.
- Conditions: names `always, never, click, singleClick, pointerMove,
  noModifierKeys, altKeyOnly, shiftKeyOnly, altShiftKeysOnly,
  platformModifierKey(Only), mouseOnly, primaryAction, mouseActionButton,
  targetNotEditable` or a JS function called per event with `{type, pixel,
  coordinate, shiftKey, altKey, ctrlKey, metaKey, button, key,
  originalEvent: {...same flags}}`. For Select `condition`, `click`,
  `singleClick`, `pointerMove`, `altKeyOnly` choose the trigger; other
  conditions filter single clicks. `doubleClick` is unsupported. At most 32
  live function conditions (trampoline table); the slot is freed when the
  interaction is dropped. `coordinate` is only set for events handled
  with a function condition present.
- Sketch/hover overlay: Draw's sketch (outline + cursor point) and Modify's
  hover vertex are drawn on an extra top slot of
  `Renderer::set_vector_layers` (`Renderer::update_vector_layer`, additive
  in ol-render, re-rasterizes just that slot). `style` of Draw/Modify must
  be Style(s) (no functions); default = select-like style.
- Cursor: pointer while a Select with `pointerMove` has a selection or
  Modify hovers a vertex; crosshair while a Draw is active.
- Listener calls are deferred until the interaction set is no longer
  borrowed (`edit::defer`), so listeners may call back into the map,
  add/remove interactions, etc. Source events (`addfeature`,
  `changefeature`) for in-place edits are delivered the same way.
- Small additive changes elsewhere: ol-edit-draw `Draw::finish_drawing`,
  ol-edit-select `Select::has_pending`, ol-render
  `Renderer::update_vector_layer`, ol-web `LayerCell::uid/hit_uids/
  set_highlights`, `LayerSet::by_uid`, `SourceCell::flush_events`,
  `LayerRender::update_hl`, `style_spec::default_edit_style`.
- Gaps: Select `style` shown only on layers of the map (`layers` filter
  does not limit the highlight to those layers); Modify/Draw do not mirror
  OpenLayers' hit detection of vertices drawn with styles; Draw has no
  `features`/`geometryFunction`/`trace`; Circle yields polygons;
  `getFeatures()` is not an `ol/Collection` (no events); the selection
  survives feature removal only as vanished entries (filtered); Escape
  works only while the canvas is focused; JS `style` functions for the
  selection are evaluated per selected feature on re-style only.
- Unverified at runtime (no browser): all JS-facing behaviour, the DOM
  event wiring (cancel, cursor), sketch overlay rendering and
  re-rasterization, the example toolbar. Native tests cover condition
  mapping and trampolines, hit ordering across layers, select (delay,
  layers/filter), selection style cache invalidation, Translate
  following Select, cancel, Draw into a source with `addfeature`,
  Escape/cancel abort, Modify drag with events, Snap, event order,
  deferred callbacks and handle detach.

## Verification

Native tests cover: View zoom limits/snapping, `coordinate_to_pixel`,
layer set order/active tile choice, listener keys/once, fit (pending,
immediate, animated). wasm32 `check`/`clippy` cover the facade and web glue.
Unverified at runtime (no browser): all JS-facing behaviour, GeoJSON
reload, layer add/remove redraw, wheel snapping, `fit` end to end, the
example page.

## Phase 6, step 3: helper modules, sources, GeoJSON, geometry, events

Native tested (ol-core, ol-web): `ol-core/src/sphere.rs`,
`ol-core/src/view.rs` custom easing, `ol-core/src/tilegrid.rs`
(`{-y}`, `{a-c}` in `expand_url`), `ol-web/src/condition.rs`,
`tile_presets.rs`, `geomjson.rs` (format/sphere/transform helpers) and the
event trackers in `logic.rs`. The JS-facing glue is **unverified at runtime**
(no browser, no wasm-bindgen CLI).

- Helper functions (`helpers.rs`): exported as `<module>_<name>`
  (`extent_getCenter`, `coordinate_toStringXY`, `math_clamp`,
  `sphere_getDistance`, `proj_transform`, `easing_linear`, ...);
  `rust/site/exports.json` maps the OpenLayers module paths to them.
  `ol/proj`: `fromLonLat/toLonLat(coord, projection)`, `transform`,
  `transformExtent(extent, src, dst, stops)`, `get` (read-only
  `ProjectionInfo`: `getCode/getUnits/getExtent/getWorldExtent/
  getMetersPerUnit/isGlobal/getPointResolution`), `getPointResolution`,
  `addProjection(get(code))`, and `addProj4Definition(code, proj4def,
  {extent, worldExtent, global, axisOrientation})`, the Rust replacement of
  `proj4.defs()` + `register(proj4)` (ol-proj uses proj4rs). `register`,
  `proj4` and `ol/proj/Projection` are not mapped; `useGeographic` is
  unsupported because `View` has no `projection` option (the view is
  EPSG:3857). Extent and coordinate functions mutate their argument like
  OpenLayers where it does; `dest` arguments are honoured.
- `ol/events/condition` (`site/alias/condition.js`): functions
  `event -> boolean` on `{type, originalEvent}`; each carries a
  `_condName` that `Select/Draw/Modify/Translate` use to select the native
  condition. Map events now carry `originalEvent: {shiftKey, altKey,
  ctrlKey, metaKey, button, pointerType, isPrimary}` (pointer events).
  `unByKey(key | key[])` works on keys from `map/source/interaction .on`.
- Easing: `animate({easing})` accepts a name or a function `t -> number`
  (also the `ol/easing` functions); the function runs in the frame loop and
  must not call into the view.
- Sources: real `OSM`, `XYZ`, `ImageTile`, `StadiaMaps` classes. XYZ-like
  options: `url` (`{z}/{x}/{y}`, `{-y}`, `{a-c}`), `minZoom`, `maxZoom`,
  `tileSize` (number or square `[w, h]`; non-square throws), `attributions`,
  `wrapX` (stored; the renderer always wraps), `tilePixelRatio` (stored only;
  `@2x` Stadia tiles are drawn into 256 px grid tiles). `crossOrigin`,
  `projection`, `tileGrid`, `tileLoadFunction`, `ImageTile.loader` are
  ignored or throw. The tile layer still latches one source (see Gaps).
  `tileSize` 512 makes the grid use 512 px tiles. `TileDebug` is not done.
- `GeoJSON({dataProjection = 'EPSG:4326', featureProjection})`:
  `readFeatures/readFeature/readGeometry` (string or object source),
  `writeFeatures/writeFeature/writeGeometry` (JSON strings) and
  `write*Object`. Without `featureProjection` there is no conversion. Used
  as `VectorSource({url, format})` it keeps working (the source reads the
  format's projections, default feature projection EPSG:3857).
- Geometry methods on the six classes: `clone`, `getClosestPoint`,
  `intersectsCoordinate`, `intersectsExtent`, `transform`, `translate`,
  `rotate`, `scale`, `simplify`, `getFirst/LastCoordinate`, `getLength`,
  `getArea` (planar). Methods that mutate do so in place and update the
  owning feature. `CircleGeometry` (`ol/geom/Circle`; the name `Circle` is
  the style) has center/radius, `clone`, `transform`, `translate`,
  `toPolygon`; as a feature geometry it is stored as a 64-gon.
  GeometryCollection is not done.
- Controls: `ZoomToExtent({extent, label, tipLabel, duration})`;
  `ol/control/defaults` and `ol/interaction/defaults` return arrays with a
  Collection-like `extend`; `map.getControls()` / `map.getOverlays()` are
  live lists (`getArray/getLength/item/push/remove/clear/extend`, no
  events); `map.getEventPixel(event)` / `getEventCoordinate(event)`.
  `ZoomSlider` is not done.
- Map events added: `singleclick` (250 ms after a click unless a second
  click or a DOM `dblclick` came), `dblclick`, `pointerdrag` (pointer moves
  while pressed), `rendercomplete` (first frame after a render with no
  animation, drag, pending tile or overlay re-raster; an approximation: it
  does not wait for vector sources still loading), `loadstart`/`loadend`
  (pending tile requests go from 0 to some, and back). Additive hooks in
  ol-web: `MapEvent.detail` (`PointerDetail`), `MapEvent::bare`, the
  trackers in `logic.rs`, `LayerCell` tile options.

## Phase 6 step 5: view projections and useGeographic

Nothing here has run in a browser or on a GPU; pure logic is covered by
native tests (ol-core view/tilegrid, ol-web userproj/logic/vector,
ol-controls scale). Facade glue (wasm32) is only type-checked.

- `new View({projection, center, zoom, resolution, extent, minZoom,
  maxZoom, constrainResolution, rotation})`: `projection` is a code or a
  `get()` result; the code must be registered (built-in 3857/4326 aliases or
  `addProj4Definition`), else the constructor throws. ol-core `View` takes a
  `ViewProjection` (code, extent, metersPerUnit, global, wrapX) so ol-core
  does not depend on ol-proj. Zoom 0 resolution = longest extent side / 256
  (3857 unchanged: 156543.03...; 4326: 360/256). A projection without extent
  uses the globe in degrees converted by metersPerUnit. For a global
  projection the center is clamped vertically to the extent only (x free);
  an explicit `extent` option replaces that constraint. `getProjection()`
  returns a `ProjectionInfo`. `fit`, `calculateExtent`, `getZoom`, animation
  and rotation work in view units.
- Tile grids: `ol-core TileGrid` has an explicit `origin`; `for_extent`
  (createXYZ/createForProjection) and `with_origin` build non-3857 grids.
  `XYZ({projection, tileGrid})`: `tileGrid` is `new TileGrid({origin|extent,
  resolutions, tileSize, minZoom})`, `createXYZ({extent|projection, ...})` or
  `createForProjection(p, maxZoom, tileSize)` (square tiles only). Without
  `tileGrid` the default grid is built from the view projection extent when
  the map syncs layers; the renderer and the tile planner use the per-layer
  grid (origin, resolutions, tile size) and re-plan when it changes.
- No reprojection: a tile layer whose `projection` differs from the view
  projection is not drawn and an error naming both projections and
  "reprojection is not supported" is logged to the console when the map
  syncs its layers (first render), not at `addLayer`. Layers without a
  `projection` follow the view.
- Vector sources: `VectorSource({url, format})` reads in `dataProjection`
  (default 4326) and converts to the feature projection. With no explicit
  `featureProjection`, that is the view projection of the map showing the
  source, set lazily by the frame loop before a load starts, so creation
  order does not matter; a url source that already loaded is loaded again
  if the map's view projection changes. An explicit `featureProjection`
  pins it. `Feature`/geometry coordinates are in the view projection.
  Hit tolerance is pixels * resolution, so it is in view units for any
  projection. Draw/Modify/Snap work on the source coordinates unchanged.
  Not checked: Draw Circle and sphere helpers still default to EPSG:3857
  (`sphere_getLength/getArea` take a `projection` option).
- Controls: `ScaleLine` uses the view projection and
  `getPointResolution` (metric/imperial in a degree view via meters per
  unit and latitude; `degrees` units use the resolution directly).
  `MousePosition({projection})` transforms from the view projection to any
  registered code (default: the user projection if set, else view
  coordinates). `ZoomToExtent` defaults to the view projection extent.
- User projection (`ol_web::userproj`, thread-local): exports
  `useGeographic`, `setUserProjection`, `clearUserProjection`,
  `getUserProjection`, `toUserCoordinate`, `fromUserCoordinate`,
  `toUserExtent`, `fromUserExtent`. When set, these facade APIs convert
  (user <-> view projection): `View` constructor `center`/`extent`,
  `getCenter`/`setCenter`, `center` getter, `calculateExtent`/`getExtent`,
  `fit(extent)`, `animate({center, anchor})`, `Map.getCoordinateFromPixel`,
  `getPixelFromCoordinate`, `getEventCoordinate`, map event `coordinate`,
  `Overlay` position (constructor, `setPosition`, `getPosition`; uses the
  view projection of the most recently created map), `MousePosition`
  default projection. NOT converted: `View.fit(geometry)` (not supported
  anyway), `Feature`/geometry coordinates (they stay in the view projection;
  convert with `fromLonLat`-style helpers or `transform`), `Draw`/`Modify`
  results and sketches, `Select`/`Translate` coordinates, `Snap`,
  `getCenter` on `animate` start values, `ZoomToExtent({extent})`. Unlike
  OpenLayers, `VectorSource` GeoJSON loading is not changed by the user
  projection: it follows the view projection.
- `ol/proj/proj4` `register`, `ol/proj/Projection` constructor, `getTransform`
  and `clearAllProjections` are still not mapped. `TileWMS`, `WMTS`, image
  layers are not available.
- Unverified at runtime: everything above in a browser; the layer-mismatch
  error path; lazy source reload; wasm size impact.

# Phase 6, step 6: Icon and Text styles

## Done
- `new Text({text, font, offsetX, offsetY, scale, rotation, rotateWithView,
  textAlign, textBaseline, placement, fill, stroke, backgroundFill,
  backgroundStroke, padding, maxAngle, overflow})`, `getText/setText`,
  `getFont/setFont`. `text` may be a string or a rich text array
  (`[text, font, ...]`): flattened to the concatenated plain text, per-run
  fonts are ignored. Without `fill` the OL default `#333` is used.
- `new Icon({src, anchor, anchorXUnits, anchorYUnits, anchorOrigin, color,
  opacity, scale, rotation, size, offset, width, height, displacement,
  crossOrigin, imgSize})`, `getSrc`, `getOpacity`. `src` may be a URL or a
  data URI.
- `Style({text, image: Icon|Circle|RegularShape, ...})`; `style.getText()`
  returns the Text shared with the Style, `setText(Text)`, `getImage()`
  returns a copy (new Circle/RegularShape/Icon).
- A style function may return a new `Text` per feature: the per-feature
  render cache re-runs it only when the feature revision or the resolution
  changes (native test in `ol-web/src/vector.rs`).
- `rust/site/exports.json`: `ol/style/Text.js`, `ol/style/Icon.js` and the
  `Text`/`Icon` names of `ol/style.js`. `check_imports.py`: fully mappable
  examples 71 -> 82.
- Demo: labelled points and an Icon marker (inline SVG data URI) in
  `examples/facade/index.html`.

## Unverified (no browser)
- All Canvas2D text measurement/drawing, icon loading, DPR scaling and the
  Renderer wiring (`ol-web/src/browser_style.rs`, `set_providers`).
- `setText` on a Text already used in a cached layer style does not
  restyle by itself: call `layer.setStyle(...)`/change the feature.
- Not implemented: declutter, curved line text, `rotateWithView`, `overflow`
  and `maxAngle` (stored only), per-run rich text fonts, `Icon.rotateWithView`.
- Icon hit area is the scaled `imgSize`/`size` box; icons without either
  are not hit-detectable (the decoded size is not known to the hit test).
- Files outside this part touched (additive): `ol-web/src/web.rs` (provider
  install, 6 lines), `ol-web/src/lib.rs`, `ol-web/Cargo.toml` (web-sys
  features).

# Vector tile layers (Phase 6, step 8)

- `MVT({layers, layerName, idProperty})` (`ol/format/MVT.js`;
  `featureClass` ignored), `VectorTileSource({url|urls, format, maxZoom,
  minZoom, tileSize=512, attributions, projection, tileUrlFunction})`
  (`ol/source/VectorTile.js`), `VectorTileLayer({source, style, declutter,
  opacity, visible, zIndex})` (`ol/layer/VectorTile.js`) with
  `get/setSource` (snapshot source), `get/setStyle`, opacity, visible,
  zIndex. `declutter`, `renderMode`, `background` are ignored.
- `Feature#getType()` added. `forEachFeatureAtPixel`, `getFeaturesAtPixel`,
  `hasFeatureAtPixel` include vector tile layers; features carry the source
  layer name in `layer` (or `layerName`).
- `check_imports.py` fully mappable: 86 -> 90.
- Release wasm size: 4582094 bytes (raw).
- Unverified at runtime: everything (no browser, GPU or real tile servers);
  compile/clippy/native tests only. A live source object is not shared with
  the layer (`getSource` returns a snapshot).

# Vector formats: KML, GPX, TopoJSON, WKT, Polyline, WKB

- Classes `KML`, `GPX`, `TopoJSON`, `WKT`, `Polyline`, `WKB` (`ol-wasm/src/formats.rs`, logic in `ol-web/src/formats.rs`), imports `ol/format/<Name>.js` in `rust/site/exports.json`. `check_imports.py` fully mappable examples 86 -> 93 on the original base (98 after rebasing onto the vector tile work).
- Common: `{dataProjection = 'EPSG:4326', featureProjection}` in the constructor and per call, `readFeatures`, `readFeature`, `readGeometry`, `writeFeatures`, `writeFeature`, `writeGeometry`, `getType`. Sources may be a string, an XML Document/Element (serialized with XMLSerializer) or, for WKB, an ArrayBuffer/Uint8Array. Writers return strings (WKB with `hex: false`: Uint8Array); no `writeFeaturesNode`/object variants.
- KML options `extractStyles`, `showPointNames`, `defaultStyle`; read features get their own `Style` objects (stroke, fill, Icon with hotSpot anchor, name label). `readName` works; `readNetworkLinks` throws (unsupported), as do gx:Track, `writeStyles`, `iconUrlFunction`, `crossOrigin`. `readGeometry` of a GeometryCollection (e.g. mixed MultiGeometry) is `undefined`, as GeometryCollection is not a facade class.
- GPX `readMetadata`; TopoJSON `layerName`, `layers` (read only); WKT `splitCollection`; Polyline `factor`, `geometryLayout` XY/XYZ; WKB `splitCollection`, `hex`, `littleEndian`, `ewkb`, `srid` (true: from `dataProjection`, number, false).
- `VectorSource({url, format})` with any of these loads through fetch: text for all but `WKB({hex: false})`, which loads as ArrayBuffer. The format's projections apply (feature projection follows the map view as for GeoJSON unless given). Features read from KML keep their derived style (own feature style). Without `format` the source still loads GeoJSON. Files touched outside this part (additive): `ol-web/src/vector.rs` (`set_format`, `set_from_payload`), `ol-web/src/web.rs` (`load_geojson` fetches bytes or text), `ol-web/src/lib.rs`, `ol-wasm/src/vector.rs` (format hookup, `styles_arg` visibility), `ol-wasm/src/lib.rs`, `site/site_lib.py` (scan `format_class!`).

## Unverified (no browser)
- All JS-facing behavior: constructors, XMLSerializer path for Document/Element sources, Uint8Array/ArrayBuffer handling, VectorSource loading with these formats (fetch, array buffer), `_id` lookup of the format object in `VectorSource`. Only the Rust cores are tested natively.
- A `WKT`/`Polyline` source reads one feature per response (as OpenLayers).
- KML icon scale uses the declared `gx:w`/`gx:h`; KML `gx:x`/`gx:y` offsets use the top-left origin of this port's Icon.

## Phase 6, step 7: TileWMS, ImageWMS, ImageStatic, ImageLayer

JS glue in `ol-wasm/src/wms.rs`; native-tested logic in `ol-web`
(`wms.rs`, `image_layers.rs`, `load_events.rs`). Nothing here has run in a
browser, on a GPU or against a WMS server.

- `new TileWMS({url | urls, params, serverType, hidpi, projection,
  tileGrid, tileSize, gutter, attributions, tileUrlFunction})`; use as
  `new TileLayer({source})`. `getParams/setParams/updateParams` (changing
  params drops the layer's tiles and reloads), `getUrls/setUrl/setUrls`,
  `getGutter`, `setTileUrlFunction`, `getAttributions`,
  `on/once/un` for `tileloadstart/tileloadend/tileloaderror` (listener gets
  `{type, url, tileCoord, tile: {src, getTileCoord()}}`; an array of types
  works). `TileLayer.getSource()` returns the live `TileWMS` for WMS
  layers. Axis order, versions and hidpi: see ol-web status.
- `tileUrlFunction(tileCoord, pixelRatio, projection)` is supported on
  `TileWMS`: called on the main thread per planned tile (string result;
  `projection` is the `get()` object); it must not call into the map.
  `tileLoadFunction` is ignored with a console warning. `gutter` is stored
  only. Only the tile grid of the source is used: no reprojection.
- `new ImageWMS({url, params, ratio = 1.5, hidpi, serverType,
  projection, attributions})`, `new ImageStatic({url, imageExtent,
  projection, attributions})`, `new ImageLayer({source, opacity, visible,
  zIndex})` with `getSource/setSource`, `get/setOpacity`, `get/setVisible`,
  `get/setZIndex`. ImageWMS: `getParams/setParams/updateParams/getUrl/
  setUrl`; both: `on/once/un` for `imageloadstart/imageloadend/
  imageloaderror` (`{type, url}`), `getAttributions`; ImageStatic:
  `getImageExtent/getUrl`. No min/max zoom or resolution options (other
  layer classes have none). `crossOrigin` ignored, `imageLoadFunction`
  ignored with a warning.
- Draw order: image layers and tile layers form one stage below vector
  layers, ordered by z-index, ties in layer list order.
- `rust/site/exports.json`: `ol/source/TileWMS.js`, `ol/source/ImageWMS.js`,
  `ol/source/ImageStatic.js`, `ol/layer/Image.js`. `check_imports.py` fully
  mappable examples: 86 -> 95. `ol/source/Image.js` (custom `createLoader`
  based examples: mapserver-wms, mapserver-cgi, wms-image-svg) is not
  mapped.
- Unverified: all of the above at runtime; event timing; fetch/CORS of WMS
  images; the GPU image path.

## Phase 7 step 4: TileJSON and proj4 register

- `new TileJSON({url, tileJSON, crossOrigin, jsonp, tileSize, wrapX,
  attributions})` (`ol-wasm/src/tilejson.rs`, parser
  `ol_web::tilejson::parse_tilejson`, native-tested). `url` is fetched
  with `fetch`; `tileJSON` (object or string) is applied at once. Used:
  `tiles[0]` (with `scheme: tms` every `{y}` becomes `{-y}`), `minzoom`,
  `maxzoom` (default 22), `attribution` (HTML kept; the `attributions`
  option wins). Ignored: `bounds` (use the layer `extent` option once it
  exists), `grids`/`data`/`template`, `crossOrigin`, `jsonp`. The source
  has `getState()` (`loading|ready|error`), `getTileJSON()`,
  `getUrls()`, `getAttributions()`, `on/once/un` for `change` and `ready`.
- Layers using it start with an empty url: the tile model requests
  nothing for an empty url (`source_tile_url` returns `None`). On `ready`
  the url, zoom range, tile size and attribution are set on every attached
  layer (same path as `setUrl`). `TileLayer.getSource()` still returns a
  snapshot `XYZ`, not the live `TileJSON`.
- `ProjectionInfo.setExtent(extent)` / `setWorldExtent(extent)`: rebuild
  the registry entry (`ol_proj::set_extent` / `set_world_extent`, tested).
  The object they are called on is updated; other earlier `get()` results
  stay stale copies.
- Site: bare `proj4` and `ol/proj/proj4.js` (`register`) via
  `rust/site/alias/proj4.js` and `proj4-register.js` (see site README).
  Fully mappable examples: 107 -> 114.
- TileJSON examples (7): tilejson, layer-extent, layer-group,
  min-max-resolution, semi-transparent-layer, layer-zoom-limits, utfgrid.
  Now map by imports: tilejson, layer-extent, min-max-resolution,
  semi-transparent-layer, layer-zoom-limits (5). layer-group needs
  `ol/layer/Group.js`; utfgrid needs UTFGrid.
- proj4 examples (14): cog-modeltransformation, cog-projection,
  equal-earth-geojson, geozarr-datacube, multiple-cogs, print-to-scale,
  reprojection-by-code, reprojection-image, reprojection,
  scaleline-indiana-east, sphere-mollweide, stac-item,
  vector-tiles-reprojected, wms-image-custom-proj. Now map by imports:
  reprojection-image, scaleline-indiana-east (2). The rest are blocked by
  other modules (WebGLTile, GeoTIFF, WMTS, Graticule, Projection class,
  TileDebug, ol/render/Feature, ol-mapbox-style, ...). reprojection-image
  and others still need layer reprojection to render correctly.
- Unverified (no browser): the fetch path, event timing, the shims in a
  page, that the facade `transform` accepts the arrays the shim passes.
  Exact proj4 behaviour (axis, towgs84, nadgrids) is whatever proj4rs
  does; WKT definitions (reprojection-by-code) are not parsed and log an
  error. `fromProjectionCode` and `ol/proj/Projection` are not provided.

## View constraints (phase 7, step 3)

- `new View({...})` parses `extent`, `constrainOnlyCenter`, `smoothExtentConstraint`, `showFullExtent`, `multiWorld`, `resolutions`, `zoomFactor`, `maxResolution`, `minResolution`, `minZoom`, `maxZoom`, `constrainResolution`, `enableRotation`, `constrainRotation` (boolean or number), `rotation`. `zoom` uses `getResolutionForZoom` (the `resolutions` list when present).
- New methods: `getMinResolution`, `getMaxResolution`, `getResolutions`, `isDef`, `getConstrainedZoom/Resolution/Center`, `getResolutionForZoom`, `getZoomForResolution`.
- Options used by examples/*.js `new View({})` (view count): extent 11, minZoom 12, maxZoom 23, rotation 7, showFullExtent 5, multiWorld 5, resolutions 3, constrainOnlyCenter 3, padding 1, constrainRotation 1, constrainResolution 1.
- Unverified at runtime (no browser): all facade behaviour; the constraint logic itself is covered by native tests in ol-core. `smoothResolutionConstraint` is ignored.

## Layer options (Phase 7, gap `layer-options`)

Shared by `TileLayer`, `VectorLayer`, `ImageLayer`, `VectorTileLayer`
(`src/layer_opts.rs`, macro `layer_common!`):

- Constructor options: `minResolution`, `maxResolution`, `minZoom`,
  `maxZoom`, `extent`, `background` (CSS color string or function of the
  resolution returning one), `className`, `preload`, `properties`.
- Getters/setters: `get/setMinResolution`, `MaxResolution`, `MinZoom`,
  `MaxZoom`, `Extent`, `Background`, `getClassName`, `get/setPreload`.
- Observable: `get/set/getProperties/setProperties/on/once/un` with
  `change:<key>` (and `propertychange`) events `{type, key, oldValue}`
  for `opacity`, `visible`, `zIndex`, the new options, custom properties
  and `change:source` (fired by `setSource`). `set(key, v, silent)`.
  Listener/property state is kept per layer cell in a thread-local table
  (never freed). `un` takes a key object or `(type, listener)`.
- Semantics: see ol-web PORT_STATUS (`Layer.js` inView: minZoom exclusive,
  maxZoom inclusive).
- `className` is stored only (all layers share the map canvas).
  `preload` is stored only (no-op). `background` applies to TileLayer and
  VectorTileLayer only; a function returning a non-string paints nothing.
- Not done: `getMinZoom` etc. are not live-linked to the source; `set` of
  `source` through `set('source', ...)` only stores a property.
- Unverified at runtime (no browser/GPU): all of the above, including
  the observable events and the visual result of scissor/background.

## Flat styles (phase 7, `flat-style`)

- `flat.rs`: `style_def_arg` (used by `style` options and `setStyle` of
  VectorLayer/VectorTileLayer/Feature/Select/Modify) accepts a plain
  object, a non-empty array of plain objects (flat styles or rules
  `{filter, style, else}`), or a function returning one; `Style`
  instances/arrays and null behave as before. The JS value is converted
  to JSON once per `setStyle`; parsed styles are cached by JSON text
  (a new object with identical content reuses the parse). Expression-free
  styles become `StyleDef::Static`; others a `StyleDef::Func` evaluated
  per feature and resolution, so the existing per-feature/tile style
  cache applies. A function returning a flat style is re-parsed from the
  cache on each call (JSON conversion per call: slower than returning a
  `Style`).
- Unsupported keys: logged once with `console.warn` and ignored; a
  structurally invalid style (non-object, unknown operator, wrong arity,
  object without any symbolizer key, non-literal `icon-src`) throws
  `Invalid flat style: ...` at `setStyle`/option time (from a style
  function it is logged and the feature gets no style). Keys and
  expressions: see ol-web PORT_STATUS.
- `ol/style/flat.js` is only referenced in JSDoc `import()` types in
  examples; no import alias is needed. `layer.setStyle(obj)` /
  `getStyle()` return the value given.
- Unverified at runtime (no browser/GPU): conversion of real JS style
  objects through `JSON.stringify`, console warnings, rendering of the
  produced styles. Native tests cover parsing, evaluation and conversion.

## Helper modules: Collection, color, transform, proj extras

Examples use exactly (grep of `examples/*.js`):
- `ol/Collection`: `new Collection(array)` (vector-labels-justify-text, as
  the `features` option of VectorSource).
- `ol/color`: `asArray` (export-map).
- `ol/transform`: `create`, `compose`, `toString` (offscreen-canvas),
  `composeCssTransform` (svg-layer).
- `ol/proj`: `getTransform` (reprojection-by-code),
  `addCoordinateTransforms` (wms-custom-proj).

Implemented:
- `ol-core::transform` (new, pure): create, reset, multiply, apply, rotate,
  scale, translate, compose, composeCssTransform, invert, toString/fromString.
- `ol-proj`: user transform registry (`add_custom_transform`,
  `clear_custom_transforms`); user transforms take precedence over built-in
  ones; `ol_proj::clear()` drops them.
- `ol-wasm/src/collection.rs`: `Collection` class over
  `ol_core::collection` (getArray, getLength, item, push, pop, insertAt,
  removeAt, remove, setAt, clear, extend, forEach, on/un for `add`,
  `remove`, `change:length`, `unique` option). `on` returns a key for
  `unByKey`. `array_arg` accepts a Collection (a snapshot of getArray())
  for `layers`, `controls`, `interactions`, `features`; later changes
  are NOT mirrored into the map/source.
- `ol-wasm/src/color_fns.rs`: `asArray`, `asString`, `fromString`,
  `toString`, `isStringColor` (CSS subset of `ol_core::color`; no canvas
  fallback, no lchuv/normalize as no example uses them).
- `ol-wasm/src/transform_fns.rs`: `ol/transform` functions (arrays are
  modified in place), `proj.getTransform`, `proj.addCoordinateTransforms`,
  `proj.clearAllProjections`. `exports.json` maps all of them;
  `site_lib.scan_facade_exports` knows the `color_`/`transform_` prefixes.
- `check_imports.py`: 115 fully mappable (was 114; the rest of the
  affected examples also need Projection class, Layer render, workers).

Unverified (no browser): all wasm-bindgen glue (Collection events and
listeners, JS callbacks in addCoordinateTransforms, getTransform's
returned function). Native tests cover the pure pieces only
(ol-core transform, ol-proj custom transforms, existing collection/color).
The wasm crate is empty on native targets, so facade code is only
type-checked for wasm32.

## Overlay extras (gap `overlay-extra`)

- Subset used by `examples/*.js` (grep): `new Overlay(` in 7 examples;
  options `autoPan`, `className`, `insertFirst`, `stopEvent`; methods
  `getElement`, `getPosition`, `setPosition`, `setOffset`.
- Added: options `id`, `className`, `stopEvent` (true: overlay lives in
  the controls container), `insertFirst`, `autoPanMargin`,
  `autoPanAnimation.duration`; `getId`, `getOptions`, `getPositioning`,
  `setElement`, `setMap(null)`, `on/once/un` (`change:position`,
  `change:element`, `change:offset`, `change:positioning`, `change:map`);
  `map.getOverlayById`. `getOverlays()` prunes overlays removed via
  `setMap(null)`.
- Pure logic: `ol-controls/src/autopan.rs` (`auto_pan_delta`,
  `overlay_rect`, `positioning_name`), natively tested.
- Not done: `getMap` returns `null`; `setMap(map)` throws (use
  `map.addOverlay`); `change:*` events are only fired by the setters
  (not by `set('position', ...)`/`get`); event objects are plain
  `{type, key}`; `autoPan.animation.easing` ignored.
- Unverified (no browser): DOM container choice, insertFirst ordering,
  autoPan on real layouts, listener calls from JS.

## Style geometry (phase 8, gap `style-geometry`)

Usage shapes of `new Style({geometry|renderer})` in examples/*.js:
- static geometry: `geometry: new Point(..)` style over a feature (modify-scale-and-rotate, polygon vertices etc.);
- function `feature -> geometry`: polygon-styles (`new MultiPoint(ring)` = vertices), modify-scale-and-rotate (`feature.get('modifyGeometry').geometry || feature.getGeometry()`), draw-and-modify-geodesic (returns a property value);
- property name string: none found;
- `renderer`: only style-renderer.js (canvas callback).

Done: `Style({geometry})` accepts a geometry class, a property name
(`'geometry'` = the feature geometry; other names: a geometry object or
GeoJSON-like value) or a function `(feature) -> geometry`. `Style#getGeometry`
(option as given or null), `getGeometryFunction`, `setGeometry` (applies at
the next style evaluation). One feature can carry several styles each on its
own geometry. A geometry resolving to nothing skips that style.
Files: `ol-render/src/style.rs` (`FeatureStyle::geometry_src`, opaque
`GeometrySource`), `ol-web/src/vector.rs` (`StyleGeometry`,
`resolve_style_geometries`, cache and hit detection), `ol-wasm/src/vector.rs`.
The result is cached per feature revision and resolution like the style
(a function geometry sees the feature at that revision; a geometry that
depends on other state needs a feature change or `layer.setStyle`).
Not supported: `renderer` (ignored with a one-time console warning);
GeometryCollection results (not a facade class) are not drawn.
Unverified: JS callbacks and rendering in a browser/GPU (native tests cover
resolution, caching, hit detection). `check_imports.py`: 114 fully mappable
(unchanged).

## Phase 8 step 3: Projection class (gap `projection-class`)

Example usage shapes (grep of `examples/*.js`):
- `new Projection({code, units: 'pixels', extent})` as `ImageStatic` projection (static-image).
- `new Projection({code, extent, units: 'm'})` + `addProjection` + `addCoordinateTransforms('EPSG:4326', projection, fwd, inv)` (wms-custom-proj).
- `new Projection({code, units: 'm'})` without extent as View projection (wms-no-proj); `{code, extent}` as ImageWMS projection (wms-image-custom-proj, with proj4 registered under the same code, so the existing definition wins).
- `{code, extent, worldExtent}` for View/Graticule (sphere-mollweide); `{code, units: 'tile-pixels', extent}` as GeoJSON `dataProjection` (geojson-vt).
- `getTransform('EPSG:4326', newProj)` (reprojection-by-code) is NOT provided.

Implementation:
- ol-proj: `Projection::unit_only(code, units, metersPerUnit, opts)` (kind `UnitOnly`, no proj4 definition); `add_transform(src, dst, fn)` registers a custom transform that takes priority for exactly that pair; `clear()` drops them. Unit-only projections transform only to an equivalent (same code) projection; other pairs give no transform.
- ol-wasm `projection_class.rs`: `new Projection({code, units = 'm', extent, axisOrientation, global, metersPerUnit, worldExtent, getPointResolution})`. The facade class `ProjectionInfo` is renamed `Projection` (same object returned by `get(code)`). The constructor registers the projection under `code` if the code is free (OpenLayers does not; this lets View/ImageStatic/tile grids that resolve projections by code accept it). If the code exists (e.g. proj4 registered), the registered one is kept for lookups; `addProjection(p)` always replaces.
- `setExtent/setWorldExtent` on any `Projection` update the registry when the code is registered. `setGetPointResolution(fn|null)` and the `getPointResolution` option store a JS callback `(resolution, point) => number` per code, used by `getPointResolution` (method and ol/proj function).
- `addCoordinateTransforms(source, destination, forward, inverse)`: both projections must be registered (or code strings of registered projections). Callbacks take `[x, y]` and return `[x, y]` (errors / bad returns give NaN). They are called once per coordinate across the JS/wasm boundary: `transformExtent` = 4 calls per stop, so reprojecting many coordinates is slower than built-in transforms. Used by `transform`, `transformExtent`, `fromLonLat/toLonLat`, `ScaleLine`, `MousePosition`.
- Not provided: `fromProjectionCode`, `getTransform`, layer reprojection (a layer projection different from the view still logs "reprojection is not supported").
- Site: `ol/proj/Projection.js` default -> `Projection`; `ol/proj.js` `addCoordinateTransforms`. `check_imports.py`: 118 fully mappable (was 114).

Unverified (no browser): all JS-facing behavior (constructor, callbacks, examples rendering). Native tests cover unit-only projections and custom transforms in ol-proj; wasm build checked only for compilation. Release wasm: 5429420 bytes.

## Phase 9 step 2a: pure helper facade gaps

New facade file `ol-wasm/src/extent_fns.rs` (flat `<module>_<name>` exports,
listed in `rust/site/exports.json`); pure logic in ol-core (`color.rs`
named colours, `hsl/hsla/hwb/lch` parsing) and ol-format (`polyline.rs`
JS-compatible 32-bit integer encode/decode helpers), native tested.

Added: `ol/extent` coordinateRelationship, intersectsSegment, getDifference,
subtractExtents, wrapX, wrapAndSliceX, getWorldOffsets, approximatelyEquals,
createOrUpdate{Empty,FromCoordinate,FromCoordinates,FromRings,
FromFlatCoordinates}, extend{Coordinate,Coordinates,Rings,FlatCoordinates,XY},
forEachCorner, getCorner, getRotatedViewport, returnOrUpdate. `ol/math`
round, floor, ceil, wrap, squaredSegmentDistance, solveLinearSystem.
`ol/coordinate` closestOnCircle, wrapX, wrapXNearest, getWorldsAway.
`ol/format/Polyline` encode/decode Deltas, Floats, SignedIntegers,
UnsignedIntegers, encodeUnsignedInteger. `ol/color` rgbaToLcha, lchaToRgba,
withAlpha; `asArray(array)` returns the same instance, `asString(string)`
returns the string; all 148 CSS named colours, `hsl/hsla/hwb`, `lch(...)`
incl. `lch(from <color> l c h)`; parse errors are `Error` objects. `ol/transform`
makeScale, makeInverse, set, setFromArray, determinant, fromString,
equivalent. `ol/proj/proj4` get/setProjectionCodeLookup (stored function;
the default rejects, as there is no network fetch).

Known remaining gaps (cause in parentheses):
- `ol/extent.applyTransform` with a `getTransform` result: the transform
  function receives flat arrays, the facade `getTransform` takes one
  coordinate (3 tests).
- `ol/proj/proj4` isRegistered, unregister, fromProjectionCode,
  fromProjectionDefinition are not provided (12 tests).
- `ol/color`: `lch(from rgba(...) l c h)` differs by one in one channel
  (canvas vs. float rounding); rgb->lch->rgb deepEqual fails on last-digit
  float differences (1 test each).
- `ol/coordinate`: `add` with string deltas, `format()` without arguments.
- Polyline format class: getFlatCoordinates/getLayout (geometry owner),
  readProjection, last-digit float differences after reprojection.
- Non-wrapping projections: `wrapX` uses `isGlobal() && extent` as
  `canWrapX` (like upstream) via the registered projection.

## Phase 9 step 2b: geometry and style facade gaps

Parity run (10 affected upstream files, `--no-render` subset): before 64
passed / 192 failed, after 129 passed / 127 failed.

Done:
- Geometry classes: `getLayout`, `getStride`, `getFlatCoordinates` (XY
  only, plain array), `containsXY`, `getSimplifiedGeometry`, `getExtent`
  as a plain array (was a Float64Array, which failed deepEqual).
  `getPoints/getPoint/appendPoint` (MultiPoint),
  `getLineStrings/getLineString/appendLineString` (MultiLineString),
  `getPolygons/getPolygon/appendPolygon` (MultiPolygon),
  `getLinearRings/getLinearRing` (Polygon; rings are LineStrings, there is
  no LinearRing class).
- `getCoordinateAtM` on LineString and MultiLineString: M is the length
  along the parts (no stored M), `interpolate` counts gaps
  (`ol-geom/src/measure.rs`, native tests).
- Circle geometry: `getLayout`, `getStride`, `getFlatCoordinates`, `rotate`.
- Styles: `clone()` on Fill, Stroke, Circle, RegularShape, Icon, Text,
  Style. Getters: Fill/Stroke (color as `[r,g,b,a]`, width, cap, join,
  dash, offset, miter limit), Circle (radius, fill, stroke), RegularShape
  (points, radius, radius2, angle, rotation, fill, stroke, size,
  imageSize, origin, anchor), Text (fill, stroke, background*, offsets,
  scale, rotation, rotateWithView + setter, align, baseline, placement,
  maxAngle, overflow, padding), Style (fill, stroke).
- `RegularShape` options no longer validated: upstream accepts missing
  `points`/`radius` (shape draws nothing). Only negative or NaN rejected.
  `ol-web/src/style_calc.rs` ports `calculateLineJoinSize_` for `getSize`.
- `createDefaultStyle` exported from `ol/style/Style.js`
  (`style_fns.rs`). `layer.getStyle()` still returns `undefined` for the
  default style, so `Vector.test.js` getStyle identity check still fails
  where it compares with the function.

Not done:
- Z/M storage: geo-types keeps XY only, so `getCoordinates` of Z/M
  geometries, `XYM`/`XYZM` layouts and M-based `getCoordinateAtM` fail.
- `applyTransform`, `setProperties`, `getInteriorPoints`,
  `getFlatMidpoints`, `setFlatCoordinates`, Circle `on`/`getSimplifiedGeometry`
  (no event system on geometries), `getTransformFromProjections`.
- Styles: `setColor`/`getKey` on Fill (immutable), `getDisplacement`,
  `setOpacity`, `getOptional`, `getRepeat`, `getImage` (canvas),
  `createPath_` (private), `scale`/`displacement` on RegularShape.
- Geometry-valued getters return new wrappers, not shared state.

## Control, Overlay, Map interface gaps (Phase 9 step 2d)

From the upstream parity run (`control/*`, `overlay`, `layer/{Image,Tile}`, `source/StadiaMaps`, `node/View`). New code: `ol-wasm/src/control_api.rs`, `map_api.rs`; `ol-core` View setters; `ol-controls` host/scale line/full screen/overlay.

Added:
- All controls: `element` getter, `setMap(map|null)` (calls `map.addControl`, moves from another map), `getMap()` (only the map given to `setMap`; `null` after `map.addControl`), `setTarget/getTarget` (element or id; used when the control is added), `dispose()` (removes from map and document, object stays usable), `render()`.
- `ScaleLine`: `getUnits`, `setUnits` re-renders at once, `className`, `render` option (replaces default rendering, called on every postrender and `renderSync`), `minWidth_`, `maxWidth_`, `innerElement_`.
- `ZoomToExtent#handleZoomToExtent` (extent in user coordinates; default is the view projection extent).
- `FullScreen`: `label`/`labelActive` as string or element, `tipLabel`, `className`, `activeClassName`, `inactiveClassName`, `button_`, `labelNode_`, `labelActiveNode_`; default label is U+26F6 as upstream.
- `Overlay`: `element` may be omitted (empty div); `element` getter (the container), `setVisible/getVisible`.
- `Map`: `render()` (next frame), `renderSync()`, `setView(view)`.
- `View`: `setResolutions`, `setMaxResolution`, `setMinResolution`, `setExtent`, `padding` get/set, `get(key)` for center/resolution/rotation/zoom/minZoom/maxZoom; `getCenter()`/`getResolutions()` now return plain Arrays. `withZoom`, `withExtentCenter`, `withHigherResolutions`, `withLowerResolutions` (`ol/View.js`); `proj.addCommon` (no-op: built-in projections are restored by `clearAllProjections`).
- Layers: `dispose()` (no-op: layers own no GPU/DOM resources, the map releases them), `TileLayer#get/setUseInterimTilesOnError` (stored only). Sources `XYZ/OSM/ImageTile/StadiaMaps#getTileGrid()` (explicit grid, else the default EPSG:3857 grid of the source zoom range).
- Native tests: `ScaleUnits::name`, `View::set_resolutions/set_min_resolution/set_max_resolution/set_padding`.

`renderSync()` limits: it re-measures the target, issues the draw of the current state and renders controls and overlays synchronously. The WebGPU submit is asynchronous, so pixels are not readable on return; before the asynchronous map start has finished only controls/overlays are rendered; map `postrender` listeners are not called by it.
`setView(view)` copies the state of `view` into the map's own view object (the map keeps its view identity; later changes of the passed view are not seen). `setView(null)` keeps the current view.

Not closed (reason):
- `layer.getData(pixel)` (Image, Tile): needs a synchronous read-back of rendered or source pixels; GPU read-back is asynchronous and layers are not rendered to separate canvases.
- `ScaleLine#render` as an overridable property / `ctrl.render === ScaleLine.prototype.render`: needs JS subclassing of Rust classes (only the `render` option works).
- Scale bar text values (`scalebar text` tests, 4 failures): the facade computes the scale denominator from the point resolution; upstream uses another dpi/meters-per-unit rounding. Not investigated further.
- Custom proj4 projection `Indiana-East` (3 failures): `no transform from EPSG:4326 to Indiana-East`; registering a proj4 definition through `register(proj4)` is not wired for this definition (projection area, not control code).
- `map.once('postrender')` after `setView` / `ScaleLine` unit tests using a `beforeEach` waiting for `postrender` (3 timeouts), Tile `frameState.animate` tests (2 timeouts), Tile reprojected `getData`, Image `getData` (timeouts): need `postrender` after `setView` on a not yet initialised map, `frameState` and tile internals (private).
- `Control` subclassing, `getMap()` after `map.addControl`, `FullScreen` events `enterfullscreen/leavefullscreen`, `source` and `keys` options: DOM-level subclassing model / not implemented.
- `view.fitInternal`, `getViewStateAndExtent`, `getUpdatedOptions_`, `applyOptions_`, property change events on the View: private internals.
