//! Vertex edits addressed by the paths of `ol_geom::query`
//! (Point `[0]`, LineString `[v]`, Polygon `[ring, v]`, MultiPoint `[part]`,
//! MultiLineString `[part, v]`, MultiPolygon `[part, ring, v]`).
//!
//! Rings are edited in open form (without the closing vertex); the closing
//! vertex is restored automatically.

use ol_geom::geo_types::{Coord, Geometry as G, LineString, Polygon};

type Op<'a, R> = &'a mut dyn FnMut(&mut Vec<Coord<f64>>, bool) -> R;

fn edit_polygon<R>(p: &mut Polygon<f64>, ring: usize, op: Op<R>) -> Option<R> {
    let taken = std::mem::replace(p, Polygon::new(LineString(vec![]), vec![]));
    let (mut ext, mut ints) = taken.into_inner();
    let r = if ring == 0 {
        Some(edit_open(&mut ext, op))
    } else {
        ints.get_mut(ring - 1).map(|l| edit_open(l, op))
    };
    *p = Polygon::new(ext, ints);
    r
}

fn edit_open<R>(l: &mut LineString<f64>, op: Op<R>) -> R {
    if l.0.len() > 1 && l.0.first() == l.0.last() {
        l.0.pop();
    }
    op(&mut l.0, true)
}

/// Run `op` on the coordinates of the line or ring at `chain`; the flag is
/// true for rings (open form).
fn edit_chain<R>(g: &mut G<f64>, chain: &[usize], op: Op<R>) -> Option<R> {
    match g {
        G::LineString(l) if chain.is_empty() => Some(op(&mut l.0, false)),
        G::MultiLineString(m) if chain.len() == 1 => {
            m.0.get_mut(chain[0]).map(|l| op(&mut l.0, false))
        }
        G::Polygon(p) if chain.len() == 1 => edit_polygon(p, chain[0], op),
        G::MultiPolygon(m) if chain.len() == 2 => {
            m.0.get_mut(chain[0])
                .and_then(|p| edit_polygon(p, chain[1], op))
        }
        _ => None,
    }
}

fn c(p: [f64; 2]) -> Coord<f64> {
    Coord { x: p[0], y: p[1] }
}

/// Move the vertex at `path`. Returns false for an invalid path.
pub fn set_vertex(g: &mut G<f64>, path: &[usize], to: [f64; 2]) -> bool {
    match (&mut *g, path) {
        (G::Point(p), [0]) => {
            p.0 = c(to);
            return true;
        }
        (G::MultiPoint(m), [i]) => {
            return m.0.get_mut(*i).map(|p| p.0 = c(to)).is_some();
        }
        _ => {}
    }
    let Some((v, chain)) = path.split_last() else {
        return false;
    };
    edit_chain(g, chain, &mut |cs, _| match cs.get_mut(*v) {
        Some(x) => {
            *x = c(to);
            true
        }
        None => false,
    })
    .unwrap_or(false)
}

/// Insert a vertex into the segment starting at `segment` of the line or
/// ring at `chain` (the `SegmentHit` path).
pub fn insert_vertex(g: &mut G<f64>, chain: &[usize], segment: usize, at: [f64; 2]) -> bool {
    edit_chain(g, chain, &mut |cs, _| {
        if segment < cs.len() {
            cs.insert(segment + 1, c(at));
            true
        } else {
            false
        }
    })
    .unwrap_or(false)
}

