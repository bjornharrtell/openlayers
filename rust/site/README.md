# rust/site: JS examples on the Rust/wasm facade

> Development: `cargo xtask wasm` builds the package and `cargo xtask watch --serve`
> rebuilds and live-reloads (run from `rust/`; see `xtask/README.md`).

Runs unmodified `examples/<name>.js` against the `ol-wasm` facade by mapping
`ol/...` and `../src/ol/...` imports to ES module shims. Python 3 (stdlib
only) is used because node is not assumed; no npm install is needed.

## Build and serve

Shortcut for steps 1 to 5: `sh rust/site/build-all.sh`.

1. Build the wasm package into `rust/site/pkg` (needs the wasm32 target and
   wasm-bindgen CLI; this is the same build as `rust/examples/facade/build.sh`
   with another output dir): `sh rust/site/build-wasm.sh`
2. `cd rust/site`
3. Generate shims and import map: `python3 gen_shims.py` (writes `ol/`,
   `importmap.json`; fails if `exports.json` names a facade export that
   ol-wasm lacks)
4. Build pages: `python3 build_examples.py accessible center ...` or
   `python3 build_examples.py --all-mappable`. A named example with an
   unresolved import fails (exit 1) and lists the missing modules/names.
5. `python3 make_index.py` writes `dist/index.html` (filter box).
6. Serve the site root (not `dist`, the pages load `../../ol` and `pkg`):
   `python3 -m http.server -d rust/site` and open
   <http://localhost:8000/dist/index.html> (use `localhost`: WebGPU needs a
   secure context).

## Files

- `exports.json`: module path -> export name (`default` or named) ->
  `facade:<ol-wasm export>` or `alias:<file in alias/>:<export>`.
- `alias/`: small plain-JS stand-ins for classes the facade lacks:
  `OSM` (XYZ with OSM url/attribution), `GeoJSON` (projection holder),
  `ol/control/defaults`, `toLonLat`/`transform` (4326 <-> 3857 only).
  `ol/layer/Vector.js`, `ol/source/XYZ.js` map directly to facade classes.
- `ol/_runtime.js` (generated): the one `await init()` shared by all shims.
- `site_lib.py`: pure functions (front matter, import scan, specifier
  rewriting, import map). `ol.css` imports are replaced by `ol/_empty.js` and
  the page links `ol-controls/ol.css`.
- `check_imports.py [-v]`: scans all `examples/*.js`, writes
  `import-report.json`, prints counts and the most common missing modules.
- Examples' `resources:` (CSS/JS URLs) are linked as-is; `data/` and
  `resources/` paths found in string literals are copied next to the page.
  `<%= %>`/`{{ }}` placeholders: none occur in `examples/*.html` (the layout
  is applied upstream); if one appears the example is reported unresolved.

## Tests

`cd rust/site && python3 -m unittest discover -s tests`

## Unverified

Nothing here was run in a browser (no WebGPU, no wasm-bindgen CLI at
authoring time). Page loading, import-map resolution in a browser and the
facade runtime behaviour are untested; only the generators and pure
functions are tested. Facade gaps (see `ol-wasm/PORT_STATUS.md`) mean many
mappable examples will still behave differently: the check only tests
imports, not the API calls used.

## proj4 shim (Phase 7 step 4)

- `alias/proj4.js` serves the bare `import proj4 from 'proj4'` (import map
  entry from `site_lib.BARE_ALIASES`; `check_imports.py` no longer lists
  `proj4`). No real proj4 is loaded. Supported: `proj4.defs(code, def)`,
  `proj4.defs(code)`, `proj4.defs([[code, def], ...])`, `proj4(from, to,
  coord)`, `proj4(from, to).forward/inverse`, `proj4(to, coord)`. Transforms
  go through the facade `transform`, so codes must be registered first.
- `alias/proj4-register.js` is `ol/proj/proj4.js`: `register(proj4)` calls
  `addProj4Definition` for each definition added since the last call (no
  extents; examples then call `get(code).setExtent(...)`, now supported by
  `ProjectionInfo`). `fromProjectionCode` is not provided.
- `ol/source/TileJSON.js` maps to the facade `TileJSON`.
- Unverified: all of this in a browser.
