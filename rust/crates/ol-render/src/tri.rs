//! Small vector-tile-style path: triangulate polygon rings (with holes) with
//! `rearcut` for a GPU-drawn colored triangle pipeline. No MVT decoding.
//! The `rearcut::earcut` call below is written from memory of its API
//! (vertices as `[[f32; 2]]`, hole start indices, output index Vec) and is
//! unverified; it is isolated in one line so a signature fix is trivial.

/// Triangulate one polygon: `rings[0]` is the exterior, the rest are holes.
/// Rings may be open or closed. Returns (vertices, triangle indices).
pub fn triangulate_polygon(rings: &[Vec<[f32; 2]>]) -> (Vec<[f32; 2]>, Vec<u32>) {
    let mut verts: Vec<[f32; 2]> = Vec::new();
    let mut holes: Vec<u32> = Vec::new();
    for (i, r) in rings.iter().enumerate() {
        let mut r: &[[f32; 2]] = r;
        if r.len() > 1 && r.first() == r.last() {
            r = &r[..r.len() - 1];
        }
        if r.len() < 3 {
            if i == 0 {
                return (vec![], vec![]);
            }
            continue;
        }
        if i > 0 {
            holes.push(verts.len() as u32);
        }
        verts.extend_from_slice(r);
    }
    let mut idx: Vec<u32> = Vec::new();
    rearcut::earcut(&verts, &holes, &mut idx);
    (verts, idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(v: &[[f32; 2]], idx: &[u32]) -> f32 {
        idx.chunks(3)
            .map(|t| {
                let (a, b, c) = (v[t[0] as usize], v[t[1] as usize], v[t[2] as usize]);
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0
            })
            .sum()
    }

    #[test]
    fn square_with_hole() {
        let outer = vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0], [0.0, 0.0]];
        let hole = vec![[1.0, 1.0], [1.0, 3.0], [3.0, 3.0], [3.0, 1.0]];
        let (v, idx) = triangulate_polygon(&[outer, hole]);
        assert_eq!(idx.len() % 3, 0);
        assert!((area(&v, &idx) - 12.0).abs() < 1e-4); // 16 - 4
    }

    #[test]
    fn degenerate_exterior_is_empty() {
        let (v, idx) = triangulate_polygon(&[vec![[0.0, 0.0], [1.0, 1.0]]]);
        assert!(v.is_empty() && idx.is_empty());
    }
}
