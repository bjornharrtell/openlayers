# ol-controls port status

Map controls and overlays as DOM widgets (web-sys), plus the pure logic
they use. wasm32 only except `logic` and `scale`, which build and are
tested natively. Facade exports live in `ol-wasm/src/controls.rs`;
`ol.css` holds the ported rules of `src/ol/ol.css`.

## Ported

- `Zoom` (+/- buttons, `view.animate` by `delta`), `Rotate` (reset north by
  animation, compass rotates with the view, hidden at rotation 0 when
  `autoHide`), `Attribution` (collapsible; text from the `attributions`
  option of the layer's `XYZ` source, string or array; hidden when there is
  none; collapsed by default under 600 px), `ScaleLine` (line or bar,
  metric/imperial/nautical/us/degrees, `minWidth`, `maxWidth`, `dpi`;
  step selection in `scale::select_step`, ported from ScaleLine.js and
  using `ol_proj::get_point_resolution`), `MousePosition` (template string
  or function format, optional lon/lat), `FullScreen` (Fullscreen API on the
  map target).
- `Overlay` (`element`, `position`, `offset`, `positioning`, `autoPan`):
  CSS transform repositioned on every postrender; `autoPan` pans once after
  `setPosition` using `pan_delta` (port of `panIntoView`).
- Map: `addControl/removeControl/addOverlay/removeOverlay`, default
  controls when `controls` is omitted, `controls: []` disables.
- Containers `ol-overlaycontainer` (overlays) and
  `ol-overlaycontainer-stopevent` (controls) are appended to the map target.

## Gaps

- Not ported: ZoomSlider, OverviewMap, ZoomToExtent, Rotate/Zoom tips,
  `target` option, `className`, control events, `stopEvent`/`insertFirst`
  overlay options, `getOverlayById`, map `getControls()/getOverlays()`.
- Scale line and mouse position assume the view projection is EPSG:3857
  (the facade view has no projection); `MousePosition.projection` accepts
  only EPSG:4326/CRS:84.
- Controls render on `postrender` only, which the map fires when it draws;
  an unchanged view does not refresh them (attribution changes redraw
  since a layer change dirties the map).
- Pointer events on the map canvas: the control container is above the
  canvas with `pointer-events: none` except the widgets themselves.
- `autoPan` measures with `getBoundingClientRect`, so a hidden or detached
  element does not pan.
- One `Rc` handle per JS object; a control removed from one map can be
  added to another, but is not shared between maps at once.

## Unverified at runtime

Everything DOM-facing: no browser was available. Verified only by native
unit tests of `logic`/`scale`, and `cargo check`/`clippy` for wasm32.
Layout, CSS, fullscreen, click handling and autoPan behaviour have not
been seen.
