//! Geometry helpers on top of geo-types. Phase 0: GeoJSON to projected shapes.
use geo_types::{Geometry, LineString, Polygon};
use std::str::FromStr;

pub type Ring = Vec<[f64; 2]>;

/// Polygon = exterior ring followed by holes.
#[derive(Default, Debug, Clone)]
pub struct Shapes {
    pub polygons: Vec<Vec<Ring>>,
    pub lines: Vec<Ring>,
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
        _ => {} // points: not rendered in Phase 0
    }
}

/// Parse GeoJSON (lon/lat) into EPSG:3857 shapes.
pub fn parse_geojson(text: &str) -> Result<Shapes, String> {
    let gj = geojson::GeoJson::from_str(text).map_err(|e| e.to_string())?;
    let mut geoms: Vec<geojson::Geometry> = Vec::new();
    match gj {
        geojson::GeoJson::Geometry(g) => geoms.push(g),
        geojson::GeoJson::Feature(f) => geoms.extend(f.geometry),
        geojson::GeoJson::FeatureCollection(fc) => {
            geoms.extend(fc.features.into_iter().filter_map(|f| f.geometry))
        }
    }
    let mut out = Shapes::default();
    for g in geoms {
        let g: Geometry<f64> = g.try_into().map_err(|e: geojson::Error| e.to_string())?;
        flatten(&g, &mut out);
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
    fn rejects_garbage() {
        assert!(parse_geojson("nope").is_err());
    }
}
