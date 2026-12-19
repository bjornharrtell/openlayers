# ol-edit-select port status

Pure Select and Translate interactions (Phase 5, step 4a). No web
dependencies; wasm32 compatible. Both implement ol-core's `Interaction`.

## Ported

- `Select`: modes click, singleClick (delay fired by `tick`, cancelled by
  `DblClick`), pointerMove, altClick; `condition`, `toggle_condition`
  (shift), `add_condition`, `remove_condition`, `multi`, `layers`, `filter`,
  `hit_tolerance` (css px), `get_features`/`get_hits`, `set_selection`,
  `clear`, `revision`, opaque `style` id. Events are queued
  (`take_events`) as `SelectEvent {selected, deselected, pixel}`.
- `Translate`: down on a feature (optionally restricted by `set_features`,
  `layers`, `filter`, `hit_tolerance`) starts a drag; the whole `features`
  set moves together. Moves apply `original.translate(total)` through
  `update_feature` (re-indexed). Events start/translating/end with total
  delta, pointer coordinate and start coordinate. Drag is stopped
  (`Flow::Stop`) so `DragPan` below it does not pan. Delta is computed in map
  space so rotated views work.
- `FeatureHit` / `FeatureEdit` traits and `SourceHit`, a default provider over
  `Rc<RefCell<VectorSource>>` layers (later layer on top, newest feature
  first, tolerance in map units plus `hit_tolerance * resolution`).

## Deviations / gaps

- ol-core has no click events: a click is primary down + up of one pointer
  within `click_tolerance` (6 px) without moving further.
- Select never stops propagation.
- `Translate::cancel` (and deactivation mid drag) restores the original
  geometry and queues a zero-delta `End`; JS has no cancel. A pointer-cancel
  is not distinguishable from pointer up in ol-core's `InputEvent`, so the
  host must call `cancel()` itself.
- Translate does not auto-follow a Select collection; the host passes the
  selection via `set_features`. No cursor handling, no `translate` of
  features while `features` is empty list (nothing moves).
- Select `style` is only stored. No pixel-exact (rendered) hit detection:
  needs an ol-web provider.
- Hit filter receives `Hit {layer, uid}` instead of feature and layer.
- Event `deselected` order is last selected first.

## Tests

`cargo test -p ol-edit-select` (27): click/replace, empty-space deselect,
toggle, multi, add/remove, layer and filter, hit tolerance, polygon hit,
set_selection/clear/revision, drag not selecting, singleClick delay,
altClick, pointerMove, translate events and ordering, re-indexing, limited
feature set, rotated view, resolution scaling, cancel. JS browser specs were
not run.
