# ol-edit-draw port status

Phase 5 step 4b: Draw, Modify, Snap as pure state machines (no web deps,
wasm32 checked). Driven by `ol_core::interaction::InputEvent`, acting on
`&mut VectorSource` through `EditCtx` (edits use `update_feature`, so the
index stays consistent). Events are queued and read with `take_events()`;
sketch state is exposed for a temporary render layer
(`Draw::sketch_geometry`, `sketch_point`, `sketch_circle`,
`Modify::vertex_point`). Snap is an optional hook (`Snap::hook()`) in
`EditCtx::snap`; `Snap::snap(sources, coord, resolution)` is the pure query.

The interactions are not `ol_core::Interaction` trait objects (that trait
takes a `View` context, not a source); the host calls `handle_event`
and stops propagation when it returns `Flow::Stop` (freehand draw,
active modify drags).

## Ported
- Draw: Point, LineString, Polygon, Circle, MultiPoint; click-to-add,
  finish on double click / click on first (polygon) or last (line) point,
  `min_points`, `max_points`, `finish_condition`, `condition`, freehand
  (`freehand` or `freehand_condition`, default shift), `snap_tolerance`,
  `abort_drawing`, `remove_last_point`, `geometry_function` (plain fn),
  line extension (`extend_line`), drawstart/drawend/drawabort, feature
  added to the source on drawend.
- Modify: vertex drag, segment drag-to-insert, alt+click delete,
  `pixel_tolerance`, `only` uid restriction, shared vertices move together,
  modifystart/modifyend with uids; Point, MultiPoint, LineString,
  MultiLineString, Polygon with holes, MultiPolygon; minimum sizes kept.
- Snap: vertex priority over edge, `edge`/`vertex` options, pixel tolerance
  scaled by resolution, multiple sources, excluded uids.

## Gaps
- Circle: `ol_geom::Geometry` has no Circle variant. Draw Circle produces a
  32-sided polygon (exact circle via `sketch_circle`); Modify edits it as a
  polygon. No true Circle radius editing.
- Draw: no `extend_existing` for features other than LineString, no
  `stopClick`, `wrapX`, `trace`, `dragVertexDelay`, `style`; feature ids
  are not generated; MultiPoint/multi-geometry types other than MultiPoint
  are not offered; `geometry_function` gets coordinates, not the old
  geometry. Touch input uses the same click logic (no long-press logic).
- Modify: deletion happens on press; no `insertVertexCondition`, no
  `hitDetection` layer, no rotation-aware tolerance, no GeometryCollection,
  no drag of a feature interior; `Modify` does not listen to feature
  changes (vertices are re-queried per event).
- Snap: no intersection snapping, no source tracking (sources passed per
  query); the nearest vertex is chosen, not JS's segment-end heuristic.
- Dispatch inside `Interactions` is not wired (needs a ctx adapter).

## Tests
`cargo test -p ol-edit-draw` (40): geometry vertex edit helpers (closing
vertex, holes, multi geometries, minimums), snap priority/tolerance/
options/exclusion, draw flows (types, polygon closing, min/max points,
finish condition, double click, abort, remove last point, freehand,
snap hook, extend, inactive), modify (vertex drag with index check,
segment insert, delete and minimum ring, holes, multi geometries,
restriction, shared vertices, snap while dragging, hover). Ported from JS
specs in spirit; browser specs not run.
