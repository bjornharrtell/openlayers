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
