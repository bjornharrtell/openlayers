# ol-web port status

## Phase 6, step 4: per-layer tile sources

`tile_layers.rs` (pure, native tests) + `web.rs` glue.

- Every XYZ `LayerCell` (visible or not) has a source `(uid, url, max_zoom)`
  in `TileModel`, and its own `TileGrid::xyz(max_zoom)`.
- Each frame, `request_tiles` plans, for each visible XYZ layer (topmost
  first), the visible tiles at the grid's zoom for the current resolution.
  Cached, in-flight and failed tiles are skipped. At most 16
  (`MAX_IN_FLIGHT`) requests run across all layers; layers are served
  round-robin. A non-2xx response counts as failed (not retried until the
  url changes; `retry_failed` exists but is not called).
- Changes (`setUrl`, `setSource`, max zoom) bump the layer generation:
  in-flight responses of the old generation are ignored (not aborted; the
  fetch finishes but is dropped), the renderer drops the layer's tiles.
  `setVisible`, `setOpacity`, `setZIndex`, add/remove go through
  `Renderer::set_tile_layers` on the layer-set signature; removing a layer
  calls `Renderer::remove_layer`, freeing its tiles.
- Url templates: `{z}`, `{x}`, `{y}`, `{-y}`, and one `{a-c}`/`{0-9}`
  subdomain range (index `(x+y) % n`). The old `expand_url` in ol-core is
  no longer used by ol-web.
- Drawing uses `Renderer::render_layers`; see ol-render/PORT_STATUS.md for
  the order. Tile layers are drawn below all vector layers.

## Replacement text for ol-wasm PORT_STATUS.md, 'Layer drawing'

> Every visible XYZ tile layer is drawn, each with its own url, grid,
> max zoom, opacity, visibility and z-index, and its own tile requests
> (16 in flight in total). Changing a layer's url, visibility, opacity or
> z-index, or adding/removing a layer, takes effect on the next frame; a
> changed url drops that layer's tiles. Tile layers are drawn in z-index
> order below all vector layers (tile and vector layers are not
> interleaved). Not supported: tile fade, preload, non-XYZ grids, per-layer
> projection, request abort, retry of failed tiles.

## Facade changes (not made, ol-wasm untouched)
None required for the above. For a non-3857 or custom grid the facade
would have to pass a grid to `LayerCell` (it carries only url and
max_zoom now).

## Unverified at runtime (no GPU/browser)
Compositing order, opacity blending with fallbacks, eviction under load,
and the whole `web.rs` frame/fetch flow are compile-checked only.

# Phase 6, step 8: vector tile layers

`vector_tiles.rs` (pure, native tests) + `web.rs` glue.

- `VtSpec`: url templates (`{z}/{x}/{y}`, `{-y}`, `{a-c}`, several urls
  picked by `(x+y) % n`) or a `tileUrlFunction`, min/max zoom, `tileSize`
  (default 512), MVT options. Grid: `TileGrid::for_extent` of the view
  projection extent. A `projection` differing from the view is not
  reprojected (not checked for vector tiles yet).
- Planning reuses `TileModel::plan` (same 16-request limit, round robin
  with XYZ layers). Overzoom: `zoom_for_resolution` clamps to max zoom, so
  the maxZoom tiles are reused. Responses are fetched as ArrayBuffer and
  decoded by `ol_format::mvt::read_features` straight into map coordinates.
- `VtLayer` keeps a per-tile feature cache (LRU, 256 tiles, visible tiles
  never evicted). Each tile caches its styled features by (style
  generation, resolution if a style function was used): a pan only styles
  newly visible tiles; a zoom step or `setStyle` restyles.
- Rendering choice: MERGED per layer. All styled features of the visible
  tiles are pushed as one vector slot (`Renderer::set_vector_layers`)
  when `VtLayer::version` changes; the renderer's existing slot overlay
  (re-raster after the view settles, stretched during gestures) applies.
  Per-tile textures were not used (would need new gpu.rs code). The
  ol-render side needed no change (`ol-render/src/vtile.rs` not created).
  Cost: the slot is re-rasterized whenever the visible set changes.
- Vector tile layers are `LayerKind::VectorTile`, state is in a
  thread-local registry keyed by `LayerCell::uid` (LayerCell untouched
  except the enum variant). They sort with vector layers by z-index.
- Hit testing: `hit_layers` (used by forEachFeatureAtPixel) calls
  `vector_tiles::hit_layer`; same tolerance logic as `style_hits`.
  Wrapper features are `FeatureCell`s (get/getProperties/getId/getGeometry).
