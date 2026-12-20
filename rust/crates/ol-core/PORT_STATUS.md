# ol-core port status (Phase 1)

No web dependencies; no external crates.

## Ported modules
| Rust module | JS original | Notes |
|---|---|---|
| math | math.js | all functions; `js_round` mimics JS `Math.round` |
| coordinate | coordinate.js | projection args replaced by `(extent, can_wrap_x)`; circle by center+radius |
| extent | extent.js, extent/Relationship.js | full API; in-place variants take `&mut`, optional `dest` variants return values; projection args as in coordinate |
| easing | easing.js | all five |
| color | color.js | hex, rgb()/rgba() legacy and modern, `none`, `transparent`, basic named colors, LCHA conversion, `to_string`. No canvas fallback: other CSS names (full named-color table, hsl(), etc.) are not parsed. No parse cache |
| events | events/Event.js, events/Target.js | `Event<D>`, `EventTarget<D>` with on/once/un, stop_propagation, prevent_default, dispose |
| object | Observable.js, Object.js | `Observable` (revision, change), `BaseObject` (typed `Value` properties, `change:<key>` and `propertychange` events with old value). No `bindTo`/`notify` aliasing |
| collection | Collection.js | add/remove events, observable length, unique option |
| array | array.js | only `linear_find_nearest` (needed by constraints and tile grid) |
| constraints | centerconstraint.js, resolutionconstraint.js, rotationconstraint.js | closures as `Rc<dyn Fn>` |
| view | View.js (model only) | center/resolution/rotation/zoom, constraints applied in setters, animation queue with easing (center, resolution/zoom, rotation, anchor), `fit_extent` with padding, min resolution, max zoom, rotation |
| tilegrid | tilegrid.js, TileGrid.js, TileRange.js, tilecoord | `create_xyz` options, explicit resolutions, fractional zoom, tile range, coordinate to tile, tile center |
| tilequeue | structs/PriorityQueue.js, TileQueue.js | generic `PriorityQueue`, `TileQueue` keyed by tile key (no Tile object), `get_tile_priority` |

## Skipped
- expr (expression engine)
- style types
- View: `fit` for geometries, `padToCenter`/center shift, `zoom` constraints from `constrainOnlyCenter`/`extent` options objects, `ViewHint`s, `getState`/view state caching, animation callbacks and `animate` interrupt semantics, `getZoomForResolution` with non-power-of-two `zoomFactor`, projection-based `multiWorld`
- TileGrid: non-square tile sizes, per-zoom tile sizes, custom origins/origin corners, `tileSizes`, `sizes` per zoom, `getTileCoordForCoordAndZ` with `tileCoord` out-parameter
- color: `asArray`/`asString` helpers and cache
- TileQueue: tile-object event wiring (listeners on tile change); replaced by `handle_tile_change`
- Collection: JS `getArray` mutation semantics

## Test coverage
Native `#[test]`s inside each module. Tests were written against the JS behaviour in the corresponding `test/node` and `test/browser` specs where they exist (math, coordinate, extent, easing, color, Collection, PriorityQueue/TileQueue, TileRange, tilegrid, constraints) but are not a one-to-one transcription: many JS tests need DOM, projections or geometry classes, which are not in ol-core. View animation and fit tests are new.

Run: `cargo test -p ol-core` (see report for what ran).

## View constraints (phase 7, step 3)

- `View::apply_constraint_options(&ConstraintOptions)` ports `createCenterConstraint`, `createResolutionConstraint` and `createRotationConstraint`: `extent`, `constrainOnlyCenter`, `smoothExtentConstraint` (default true; used by `set_center_moving`, called for animation steps), `showFullExtent`, `multiWorld` (false on a global projection caps the resolution so the projection extent fills the viewport), `resolutions` (snap or clamp; zoom <-> resolution interpolates between entries as `getZoomForResolution`/`getResolutionForZoom`), `zoomFactor`, `maxResolution`/`minResolution`, `minZoom`/`maxZoom` (indices into `resolutions` when given), `enableRotation`, `constrainRotation` (`ConstrainRotation::{SnapZero, Off, Steps(n)}`).
- New helpers: `min_resolution_limit`, `max_resolution_limit`, `zoom_for_resolution`, `resolutions`, `zoom_factor`, `set_viewport_size` (re-applies constraints, used by `ViewCell::set_size`), `set_enable_rotation`, `set_constrain_rotation`. Existing method signatures are unchanged.
- Rotation interactions already read `rotation_disabled()`, so `enableRotation: false` gates DragRotate/PinchRotate.
- Not ported: `smoothResolutionConstraint` (resolution constraint is never smoothed), `padding` as a View option (fit padding already exists), `setProperties` style setters for the constraint options, `getViewStateAndExtent`.
- Native tests: extent smooth/non-smooth, constrainOnlyCenter, showFullExtent, resolutions snapping/fractional zoom, zoomFactor, rotation options, multiWorld on 3857 and 4326.
