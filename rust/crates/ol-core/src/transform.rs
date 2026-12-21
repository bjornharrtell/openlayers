//! Affine 2d transforms (port of `ol/transform.js`): `[a, b, c, d, e, f]`.
pub type Transform = [f64; 6];

pub const IDENTITY: Transform = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

pub fn create() -> Transform {
    IDENTITY
}

pub fn reset(t: &mut Transform) {
    *t = IDENTITY;
}

/// `t1 = t1 * t2`.
pub fn multiply(t1: &mut Transform, t2: &Transform) {
    let [a1, b1, c1, d1, e1, f1] = *t1;
    let [a2, b2, c2, d2, e2, f2] = *t2;
    *t1 = [
        a1 * a2 + c1 * b2,
        b1 * a2 + d1 * b2,
        a1 * c2 + c1 * d2,
        b1 * c2 + d1 * d2,
        a1 * e2 + c1 * f2 + e1,
        b1 * e2 + d1 * f2 + f1,
    ];
}

pub fn apply(t: &Transform, c: [f64; 2]) -> [f64; 2] {
    [
        t[0] * c[0] + t[2] * c[1] + t[4],
        t[1] * c[0] + t[3] * c[1] + t[5],
    ]
}

pub fn rotate(t: &mut Transform, angle: f64) {
    let (sin, cos) = angle.sin_cos();
    multiply(t, &[cos, sin, -sin, cos, 0.0, 0.0]);
}

pub fn scale(t: &mut Transform, x: f64, y: f64) {
    multiply(t, &[x, 0.0, 0.0, y, 0.0, 0.0]);
}

pub fn translate(t: &mut Transform, dx: f64, dy: f64) {
    multiply(t, &[1.0, 0.0, 0.0, 1.0, dx, dy]);
}

/// Initial translation, scale, rotation, final translation (in that order).
pub fn compose(dx1: f64, dy1: f64, sx: f64, sy: f64, angle: f64, dx2: f64, dy2: f64) -> Transform {
    let (sin, cos) = angle.sin_cos();
    [
        sx * cos,
        sy * sin,
        -sx * sin,
        sy * cos,
        dx2 * sx * cos - dy2 * sx * sin + dx1,
        dx2 * sy * sin + dy2 * sy * cos + dy1,
    ]
}

pub fn determinant(m: &Transform) -> f64 {
    m[0] * m[3] - m[1] * m[2]
}

/// Inverse, or `None` when the matrix is singular.
pub fn inverse(s: &Transform) -> Option<Transform> {
    let det = determinant(s);
    if det == 0.0 {
        return None;
    }
    let [a, b, c, d, e, f] = *s;
    Some([
        d / det,
        -b / det,
        -c / det,
        a / det,
        (c * f - d * e) / det,
        -(a * f - b * e) / det,
    ])
}

fn js_num(v: f64) -> String {
    if v.is_infinite() {
        return if v > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if v == 0.0 {
        return "0".into();
    }
    format!("{v}")
}

/// `matrix(a, b, c, d, e, f)` CSS string.
pub fn to_string(m: &Transform) -> String {
    let v: Vec<String> = m.iter().map(|x| js_num(*x)).collect();
    format!("matrix({})", v.join(", "))
}

/// Parse a CSS `matrix(...)` string; `None` unless it has 6 numbers.
pub fn from_string(s: &str) -> Option<Transform> {
    let inner = s.trim().strip_prefix("matrix(")?.strip_suffix(')')?;
    let mut out = [0.0; 6];
    let mut n = 0;
    for p in inner.split(',') {
        if n >= 6 {
            return None;
        }
        out[n] = p.trim().parse().ok()?;
        n += 1;
    }
    (n == 6).then_some(out)
}

pub fn compose_css_transform(
    dx1: f64,
    dy1: f64,
    sx: f64,
    sy: f64,
    angle: f64,
    dx2: f64,
    dy2: f64,
) -> String {
    to_string(&compose(dx1, dy1, sx, sy, angle, dx2, dy2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: &[f64], b: &[f64]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-12)
    }

    #[test]
    fn identity_and_apply() {
        assert_eq!(apply(&create(), [3.0, 4.0]), [3.0, 4.0]);
        let mut t = create();
        translate(&mut t, 1.0, 2.0);
        scale(&mut t, 2.0, 3.0);
        assert_eq!(apply(&t, [1.0, 1.0]), [3.0, 5.0]);
    }

    #[test]
    fn rotate_quarter() {
        let mut t = create();
        rotate(&mut t, std::f64::consts::FRAC_PI_2);
        assert!(close(&apply(&t, [1.0, 0.0]), &[0.0, 1.0]));
    }

    #[test]
    fn compose_matches_chain() {
        let c = compose(5.0, 6.0, 2.0, 3.0, 0.5, 7.0, 8.0);
        let mut t = create();
        translate(&mut t, 5.0, 6.0);
        scale(&mut t, 2.0, 3.0);
        rotate(&mut t, 0.5);
        translate(&mut t, 7.0, 8.0);
        assert!(close(&c, &t));
    }

    #[test]
    fn invert_roundtrip() {
        let t = compose(5.0, 6.0, 2.0, 3.0, 0.5, 7.0, 8.0);
        let inv = inverse(&t).unwrap();
        let p = apply(&inv, apply(&t, [1.5, -2.0]));
        assert!(close(&p, &[1.5, -2.0]));
        assert!(inverse(&[0.0; 6]).is_none());
    }

    #[test]
    fn css_strings() {
        assert_eq!(to_string(&IDENTITY), "matrix(1, 0, 0, 1, 0, 0)");
        assert_eq!(
            compose_css_transform(1.0, 2.0, 1.0, 1.0, 0.0, 0.0, 0.0),
            "matrix(1, 0, 0, 1, 1, 2)"
        );
        assert_eq!(
            from_string("matrix(1, 0, 0, 1, 0.5, 2)"),
            Some([1.0, 0.0, 0.0, 1.0, 0.5, 2.0])
        );
        assert_eq!(from_string("matrix(1,2)"), None);
        assert_eq!(from_string("scale(2)"), None);
    }
}
