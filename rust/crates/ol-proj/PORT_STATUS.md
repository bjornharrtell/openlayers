# ol-proj port status (Phase 1)

## Build and test status
- Compiled and run natively (11 tests pass) after the parent fixed expectations; wasm32 not yet checked. Original note: nothing was compiled by the child. The sandbox has no C compiler (`cc`), so
  build scripts of proc-macro deps (quote, proc-macro2, thiserror) fail to
  link for native and wasm32 checks alike. proj4rs 0.1.10 API usage was
  checked by reading its source only. Expect compile fixes on first build.
- Tests are written but unrun.

## Ported
- `units.rs`: Units enum, meters-per-unit (ol/proj/Units.js).
- `projection.rs`: Projection (code, units, extent, worldExtent, global,
  metersPerUnit, axisOrientation), registry get/add/add_as/add_equivalent/
  clear, proj4 definition registration, built-in EPSG:3857 (+ 900913,
  102100, 102113, URN/URL aliases) and EPSG:4326 (+ CRS:84, URN/URL aliases),
  equivalence check.
- `transform.rs`: pure-Rust 3857/4326 fast paths, proj4rs transforms for
  other projections (mixed via lon/lat), cached getTransform, transform,
  transformExtent (corner or N-stop), haversine distance,
  getPointResolution (3857 fast path, generic sampling).

## Skipped
- UTM helpers (ol/proj/utm.js), `useGeographic`, `setUserProjection`/user
  projection handling, `fromUserCoordinate`/`toUserCoordinate`.
- proj4 `register()` global lookup, projection-to-projection custom
  `addCoordinateTransforms`, `addEquivalentTransforms`, `Projection`
  `getPointResolution` override callbacks, `disableCoordinateWarning`.
- Antimeridian/world wrapping helpers, `fromEPSGCode` (network), `epsg3857`
  `get_point_resolution` for non-degree custom units beyond table.
- Bulk-array transforms (`transform` on flat arrays).

## Test coverage (unit tests, unrun)
units table; aliases/axis/units/global of built-ins; 3857<->4326 values and
round trip; transform cache identity; EPSG:21781 proj4 registration and
transform both ways plus via 3857; extent transform; point resolution.
Ported loosely from test/browser/spec/ol/proj.test.js and proj/Projection.test.js.
