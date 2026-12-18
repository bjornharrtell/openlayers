# ol-source port status

Port of `ol/source/Vector.js` (Phase 4, step 1).

Done:
- `VectorSource`: add_feature(s), remove_feature, clear, get_feature(_by_id),
  get_features, get_features_in_extent, for_each_feature(_in_extent),
  get_closest_feature_to_coordinate (with filter), get_extent, is_empty.
- rstar R-tree index (pure Rust), updated via `update_feature` /
  `FeatureHandle` (geometry edits re-index). Features without geometry are
  kept but not indexed (like `nullGeometryFeatures_`).
- Events via ol-core `EventTarget`: addfeature, removefeature, changefeature,
  clear, change. `revision()` counter for renderers.
- `add_geojson` / `from_geojson` / `set_features_from_text` with optional
  vertex transform closure (`ReadOptions::transform`).

Differences / not done:
- Features are owned by the source and addressed by `Uid`; no shared
  `Feature` objects, so no automatic change listening: edit through
  `update_feature`.
- Extent queries use bounding boxes (as the JS index does).
- Duplicate ids: second feature is rejected (None).
- Async loaders, loading strategies, `wrapX`, `useSpatialIndex=false`,
  `getFeaturesCollection`, `getFeaturesAtCoordinate`, `removeLoadedExtent`,
  `loadstart/end/error` events: not ported.
