//! Extent computation, closest point and extent intersection.
//! Extents are `[minx, miny, maxx, maxy]`.
use geo_types::{Coord, Geometry as G};

pub const EMPTY: [f64; 4] = [
    f64::INFINITY,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
];

fn extend(e: &mut [f64; 4], c: Coord<f64>) {
    e[0] = e[0].min(c.x);
    e[1] = e[1].min(c.y);
    e[2] = e[2].max(c.x);
    e[3] = e[3].max(c.y);
}

/// All vertices of a geometry.
pub fn coords(g: &G<f64>, out: &mut Vec<Coord<f64>>) {
    match g {
        G::Point(p) => out.push(p.0),
        G::Line(l) => out.extend([l.start, l.end]),
        G::LineString(l) => out.extend(&l.0),
        G::Polygon(p) => {
            out.extend(&p.exterior().0);
            p.interiors().iter().for_each(|r| out.extend(&r.0));
        }
        G::MultiPoint(m) => out.extend(m.0.iter().map(|p| p.0)),
        G::MultiLineString(m) => m.0.iter().for_each(|l| out.extend(&l.0)),
        G::MultiPolygon(m) => m.0.iter().for_each(|p| coords(&G::Polygon(p.clone()), out)),
        G::GeometryCollection(c) => c.0.iter().for_each(|g| coords(g, out)),
        G::Rect(r) => out.extend([r.min(), r.max()]),
        G::Triangle(t) => out.extend([t.v1(), t.v2(), t.v3()]),
    }
}

/// Returns [`EMPTY`] for geometries without vertices.
pub fn geometry_extent(g: &G<f64>) -> [f64; 4] {
    let mut v = Vec::new();
    coords(g, &mut v);
    let mut e = EMPTY;
    v.into_iter().for_each(|c| extend(&mut e, c));
    e
}

pub fn is_empty(e: &[f64; 4]) -> bool {
    e[2] < e[0] || e[3] < e[1]
}

pub fn extents_intersect(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

fn seg_intersects_extent(a: Coord<f64>, b: Coord<f64>, e: &[f64; 4]) -> bool {
    // Liang-Barsky clipping.
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    for (p, q) in [
        (-dx, a.x - e[0]),
        (dx, e[2] - a.x),
        (-dy, a.y - e[1]),
        (dy, e[3] - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return false;
                }
                t0 = t0.max(r);
            } else {
                if r < t0 {
                    return false;
                }
                t1 = t1.min(r);
            }
        }
    }
    true
}

fn in_ext(c: Coord<f64>, e: &[f64; 4]) -> bool {
    c.x >= e[0] && c.x <= e[2] && c.y >= e[1] && c.y <= e[3]
}

