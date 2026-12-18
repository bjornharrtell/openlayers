//! Coordinate helpers (port of `ol/coordinate.js`).
//!
//! Projection-dependent functions take the projection extent and a
//! `can_wrap_x` flag instead of a projection object.
use crate::extent::Extent;
use crate::math::{clamp, modulo, to_fixed};
use crate::Coordinate;

pub fn add(c: &mut Coordinate, delta: Coordinate) -> &mut Coordinate {
    c[0] += delta[0];
    c[1] += delta[1];
    c
}

/// Closest point on a circle's circumference.
pub fn closest_on_circle(c: Coordinate, center: Coordinate, radius: f64) -> Coordinate {
    let mut dx = c[0] - center[0];
    let dy = c[1] - center[1];
    if dx == 0.0 && dy == 0.0 {
        dx = 1.0;
    }
    let d = (dx * dx + dy * dy).sqrt();
    [center[0] + radius * dx / d, center[1] + radius * dy / d]
}

/// Closest point on a segment.
pub fn closest_on_segment(c: Coordinate, segment: [Coordinate; 2]) -> Coordinate {
    let [x1, y1] = segment[0];
    let [x2, y2] = segment[1];
    let dx = x2 - x1;
    let dy = y2 - y1;
    let along = if dx == 0.0 && dy == 0.0 {
        0.0
    } else {
        (dx * (c[0] - x1) + dy * (c[1] - y1)) / (dx * dx + dy * dy)
    };
    if along <= 0.0 {
        [x1, y1]
    } else if along >= 1.0 {
        [x2, y2]
    } else {
        [x1 + along * dx, y1 + along * dy]
    }
}

fn fixed(v: f64, digits: usize) -> String {
    format!("{:.*}", digits, v)
}

pub fn format(c: Coordinate, template: &str, fraction_digits: usize) -> String {
    template
        .replacen("{x}", &fixed(c[0], fraction_digits), 1)
        .replacen("{y}", &fixed(c[1], fraction_digits), 1)
}

pub fn to_string_xy(c: Coordinate, fraction_digits: usize) -> String {
    format(c, "{x}, {y}", fraction_digits)
}

pub fn degrees_to_string_hdms(hemispheres: &str, degrees: f64, fraction_digits: usize) -> String {
    let normalized = modulo(degrees + 180.0, 360.0) - 180.0;
    let x = (3600.0 * normalized).abs();
    let decimals = fraction_digits as i32;
    let mut deg = (x / 3600.0).floor();
    let mut min = ((x - deg * 3600.0) / 60.0).floor();
    let mut sec = to_fixed(x - deg * 3600.0 - min * 60.0, decimals);
    if sec >= 60.0 {
        sec = 0.0;
        min += 1.0;
    }
    if min >= 60.0 {
        min = 0.0;
        deg += 1.0;
    }
    let mut out = format!("{}\u{b0}", deg);
    if min != 0.0 || sec != 0.0 {
        out.push_str(&format!(" {:02}\u{2032}", min));
    }
    if sec != 0.0 {
        let width = 2 + if fraction_digits > 0 {
            fraction_digits + 1
        } else {
            0
        };
        out.push_str(&format!(
            " {:0>w$.p$}\u{2033}",
            sec,
            w = width,
            p = fraction_digits
        ));
    }
    if normalized != 0.0 {
        let idx = if normalized < 0.0 { 1 } else { 0 };
        out.push(' ');
        out.push(hemispheres.chars().nth(idx).unwrap_or(' '));
    }
    out
}

pub fn to_string_hdms(c: Coordinate, fraction_digits: usize) -> String {
    format!(
        "{} {}",
        degrees_to_string_hdms("NS", c[1], fraction_digits),
        degrees_to_string_hdms("EW", c[0], fraction_digits)
    )
}

pub fn equals(a: Coordinate, b: Coordinate) -> bool {
    a[0] == b[0] && a[1] == b[1]
}

pub fn rotate(c: &mut Coordinate, angle: f64) -> &mut Coordinate {
    let (s, co) = angle.sin_cos();
    let x = c[0] * co - c[1] * s;
    let y = c[1] * co + c[0] * s;
    c[0] = x;
    c[1] = y;
    c
}

pub fn scale(c: &mut Coordinate, k: f64) -> &mut Coordinate {
    c[0] *= k;
    c[1] *= k;
    c
}

pub fn squared_distance(a: Coordinate, b: Coordinate) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx * dx + dy * dy
}

pub fn distance(a: Coordinate, b: Coordinate) -> f64 {
    squared_distance(a, b).sqrt()
}

pub fn squared_distance_to_segment(c: Coordinate, segment: [Coordinate; 2]) -> f64 {
    squared_distance(c, closest_on_segment(c, segment))
}

/// Number of worlds the coordinate is away from the projection extent.
pub fn get_worlds_away(
    c: Coordinate,
    proj_extent: &Extent,
    can_wrap_x: bool,
    source_extent_width: Option<f64>,
) -> f64 {
    if can_wrap_x && (c[0] < proj_extent[0] || c[0] > proj_extent[2]) {
        let w = source_extent_width
            .filter(|w| *w != 0.0)
            .unwrap_or(proj_extent[2] - proj_extent[0]);
        ((c[0] - proj_extent[0]) / w).floor()
    } else {
        0.0
    }
}

pub fn wrap_x<'a>(
    c: &'a mut Coordinate,
    proj_extent: &Extent,
    can_wrap_x: bool,
) -> &'a mut Coordinate {
    if can_wrap_x {
        let world = proj_extent[2] - proj_extent[0];
        let away = get_worlds_away(*c, proj_extent, can_wrap_x, Some(world));
        if away != 0.0 {
            c[0] -= away * world;
        }
    }
    c
}

