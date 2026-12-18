# ol-geom port status

Ported:
- Geometry wrapper over geo-types with Layout (XY/XYZ/XYM/XYZM) metadata (Z/M values are not stored)
- extent, intersects-extent (Liang-Barsky, polygon area semantics), closest point
- transform via closure (no ol-proj dependency)
- Douglas-Peucker simplify (distance tolerance, rings keep >= 4 vertices)
- flat-coordinate helpers (flatten/deflatten, length, ring orientation)
- Feature (id, geometry, serde_json properties)

Skipped: Circle, interpolate/layout-aware ops, simplifyTransformed, textpath/flat helpers, geometry-change events, polygon fromCircle/fromExtent, Z/M storage, Rect-as-OL-extent distinctions.

Tests: 8 native unit tests (extent, flat, simplify, transform, feature). Not ported verbatim from JS.
Known gap: polygon-inside-hole edge case for intersects-extent is approximate.
