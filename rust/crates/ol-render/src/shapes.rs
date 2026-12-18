//! Projected vector shapes for the CPU rasterizer (lon/lat GeoJSON to EPSG:3857).
use geo_types::{Geometry, LineString, Polygon};

pub type Ring = Vec<[f64; 2]>;

/// Polygon = exterior ring followed by holes.
#[derive(Default, Debug, Clone)]
pub struct Shapes {
    pub polygons: Vec<Vec<Ring>>,
    pub lines: Vec<Ring>,
    /// Point locations (map coordinates); MultiPoint is flattened.
    pub points: Vec<[f64; 2]>,
}

fn ring_with(l: &LineString<f64>, f: &dyn Fn([f64; 2]) -> [f64; 2]) -> Ring {
    l.0.iter().map(|c| f([c.x, c.y])).collect()
}

fn poly_with(p: &Polygon<f64>, f: &dyn Fn([f64; 2]) -> [f64; 2]) -> Vec<Ring> {
    let mut v = vec![ring_with(p.exterior(), f)];
    v.extend(p.interiors().iter().map(|r| ring_with(r, f)));
    v
}

fn lonlat(c: [f64; 2]) -> [f64; 2] {
    ol_proj::lonlat_to_3857(c)
}

fn identity(c: [f64; 2]) -> [f64; 2] {
    c
}

/// Flatten a geometry whose coordinates are lon/lat into EPSG:3857 shapes.
pub fn flatten(g: &Geometry<f64>, out: &mut Shapes) {
    flatten_with(g, out, &lonlat);
}

/// Flatten a geometry that is already in map coordinates (no conversion).
pub fn flatten_map(g: &Geometry<f64>, out: &mut Shapes) {
    flatten_with(g, out, &identity);
}

/// Flatten, mapping every vertex through `f`.
pub fn flatten_with(g: &Geometry<f64>, out: &mut Shapes, f: &dyn Fn([f64; 2]) -> [f64; 2]) {
    match g {
        Geometry::LineString(l) => out.lines.push(ring_with(l, f)),
        Geometry::MultiLineString(m) => out.lines.extend(m.0.iter().map(|l| ring_with(l, f))),
        Geometry::Polygon(p) => out.polygons.push(poly_with(p, f)),
        Geometry::MultiPolygon(m) => out.polygons.extend(m.0.iter().map(|p| poly_with(p, f))),
        Geometry::GeometryCollection(c) => c.0.iter().for_each(|g| flatten_with(g, out, f)),
        Geometry::Point(p) => out.points.push(f([p.x(), p.y()])),
        Geometry::MultiPoint(m) => out.points.extend(m.0.iter().map(|p| f([p.x(), p.y()]))),
        Geometry::Rect(r) => out.polygons.push(poly_with(&r.to_polygon(), f)),
        Geometry::Triangle(t) => out.polygons.push(poly_with(&t.to_polygon(), f)),
        Geometry::Line(l) => out
            .lines
            .push(vec![f([l.start.x, l.start.y]), f([l.end.x, l.end.y])]),
    }
}

/// Parse GeoJSON (lon/lat) into EPSG:3857 shapes using ol-format.
pub fn parse_geojson(text: &str) -> Result<Shapes, String> {
    let features = ol_format::geojson::read_features(text).map_err(|e| e.to_string())?;
    let mut out = Shapes::default();
    for f in features {
        if let Some(g) = f.geometry {
            flatten(&g.geom, &mut out);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_collection() {
        let s = parse_geojson(
            r#"{"type":"FeatureCollection","features":[
            {"type":"Feature","properties":{},"geometry":{"type":"Polygon","coordinates":[[[0,0],[10,0],[10,10],[0,0]]]}},
            {"type":"Feature","properties":{},"geometry":{"type":"LineString","coordinates":[[0,0],[1,1]]}}]}"#,
        )
        .unwrap();
        assert_eq!(s.polygons.len(), 1);
        assert_eq!(s.lines.len(), 1);
        assert_eq!(s.polygons[0][0].len(), 4);
    }

    #[test]
    fn parses_points() {
        let s = parse_geojson(
            r#"{"type":"FeatureCollection","features":[
            {"type":"Feature","properties":{},"geometry":{"type":"Point","coordinates":[0,0]}},
            {"type":"Feature","properties":{},"geometry":{"type":"MultiPoint","coordinates":[[1,1],[2,2]]}}]}"#,
        )
        .unwrap();
        assert_eq!(s.points.len(), 3);
        assert!(s.points[0][0].abs() < 1e-6);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_geojson("nope").is_err());
    }
}
