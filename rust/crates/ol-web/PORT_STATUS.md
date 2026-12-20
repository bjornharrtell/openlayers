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