/// Remove the vertex at `path`, keeping minimums (lines 2, rings 3
/// distinct vertices, multi-points 1 point). Returns whether it was removed.
pub fn remove_vertex(g: &mut G<f64>, path: &[usize]) -> bool {
    if let (G::MultiPoint(m), [i]) = (&mut *g, path) {
        if m.0.len() > 1 && *i < m.0.len() {
            m.0.remove(*i);
            return true;
        }
        return false;
    }
    let Some((v, chain)) = path.split_last() else {
        return false;
    };
    edit_chain(g, chain, &mut |cs, ring| {
        let min = if ring { 3 } else { 2 };
        if cs.len() > min && *v < cs.len() {
            cs.remove(*v);
            true
        } else {
            false
        }
    })
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ol_geom::geo_types::{line_string, polygon, MultiPoint, MultiPolygon, Point};

    fn holed() -> G<f64> {
        G::Polygon(polygon!(
            exterior: [(x: 0.0, y: 0.0), (x: 10.0, y: 0.0), (x: 10.0, y: 10.0), (x: 0.0, y: 10.0)],
            interiors: [[(x: 4.0, y: 4.0), (x: 6.0, y: 4.0), (x: 6.0, y: 6.0), (x: 4.0, y: 6.0)]],
        ))
    }

    #[test]
    fn set_closing_vertex_of_ring() {
        let mut g = holed();
        assert!(set_vertex(&mut g, &[0, 0], [-1.0, -1.0]));
        let G::Polygon(p) = &g else { panic!() };
        assert_eq!(p.exterior().0[0], c([-1.0, -1.0]));
        assert_eq!(p.exterior().0[4], c([-1.0, -1.0]));
        assert!(!set_vertex(&mut g, &[0, 9], [0.0, 0.0]));
    }

    #[test]
    fn insert_in_closing_segment_and_hole() {
        let mut g = holed();
        assert!(insert_vertex(&mut g, &[0], 3, [0.0, 5.0]));
        assert!(insert_vertex(&mut g, &[1], 0, [5.0, 4.0]));
        let G::Polygon(p) = &g else { panic!() };
        assert_eq!(p.exterior().0.len(), 6);
        assert_eq!(p.exterior().0[4], c([0.0, 5.0]));
        assert_eq!(p.interiors()[0].0.len(), 6);
        assert_eq!(p.interiors()[0].0[1], c([5.0, 4.0]));
    }

    #[test]
    fn remove_respects_minimums() {
        let mut tri = G::Polygon(polygon![(x: 0.0, y: 0.0), (x: 1.0, y: 0.0), (x: 0.0, y: 1.0)]);
        assert!(!remove_vertex(&mut tri, &[0, 0]));
        let mut g = holed();
        assert!(remove_vertex(&mut g, &[0, 0]));
        let G::Polygon(p) = &g else { panic!() };
        assert_eq!(p.exterior().0.len(), 4);
        assert_eq!(p.exterior().0[0], c([10.0, 0.0]));
        assert_eq!(p.exterior().0[3], c([10.0, 0.0]));
        let mut l = G::LineString(line_string![(x: 0.0, y: 0.0), (x: 1.0, y: 1.0)]);
        assert!(!remove_vertex(&mut l, &[0]));
    }

    #[test]
    fn multi_geometries() {
        let mut mp = G::MultiPoint(MultiPoint(vec![Point::new(0.0, 0.0), Point::new(1.0, 1.0)]));
        assert!(set_vertex(&mut mp, &[1], [2.0, 2.0]));
        assert!(remove_vertex(&mut mp, &[0]));
        assert!(!remove_vertex(&mut mp, &[0]));
        let mut m = G::MultiPolygon(MultiPolygon(vec![
            ol_geom::circle::polygon_from_extent(&[0.0, 0.0, 1.0, 1.0]),
            ol_geom::circle::polygon_from_extent(&[5.0, 5.0, 6.0, 6.0]),
        ]));
        assert!(set_vertex(&mut m, &[1, 0, 2], [7.0, 7.0]));
        assert!(insert_vertex(&mut m, &[0, 0], 0, [0.0, 0.5]));
        let G::MultiPolygon(mm) = &m else { panic!() };
        assert_eq!(mm.0[1].exterior().0[2], c([7.0, 7.0]));
        assert_eq!(mm.0[0].exterior().0.len(), 6);
    }
}
