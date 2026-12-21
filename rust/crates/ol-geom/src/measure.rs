//! Coordinate at a measure (`getCoordinateAtM`) for geometries that carry
//! no M values: the measure is the distance along the parts.

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
}

fn part_length(p: &[[f64; 2]]) -> f64 {
    p.windows(2).map(|w| dist(w[0], w[1])).sum()
}

/// The point `d` along the part `p` (clamped to its ends).
fn along(p: &[[f64; 2]], d: f64) -> [f64; 2] {
    let mut left = d;
    for w in p.windows(2) {
        let l = dist(w[0], w[1]);
        if left <= l && l > 0.0 {
            let t = left / l;
            return [
                w[0][0] + (w[1][0] - w[0][0]) * t,
                w[0][1] + (w[1][1] - w[0][1]) * t,
            ];
        }
        left -= l;
    }
    p[p.len() - 1]
}

/// The coordinate whose measure (distance along `parts`) is `m`.
/// `interpolate` counts the gaps between parts as part of the measure.
/// Outside the measured range the end coordinate is returned when
/// `extrapolate` is set, else `None`.
pub fn coordinate_at_length(
    parts: &[Vec<[f64; 2]>],
    m: f64,
    extrapolate: bool,
    interpolate: bool,
) -> Option<[f64; 2]> {
    let parts: Vec<&Vec<[f64; 2]>> = parts.iter().filter(|p| !p.is_empty()).collect();
    let first = parts.first()?;
    let last = parts.last()?;
    let mut spans = Vec::with_capacity(parts.len());
    let mut pos = 0.0;
    for (i, p) in parts.iter().enumerate() {
        if i > 0 && interpolate {
            pos += dist(parts[i - 1][parts[i - 1].len() - 1], p[0]);
        }
        let end = pos + part_length(p);
        spans.push((pos, end));
        pos = end;
    }
    if m.is_nan() {
        return None;
    }
    if m < 0.0 {
        return extrapolate.then(|| first[0]);
    }
    if m > pos {
        return extrapolate.then(|| last[last.len() - 1]);
    }
    for (i, p) in parts.iter().enumerate() {
        let (s, e) = spans[i];
        if m >= s && m <= e {
            return Some(along(p, m - s));
        }
        if i + 1 < parts.len() && m > e && m < spans[i + 1].0 {
            let a = p[p.len() - 1];
            let b = parts[i + 1][0];
            let t = (m - e) / (spans[i + 1].0 - e);
            return Some([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts() -> Vec<Vec<[f64; 2]>> {
        vec![vec![[0.0, 0.0], [3.0, 4.0]], vec![[6.0, 4.0], [6.0, 10.0]]]
    }

    #[test]
    fn length_as_measure() {
        let p = parts();
        assert_eq!(
            coordinate_at_length(&p, 2.5, false, false),
            Some([1.5, 2.0])
        );
        assert_eq!(
            coordinate_at_length(&p, 5.0, false, false),
            Some([3.0, 4.0])
        );
        assert_eq!(
            coordinate_at_length(&p, 7.0, false, false),
            Some([6.0, 6.0])
        );
        assert_eq!(
            coordinate_at_length(&p, 11.0, false, false),
            Some([6.0, 10.0])
        );
        assert_eq!(coordinate_at_length(&p, -1.0, false, false), None);
        assert_eq!(
            coordinate_at_length(&p, -1.0, true, false),
            Some([0.0, 0.0])
        );
        assert_eq!(coordinate_at_length(&p, 12.0, false, false), None);
        assert_eq!(
            coordinate_at_length(&p, 12.0, true, false),
            Some([6.0, 10.0])
        );
    }

    #[test]
    fn gaps_with_interpolation() {
        let p = parts();
        assert_eq!(coordinate_at_length(&p, 6.5, false, true), Some([4.5, 4.0]));
        assert_eq!(coordinate_at_length(&p, 8.0, false, true), Some([6.0, 4.0]));
        assert_eq!(
            coordinate_at_length(&p, 10.0, false, true),
            Some([6.0, 6.0])
        );
        assert_eq!(
            coordinate_at_length(&p, 14.0, false, true),
            Some([6.0, 10.0])
        );
        assert_eq!(coordinate_at_length(&p, 15.0, false, true), None);
        assert_eq!(
            coordinate_at_length(&p, 15.0, true, true),
            Some([6.0, 10.0])
        );
    }
}
