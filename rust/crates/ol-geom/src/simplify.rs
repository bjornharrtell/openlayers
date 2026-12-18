//! Douglas-Peucker simplification (ol/geom/flat/simplify semantics:
//! the tolerance is a distance; endpoints are always kept).
use geo_types::{Coord, Geometry as G, LineString, Polygon};

fn seg_d2(p: Coord<f64>, a: Coord<f64>, b: Coord<f64>) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    let (mut x, mut y) = (a.x, a.y);
    if l2 > 0.0 {
        let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0);
        x += dx * t;
        y += dy * t;
    }
    (p.x - x).powi(2) + (p.y - y).powi(2)
}

/// Simplify a vertex list with squared tolerance.
pub fn douglas_peucker(pts: &[Coord<f64>], squared_tolerance: f64) -> Vec<Coord<f64>> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((s, e)) = stack.pop() {
        let mut max = 0.0;
        let mut idx = 0;
        for i in s + 1..e {
            let d = seg_d2(pts[i], pts[s], pts[e]);
            if d > max {
                max = d;
                idx = i;
            }
        }
        if max > squared_tolerance {
            keep[idx] = true;
            stack.push((s, idx));
            stack.push((idx, e));
        }
    }
    pts.iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(p, _)| *p)
        .collect()
}

pub fn simplify_line(l: &LineString<f64>, tolerance: f64) -> LineString<f64> {
    LineString(douglas_peucker(&l.0, tolerance * tolerance))
}

/// Rings keep at least 4 vertices when the input has them.
pub fn simplify_ring(l: &LineString<f64>, tolerance: f64) -> LineString<f64> {
    let s = simplify_line(l, tolerance);
    if s.0.len() < 4 && l.0.len() >= 4 {
        l.clone()
    } else {
        s
    }
}

fn poly(p: &Polygon<f64>, t: f64) -> Polygon<f64> {
    Polygon::new(
        simplify_ring(p.exterior(), t),
        p.interiors().iter().map(|r| simplify_ring(r, t)).collect(),
    )
}

pub fn simplify_geometry(g: &G<f64>, t: f64) -> G<f64> {
    use geo_types::*;
    match g {
        G::LineString(l) => G::LineString(simplify_line(l, t)),
        G::MultiLineString(m) => G::MultiLineString(MultiLineString(
            m.0.iter().map(|l| simplify_line(l, t)).collect(),
        )),
        G::Polygon(p) => G::Polygon(poly(p, t)),
        G::MultiPolygon(m) => {
            G::MultiPolygon(MultiPolygon(m.0.iter().map(|p| poly(p, t)).collect()))
        }
        G::GeometryCollection(c) => G::GeometryCollection(GeometryCollection(
            c.0.iter().map(|g| simplify_geometry(g, t)).collect(),
        )),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn removes_collinear_and_small() {
        let l = LineString::from(vec![(0.0, 0.0), (5.0, 0.1), (10.0, 0.0), (10.0, 10.0)]);
        let s = simplify_line(&l, 1.0);
        assert_eq!(
            s,
            LineString::from(vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)])
        );
        assert_eq!(simplify_line(&l, 0.01).0.len(), 4);
    }
}