pub fn wrap_x_nearest<'a>(
    c: &'a mut Coordinate,
    proj_extent: &Extent,
    can_wrap_x: bool,
    reference_x: f64,
) -> &'a mut Coordinate {
    if can_wrap_x {
        let world = proj_extent[2] - proj_extent[0];
        let n = crate::math::js_round((reference_x - c[0]) / world);
        if n != 0.0 {
            c[0] += n * world;
        }
    }
    c
}

/// Angle between p0->pA and p0->pB in `[0, 2PI]`.
pub fn angle_between(p0: Coordinate, pa: Coordinate, pb: Coordinate) -> f64 {
    let len_a = ((pa[0] - p0[0]).powi(2) + (pa[1] - p0[1]).powi(2)).sqrt();
    let ta = [(pa[0] - p0[0]) / len_a, (pa[1] - p0[1]) / len_a];
    let oa = [-ta[1], ta[0]];
    let len_b = ((pb[0] - p0[0]).powi(2) + (pb[1] - p0[1]).powi(2)).sqrt();
    let tb = [(pb[0] - p0[0]) / len_b, (pb[1] - p0[1]) / len_b];
    let mut angle = if len_a == 0.0 || len_b == 0.0 {
        0.0
    } else {
        clamp(tb[0] * ta[0] + tb[1] * ta[1], -1.0, 1.0).acos()
    };
    angle = angle.max(0.00001);
    let clockwise = tb[0] * oa[0] + tb[1] * oa[1] > 0.0;
    if clockwise {
        angle
    } else {
        std::f64::consts::PI * 2.0 - angle
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const C: Coordinate = [7.85, 47.983333];

    #[test]
    fn add_works() {
        let mut c = [1.0, 2.0];
        add(&mut c, [3.0, -1.0]);
        assert_eq!(c, [4.0, 1.0]);
    }

    #[test]
    fn closest_circle() {
        assert_eq!(closest_on_circle([5.0, 0.0], [0.0, 0.0], 2.0), [2.0, 0.0]);
        assert_eq!(closest_on_circle([0.0, 0.0], [0.0, 0.0], 2.0), [2.0, 0.0]);
    }

    #[test]
    fn closest_segment() {
        let s = [[0.0, 0.0], [10.0, 0.0]];
        assert_eq!(closest_on_segment([5.0, 3.0], s), [5.0, 0.0]);
        assert_eq!(closest_on_segment([-5.0, 3.0], s), [0.0, 0.0]);
        assert_eq!(closest_on_segment([15.0, 3.0], s), [10.0, 0.0]);
        assert_eq!(squared_distance_to_segment([5.0, 3.0], s), 9.0);
        let d = [[1.0, 1.0], [1.0, 1.0]];
        assert_eq!(closest_on_segment([4.0, 5.0], d), [1.0, 1.0]);
    }

    #[test]
    fn string_xy() {
        assert_eq!(to_string_xy(C, 0), "8, 48");
        assert_eq!(to_string_xy(C, 1), "7.8, 48.0");
        assert_eq!(to_string_xy(C, 2), "7.85, 47.98");
        assert_eq!(
            format(C, "Coordinate is ({x}|{y}).", 2),
            "Coordinate is (7.85|47.98)."
        );
    }

    #[test]
    fn hdms() {
        // 58' 59.9988" rounds up to 59' 0"
        assert_eq!(
            to_string_hdms(C, 0),
            "47\u{b0} 59\u{2032} N 7\u{b0} 51\u{2032} E"
        );
    }

    #[test]
    fn hdms_simple() {
        assert_eq!(degrees_to_string_hdms("NS", 0.0, 0), "0\u{b0}");
        assert_eq!(
            degrees_to_string_hdms("NS", 45.5, 0),
            "45\u{b0} 30\u{2032} N"
        );
        assert_eq!(degrees_to_string_hdms("EW", -90.0, 0), "90\u{b0} W");
        assert_eq!(
            degrees_to_string_hdms("NS", 10.5125, 1),
            "10\u{b0} 30\u{2032} 45.0\u{2033} N"
        );
    }

    #[test]
    fn rotate_scale() {
        let mut c = [1.0, 0.0];
        rotate(&mut c, PI / 2.0);
        assert!(c[0].abs() < 1e-12 && (c[1] - 1.0).abs() < 1e-12);
        let mut c = [2.0, 3.0];
        scale(&mut c, 2.0);
        assert_eq!(c, [4.0, 6.0]);
    }

    #[test]
    fn distances() {
        assert_eq!(distance([0.0, 0.0], [3.0, 4.0]), 5.0);
        assert!(equals([1.0, 2.0], [1.0, 2.0]));
        assert!(!equals([1.0, 2.0], [1.0, 3.0]));
    }

    #[test]
    fn wrapping() {
        let e = [-180.0, -90.0, 180.0, 90.0];
        let mut c = [190.0, 0.0];
        wrap_x(&mut c, &e, true);
        assert_eq!(c, [-170.0, 0.0]);
        let mut c = [190.0, 0.0];
        wrap_x(&mut c, &e, false);
        assert_eq!(c, [190.0, 0.0]);
        let mut c = [-170.0, 0.0];
        wrap_x_nearest(&mut c, &e, true, 170.0);
        assert_eq!(c, [190.0, 0.0]);
        assert_eq!(get_worlds_away([-190.0, 0.0], &e, true, None), -1.0);
    }

    #[test]
    fn angle() {
        let a = angle_between([0.0, 0.0], [1.0, 0.0], [0.0, 1.0]);
        assert!((a - PI / 2.0).abs() < 1e-12);
        let b = angle_between([0.0, 0.0], [1.0, 0.0], [0.0, -1.0]);
        assert!((b - 3.0 * PI / 2.0).abs() < 1e-12);
    }
}
