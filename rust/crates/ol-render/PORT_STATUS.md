# ol-render port status (Phase 3, step 1)

## Done
- `overlay.rs`: pure `overlay_matrix(raster_view, current_view, w, h)`
  (column-major 4x4 mapping the cached quad to the current view; handles
  pan, zoom, rotation) and `Settle` debounce (`SETTLE_MS` = 120 ms;
  immediate re-raster on first draw, size change or data/style change).
  Native unit tests cover both, including a check against `to_pixel`.
- `gpu.rs`: overlay texture is kept with its `ViewState` and drawn with a
  per-frame transform; re-rasterized only when `Settle` says so.
- Points: `Shapes.points` (Point, MultiPoint) drawn as circles by
  `raster::rasterize` using `Style::point_radius`, fill and stroke.
- `Style` gained `point_radius` (default 5 px). Fill, stroke color/width,
  dash, cap, join already existed; defaults unit-tested, pixel tests added.

## API notes for ol-web
- No existing function names changed. `Renderer::render` keeps its
  signature (reads `performance.now()` itself). Added `render_at(.., now_ms)`
  and `overlay_pending()`.
- `Shapes` and `Style` have a new public field; struct-literal constructors
  need `..Default::default()`. ol-web only uses `set_vector` (checked by grep).
- ol-web must keep requesting animation frames while `overlay_pending()` is
  true, otherwise the overlay will not re-sharpen after a gesture ends.
  Not wired (outside this task).
- Cargo.toml: web-sys features `Window`, `Performance` added.

## Unverified (no browser / GPU), step 1
- Everything in `gpu.rs` is only compile-checked for wasm32: the quad
  transform on screen, texture reuse, and the 120 ms settle behaviour.
- Matrix orientation is verified only mathematically in native tests.
- While zoomed far out/in the stale overlay is scaled bilinearly; edges of
  the viewport show no content until re-rasterization (no oversized buffer).
- Native clippy reports unused-dependency warnings for wgpu/web-sys
  (wasm-only deps); pre-existing.

# Phase 3, step 3

## Done
- `tiles.rs` (pure, native tests): `clamp_opacity`, `Lru` (touch/evict with
  a keep-set), `find_ancestor` (nearest cached lower-zoom ancestor plus
  its sub-UV rect, via ol-core `TileGrid`), `sub_uv`.
- `Renderer`: `set_tile_opacity`/`tile_opacity`,
  `set_overlay_opacity`/`overlay_opacity` (premultiplied: sample * opacity
  in `fs_tex`; uniform buffers grew 64 -> 80 bytes, `o.x` = opacity;
  style alpha is untouched), `set_max_tiles`/`max_tiles` (default 512).
- Eviction: LRU, run on `add_tile` and each frame; tiles used in the
  current frame (visible + fallback ancestors) are never evicted, so the
  cache can exceed the limit while more tiles are visible.
- Fallback: a visible tile that is not cached is drawn from its nearest
  cached ancestor (scaled sub-rect), before real tiles so they cover it.
  Descendants are not used.

## Unverified (no browser / GPU), step 3
- All `gpu.rs` changes are only compile/clippy-checked for wasm32: the
  WGSL uniform layout (mat4 + vec4, 80 bytes), opacity blending result,
  fallback placement/UV orientation, and eviction under real load.
- Fallback draws overlap real tiles' area only when the real tile exists;
  with opacity < 1 a fallback under a real tile is not drawn (only missing
  tiles get one), so no double blending.
- Ancestor UV math is covered natively; texture filtering at tile edges
  (possible bleed) is not.

# Phase 4, step 2

## Done
- `style.rs`: `Fill`, `Stroke` (color, width, line_cap, line_join,
  line_dash, line_dash_offset, miter_limit), `CircleStyle`, `RegularShape`
  (points, radius, radius2, angle, rotation), `ImageStyle`, `FeatureStyle`
  (fill, stroke, image, z_index, geometry name), `RenderFeature`
  (shapes, named `geometries`, style list, z_index), `VectorLayerData`
  (features, opacity), `parse_color` (CSS via `ol_core::color`, RGBA f32),
  and `From<&raster::Style> for FeatureStyle` as a migration helper.
- `raster::rasterize_features` + pure `draw_order` (feature z, style z,
  input order). Polygons fill+stroke, lines stroke, points draw the image
  (circle or regular polygon/star). Native pixel tests for each.
- `Renderer::set_vector_layers(Vec<VectorLayerData>)`: one `Slot` per layer
  with its own texture, uniform (matrix + opacity) and `Settle`. Drawn in
  order above tiles. `set_vector`/`set_style` remain: they become a
  legacy first slot (opacity from `set_overlay_opacity`).
- Old `Style`, `set_style`, `set_vector`, `overlay_pending` unchanged in
  signature. Checks: test, fmt, clippy (ol-render), wasm32 workspace check.

## Unverified (no browser / GPU)
- All `gpu.rs` changes are compile-checked only: per-layer compositing,
  opacity, and settle behaviour at runtime.
- Setting data or style rebuilds all slots (textures are recreated).
- Regular shape with `rotation` is added to `angle` (OL rotates the
  symbol; here the path is rotated, same result for fill/stroke).
- Points without `image` are not drawn by `rasterize_features`; line
  caps/joins and miter_limit pass to tiny-skia unchecked against canvas.
- Fills use even-odd for polygon holes; no circle `points=Infinity`.

# Phase 6, step 4: multiple tile layers

## Done
- `tiles.rs` (pure, native tests): `TileKey{layer, coord}`, `TileLayerSpec{id,
  opacity, visible, z, grid}`, `draw_order`, `plan_layer` (per-layer cached
  / ancestor-fallback plan, one quad per wanted tile), `TileCache` (LRU keyed
  by `TileKey`, per-layer budget `max_layer` = 512, shared budget
  `max_total` = 1024, keys used by the frame protected, `remove_layer`),
  `Lru::evict_where`, `same_grid`.
