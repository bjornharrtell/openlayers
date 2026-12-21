//! Geometry types and algorithms on top of `geo-types`.

pub mod circle;
pub mod extent;
pub mod feature;
pub mod flat;
pub mod measure;
pub mod query;
pub mod simplify;

pub use circle::Circle;
pub use query::{SegmentHit, VertexCandidate};

pub use feature::Feature;
pub use geo_types;
use geo_types::{Coord, Geometry as G, LineString, Polygon};

/// Coordinate layout (as in ol/geom/Geometry).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Layout {
    #[default]
    XY,
    XYZ,
    XYM,
    XYZM,
}

impl Layout {
    pub fn stride(self) -> usize {
        match self {
            Layout::XY => 2,
            Layout::XYZ | Layout::XYM => 3,
            Layout::XYZM => 4,
        }
    }
    pub fn extra_stride(self) -> usize {
        self.stride() - 2
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "XY" => Some(Layout::XY),
            "XYZ" => Some(Layout::XYZ),
            "XYM" => Some(Layout::XYM),
            "XYZM" => Some(Layout::XYZM),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    pub geom: G<f64>,
    pub layout: Layout,
    /// Optional per-vertex extra values (Z, M, or Z,M interleaved) in the
    /// same vertex traversal order as `geom`. Empty for `Layout::XY` or when
    /// extra values were not supplied.
    pub extra: Vec<f64>,
}

impl Geometry {
    pub fn new(geom: G<f64>) -> Self {
        Self {
            geom,
            layout: Layout::XY,
            extra: Vec::new(),
        }
    }
    pub fn with_layout(geom: G<f64>, layout: Layout) -> Self {
        Self {
            geom,
            layout,
            extra: Vec::new(),
        }
    }
    pub fn with_layout_and_extra(geom: G<f64>, layout: Layout, extra: Vec<f64>) -> Self {
        Self {
            geom,
            layout,
            extra,
        }
    }
    /// Extra values (`[z]`, `[m]`, or `[z, m]`) for vertex `index` in flat
    /// traversal order, or `&[]` if absent.
    pub fn extra_for_vertex(&self, index: usize) -> &[f64] {
        let es = self.layout.extra_stride();
        if es == 0 {
            return &[];
        }
        let start = index.saturating_mul(es);
        let end = start.saturating_add(es);
        self.extra.get(start..end).unwrap_or(&[])
    }
    /// Interleaved flat coordinates (`[x, y, ...extra]`) in traversal order.
    pub fn flat_coordinates(&self) -> Vec<f64> {
        let es = self.layout.extra_stride();
        let mut out = Vec::new();
        let mut idx = 0usize;
        let _ = transform_dyn(&self.geom, &mut |c| {
            out.push(c.x);
            out.push(c.y);
            if es > 0 {
                let start = idx * es;
                if let Some(slice) = self.extra.get(start..start + es) {
                    out.extend_from_slice(slice);
                } else {
                    out.resize(out.len() + es, 0.0);
                }
            }
            idx += 1;
            c
        });
        out
    }
    /// Count of vertices in flat traversal order.
    pub fn vertex_count(&self) -> usize {
        let mut n = 0usize;
        let _ = transform_dyn(&self.geom, &mut |c| {
            n += 1;
            c
        });
        n
    }
    pub fn extent(&self) -> [f64; 4] {
        extent::geometry_extent(&self.geom)
    }
    pub fn intersects_extent(&self, e: &[f64; 4]) -> bool {
        extent::intersects_extent(&self.geom, e)
    }
    pub fn closest_point(&self, p: [f64; 2]) -> Option<[f64; 2]> {
        extent::closest_point(&self.geom, p)
    }
    pub fn transform<F: FnMut(Coord<f64>) -> Coord<f64>>(&self, f: F) -> Geometry {
        Geometry {
            geom: transform(&self.geom, f),
            layout: self.layout,
            extra: self.extra.clone(),
        }
    }
    pub fn distance_to_point(&self, p: [f64; 2]) -> Option<f64> {
        query::distance_to_point(&self.geom, p)
    }
    pub fn contains_xy(&self, x: f64, y: f64) -> bool {
        query::contains_xy(&self.geom, x, y)
    }
    pub fn intersects_coordinate_with_tolerance(&self, c: [f64; 2], tolerance: f64) -> bool {
        query::intersects_coordinate_with_tolerance(&self.geom, c, tolerance)
    }
    pub fn closest_segment_point(&self, p: [f64; 2]) -> Option<SegmentHit> {
        query::closest_segment_point(&self.geom, p)
    }
    pub fn vertex_candidates(&self) -> Vec<VertexCandidate> {
        query::vertex_candidates(&self.geom)
    }
    pub fn length(&self) -> f64 {
        query::length(&self.geom)
    }
    pub fn area(&self) -> f64 {
        query::area(&self.geom)
    }
    pub fn translate(&self, dx: f64, dy: f64) -> Geometry {
        self.transform(|c| Coord {
            x: c.x + dx,
            y: c.y + dy,
        })
    }
    /// Rotate counter-clockwise by `angle` radians about `anchor`.
    pub fn rotate(&self, angle: f64, anchor: [f64; 2]) -> Geometry {
        let (s, co) = angle.sin_cos();
        self.transform(|c| {
            let dx = c.x - anchor[0];
            let dy = c.y - anchor[1];
            Coord {
                x: anchor[0] + dx * co - dy * s,
                y: anchor[1] + dx * s + dy * co,
            }
        })
    }
    pub fn scale(&self, sx: f64, sy: f64, anchor: [f64; 2]) -> Geometry {
        self.transform(|c| Coord {
            x: anchor[0] + (c.x - anchor[0]) * sx,
            y: anchor[1] + (c.y - anchor[1]) * sy,
        })
    }
    pub fn simplify(&self, tolerance: f64) -> Geometry {
        Geometry {
            geom: simplify::simplify_geometry(&self.geom, tolerance),
            layout: Layout::XY,
            extra: Vec::new(),
        }
    }
}

impl From<G<f64>> for Geometry {
    fn from(g: G<f64>) -> Self {
        Geometry::new(g)
    }
}

fn map_ls<F: FnMut(Coord<f64>) -> Coord<f64>>(l: &LineString<f64>, f: &mut F) -> LineString<f64> {
    LineString(l.0.iter().map(|c| f(*c)).collect())
}

fn map_poly<F: FnMut(Coord<f64>) -> Coord<f64>>(p: &Polygon<f64>, f: &mut F) -> Polygon<f64> {
    Polygon::new(
        map_ls(p.exterior(), f),
        p.interiors().iter().map(|r| map_ls(r, f)).collect(),
    )
}

/// Apply a coordinate function to every vertex.
pub fn transform<F: FnMut(Coord<f64>) -> Coord<f64>>(g: &G<f64>, mut f: F) -> G<f64> {
    transform_dyn(g, &mut f)
}

fn transform_dyn<F: FnMut(Coord<f64>) -> Coord<f64>>(g: &G<f64>, f: &mut F) -> G<f64> {
    use geo_types::*;
    match g {
        G::Point(p) => G::Point(Point(f(p.0))),
        G::Line(l) => G::Line(Line::new(f(l.start), f(l.end))),
        G::LineString(l) => G::LineString(map_ls(l, f)),
        G::Polygon(p) => G::Polygon(map_poly(p, f)),
        G::MultiPoint(m) => G::MultiPoint(MultiPoint(m.0.iter().map(|p| Point(f(p.0))).collect())),
        G::MultiLineString(m) => {
            G::MultiLineString(MultiLineString(m.0.iter().map(|l| map_ls(l, f)).collect()))
        }
        G::MultiPolygon(m) => {
            G::MultiPolygon(MultiPolygon(m.0.iter().map(|p| map_poly(p, f)).collect()))
        }
        G::GeometryCollection(c) => G::GeometryCollection(GeometryCollection(
            c.0.iter().map(|g| transform_dyn(g, f)).collect(),
        )),
        G::Rect(r) => {
            let a = f(r.min());
            let b = f(r.max());
            G::Rect(Rect::new(a, b))
        }
        G::Triangle(t) => G::Triangle(Triangle::new(f(t.v1()), f(t.v2()), f(t.v3()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo_types::Point;
    #[test]
    fn transform_and_layout() {
        let g = Geometry::with_layout(G::Point(Point::new(1.0, 2.0)), Layout::XYZ);
        let t = g.transform(|c| Coord {
            x: c.x * 2.0,
            y: c.y + 1.0,
        });
        assert_eq!(t.geom, G::Point(Point::new(2.0, 3.0)));
        assert_eq!(t.layout.stride(), 3);
        assert_eq!(t.extent(), [2.0, 3.0, 2.0, 3.0]);
    }
    #[test]
    fn feature_props() {
        let mut f = Feature::with_geometry(Geometry::new(G::Point(Point::new(0.0, 0.0))));
        f.set("a", serde_json::json!(1));
        assert_eq!(f.get("a"), Some(&serde_json::json!(1)));
    }
    #[test]
    fn preserves_zm_extra_on_transform() {
        let g = Geometry::with_layout_and_extra(
            G::Point(Point::new(1.0, 2.0)),
            Layout::XYZM,
            vec![3.0, 4.0],
        );
        assert_eq!(g.flat_coordinates(), vec![1.0, 2.0, 3.0, 4.0]);
        assert_eq!(g.extra_for_vertex(0), &[3.0, 4.0]);
        let t = g.translate(10.0, 20.0);
        assert_eq!(t.layout, Layout::XYZM);
        assert_eq!(t.flat_coordinates(), vec![11.0, 22.0, 3.0, 4.0]);
        let s = g.simplify(0.0);
        assert_eq!(s.layout, Layout::XY);
        assert!(s.extra.is_empty());
    }
}
