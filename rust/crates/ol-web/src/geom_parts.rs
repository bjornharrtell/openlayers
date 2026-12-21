//! Pure part accessors for the geometry facade: the single geometries a
//! multi geometry is made of, polygon rings and flat coordinate arrays.
use ol_geom::geo_types::{Geometry as G, LineString, Point, Polygon};
use ol_geom::{Geometry, Layout};

fn wrap(g: G<f64>) -> Geometry {
    Geometry::new(g)
}

fn slice_extra(src: &Geometry, start_vertex: usize, count: usize) -> Vec<f64> {
    let es = src.layout.extra_stride();
    if es == 0 || src.extra.is_empty() {
        return Vec::new();
    }
    let s = start_vertex * es;
    let e = (start_vertex + count) * es;
    src.extra.get(s..e).unwrap_or(&[]).to_vec()
}

fn wrap_part(src: &Geometry, g: G<f64>, start_vertex: usize, count: usize) -> Geometry {
    if src.layout == Layout::XY || src.extra.is_empty() {
        Geometry::with_layout(g, src.layout)
    } else {
        Geometry::with_layout_and_extra(g, src.layout, slice_extra(src, start_vertex, count))
    }
}

fn poly_vertex_count(p: &Polygon<f64>) -> usize {
    p.exterior().0.len() + p.interiors().iter().map(|r| r.0.len()).sum::<usize>()
}

/// The Points of a MultiPoint (a Point gives itself).
pub fn points(g: &Geometry) -> Vec<Geometry> {
    match &g.geom {
        G::MultiPoint(m) => {
            m.0.iter()
                .enumerate()
                .map(|(i, p)| wrap_part(g, G::Point(*p), i, 1))
                .collect()
        }
        G::Point(p) => vec![wrap_part(g, G::Point(*p), 0, 1)],
        _ => vec![],
    }
}

/// The LineStrings of a MultiLineString (a LineString gives itself).
pub fn line_strings(g: &Geometry) -> Vec<Geometry> {
    match &g.geom {
        G::MultiLineString(m) => {
            let mut offset = 0usize;
            m.0.iter()
                .map(|l| {
                    let n = l.0.len();
                    let sub = wrap_part(g, G::LineString(l.clone()), offset, n);
                    offset += n;
                    sub
                })
                .collect()
        }
        G::LineString(l) => vec![wrap_part(g, G::LineString(l.clone()), 0, l.0.len())],
        _ => vec![],
    }
}

/// The Polygons of a MultiPolygon (a Polygon gives itself).
pub fn polygons(g: &Geometry) -> Vec<Geometry> {
    match &g.geom {
        G::MultiPolygon(m) => {
            let mut offset = 0usize;
            m.0.iter()
                .map(|p| {
                    let n = poly_vertex_count(p);
                    let sub = wrap_part(g, G::Polygon(p.clone()), offset, n);
                    offset += n;
                    sub
                })
                .collect()
        }
        G::Polygon(p) => vec![wrap_part(g, G::Polygon(p.clone()), 0, poly_vertex_count(p))],
        _ => vec![],
    }
}

/// The rings of a Polygon, exterior first, as LineStrings.
pub fn linear_rings(g: &Geometry) -> Vec<Geometry> {
    match &g.geom {
        G::Polygon(p) => {
            let mut offset = 0usize;
            std::iter::once(p.exterior())
                .chain(p.interiors().iter())
                .map(|r| {
                    let n = r.0.len();
                    let sub = wrap_part(g, G::LineString(r.clone()), offset, n);
                    offset += n;
                    sub
                })
                .collect()
        }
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

    #[test]
    fn parts_preserve_zm_extras() {
        let mp = crate::geomjson::from_kind_coords_with_layout(
            "MultiPoint",
            &json!([[1.0, 2.0, 10.0], [3.0, 4.0, 20.0]]),
            Some("XYM"),
        )
        .unwrap();
        assert_eq!(mp.layout, Layout::XYM);
        let pts = points(&mp);
        assert_eq!(pts.len(), 2);
        assert_eq!(pts[0].layout, Layout::XYM);
        assert_eq!(pts[0].flat_coordinates(), vec![1.0, 2.0, 10.0]);
        assert_eq!(pts[1].flat_coordinates(), vec![3.0, 4.0, 20.0]);
    }
}