- `Renderer`: `set_tile_layers(Vec<TileLayerSpec>)`, `add_layer_tile`,
  `has_layer_tile`, `remove_layer`, `clear_layer_tiles`,
  `layer_tile_count`, `set_max_total_tiles`, `render_layers[_at](view,
  legacy, wanted)`. `set_max_tiles` is now the per-layer budget.
- Legacy API kept: `add_tile`, `has_tile`, `set_tile_opacity`, `render`,
  `render_at` act on layer 0 (`LEGACY_LAYER`; ids 0 in `set_tile_layers`
  are ignored).
- A bitmap for a layer that is not set (removed layer, stale response) is
  dropped by `add_layer_tile`. Changing a layer's grid drops its tiles.

## Draw order (exact)
Bottom to top: legacy layer 0 tiles; `set_tile_layers` layers sorted by
`z` (stable, list order on ties; invisible or opacity 0 skipped); the
`set_triangles` mesh; vector slots in slot order. All tile layers are below
all vector slots; tile layers and vector layers are not interleaved by
z-index in the renderer. Per layer: fallbacks (nearest cached ancestor of
the same layer) first, then real tiles. A wanted tile is drawn either
directly or from one ancestor, never both, so a layer does not blend with
itself; each layer has its own uniform (matrix + opacity).

## Unverified (no browser / GPU)
- Compositing order, opacity blending with fallbacks (real tiles are not
  drawn over their fallback only when the tile is missing; neighbouring
  fallbacks of different zoom do not overlap), per-layer uniform buffers
  and bind groups, and eviction under load: compile/clippy-checked only.
- Native tests cover cache keys, budgets, protection of in-use tiles,
  draw order and ancestor planning.
- Eviction counts tiles, not bytes.
- Not done: interleaving tile layers with vector layers by z (needs the
  vector slots to carry a z), tile fade, preload.

# Phase 6, step 6: Icon and Text styles

## Done
- `style.rs`: `TextStyle`, `IconStyle`, `ImageStyle::Icon`,
  `FeatureStyle::text`, enums for align/baseline/placement/anchor units/origin.
- `label.rs` (pure, native tests): `TextProvider` (measure, line height,
  render label bitmap) and `ImageProvider` (state `Loading|Ready|Failed`,
  `generation`) traits; `FakeText` (fixed advance per char, solid label
  bitmaps) and `FakeImages`; `layout_label` (multi-line, alignment and
  baseline factors as OL, padding/stroke box), `label_transform` (offset,
  scale, rotation), `line_label_anchor`, `line_midpoint`, `ring_centroid`,
  `icon_layout` (anchor units/origin, displacement, width/height, sprite
  rect), `icon_hit_box`, `bitmap_to_pixmap` (tint multiply, premultiply).
- `raster::rasterize_features_with(.., &RasterCtx)` returns a
  `RasterReport`; icons whose image is loading are skipped and counted.
  `needs_rerender` is true once the provider generation changed.
  `Renderer::set_providers` installs the providers; a slot with pending
  images re-rasterizes when the generation changes (`overlay_pending`).
  `rasterize_features` is unchanged (no providers: icons/labels skipped).
- Placement: point labels at points; lines/polygons without
  `placement: line` get a label at the line midpoint / ring centroid
  (approximation of OL's interior point); `placement: line` draws one
  straight label per line on the first segment long enough (else the
  longest), rotated to its angle and kept upright.

## Unverified / not done
- No declutter: labels overlap. No curved text path; `maxAngle`,
  `overflow`, `rotateWithView` stored only. Labels are bitmaps rendered at
  scale 1 and resampled bilinearly for `scale != 1`.
- Canvas2D, DPR scaling and image decoding are compile-checked only; the
  browser baseline factors (`alphabetic` 0.8 etc.) are OL's constants, not
  measured.
- Only Point icons are drawn (as with Circle); text on MultiPolygon uses the
  first ring of each polygon.

# Phase 6, step 8: vector tiles

No ol-render change. Vector tiles are drawn as ordinary vector slots
(merged styled features of the visible tiles; see ol-web/PORT_STATUS.md).
No `vtile.rs` was needed. Unverified: drawing at runtime, large slot
re-raster cost for dense tiles.

# Phase 6, step 7: image layers

## Done
- `images.rs` (pure, native tests): `ImageLayerSpec{id, opacity, visible, z,
  after_tiles}`, `stage_order(tiles, images)` (tile and image layers in one
  list, sorted by z; ties keep the map layer list order through
  `after_tiles` = number of tile layers before the image layer),
  `image_quad(extent)`.
- `Renderer`: `set_image_layers`, `set_layer_image(id, extent, bitmap)`
  (one texture per layer; the previous texture is dropped, so freed, when
  replaced), `clear_layer_image`, `has_layer_image`. An image reuses the
  tile pipeline, tile bind group layout and per-layer matrix + opacity
  uniform: one quad with its own texture. `render_layers` draws tile and
  image layers in `stage_order`.

## Draw order
Legacy layer 0, then tile and image layers sorted by z (ties: map layer
list order), then the triangle mesh, then vector slots. Tiles and images
share the `below vector layers` stage; they are not interleaved with
vector layers.

## Unverified (no browser / GPU)
- `gpu.rs` changes are compile/clippy checked only: image quad placement
  and texture orientation (v = 0 at the top edge), opacity, texture
  release, order against tile layers.
- A bitmap larger than the device texture limit is not handled.
>>>>>>> bb0ffc903 (Add WMS tile and image layers)
