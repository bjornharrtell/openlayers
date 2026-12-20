# ol-format port status

Ported:
- GeoJSON read/write (geojson crate): collections, features, ids, properties, Z flag as layout
- WKT read/write (wkt crate), XY only (Z/M dropped on read)
- MVT read: hand-written prost structs (no protoc), command decoding, tags/keys/values, extent, ring orientation to polygons with holes

Skipped: XML formats, MVT write, GeoJSON dataProjection/featureProjection options, WKT Z/M layouts, geometry name, MVT featureClass/extent options.

Tests: 12 native tests, including a 35-byte hand-assembled MVT fixture and polygon-hole decoding. Not ported verbatim from JS.

MVT (step 8): `mvt::read_features(bytes, &MvtOptions{layers, layer_name, id_property}, Some(tile_extent))` filters source layers, sets the layer property (default `layer`), moves `idProperty` into the id and converts tile units to map coordinates (y flipped). 1 native test; no real-server tiles tried.

## More vector formats (phase 6, step 9)

New modules: `xml` (small DOM on quick-xml 0.42, namespaces ignored, entities and CDATA resolved), `kml`, `gpx`, `topojson`, `polyline`, `wkb`.

- KML read: Placemark (Point, LineString, LinearRing, Polygon with holes, MultiGeometry merged into Multi* or a GeometryCollection), name/description/address/phoneNumber/visibility/open, ExtendedData Data and SchemaData/SimpleData, Folder/Document nesting, Style/StyleMap (normal pair)/styleUrl (also without `#`), `readName`. Styles come back as data (`StyleDesc`: fill, stroke, icon with hotSpot anchor, LabelStyle text, name labels for points); colors are aabbggrr -> rgba. Options: `extract_styles`, `show_point_names`, `default_style`. Geometries carry the XYZ layout, altitudes are not stored (geo-types is XY). KML write: Placemarks with simple geometries, known properties as elements, others as ExtendedData; no styles.
  Not supported: gx:Track/MultiTrack, NetworkLink and `readNetworkLinks`, Region, overlays, KMZ, external style files, `iconUrlFunction`; icon size is only known when `gx:w`/`gx:h` are given (OL also uses the loaded image size).
- GPX read: wpt/rte/trk (trkseg -> MultiLineString lines), layout XYZ/XYM/XYZM from ele/time (values themselves not stored), name/cmt/desc/src/type/sym/fix/link/numbers as properties, `read_metadata`. Write: Point/LineString/MultiLineString as wpt/rte/trk (no ele/time on route/track points). `extensions` ignored.
- TopoJSON read: transform and delta arcs, reversed arcs, stitching, all geometry objects, ids, properties, `layers`, `layer_name`. No write.
- Polyline: factor, XY/XYZ, read/write geometry and feature (LineString only).
- WKB: ISO and EWKB, little/big endian, Z/M layouts (values skipped on read, written as 0), SRID, hex helpers, all geometry types incl. GeometryCollection; counts are bounds-checked.
- WKT: unchanged (the facade adds `splitCollection` and collection writing).

Tests: 30 new native tests (polyline Google example, WKB known bytes, TopoJSON arc cases, GPX/KML inline fixtures and `examples/data/gpx/fells_loop.gpx`, `examples/data/kml/2012_Earthquakes_Mag5.kml` via include_str!). Written from the behaviour of the JS specs, not ported verbatim.
