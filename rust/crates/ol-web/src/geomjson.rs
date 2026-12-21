//! GeoJSON-like (de)serialization of geometries for the JS facade.
//! Coordinates are used as given (map projection); no projection here.
use ol_geom::Geometry;
use serde_json::{json, Value};

/// Build a geometry of `kind` ("Point", "LineString", "Polygon",
/// "MultiPoint", "MultiLineString", "MultiPolygon") from nested coordinates.
pub fn from_kind_coords(kind: &str, coords: &Value) -> Result<Geometry, String> {
    from_geojson(&json!({"type": kind, "coordinates": coords}))
}

/// Build a geometry with an explicit optional OpenLayers layout (`"XY"`,
/// `"XYZ"`, `"XYM"`, `"XYZM"`). When `layout` is `"XYM"` and coordinates have
/// 3 elements, the 3rd element is preserved as M.
pub fn from_kind_coords_with_layout(
    kind: &str,
    coords: &Value,
    layout: Option<&str>,
) -> Result<Geometry, String> {
    let mut g = from_kind_coords(kind, coords)?;
    if let Some(l) = layout.and_then(ol_geom::Layout::parse) {
        g.layout = l;
        let es = l.extra_stride();
        let n = g.vertex_count();
        if es == 0 {
            g.extra.clear();
        } else if g.extra.len() < n * es {
            g.extra.resize(n * es, 0.0);
        } else if g.extra.len() > n * es {
            g.extra.truncate(n * es);
        }
    }
    Ok(g)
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

/// Transform a geometry between registered projection codes.
pub fn transform_geometry(g: &Geometry, src: &str, dst: &str) -> Result<Geometry, String> {
    let f = ol_proj::get_transform(src, dst)
        .ok_or_else(|| format!("unknown projection pair {src} -> {dst}"))?;
    Ok(g.transform(|c| {
        let o = f([c.x, c.y]);
        ol_geom::geo_types::Coord { x: o[0], y: o[1] }
    }))
}

/// Parse GeoJSON text into features, reading coordinates in `data` and
/// returning them in `feature` (no conversion when equal or `None`).
pub fn read_features(
    text: &str,
    data: &str,
    feature: Option<&str>,
) -> Result<Vec<ol_geom::Feature>, String> {
    let mut fs = ol_format::geojson::read_features(text).map_err(|e| e.to_string())?;
    if let Some(to) = feature.filter(|f| *f != data) {
        for f in &mut fs {
            if let Some(g) = &f.geometry {
                f.geometry = Some(transform_geometry(g, data, to)?);
            }
        }
    }
    Ok(fs)
}

/// Serialize features as a GeoJSON FeatureCollection; geometries are
/// converted from `feature` to `data` first when they differ.
pub fn write_features(
    fs: &[ol_geom::Feature],
    feature: Option<&str>,
    data: &str,
) -> Result<String, String> {
    let mut out = fs.to_vec();
    if let Some(from) = feature.filter(|f| *f != data) {
        for f in &mut out {
            if let Some(g) = &f.geometry {
                f.geometry = Some(transform_geometry(g, from, data)?);
            }
        }
    }
    Ok(ol_format::geojson::write_features(&out))
}

/// Parse a GeoJSON geometry text, converting from `data` to `feature`.
pub fn read_geometry_text(
    text: &str,
    data: &str,
    feature: Option<&str>,
) -> Result<Geometry, String> {
    let g = ol_format::geojson::read_geometry(text).map_err(|e| e.to_string())?;
    match feature.filter(|f| *f != data) {
        Some(to) => transform_geometry(&g, data, to),
        None => Ok(g),
    }
}

/// GeoJSON text of one feature, converting from `feature` to `data`.
pub fn write_feature_text(
    f: &ol_geom::Feature,
    feature: Option<&str>,
    data: &str,
) -> Result<String, String> {
    let mut out = f.clone();
    if let (Some(from), Some(g)) = (feature.filter(|x| *x != data), &f.geometry) {
        out.geometry = Some(transform_geometry(g, from, data)?);
    }
    Ok(ol_format::geojson::feature_to_geojson(&out).to_string())
}

/// GeoJSON text of one geometry, converting from `feature` to `data`.
pub fn write_geometry_text(
    g: &Geometry,
    feature: Option<&str>,
    data: &str,
) -> Result<String, String> {
    match feature.filter(|x| *x != data) {
        Some(from) => Ok(ol_format::geojson::write_geometry(&transform_geometry(
            g, from, data,
        )?)),
        None => Ok(ol_format::geojson::write_geometry(g)),
    }
}

/// Spherical (great circle) length in meters of a geometry in `projection`.
pub fn sphere_length(g: &Geometry, projection: &str, radius: f64) -> Result<f64, String> {
    use ol_core::sphere::get_length_of_line;
    use ol_geom::geo_types::Geometry as G;
    let g = transform_geometry(g, projection, "EPSG:4326")?;
    fn ls(l: &ol_geom::geo_types::LineString<f64>, r: f64) -> f64 {
        let pts: Vec<[f64; 2]> = l.0.iter().map(|c| [c.x, c.y]).collect();
        get_length_of_line(&pts, r)
    }
    fn poly(p: &ol_geom::geo_types::Polygon<f64>, r: f64) -> f64 {
        ls(p.exterior(), r) + p.interiors().iter().map(|i| ls(i, r)).sum::<f64>()
    }
    fn one(g: &G<f64>, r: f64) -> f64 {
        match g {
            G::LineString(l) => ls(l, r),
            G::MultiLineString(m) => m.0.iter().map(|l| ls(l, r)).sum(),
            G::Polygon(p) => poly(p, r),
            G::MultiPolygon(m) => m.0.iter().map(|p| poly(p, r)).sum(),
            G::GeometryCollection(c) => c.0.iter().map(|g| one(g, r)).sum(),
            G::Line(l) => ls(
                &ol_geom::geo_types::LineString::from(vec![l.start, l.end]),
                r,
            ),
            G::Rect(x) => poly(&x.to_polygon(), r),
            G::Triangle(t) => poly(&t.to_polygon(), r),
            _ => 0.0,
        }
    }
    Ok(one(&g.geom, radius))
}

/// Spherical area in square meters of a geometry in `projection`.
pub fn sphere_area(g: &Geometry, projection: &str, radius: f64) -> Result<f64, String> {
    use ol_core::sphere::get_polygon_area;
    use ol_geom::geo_types::Geometry as G;
    let g = transform_geometry(g, projection, "EPSG:4326")?;
    fn poly(p: &ol_geom::geo_types::Polygon<f64>, r: f64) -> f64 {
        let ring = |l: &ol_geom::geo_types::LineString<f64>| -> Vec<[f64; 2]> {
            l.0.iter().map(|c| [c.x, c.y]).collect()
        };
        let mut rings = vec![ring(p.exterior())];
        rings.extend(p.interiors().iter().map(ring));
        get_polygon_area(&rings, r)
    }
    fn one(g: &G<f64>, r: f64) -> f64 {
        match g {
            G::Polygon(p) => poly(p, r),
            G::MultiPolygon(m) => m.0.iter().map(|p| poly(p, r)).sum(),
            G::GeometryCollection(c) => c.0.iter().map(|g| one(g, r)).sum(),
            G::Rect(x) => poly(&x.to_polygon(), r),
            G::Triangle(t) => poly(&t.to_polygon(), r),
            _ => 0.0,
        }
    }
    Ok(one(&g.geom, radius))
}

/// First and last coordinate of a geometry (flat vertex order).
pub fn first_last(g: &Geometry) -> Option<([f64; 2], [f64; 2])> {
    let flat = flat_coords(g);
    Some((*flat.first()?, *flat.last()?))
}

/// First and last full coordinate (including Z/M when present).
pub fn first_last_full(g: &Geometry) -> Option<(Vec<f64>, Vec<f64>)> {
    let stride = g.layout.stride();
    let flat = g.flat_coordinates();
    if flat.len() < stride || stride == 0 {
        return None;
    }
    let first = flat[..stride].to_vec();
    let last = flat[flat.len() - stride..].to_vec();
    Some((first, last))
}

/// All vertices in order.
pub fn flat_coords(g: &Geometry) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    let _ = g.transform(|c| {
        out.push([c.x, c.y]);
        c
    });
    out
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

    #[test]
    fn read_and_write_with_projections() {
        let text = r#"{"type":"FeatureCollection","features":[{"type":"Feature","id":"a",
            "properties":{"n":1},"geometry":{"type":"Point","coordinates":[180,0]}}]}"#;
        let fs = read_features(text, "EPSG:4326", Some("EPSG:3857")).unwrap();
        assert_eq!(fs.len(), 1);
        let c = coordinates(fs[0].geometry.as_ref().unwrap());
        assert!((c[0].as_f64().unwrap() - 20037508.342789244).abs() < 1e-6);
        let out = write_features(&fs, Some("EPSG:3857"), "EPSG:4326").unwrap();
        let back: Value = serde_json::from_str(&out).unwrap();
        let x = back["features"][0]["geometry"]["coordinates"][0]
            .as_f64()
            .unwrap();
        assert!((x - 180.0).abs() < 1e-9);
        assert!(read_features(text, "EPSG:4326", Some("EPSG:nope")).is_err());
        let same = read_features(text, "EPSG:4326", None).unwrap();
        assert_eq!(
            coordinates(same[0].geometry.as_ref().unwrap()),
            json!([180.0, 0.0])
        );
    }

    #[test]
    fn geometry_and_feature_text_round_trip() {
        let g = read_geometry_text(
            r#"{"type":"Point","coordinates":[180,0]}"#,
            "EPSG:4326",
            Some("EPSG:3857"),
        )
        .unwrap();
        assert!((coordinates(&g)[0].as_f64().unwrap() - 20037508.342789244).abs() < 1e-6);
        let t = write_geometry_text(&g, Some("EPSG:3857"), "EPSG:4326").unwrap();
        let v: Value = serde_json::from_str(&t).unwrap();
        assert!((v["coordinates"][0].as_f64().unwrap() - 180.0).abs() < 1e-9);
        let mut f = ol_geom::Feature::with_geometry(g);
        f.set("a", json!(1));
        let t = write_feature_text(&f, Some("EPSG:3857"), "EPSG:4326").unwrap();
        let v: Value = serde_json::from_str(&t).unwrap();
        assert_eq!(v["type"], "Feature");
        assert_eq!(v["properties"]["a"], 1);
        assert!(read_geometry_text("{}", "EPSG:4326", None).is_err());
    }

    #[test]
    fn sphere_metrics_in_mercator() {
        let a = ol_proj::lonlat_to_3857([0.0, 0.0]);
        let b = ol_proj::lonlat_to_3857([0.0, 1.0]);
        let line = from_kind_coords("LineString", &json!([a, b])).unwrap();
        let l = sphere_length(&line, "EPSG:3857", ol_core::sphere::DEFAULT_RADIUS).unwrap();
        assert!((l - 111195.0797).abs() < 0.01, "{l}");
        let p = |x: f64, y: f64| ol_proj::lonlat_to_3857([x, y]);
        let ring = json!([[
            p(0.0, 0.0),
            p(0.0, 1.0),
            p(1.0, 1.0),
            p(1.0, 0.0),
            p(0.0, 0.0)
        ]]);
        let poly = from_kind_coords("Polygon", &ring).unwrap();
        let ar = sphere_area(&poly, "EPSG:3857", ol_core::sphere::DEFAULT_RADIUS).unwrap();
        assert!((ar / 1e6 - 12364.0).abs() < 10.0, "{ar}");
        assert_eq!(sphere_area(&line, "EPSG:3857", 1.0).unwrap(), 0.0);
    }

    #[test]
    fn first_and_last_coordinates() {
        let g = from_kind_coords("LineString", &json!([[1, 2], [3, 4], [5, 6]])).unwrap();
        assert_eq!(first_last(&g), Some(([1.0, 2.0], [5.0, 6.0])));
    }
}
