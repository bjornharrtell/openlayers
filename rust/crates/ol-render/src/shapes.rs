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

fn ring(l: &LineString<f64>) -> Ring {
    l.0.iter()
        .map(|c| ol_proj::lonlat_to_3857([c.x, c.y]))
        .collect()
}

fn poly(p: &Polygon<f64>) -> Vec<Ring> {
    let mut v = vec![ring(p.exterior())];
    v.extend(p.interiors().iter().map(ring));
    v
}

pub fn flatten(g: &Geometry<f64>, out: &mut Shapes) {
    match g {
        Geometry::LineString(l) => out.lines.push(ring(l)),
        Geometry::MultiLineString(m) => out.lines.extend(m.0.iter().map(ring)),
        Geometry::Polygon(p) => out.polygons.push(poly(p)),
        Geometry::MultiPolygon(m) => out.polygons.extend(m.0.iter().map(poly)),
        Geometry::GeometryCollection(c) => c.0.iter().for_each(|g| flatten(g, out)),
        Geometry::Point(p) => out.points.push(ol_proj::lonlat_to_3857([p.x(), p.y()])),
        Geometry::MultiPoint(m) => out
            .points
            .extend(m.0.iter().map(|p| ol_proj::lonlat_to_3857([p.x(), p.y()]))),
        _ => {} // Line/Rect/Triangle: not produced by the GeoJSON reader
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
