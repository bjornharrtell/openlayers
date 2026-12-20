# ol-format port status

Ported:
- GeoJSON read/write (geojson crate): collections, features, ids, properties, Z flag as layout
- WKT read/write (wkt crate), XY only (Z/M dropped on read)
- MVT read: hand-written prost structs (no protoc), command decoding, tags/keys/values, extent, ring orientation to polygons with holes

Skipped: XML formats, MVT write, GeoJSON dataProjection/featureProjection options, WKT Z/M layouts, geometry name, MVT featureClass/extent options.

Tests: 12 native tests, including a 35-byte hand-assembled MVT fixture and polygon-hole decoding. Not ported verbatim from JS.

MVT (step 8): `mvt::read_features(bytes, &MvtOptions{layers, layer_name, id_property}, Some(tile_extent))` filters source layers, sets the layer property (default `layer`), moves `idProperty` into the id and converts tile units to map coordinates (y flipped). 1 native test; no real-server tiles tried.
