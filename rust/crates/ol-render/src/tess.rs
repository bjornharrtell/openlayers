//! CPU tessellation for the vector spike. Pure functions, native-testable.

pub type P = [f64; 2];

fn area2(r: &[P]) -> f64 {
    let mut a = 0.0;
    for i in 0..r.len() {
        let (p, q) = (r[i], r[(i + 1) % r.len()]);
        a += p[0] * q[1] - q[0] * p[1];
    }
    a
}

fn cross(a: P, b: P, c: P) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn in_tri(p: P, a: P, b: P, c: P) -> bool {
    cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0
}

/// Ear-clipping triangulation of a simple ring (holes are not supported in
/// Phase 0). Accepts open or closed rings. Returns triangles as flat points.
pub fn triangulate(ring: &[P]) -> Vec<P> {
    let mut pts: Vec<P> = ring.to_vec();
    if pts.len() > 1 && pts.first() == pts.last() {
        pts.pop();
    }
    if pts.len() < 3 {
        return vec![];
    }
    if area2(&pts) < 0.0 {
        pts.reverse(); // make counter-clockwise
    }
    let mut out = Vec::new();
    let mut guard = pts.len() * pts.len();
    while pts.len() > 3 && guard > 0 {
        guard -= 1;
        let n = pts.len();
        let mut clipped = false;
        for i in 0..n {
            let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
            if cross(a, b, c) <= 0.0 {
                continue;
            }
            let blocked = pts
                .iter()
                .any(|&p| p != a && p != b && p != c && in_tri(p, a, b, c));
            if !blocked {
                out.extend([a, b, c]);
                pts.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break; // degenerate input; give up on the remainder
        }
    }
    if pts.len() == 3 {
        out.extend([pts[0], pts[1], pts[2]]);
    }
    out
}

/// Expand a polyline into butt-capped quads (two triangles per segment) with
/// the given full `width` in map units. No joins in Phase 0.
pub fn stroke_quads(line: &[P], width: f64) -> Vec<P> {
    let h = width / 2.0;
    let mut out = Vec::new();
    for w in line.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt();
        if len == 0.0 {
            continue;
        }
        let (nx, ny) = (-dy / len * h, dx / len * h);
        let (a1, a2) = ([a[0] + nx, a[1] + ny], [a[0] - nx, a[1] - ny]);
        let (b1, b2) = ([b[0] + nx, b[1] + ny], [b[0] - nx, b[1] - ny]);
        out.extend([a1, a2, b1, b1, a2, b2]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri_area(t: &[P]) -> f64 {
        t.chunks(3).map(|c| cross(c[0], c[1], c[2]).abs() / 2.0).sum()
    }

    #[test]
    fn square_area() {
        let sq = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0], [0.0, 0.0]];
        let t = triangulate(&sq);
        assert_eq!(t.len(), 6);
        assert!((tri_area(&t) - 16.0).abs() < 1e-9);
    }

    #[test]
    fn concave_l_shape_clockwise() {
        let l = [[0.0, 0.0], [0.0, 2.0], [1.0, 2.0], [1.0, 1.0], [2.0, 1.0], [2.0, 0.0]];
        assert!((tri_area(&triangulate(&l)) - 3.0).abs() < 1e-9);
    }

    #[test]
    fn stroke() {
        let q = stroke_quads(&[[0.0, 0.0], [10.0, 0.0]], 2.0);
        assert_eq!(q.len(), 6);
        assert!((tri_area(&q) - 20.0).abs() < 1e-9);
    }
}
