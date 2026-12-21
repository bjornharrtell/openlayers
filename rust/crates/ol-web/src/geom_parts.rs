//! Pure part accessors for the geometry facade: the single geometries a
//! multi geometry is made of, polygon rings and flat coordinate arrays.
//! Z and M values are not stored by geo-types, so everything is XY.
use ol_geom::geo_types::{Geometry as G, LineString, Point, Polygon};
use ol_geom::Geometry;

fn wrap(g: G<f64>) -> Geometry {
    Geometry::new(g)
}

/// The Points of a MultiPoint (a Point gives itself).
pub fn points(g: &Geometry) -> Vec<Geometry> {
    match &g.geom {
        G::MultiPoint(m) => m.0.iter().map(|p| wrap(G::Point(*p))).collect(),
        G::Point(p) => vec![wrap(G::Point(*p))],
        _ => vec![],
    }
}

/// The LineStrings of a MultiLineString (a LineString gives itself).
pub fn line_strings(g: &Geometry) -> Vec<Geometry> {
    match &g.geom {
        G::MultiLineString(m) => m.0.iter().map(|l| wrap(G::LineString(l.clone()))).collect(),
        G::LineString(l) => vec![wrap(G::LineString(l.clone()))],
        _ => vec![],
    }
}

/// The Polygons of a MultiPolygon (a Polygon gives itself).
pub fn polygons(g: &Geometry) -> Vec<Geometry> {
    match &g.geom {
        G::MultiPolygon(m) => m.0.iter().map(|p| wrap(G::Polygon(p.clone()))).collect(),
        G::Polygon(p) => vec![wrap(G::Polygon(p.clone()))],
        _ => vec![],
    }
}

/// The rings of a Polygon, exterior first, as LineStrings.
pub fn linear_rings(g: &Geometry) -> Vec<Geometry> {
    match &g.geom {
        G::Polygon(p) => std::iter::once(p.exterior())
            .chain(p.interiors().iter())
            .map(|r| wrap(G::LineString(r.clone())))
            .collect(),
        _ => vec![],
    }
}

/// Appends a Point to a MultiPoint.
pub fn append_point(g: &Geometry, p: [f64; 2]) -> Option<Geometry> {
    match &g.geom {
        G::MultiPoint(m) => {
            let mut m = m.clone();
            m.0.push(Point::new(p[0], p[1]));
            Some(wrap(G::MultiPoint(m)))
        }
        _ => None,
    }
}

/// Appends a LineString to a MultiLineString.
pub fn append_line_string(g: &Geometry, l: LineString<f64>) -> Option<Geometry> {
    match &g.geom {
        G::MultiLineString(m) => {
            let mut m = m.clone();
            m.0.push(l);
            Some(wrap(G::MultiLineString(m)))
        }
        _ => None,
    }
}

/// Appends a Polygon to a MultiPolygon.
pub fn append_polygon(g: &Geometry, p: Polygon<f64>) -> Option<Geometry> {
    match &g.geom {
        G::MultiPolygon(m) => {
            let mut m = m.clone();
            m.0.push(p);
            Some(wrap(G::MultiPolygon(m)))
        }
        _ => None,
    }
}

/// The lines (MultiLineString parts, or the single LineString) as vertex lists.
pub fn line_parts(g: &Geometry) -> Vec<Vec<[f64; 2]>> {
    let ls = |l: &LineString<f64>| l.0.iter().map(|c| [c.x, c.y]).collect::<Vec<_>>();
    match &g.geom {
        G::LineString(l) => vec![ls(l)],
        G::MultiLineString(m) => m.0.iter().map(ls).collect(),
        _ => vec![],
    }
}

/// Interleaved XY of all vertices (`getFlatCoordinates`).
pub fn flat_xy(g: &Geometry) -> Vec<f64> {
    crate::geomjson::flat_coords(g)
        .into_iter()
        .flat_map(|c| c)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geomjson::from_kind_coords;
    use serde_json::json;

    #[test]
    fn multi_parts() {
        let mp = from_kind_coords("MultiPoint", &json!([[1.0, 2.0], [3.0, 4.0]])).unwrap();
        assert_eq!(points(&mp).len(), 2);
        assert_eq!(flat_xy(&mp), vec![1.0, 2.0, 3.0, 4.0]);
        let mp = append_point(&mp, [5.0, 6.0]).unwrap();
        assert_eq!(points(&mp).len(), 3);
        let poly = from_kind_coords(
            "Polygon",
            &json!([
                [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 0.0]],
                [[1.0, 1.0], [2.0, 1.0], [2.0, 2.0], [1.0, 1.0]]
            ]),
        )
        .unwrap();
        assert_eq!(linear_rings(&poly).len(), 2);
        assert_eq!(polygons(&poly).len(), 1);
        assert!(append_polygon(&mp, Polygon::new(LineString(vec![]), vec![])).is_none());
    }

    #[test]
    fn line_parts_of_multi() {
        let m = from_kind_coords(
            "MultiLineString",
            &json!([[[0.0, 0.0], [1.0, 1.0]], [[2.0, 2.0], [3.0, 3.0]]]),
        )
        .unwrap();
        assert_eq!(line_parts(&m).len(), 2);
        assert_eq!(line_strings(&m).len(), 2);
    }
}
