//! Line offset in pixels: port of `ol/geom/flat/lineoffset.js`
//! (`offsetLineString`, `removeOffsetCycles`). Pure, native tested.
//! Positive offsets go to the right of the line direction in screen
//! coordinates (y down), as for canvas.

type P = [f64; 2];

/// `ol/coordinate.js#angleBetween`: angle in (0, 2PI] at `p0` from `pa` to `pb`.
fn angle_between(p0: P, pa: P, pb: P) -> f64 {
    let len_a = ((pa[0] - p0[0]).powi(2) + (pa[1] - p0[1]).powi(2)).sqrt();
    let ta = [(pa[0] - p0[0]) / len_a, (pa[1] - p0[1]) / len_a];
    let oa = [-ta[1], ta[0]];
    let len_b = ((pb[0] - p0[0]).powi(2) + (pb[1] - p0[1]).powi(2)).sqrt();
    let tb = [(pb[0] - p0[0]) / len_b, (pb[1] - p0[1]) / len_b];
    let mut angle = if len_a == 0.0 || len_b == 0.0 {
        0.0
    } else {
        (tb[0] * ta[0] + tb[1] * ta[1]).clamp(-1.0, 1.0).acos()
    };
    angle = angle.max(0.00001);
    let clockwise = tb[0] * oa[0] + tb[1] * oa[1] > 0.0;
    if clockwise {
        angle
    } else {
        std::f64::consts::TAU - angle
    }
}

/// Offset of one vertex along the miter (or the normal at the ends).
fn offset_vertex(p: P, prev: Option<P>, next: Option<P>, offset: f64) -> P {
    let (mut nx, mut ny) = match (prev, next) {
        (Some(q), _) => (p[0] - q[0], p[1] - q[1]),
        (None, Some(n)) => (n[0] - p[0], n[1] - p[1]),
        (None, None) => (1.0, 0.0),
    };
    let len = nx.hypot(ny);
    let (tx, ty) = (nx / len, ny / len);
    nx = -ty;
    ny = tx;
    let (Some(prev), Some(next)) = (prev, next) else {
        return [p[0] + nx * offset, p[1] + ny * offset];
    };
    let join = angle_between(p, prev, next);
    // Very sharp angles: offset along the segment direction instead.
    if join.cos() > 0.998 {
        return [p[0] + tx * offset, p[1] + ty * offset];
    }
    let (cos, sin) = ((join / 2.0).cos(), (join / 2.0).sin());
    let bx = sin * nx + cos * ny;
    let by = -cos * nx + sin * ny;
    [p[0] + bx / sin * offset, p[1] + by / sin * offset]
}

/// `offsetLineString`: the line `pts` moved by `offset` pixels to the right
/// of its direction. `closed` is true for a ring (first point equals last).
pub fn offset_line(pts: &[P], offset: f64, closed: bool) -> Vec<P> {
    let n = pts.len();
    let mut out = Vec::with_capacity(n);
    if n == 0 {
        return out;
    }
    for (j, &p) in pts.iter().enumerate() {
        let mut prev = if j > 0 { Some(pts[j - 1]) } else { None };
        let mut next = pts.get(j + 1).copied();
        if closed && j == 0 && n >= 2 {
            prev = Some(pts[n - 2]);
        }
        if closed && j == n - 1 && n >= 2 {
            next = Some(pts[1]);
        }
        out.push(offset_vertex(p, prev, next, offset));
    }
    out
}

/// `removeOffsetCycles`: cut the self-intersection loops of an offset line.
pub fn remove_offset_cycles(coords: &mut Vec<P>, closed: bool) {
    let mut i = 0usize;
    // JS: i < length*2 - 2 (flat), i.e. i < len - 1 in points; len changes.
    while i + 1 < coords.len() {
        let jmax = if closed && i == 0 {
            coords.len() as isize - 3
        } else {
            coords.len() as isize - 2
        };
        let mut j = jmax;
        while j > i as isize + 1 {
            let ju = j as usize;
            let (p1, p2, p3, p4) = (coords[i], coords[i + 1], coords[ju], coords[ju + 1]);
            let d = (p4[1] - p3[1]) * (p2[0] - p1[0]) - (p4[0] - p3[0]) * (p2[1] - p1[1]);
            if d != 0.0 {
                let t = ((p4[0] - p3[0]) * (p1[1] - p3[1]) - (p4[1] - p3[1]) * (p1[0] - p3[0])) / d;
                let u = ((p2[0] - p1[0]) * (p1[1] - p3[1]) - (p2[1] - p1[1]) * (p1[0] - p3[0])) / d;
                if t > 0.0 && t < 1.0 && u > 0.0 && u < 1.0 {
                    coords[i + 1] = [p1[0] + t * (p2[0] - p1[0]), p1[1] + t * (p2[1] - p1[1])];
                    // splice(i + 2, j - i - 1)
                    coords.drain(i + 2..i + 2 + (ju - i - 1));
                    break;
                }
            }
            j -= 1;
        }
        i += 1;
    }
}

/// The offset path used by the rasterizer: `offset_line` followed by
/// `remove_offset_cycles`. A line whose ends coincide counts as closed.
pub fn offset_path(pts: &[P], offset: f64, ring: bool) -> Vec<P> {
    if offset == 0.0 || pts.len() < 2 {
        return pts.to_vec();
    }
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let closed = ring || ((a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
    let mut v = offset_line(pts, offset, closed);
    remove_offset_cycles(&mut v, closed);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: P, b: P) -> bool {
        (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
    }

    #[test]
    fn horizontal_line_moves_down_for_positive_offset() {
        // Direction +x; right-hand side in y-down screen space is +y.
        let v = offset_path(&[[0.0, 0.0], [10.0, 0.0]], 5.0, false);
        assert!(close(v[0], [0.0, 5.0]) && close(v[1], [10.0, 5.0]));
        let v = offset_path(&[[0.0, 0.0], [10.0, 0.0]], -5.0, false);
        assert!(close(v[0], [0.0, -5.0]));
    }

    #[test]
    fn right_angle_join_uses_miter() {
        let v = offset_path(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]], 2.0, false);
        assert!(close(v[0], [0.0, 2.0]));
        assert!(close(v[1], [8.0, 2.0]), "{:?}", v[1]);
        assert!(close(v[2], [8.0, 10.0]));
    }

    #[test]
    fn zero_offset_is_identity() {
        let pts = [[0.0, 0.0], [3.0, 4.0], [9.0, 1.0]];
        assert_eq!(offset_path(&pts, 0.0, false), pts.to_vec());
    }

    #[test]
    fn closed_square_offsets_all_corners() {
        // Clockwise on screen (y down): (0,0) -> (10,0) -> (10,10) -> (0,10).
        let sq = [
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [0.0, 10.0],
            [0.0, 0.0],
        ];
        let v = offset_path(&sq, 1.0, true);
        assert_eq!(v.len(), 5);
        // Right of a clockwise ring is the inside.
        assert!(close(v[0], [1.0, 1.0]), "{:?}", v[0]);
        assert!(close(v[2], [9.0, 9.0]), "{:?}", v[2]);
        assert!(close(v[4], v[0]));
    }

    #[test]
    fn cycles_are_cut() {
        // A bow-tie style loop: the 2nd and 4th segments cross.
        let mut v = vec![
            [0.0, 0.0],
            [10.0, 10.0],
            [10.0, 0.0],
            [0.0, 10.0],
            [-5.0, 12.0],
        ];
        remove_offset_cycles(&mut v, false);
        assert!(v.len() < 5);
        assert!(close(v[1], [5.0, 5.0]), "{:?}", v);
    }
}