- Not done: declutter, per-tile texture compositing, tile fade, abort,
  retry, reprojection, feature dedup across tile borders.
- Unverified at runtime (no browser/GPU/tile server): fetch and decode
  flow, frame-loop wiring in web.rs, actual drawing.

# Phase 6, step 7: WMS and image layers

Pure modules (native tested): `wms.rs`, `image_layers.rs`,
`load_events.rs`; glue in `web.rs` (wasm32, compile checked only).

- `wms.rs`: port of `ol/source/wms.js` + `appendParams`: ordered params
  (`Object.assign` semantics, `null`/`undefined` drop a key),
  `encodeURIComponent`, JS number printing, `compareVersions`, default
  request params (REQUEST, SERVICE, VERSION 1.3.0, FORMAT image/png,
  STYLES, TRANSPARENT TRUE), CRS (>= 1.3) / SRS, BBOX with the 1.3.0
  north-east axis swap (EPSG:4326 `neu`), WIDTH/HEIGHT from extent and
  `resolution / pixelRatio`, hidpi per `serverType` (geoserver
  FORMAT_OPTIONS dpi, mapserver MAP_RESOLUTION, carmentaserver/qgis DPI;
  unknown type with ratio != 1 gives no url), several urls picked by tile
  hash. `wms_tile_url` builds the url of one tile from its coordinate.
  `WmsTileCell` is the shared source state; changes bump a revision that is
  part of `LayerCell::rev`, so the map re-syncs: `TileModel::sync` sees
  a different `LayerSource` and drops the layer's tiles (stale responses
  are ignored by generation) and reloads.
- `tile_layers.rs`: `LayerSource` gained `wms`, `url_fn`, `pixel_ratio`,
  `view_code`; `source_tile_url` picks url function > WMS > template. A
  tile without a url is marked failed and not requested again.
- `image_layers.rs`: `ImageModel` plans one image per layer. The wanted
  extent is the view extent; the request extent is the view extent grown
  by `ratio` (default 1.5) and snapped to device pixels
  (`getRequestExtent`). A new request is issued when the shown/in-flight
  image does not contain the wanted extent or the resolution changed; when
  the layer already shows an image it waits `DEBOUNCE_MS` (100 ms) of an
  unchanged wanted view first. A newer request supersedes the in-flight
  one (`seq`); responses with an old `seq` or source generation are
  ignored. The previous image stays until the new bitmap is uploaded.
  Failures are not retried until the wanted view changes. `ImageStatic` is
  requested once.
- `load_events.rs`: `LoadEvents` (listener keys, snapshot dispatch),
  `SourceHooks` (events + optional `tileUrlFunction` + revision).
  `web.rs` emits `tileloadstart` when a request starts and
  `tileloadend`/`tileloaderror` for current responses; `imageloadstart/
  end/error` likewise. No state borrow is held while JS listeners run.
- `LayerKind::Image`, `LayerCell::{wms,image,hooks}`.
- A `tileUrlFunction` runs inside `TileModel::plan` (state borrowed): it
  must not call into the map; cost is one JS call per planned tile per
  frame in which the tile is not loaded or in flight.

Not supported / deviations: `gutter` (stored), `tileLoadFunction`,
`imageLoadFunction`, `crossOrigin` (ignored), reprojection (a source
`projection` different from the view is reported; image layers are not
drawn), `ol/source/Image.js` with a custom `loader`, GetFeatureInfo and
GetLegendGraphic urls, `serverType` only affects hidpi.

Unverified at runtime: fetch/decode of images, event delivery, frame-loop
wiring, WMS servers, hidpi behaviour on real servers.

## Layer options (Phase 7, gap `layer-options`)

- `layer_limits.rs` (pure, native tests): `in_view` (as `Layer.js`
  inView: `minResolution <= res < maxResolution`, `minZoom < zoom <=
  maxZoom`, zoom = `View::zoom`), `extent_overlaps`/`filter_tiles` (tiles
  outside the layer extent are not requested or drawn),
  `image_request_extent` (images are requested for the view/extent
  intersection only), `coord_in_extent` (hit tests), `scissor_rect`
  (extent to framebuffer pixel rectangle), `Background` (color or
  resolution function).
