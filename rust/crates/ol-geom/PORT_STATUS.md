# ol-geom port status

Ported:
- Geometry wrapper over geo-types with Layout (XY/XYZ/XYM/XYZM) metadata (Z/M values are not stored)
- extent, intersects-extent (Liang-Barsky, polygon area semantics), closest point
- transform via closure (no ol-proj dependency)
- Douglas-Peucker simplify (distance tolerance, rings keep >= 4 vertices)
- flat-coordinate helpers (flatten/deflatten, length, ring orientation)
- Feature (id, geometry, serde_json properties)

Skipped: interpolate/layout-aware ops, simplifyTransformed, textpath/flat helpers, geometry-change events, Z/M storage, Rect-as-OL-extent distinctions. Circle is a standalone type (not a `Geometry` variant).

Phase 4 step 3 additions:
- `query` module: distance_to_point, contains_xy (holes, multi), intersects_coordinate_with_tolerance, closest_segment_point (path + segment index + projected point), vertex_candidates (path indices), length, area; all also methods on `Geometry`
- `Geometry::translate/rotate/scale` about an anchor
- `circle` module: `Circle` (extent, contains_xy, intersects_extent, transform, translate), `from_circle`, `polygon_from_extent`

Tests: native unit tests incl. holes, multipolygon, zero-length segments, degenerate rings, tolerance 0. Written from the JS semantics, not ported verbatim.
Known gaps: polygon-inside-hole edge case for intersects-extent is approximate; contains_xy boundary results are unspecified (distance_to_point/tolerance covers boundary hits); length of polygons is perimeter.
