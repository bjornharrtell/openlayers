//! Planar geometry queries for hit detection, snapping and editing.
//!
//! Vertex paths are nesting indices ending in the vertex index:
//! Point `[0]`, LineString/Line `[v]`, Polygon/Rect/Triangle `[ring, v]`,
//! MultiPoint `[part]`, MultiLineString `[part, v]`,
//! MultiPolygon `[part, ring, v]`; GeometryCollection prefixes the member
//! index. For segment hits `path` is the path of the line or ring
//! (the vertex path without its last index) and `segment` is the index of
//! the segment's start vertex.

use geo_types::{Coord, Geometry as G};

#[derive(Clone, Debug, PartialEq)]
pub struct VertexCandidate {
    pub path: Vec<usize>,
    pub coord: [f64; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct SegmentHit {
    pub path: Vec<usize>,
    pub segment: usize,
    pub point: [f64; 2],
    pub distance: f64,
}

struct Chain {
    path: Vec<usize>,
    coords: Vec<Coord<f64>>,
    ring: bool,
    /// Polygon id; rings with the same id form one polygon (first = exterior).
    poly: Option<usize>,
}

#[derive(Default)]
struct Parts {
    points: Vec<(Vec<usize>, Coord<f64>)>,
    chains: Vec<Chain>,
    polys: usize,
}

impl Parts {
    fn polygon(&mut self, path: &[usize], p: &geo_types::Polygon<f64>) {
        let id = self.polys;
        self.polys += 1;
        let rings = std::iter::once(p.exterior()).chain(p.interiors().iter());
        for (i, r) in rings.enumerate() {
            let mut path = path.to_vec();
            path.push(i);
            self.chains.push(Chain {
                path,
                coords: r.0.clone(),
                ring: true,
                poly: Some(id),
            });
        }
    }
    fn line(&mut self, path: Vec<usize>, l: &geo_types::LineString<f64>) {
        self.chains.push(Chain {
            path,
            coords: l.0.clone(),
            ring: false,
            poly: None,
        });
    }
    fn add(&mut self, path: &[usize], g: &G<f64>) {
        let sub = |i: usize| {
            let mut p = path.to_vec();
            p.push(i);
            p
        };
        match g {
            G::Point(p) => self.points.push((sub(0), p.0)),
            G::Line(l) => self.chains.push(Chain {
                path: path.to_vec(),
                coords: vec![l.start, l.end],
                ring: false,
                poly: None,
            }),
            G::LineString(l) => self.line(path.to_vec(), l),
            G::Polygon(p) => self.polygon(path, p),
            G::MultiPoint(m) => {
                for (i, p) in m.0.iter().enumerate() {
                    self.points.push((sub(i), p.0));
                }
            }
            G::MultiLineString(m) => {
                for (i, l) in m.0.iter().enumerate() {
                    self.line(sub(i), l);
                }
            }
            G::MultiPolygon(m) => {
                for (i, p) in m.0.iter().enumerate() {
                    self.polygon(&sub(i), p);
                }
            }
            G::GeometryCollection(c) => {
                for (i, g) in c.0.iter().enumerate() {
                    self.add(&sub(i), g);
                }
            }
            G::Rect(r) => self.polygon(path, &r.to_polygon()),
            G::Triangle(t) => self.polygon(path, &t.to_polygon()),
        }
    }
}

fn parts(g: &G<f64>) -> Parts {
    let mut p = Parts::default();
    p.add(&[], g);
    p
}

/// Closest point on segment a-b to (x, y) and the squared distance.
fn closest_on_segment(a: Coord<f64>, b: Coord<f64>, x: f64, y: f64) -> ([f64; 2], f64) {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((x - a.x) * dx + (y - a.y) * dy) / len2).clamp(0.0, 1.0)
    };
    let p = [a.x + t * dx, a.y + t * dy];
    let d2 = (x - p[0]).powi(2) + (y - p[1]).powi(2);
    (p, d2)
}