fn ring_contains(ring: &[Coord<f64>], x: f64, y: f64) -> bool {
    let mut inside = false;
    let n = ring.len();
    if n == 0 {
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

fn poly_intersects(p: &geo_types::Polygon<f64>, e: &[f64; 4]) -> bool {
    let ring = &p.exterior().0;
    if ring
        .windows(2)
        .any(|w| seg_intersects_extent(w[0], w[1], e))
    {
        return true;
    }
    let corner = Coord { x: e[0], y: e[1] };
    // Extent inside polygon (and not inside a hole)?
    if ring_contains(ring, corner.x, corner.y)
        && !p
            .interiors()
            .iter()
            .any(|h| ring_contains(&h.0, corner.x, corner.y))
    {
        return true;
    }
    false
}

/// True when the geometry intersects the extent (polygons are areas).
pub fn intersects_extent(g: &G<f64>, e: &[f64; 4]) -> bool {
    match g {
        G::Point(p) => in_ext(p.0, e),
        G::Line(l) => seg_intersects_extent(l.start, l.end, e),
        G::LineString(l) => {
            l.0.len() == 1 && in_ext(l.0[0], e)
                || l.0.windows(2).any(|w| seg_intersects_extent(w[0], w[1], e))
        }
        G::Polygon(p) => poly_intersects(p, e),
        G::MultiPoint(m) => m.0.iter().any(|p| in_ext(p.0, e)),
        G::MultiLineString(m) => {
            m.0.iter()
                .any(|l| intersects_extent(&G::LineString(l.clone()), e))
        }
        G::MultiPolygon(m) => m.0.iter().any(|p| poly_intersects(p, e)),
        G::GeometryCollection(c) => c.0.iter().any(|g| intersects_extent(g, e)),
        G::Rect(r) => extents_intersect(&[r.min().x, r.min().y, r.max().x, r.max().y], e),
        G::Triangle(t) => poly_intersects(&t.to_polygon(), e),
    }
}

fn closest_on_seg(a: Coord<f64>, b: Coord<f64>, p: [f64; 2]) -> [f64; 2] {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let d2 = dx * dx + dy * dy;
    let t = if d2 == 0.0 {
        0.0
    } else {
        (((p[0] - a.x) * dx + (p[1] - a.y) * dy) / d2).clamp(0.0, 1.0)
    };
    [a.x + t * dx, a.y + t * dy]
}

fn d2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

/// Closest point on the geometry boundary/vertices (polygon interior
/// points return the point itself, as in ol Polygon.closestPointXY).
pub fn closest_point(g: &G<f64>, p: [f64; 2]) -> Option<[f64; 2]> {
    let mut best: Option<[f64; 2]> = None;
    let mut consider = |c: [f64; 2]| {
        if best.map_or(true, |b| d2(c, p) < d2(b, p)) {
            best = Some(c);
        }
    };
    match g {
        G::Polygon(_)
        | G::MultiPolygon(_)
        | G::Triangle(_)
        | G::Rect(_)
        | G::GeometryCollection(_) => {
            if let G::GeometryCollection(c) = g {
                for g in &c.0 {
                    if let Some(c) = closest_point(g, p) {
                        consider(c);
                    }
                }
                return best;
            }
            let polys: Vec<geo_types::Polygon<f64>> = match g {
                G::Polygon(p) => vec![p.clone()],
                G::MultiPolygon(m) => m.0.clone(),
                G::Triangle(t) => vec![t.to_polygon()],
                G::Rect(r) => vec![r.to_polygon()],
                _ => unreachable!(),
            };
            for poly in &polys {
                if ring_contains(&poly.exterior().0, p[0], p[1])
                    && !poly
                        .interiors()
                        .iter()
                        .any(|h| ring_contains(&h.0, p[0], p[1]))
                {
                    return Some(p);
                }
                for r in std::iter::once(poly.exterior()).chain(poly.interiors()) {
                    r.0.windows(2)
                        .for_each(|w| consider(closest_on_seg(w[0], w[1], p)));
                }
            }
        }
        G::Point(pt) => consider([pt.x(), pt.y()]),
        G::MultiPoint(m) => m.0.iter().for_each(|pt| consider([pt.x(), pt.y()])),
        G::Line(l) => consider(closest_on_seg(l.start, l.end, p)),
        G::LineString(l) => lines(&l.0, p, &mut consider),
        G::MultiLineString(m) => m.0.iter().for_each(|l| lines(&l.0, p, &mut consider)),
    }
    best
}

fn lines(c: &[Coord<f64>], p: [f64; 2], f: &mut impl FnMut([f64; 2])) {
    if c.len() == 1 {
        f([c[0].x, c[0].y]);
    }
    c.windows(2).for_each(|w| f(closest_on_seg(w[0], w[1], p)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo_types::*;
    fn sq() -> G<f64> {
        G::Polygon(Polygon::new(
            LineString::from(vec![
                (0.0, 0.0),
                (10.0, 0.0),
                (10.0, 10.0),
                (0.0, 10.0),
                (0.0, 0.0),
            ]),
            vec![],
        ))
    }
    #[test]
    fn extent_of_line() {
        let g = G::LineString(LineString::from(vec![(1.0, 5.0), (-2.0, 3.0), (4.0, 0.0)]));
        assert_eq!(geometry_extent(&g), [-2.0, 0.0, 4.0, 5.0]);
        assert!(is_empty(&geometry_extent(&G::MultiPoint(MultiPoint(
            vec![]
        )))));
    }
    #[test]
    fn intersects() {
        assert!(intersects_extent(&sq(), &[4.0, 4.0, 5.0, 5.0]));
        assert!(intersects_extent(&sq(), &[9.0, 9.0, 20.0, 20.0]));
        assert!(!intersects_extent(&sq(), &[11.0, 0.0, 12.0, 1.0]));
        let l = G::LineString(LineString::from(vec![(0.0, 0.0), (10.0, 10.0)]));
        assert!(intersects_extent(&l, &[4.0, 4.0, 6.0, 6.0]));
        assert!(!intersects_extent(&l, &[6.0, 0.0, 8.0, 2.0]));
        assert!(intersects_extent(
            &G::Point(Point::new(1.0, 1.0)),
            &[0.0, 0.0, 1.0, 1.0]
        ));
    }
    #[test]
    fn closest() {
        let l = G::LineString(LineString::from(vec![(0.0, 0.0), (10.0, 0.0)]));
        assert_eq!(closest_point(&l, [5.0, 3.0]), Some([5.0, 0.0]));
        assert_eq!(closest_point(&l, [-5.0, 3.0]), Some([0.0, 0.0]));
        assert_eq!(closest_point(&sq(), [5.0, 5.0]), Some([5.0, 5.0]));
        assert_eq!(closest_point(&sq(), [15.0, 5.0]), Some([10.0, 5.0]));
    }
}
