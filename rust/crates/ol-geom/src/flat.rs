//! Flat coordinate helpers (stride-based arrays as in ol/geom/flat).
use geo_types::{Coord, LineString};

pub fn flatten(coords: &[Coord<f64>]) -> Vec<f64> {
    coords.iter().flat_map(|c| [c.x, c.y]).collect()
}

pub fn flatten_with_stride(coords: &[Coord<f64>], stride: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(coords.len() * stride);
    for c in coords {
        out.push(c.x);
        out.push(c.y);
        out.extend(std::iter::repeat(0.0).take(stride.saturating_sub(2)));
    }
    out
}

pub fn deflatten(flat: &[f64], stride: usize) -> Vec<Coord<f64>> {
    flat.chunks_exact(stride)
        .map(|c| Coord { x: c[0], y: c[1] })
        .collect()
}

pub fn line_string_from_flat(flat: &[f64], stride: usize) -> LineString<f64> {
    LineString(deflatten(flat, stride))
}

/// Length of a flat line.
pub fn line_length(flat: &[f64], stride: usize) -> f64 {
    flat.chunks_exact(stride)
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum()
}

/// Signed-area test as ol/geom/flat/orient linearRingIsClockwise.
pub fn is_clockwise(flat: &[f64], stride: usize) -> bool {
    let pts: Vec<&[f64]> = flat.chunks_exact(stride).collect();
    if pts.len() < 3 {
        return false;
    }
    let mut edge = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        edge += (b[0] - a[0]) * (b[1] + a[1]);
    }
    edge > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let f = [0.0, 0.0, 1.0, 2.0, 3.0, 4.0];
        assert_eq!(flatten(&deflatten(&f, 2)), f);
        assert_eq!(flatten_with_stride(&deflatten(&f, 2), 3).len(), 9);
    }
    #[test]
    fn length_and_orient() {
        assert_eq!(line_length(&[0.0, 0.0, 3.0, 4.0], 2), 5.0);
        let cw = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0];
        assert!(is_clockwise(&cw, 2));
        let ccw: Vec<f64> = cw.chunks(2).rev().flatten().copied().collect();
        assert!(!is_clockwise(&ccw, 2));
    }
}