/// Crossing-number test; boundary results are unspecified.
fn ring_contains(ring: &[Coord<f64>], x: f64, y: f64) -> bool {
    let mut inside = false;
    let n = ring.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (ring[i], ring[j]);
        if (a.y > y) != (b.y > y) && x < (b.x - a.x) * (y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn parts_contains(p: &Parts, x: f64, y: f64) -> bool {
    (0..p.polys).any(|id| {
        let mut rings = p.chains.iter().filter(|c| c.poly == Some(id));
        match rings.next() {
            Some(ext) if ring_contains(&ext.coords, x, y) => {
                !rings.any(|h| ring_contains(&h.coords, x, y))
            }
            _ => false,
        }
    })
}

/// Point-in-polygon for Polygon, MultiPolygon, Rect, Triangle and
/// collections of them (holes respected). Other types return false.
pub fn contains_xy(g: &G<f64>, x: f64, y: f64) -> bool {
    parts_contains(&parts(g), x, y)
}

/// Euclidean distance to the geometry; 0 inside a polygon. `None` if empty.
pub fn distance_to_point(g: &G<f64>, p: [f64; 2]) -> Option<f64> {
    let parts = parts(g);
    let mut best: Option<f64> = None;
    let mut upd = |d2: f64| best = Some(best.map_or(d2, |b| b.min(d2)));
    for (_, c) in &parts.points {
        upd((c.x - p[0]).powi(2) + (c.y - p[1]).powi(2));
    }
    for ch in &parts.chains {
        match ch.coords.len() {
            0 => {}
            1 => upd((ch.coords[0].x - p[0]).powi(2) + (ch.coords[0].y - p[1]).powi(2)),
            _ => {
                for w in ch.coords.windows(2) {
                    upd(closest_on_segment(w[0], w[1], p[0], p[1]).1);
                }
            }
        }
    }
    if parts_contains(&parts, p[0], p[1]) {
        return Some(0.0);
    }
    best.map(f64::sqrt)
}

/// Hit test in map units: points and lines within `tolerance`; polygons
/// when inside or the boundary is within `tolerance`.
pub fn intersects_coordinate_with_tolerance(g: &G<f64>, c: [f64; 2], tolerance: f64) -> bool {
    distance_to_point(g, c).is_some_and(|d| d <= tolerance)
}

/// Closest point on any segment (lines and rings) with its indices.
pub fn closest_segment_point(g: &G<f64>, p: [f64; 2]) -> Option<SegmentHit> {
    let parts = parts(g);
    let mut best: Option<(f64, SegmentHit)> = None;
    for ch in &parts.chains {
        for (i, w) in ch.coords.windows(2).enumerate() {
            let (pt, d2) = closest_on_segment(w[0], w[1], p[0], p[1]);
            if best.as_ref().is_none_or(|b| d2 < b.0) {
                best = Some((
                    d2,
                    SegmentHit {
                        path: ch.path.clone(),
                        segment: i,
                        point: pt,
                        distance: d2.sqrt(),
                    },
                ));
            }
        }
    }
    best.map(|b| b.1)
}

/// All vertices with their paths. Closed rings omit the duplicate
/// closing vertex.
pub fn vertex_candidates(g: &G<f64>) -> Vec<VertexCandidate> {
    let parts = parts(g);
    let mut out: Vec<VertexCandidate> = parts
        .points
        .iter()
        .map(|(path, c)| VertexCandidate {
            path: path.clone(),
            coord: [c.x, c.y],
        })
        .collect();
    for ch in &parts.chains {
        let mut n = ch.coords.len();
        if ch.ring && n > 1 && ch.coords[0] == ch.coords[n - 1] {
            n -= 1;
        }
        for (i, c) in ch.coords[..n].iter().enumerate() {
            let mut path = ch.path.clone();
            path.push(i);
            out.push(VertexCandidate {
                path,
                coord: [c.x, c.y],
            });
        }
    }
    out
}

fn chain_length(c: &[Coord<f64>]) -> f64 {
    c.windows(2)
        .map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y))
        .sum()
}

