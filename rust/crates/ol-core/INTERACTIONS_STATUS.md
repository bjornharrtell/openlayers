# Interactions status (ol-core `interaction`)

Pure Rust state machines, no web dependencies. Driven by abstract
`InputEvent`s (css px, ms timestamps) and acting on `View`.

## Ported

- `Kinetic` (decay, min velocity, delay window; time passed in).
- `DragPan` (+ kinetic inertia via `View::animate`, no inertia after multi-touch).
- `MouseWheelZoom` (line/page delta normalisation, trackpad vs wheel mode,
  trackpad pinch multiplier, `max_delta`, `duration`, `timeout`, anchor,
  `constrain_resolution`). JS timeouts are deadlines fired by `tick`, which
  `Interactions::handle_event` also calls with each event's time.
- `DoubleClickZoom` (shift zooms out), `KeyboardPan`, `KeyboardZoom`.
- `PinchZoom`, `PinchRotate` (centroid anchor, rotation threshold).
- `DragRotate` (alt+shift), `DragZoom` (shift box, `out`, `min_area`).
- `Interactions` collection: last-to-first dispatch, `Flow::Stop`
  consumption, `active` flags, pointer tracking, `default_interactions()`
  in OpenLayers order.
- Conditions: always, no_modifier_keys, alt_shift_keys_only, shift_key_only,
  mouse_action_button, primary_action, mouse_only, target_not_editable,
  platform_modifier_key.
- `View` additions: `constrained_center/resolution/zoom/rotation`,
  `set_resolution_moving`, `set_rotation_moving`, `rotation_disabled`.

## Gaps

- No view interaction hints: `beginInteraction` is a no-op; `end_interaction`
  re-implements `endInteraction`/`resolveConstraints` (animates to the
  constrained state, easeOut).
- Interactions act on pixel anchors with a caller-supplied viewport size; no
  user-projection transforms.
- Wheel interaction does not model `onFocusOnly`; `condition` is a plain fn.
  `ctrlKey` on a wheel event is treated as trackpad pinch (JS compares with
  the map-event ctrlKey).
- DragZoom exposes the box (`current_box`) but has no box events/overlay;
  `out` zoom uses a resolution ratio rather than scaling the geometry.
- Not ported: DragAndDrop, DragBox as a standalone class, Draw, Modify,
  Select, Snap, Translate, Link, DblClickDragZoom, DragRotateAndZoom,
  ExtentInteraction, Pointer-class `stopDown` options beyond defaults.
- Mouse `button`/`ctrl` WebKit-Mac quirk of `mouseActionButton` is omitted.
- Wheel zoom without constrain does not emulate the `endInteraction`
  following wheel mode (only trackpad ends with it, as in JS).

## Tests

`cargo test -p ol-core interaction`: Kinetic (window, thresholds, reset),
pinch math, wheel zoom (modes, accumulation, clamping, constrain, trackpad
snap, pinch gesture, gap redetection), keyboard, double click, drag pan
(kinetic, multi-touch, conditions), drag rotate, drag zoom, dispatch order,
stop propagation, defaults order. Ported from JS specs in spirit
(mousewheelzoom, keyboardpan/zoom, dragzoom, dragrotateandzoom); browser
specs were not run.