- Wiring: `LayerCell::{opts, update_opts, limits, in_view, clip_for}`;
  `web.rs` `visible_xyz`, `request_images`, `vector_tiles::visible_wanted`
  and `logic::hit_layers` use the in-view test, so out-of-range layers
  request no tiles/images and are not hit. Per-frame `LayerClip`s
  (`ol-render/src/clip.rs`) go to `Renderer::set_layer_clips`: hidden
  layers are skipped, `extent` becomes a scissor rect, `background`
  paints a premultiplied quad under the tiles (inside the extent, else
  the viewport).
- Vector layers: the overlay quad is drawn under the extent scissor
  (features are clipped at pixel level, not skipped).
- Rotation: the scissor is the bounding box of the rotated extent, so
  with a rotated view content can show in the corners outside the
  extent; the axis-aligned case is exact. The background quad is exact.
- Hit tests use the pointer coordinate against the extent exactly.
- Not done: `preload` (stored), `className` (stored), per-layer DOM.
  Sketch overlay slot is never clipped. Vector layer clip order assumes
  `sync_vectors`' list (visible GeoJson/VectorTile layers by z-order).
- Unverified at runtime (no browser/GPU): scissor units/orientation,
  background blending, frame wiring, vector layer clip index mapping.

## Flat styles (phase 7, `flat-style`)

- `flat_expr.rs`: expression parser/evaluator (`Expr`, `Val`, `Ctx`).
  Operators: get (with array index), has, id, geometry-type (Multi* ->
  simple type), resolution, zoom (Web Mercator, 256 px), var, literal,
  case, match, interpolate (linear/exponential; number or color output,
  RGBA component-wise as in `ol/expr/cpu.js`), step, == != < <= > >= !,
  all, any, between, + - * / % ^, abs floor ceil round sqrt clamp min
  max, in, concat, to-string, to-number, number-format (fixed digits
  only), upcase, downcase, coalesce, color, string/number/boolean
  (first matching type). Light typing: values are coerced when used.
  Unknown operators and wrong arity are parse errors.
- `flat_style.rs`: `FlatStyle::parse` (object, array of objects, rule
  array `[{filter, style, else}]`) and `evaluate(ctx) -> Vec<FeatureStyle>`;
  `FlatCache` caches parsed styles by JSON text. A style without
  `get/has/id/geometry-type/var/resolution/zoom` is evaluated once
  (`constant()`), so the facade makes it a `StyleDef::Static`.
- z-index: each flat style gives one `FeatureStyle` with its `z-index`;
  styles of a feature are ordered by z-index, ties by rule/array order.
- Occurring in examples/*.js (grep): keys stroke-{color,width,
  line-cap,line-join,line-dash,line-dash-offset,miter-limit}, fill-color,
  circle-{radius,fill-color,stroke-color,stroke-width}, shape-{points,
  radius,radius2,angle,rotation,fill-color,stroke-*}, icon-{src,anchor,
  anchor-*-units,color,opacity,scale,size,offset,width,height,
  displacement,rotate-with-view}, text-{value,font,fill-color,
  stroke-color,stroke-width,offset-y,overflow,rotate-with-view},
  z-index; expressions get, ==, resolution, <=, >=, >, <, var,
  geometry-type, interpolate (linear/exponential), match, coalesce, all,
  *, -, /, abs, zoom, id, string, number, line-metric (WebGL only).
- Unsupported (warned once, key ignored): fill-pattern-*,
  stroke-pattern-*, stroke-offset, circle/shape opacity/scale/
  displacement/rotation/rotate-with-view, text-justify/repeat/
  keep-upright, *-declutter-mode, icon-offset-origin. Unknown keys: same.
  Not supported expressions: `line-metric`, `band`, `palette`,
  `interpolate-hcl/lab`, `cubic-bezier`, `to-boolean`, `length`, `array`,
  `time`: parse error (style rejected).
- `var` evaluates to null: layer `variables` / `updateStyleVariables`
  are not implemented (the examples that use `var` are WebGL/raster).

## Style geometry (phase 8)

- `vector::StyleGeometry` (Static / Property / Func) and
  `resolve_style_geometries(styles, cell)`: each style with a
  `geometry_src` gets key `style-geometry-<i>` in `RenderFeature::geometries`
  (existing renderer support via `FeatureStyle::geometry`). Unresolvable =
  key without entry = style skipped.
- `LayerRender` caches the result in the per-feature entry (feature
  revision, resolution when the style is a function), and `hit` tests each
  style on its own geometry. Flat styles have no geometry key.
- Native tests: resolution, property/static, cache by revision, vertex hit.
  Unverified: browser/GPU drawing.