/// Planar length of lines; polygon rings count as perimeter.
pub fn length(g: &G<f64>) -> f64 {
    parts(g)
        .chains
        .iter()
        .map(|c| chain_length(&c.coords))
        .sum()
}

fn ring_area(c: &[Coord<f64>]) -> f64 {
    if c.len() < 3 {
        return 0.0;
    }
    let mut s = 0.0;
    let mut j = c.len() - 1;
    for i in 0..c.len() {
        s += (c[j].x + c[i].x) * (c[j].y - c[i].y);
        j = i;
    }
    (s / 2.0).abs()
}

/// Planar area: exterior minus holes, summed over polygons.
pub fn area(g: &G<f64>) -> f64 {
    let parts = parts(g);
    let mut total = 0.0;
    let mut seen = std::collections::HashSet::new();
    for ch in &parts.chains {
        if let Some(id) = ch.poly {
            let a = ring_area(&ch.coords);
            total += if seen.insert(id) { a } else { -a };
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::circle::polygon_from_extent;
    use crate::Geometry;
    use geo_types::{line_string, polygon, MultiPolygon, Point};

    fn holed() -> G<f64> {
        G::Polygon(polygon!(
            exterior: [(x: 0.0, y: 0.0), (x: 10.0, y: 0.0), (x: 10.0, y: 10.0), (x: 0.0, y: 10.0)],
            interiors: [[(x: 4.0, y: 4.0), (x: 6.0, y: 4.0), (x: 6.0, y: 6.0), (x: 4.0, y: 6.0)]],
        ))
    }

    #[test]
    fn point_distance() {
        let g = G::Point(Point::new(3.0, 4.0));
        assert_eq!(distance_to_point(&g, [0.0, 0.0]), Some(5.0));
        assert!(intersects_coordinate_with_tolerance(&g, [0.0, 0.0], 5.0));
        assert!(!intersects_coordinate_with_tolerance(&g, [0.0, 0.0], 4.9));
        assert!(intersects_coordinate_with_tolerance(&g, [3.0, 4.0], 0.0));
    }

    #[test]
    fn line_distance_and_zero_length() {
        let g = G::LineString(line_string![(x: 0.0, y: 0.0), (x: 10.0, y: 0.0)]);
        assert_eq!(distance_to_point(&g, [5.0, 3.0]), Some(3.0));
        assert_eq!(distance_to_point(&g, [-3.0, 4.0]), Some(5.0));
        let z = G::LineString(line_string![(x: 1.0, y: 1.0), (x: 1.0, y: 1.0)]);
        assert_eq!(distance_to_point(&z, [4.0, 5.0]), Some(5.0));
        let one = G::LineString(line_string![(x: 1.0, y: 1.0)]);
        assert_eq!(distance_to_point(&one, [4.0, 5.0]), Some(5.0));
        let empty = G::LineString(line_string![]);
        assert_eq!(distance_to_point(&empty, [0.0, 0.0]), None);
        assert!(!intersects_coordinate_with_tolerance(
            &empty,
            [0.0, 0.0],
            1.0
        ));
    }

    #[test]
    fn polygon_with_hole() {
        let g = holed();
        assert!(contains_xy(&g, 1.0, 1.0));
        assert!(!contains_xy(&g, 5.0, 5.0));
        assert!(!contains_xy(&g, 11.0, 5.0));
        assert_eq!(distance_to_point(&g, [1.0, 1.0]), Some(0.0));
        // in the hole: distance to the hole boundary
        assert_eq!(distance_to_point(&g, [5.0, 5.0]), Some(1.0));
        assert_eq!(distance_to_point(&g, [13.0, 5.0]), Some(3.0));
        assert!(intersects_coordinate_with_tolerance(&g, [1.0, 1.0], 0.0));
        assert!(intersects_coordinate_with_tolerance(&g, [10.0, 5.0], 0.0));
        assert!(!intersects_coordinate_with_tolerance(&g, [5.0, 5.0], 0.5));
        assert!(intersects_coordinate_with_tolerance(&g, [5.0, 5.0], 1.0));
    }

    #[test]
    fn multipolygon_and_degenerate() {
        let a = polygon_from_extent(&[0.0, 0.0, 1.0, 1.0]);
        let b = polygon_from_extent(&[5.0, 5.0, 6.0, 6.0]);
        let g = G::MultiPolygon(MultiPolygon(vec![a, b]));
        assert!(contains_xy(&g, 5.5, 5.5));
        assert!(!contains_xy(&g, 3.0, 3.0));
        assert_eq!(area(&g), 2.0);
        let degenerate = G::Polygon(polygon!(
            exterior: [(x: 0.0, y: 0.0), (x: 1.0, y: 1.0)],
            interiors: [],
        ));
        assert!(!contains_xy(&degenerate, 0.5, 0.5));
        assert_eq!(area(&degenerate), 0.0);
    }

    #[test]
    fn closest_segment() {
        let g = holed();
        let h = closest_segment_point(&g, [5.0, 3.0]).unwrap();
        assert_eq!(h.path, vec![1]);
        assert_eq!(h.segment, 0);
        assert_eq!(h.point, [5.0, 4.0]);
        assert_eq!(h.distance, 1.0);
        let l = G::LineString(line_string![(x: 0.0, y: 0.0), (x: 1.0, y: 0.0), (x: 1.0, y: 5.0)]);
        let h = closest_segment_point(&l, [3.0, 3.0]).unwrap();
        assert_eq!((h.segment, h.point), (1, [1.0, 3.0]));
        assert!(closest_segment_point(&G::Point(Point::new(0.0, 0.0)), [0.0, 0.0]).is_none());
    }

    #[test]
    fn vertices() {
        let v = vertex_candidates(&holed());
        assert_eq!(v.len(), 8);
        assert_eq!(v[0].path, vec![0, 0]);
        assert_eq!(v[7].path, vec![1, 3]);
        assert_eq!(v[7].coord, [4.0, 6.0]);
        let mp = G::MultiPolygon(MultiPolygon(vec![polygon_from_extent(&[
            0.0, 0.0, 1.0, 1.0,
        ])]));
        assert_eq!(vertex_candidates(&mp)[2].path, vec![0, 0, 2]);
        let p = vertex_candidates(&G::Point(Point::new(1.0, 2.0)));
        assert_eq!(p[0].path, vec![0]);
    }

    #[test]
    fn length_area() {
        let l = G::LineString(line_string![(x: 0.0, y: 0.0), (x: 3.0, y: 4.0), (x: 3.0, y: 5.0)]);
        assert_eq!(length(&l), 6.0);
        assert_eq!(area(&holed()), 96.0);
        assert_eq!(length(&G::Point(Point::new(0.0, 0.0))), 0.0);
    }

    #[test]
    fn affine() {
        let g = Geometry::new(G::LineString(
            line_string![(x: 1.0, y: 0.0), (x: 2.0, y: 0.0)],
        ));
        let t = g.translate(1.0, 2.0);
        assert_eq!(
            t.geom,
            G::LineString(line_string![(x: 2.0, y: 2.0), (x: 3.0, y: 2.0)])
        );
        let r = g.rotate(std::f64::consts::FRAC_PI_2, [0.0, 0.0]);
        if let G::LineString(l) = &r.geom {
            assert!((l.0[0].x).abs() < 1e-12 && (l.0[0].y - 1.0).abs() < 1e-12);
        } else {
            panic!();
        }
        let s = g.scale(2.0, 3.0, [1.0, 0.0]);
        assert_eq!(
            s.geom,
            G::LineString(line_string![(x: 1.0, y: 0.0), (x: 3.0, y: 0.0)])
        );
        assert_eq!(g.length(), 1.0);
        assert!(g.intersects_coordinate_with_tolerance([1.5, 0.1], 0.1));
    }
}
