//! GeoJSON-like (de)serialization of geometries for the JS facade.
//! Coordinates are used as given (map projection); no projection here.
use ol_geom::Geometry;
use serde_json::{json, Value};

/// Build a geometry of `kind` ("Point", "LineString", "Polygon",
/// "MultiPoint", "MultiLineString", "MultiPolygon") from nested coordinates.
pub fn from_kind_coords(kind: &str, coords: &Value) -> Result<Geometry, String> {
    from_geojson(&json!({"type": kind, "coordinates": coords}))
}

/// Geometry from a GeoJSON geometry object.
pub fn from_geojson(v: &Value) -> Result<Geometry, String> {
    ol_format::geojson::read_geometry(&v.to_string()).map_err(|e| e.to_string())
}

/// The GeoJSON `type` of a geometry.
pub fn type_name(g: &Geometry) -> &'static str {
    use ol_geom::geo_types::Geometry as G;
    match &g.geom {
        G::Point(_) => "Point",
        G::MultiPoint(_) => "MultiPoint",
        G::LineString(_) | G::Line(_) => "LineString",
        G::MultiLineString(_) => "MultiLineString",
        G::Polygon(_) | G::Rect(_) | G::Triangle(_) => "Polygon",
        G::MultiPolygon(_) => "MultiPolygon",
        G::GeometryCollection(_) => "GeometryCollection",
    }
}

/// Nested coordinates (`Null` for a GeometryCollection).
pub fn coordinates(g: &Geometry) -> Value {
    to_geojson(g)
        .get("coordinates")
        .cloned()
        .unwrap_or(Value::Null)
}

/// The geometry as a GeoJSON geometry object.
pub fn to_geojson(g: &Geometry) -> Value {
    serde_json::from_str(&ol_format::geojson::write_geometry(g)).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_coordinates() {
        let c = json!([[0.0, 0.0], [10.0, 5.0]]);
        let g = from_kind_coords("LineString", &c).unwrap();
        assert_eq!(type_name(&g), "LineString");
        assert_eq!(coordinates(&g), c);
        assert_eq!(g.extent(), [0.0, 0.0, 10.0, 5.0]);
    }

    #[test]
    fn rejects_bad_coordinates() {
        assert!(from_kind_coords("Point", &json!("x")).is_err());
        assert!(from_kind_coords("Nope", &json!([0, 0])).is_err());
    }

    #[test]
    fn geojson_object_and_multi() {
        let g = from_geojson(&json!({"type":"MultiPoint","coordinates":[[1,2],[3,4]]})).unwrap();
        assert_eq!(type_name(&g), "MultiPoint");
        assert_eq!(
            to_geojson(&g)["coordinates"],
            json!([[1.0, 2.0], [3.0, 4.0]])
        );
    }
}
