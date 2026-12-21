# rust/parity: upstream OpenLayers tests against the Rust/wasm facade

Phase 9 step 1. Runs unmodified upstream test files with the imports of
`src/ol/<module>.js` rewritten to the facade shims of `rust/site`. Nothing
under `src/`, `test/` or `examples/` is changed.

## Environment check (step 0), measured in the authoring sandbox

- `node`/`npm` were not on PATH. No nvm, no vendored node. Network was
  available: the official prebuilt `node-v22.24.0-linux-x64.tar.xz` was
  downloaded from nodejs.org, SHA-256 verified against `SHASUMS256.txt`, and
  unpacked to `rust/parity/.tools/` (git-ignored). No root, no compiler.
- `npm install` works only with `--legacy-peer-deps` (plain install crashed
  inside npm on this tree). Playwright browsers are NOT downloaded
  (`PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1`).
- Playwright uses the system browser via `executablePath`:
  `/usr/bin/chromium-browser` (a wrapper for the snap, Chromium 159) works
  headless with `--no-sandbox`. `navigator.gpu` is present (true).
  Whether it is a hardware or software (SwiftShader) adapter is unknown.
- `cargo install wasm-bindgen-cli` fails (no `cc`). The prebuilt musl release
  binary of wasm-bindgen 0.2.130 (matches Cargo.lock) is downloaded to
  `.tools/` instead (`bootstrap.sh`).
- `bootstrap.sh` does the node, wasm-bindgen and npm steps.

## Files

- `classify.py`: scans import lists of `test/node/ol/**/*.test.js`,
  `test/browser/spec/**/*.test.js`, `test/rendering/cases/*/main.js` against
  `rust/site/exports.json` (via `site_lib.extract_imports`) and writes
  `selection.json` (`candidate` / `blocked` + reasons / `skipped`).
  Blocked: unmapped module, external package (other than chai, proj4), test
  helper imports, WebGL, GeoTIFF, WMTS, GML/WFS/capabilities, interaction or
  renderer internals, subclassing, sinon/`vi.spyOn`/`vi.mock`. A missing
  *name* in a mapped module does not block: the plugin supplies a stub that
  throws `not provided by facade: ol/X.js#name`, so only tests using it fail.
  Candidate means only "imports are mapped"; it does not mean the facade is
  API-compatible (many candidates fail, see RESULTS.md).
- `ol-facade-alias.mjs`: vite plugin doing the import rewrite. Unmapped
  `src/ol` import throws `parity: unmapped module ol/X.js`.
- `setup.js`: minimal helper globals (replaces upstream `vitest.setup.js`,
  which imports modules the facade lacks).
- `vitest.config.mjs`: vitest browser mode, playwright, system chromium,
  candidate files from `selection.json` (or `PARITY_FILES=a,b` repo-relative).
  Node tests also run in the browser (the wasm package needs it).
- `render.mjs`: rendering batch. Serves each `test/rendering/cases/<n>/main.js`
  through vite with the plugin, 256x256 viewport, `window.render` shim
  (waits for `rendercomplete`), screenshot, pixelmatch (threshold 0.1) vs
  `expected.png`. Pass if mismatching-pixel fraction <= tolerance (default
  0.005 as upstream; a case's `render({tolerance})` overrides). Output under
  `out/render/<case>/{actual,diff}.png`, `out/render.json`. Batch list is
  `BATCH` in the file; or `node render.mjs case1 case2`.
- `run.py`: build (`rust/site/build-wasm.sh`, `gen_shims.py`), classify, vitest,
  render; writes `results.json` and `RESULTS.md`. `--no-build`, `--no-tests`,
  `--no-render`.

## Runbook

    sh rust/parity/bootstrap.sh          # once, needs network
    export PATH=$HOME/.cargo/bin:$PATH CARGO_TARGET_DIR=$HOME/olrs-target-ph
    python3 rust/parity/run.py

If node cannot be obtained, run `classify.py` only: it needs just Python, and
every run result stays `not run`.

## Caveats

- Rendering mismatches are measured against upstream canvas output. See
  `RENDERING.md` for the triage, the offscreen readback the harness needs
  (headless Chromium shows blank WebGPU canvases), the adapter (SwiftShader)
  and the per-case tolerance table in `render.mjs`. `analyze.mjs` re-measures
  with a larger threshold and after a blur.
- The `ol.css`/controls are hidden in the page (as upstream default page).
- Counts in RESULTS.md are for one run; the results are not deterministic
  guarantees.
- Facade fix needed by the harness: `site_lib.runtime_source` emitted a
  duplicate export (`proj_addCoordinateTransforms` listed twice in
  `exports.json`), which is a SyntaxError in a browser; it now de-duplicates.
