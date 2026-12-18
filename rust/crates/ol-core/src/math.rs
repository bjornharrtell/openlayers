//! Math helpers (port of `ol/math.js`).

pub fn clamp(value: f64, min: f64, max: f64) -> f64 {
    value.max(min).min(max)
}

pub fn squared_distance(x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    let dx = x2 - x1;
    let dy = y2 - y1;
    dx * dx + dy * dy
}

/// Squared distance between point (x, y) and the segment (x1, y1)-(x2, y2).
pub fn squared_segment_distance(x: f64, y: f64, mut x1: f64, mut y1: f64, x2: f64, y2: f64) -> f64 {
    let dx = x2 - x1;
    let dy = y2 - y1;
    if dx != 0.0 || dy != 0.0 {
        let t = ((x - x1) * dx + (y - y1) * dy) / (dx * dx + dy * dy);
        if t > 1.0 {
            x1 = x2;
            y1 = y2;
        } else if t > 0.0 {
            x1 += dx * t;
            y1 += dy * t;
        }
    }
    squared_distance(x, y, x1, y1)
}

/// Solve a linear system given as an augmented n x (n+1) matrix (Gaussian
/// elimination). Returns `None` when singular.
pub fn solve_linear_system(mat: &mut [Vec<f64>]) -> Option<Vec<f64>> {
    let n = mat.len();
    for i in 0..n {
        let mut max_row = i;
        let mut max_el = mat[i][i].abs();
        for r in i + 1..n {
            let v = mat[r][i].abs();
            if v > max_el {
                max_el = v;
                max_row = r;
            }
        }
        if max_el == 0.0 {
            return None;
        }
        mat.swap(max_row, i);
        for j in i + 1..n {
            let coef = -mat[j][i] / mat[i][i];
            for k in i..=n {
                if i == k {
                    mat[j][k] = 0.0;
                } else {
                    mat[j][k] += coef * mat[i][k];
                }
            }
        }
    }
    let mut x = vec![0.0; n];
    for l in (0..n).rev() {
        x[l] = mat[l][n] / mat[l][l];
        for m in (0..l).rev() {
            mat[m][n] -= mat[m][l] * x[l];
        }
    }
    Some(x)
}

pub fn to_degrees(rad: f64) -> f64 {
    rad * 180.0 / std::f64::consts::PI
}

pub fn to_radians(deg: f64) -> f64 {
    deg * std::f64::consts::PI / 180.0
}

/// Modulo whose sign follows the divisor `b`.
pub fn modulo(a: f64, b: f64) -> f64 {
    let r = a % b;
    if r * b < 0.0 {
        r + b
    } else {
        r
    }
}

pub fn lerp(a: f64, b: f64, x: f64) -> f64 {
    a + x * (b - a)
}

/// JS `Math.round`: ties round toward +infinity.
pub fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

pub fn to_fixed(n: f64, decimals: i32) -> f64 {
    let factor = 10f64.powi(decimals);
    js_round(n * factor) / factor
}

pub fn round(n: f64, decimals: i32) -> f64 {
    js_round(to_fixed(n, decimals))
}

pub fn floor(n: f64, decimals: i32) -> f64 {
    to_fixed(n, decimals).floor()
}

pub fn ceil(n: f64, decimals: i32) -> f64 {
    to_fixed(n, decimals).ceil()
}

/// Wrap `n` into `[min, max)`.
pub fn wrap(n: f64, min: f64, max: f64) -> f64 {
    if n >= min && n < max {
        return n;
    }
    let range = max - min;
    (((n - min) % range) + range) % range + min
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_works() {
        assert_eq!(clamp(0.5, 1.0, 2.0), 1.0);
        assert_eq!(clamp(1.5, 1.0, 2.0), 1.5);
        assert_eq!(clamp(3.0, 1.0, 2.0), 2.0);
    }

    #[test]
    fn solve_linear() {
        let mut m = vec![
            vec![2.0, 1.0, -1.0, 8.0],
            vec![-3.0, -1.0, 2.0, -11.0],
            vec![-2.0, 1.0, 2.0, -3.0],
        ];
        let x = solve_linear_system(&mut m).unwrap();
        assert!(
            (x[0] - 2.0).abs() < 1e-9 && (x[1] - 3.0).abs() < 1e-9 && (x[2] + 1.0).abs() < 1e-9
        );
        let mut s = vec![vec![1.0, 2.0, 3.0], vec![2.0, 4.0, 6.0]];
        assert!(solve_linear_system(&mut s).is_none());
    }

    #[test]
    fn segment_distance() {
        assert_eq!(squared_segment_distance(0.0, 1.0, -1.0, 0.0, 1.0, 0.0), 1.0);
        assert_eq!(squared_segment_distance(3.0, 0.0, -1.0, 0.0, 1.0, 0.0), 4.0);
        assert_eq!(squared_segment_distance(1.0, 1.0, 0.0, 0.0, 0.0, 0.0), 2.0);
    }

    #[test]
    fn modulo_sign() {
        assert_eq!(modulo(-1.0, 3.0), 2.0);
        assert_eq!(modulo(7.0, 3.0), 1.0);
        assert_eq!(modulo(1.0, -3.0), -2.0);
        assert_eq!(modulo(-7.0, -3.0), -1.0);
    }

    #[test]
    fn angles_lerp() {
        assert!((to_radians(180.0) - std::f64::consts::PI).abs() < 1e-12);
        assert!((to_degrees(std::f64::consts::PI) - 180.0).abs() < 1e-12);
        assert_eq!(lerp(0.0, 10.0, 0.25), 2.5);
    }

    #[test]
    fn rounding() {
        assert_eq!(to_fixed(1.2345, 2), 1.23);
        assert_eq!(round(1.5, 0), 2.0);
        assert_eq!(round(-1.5, 0), -1.0);
        assert_eq!(floor(1.994, 2), 1.0);
        assert_eq!(floor(1.999, 2), 2.0);
        assert_eq!(ceil(1.001, 2), 1.0);
        assert_eq!(ceil(1.006, 2), 2.0);
    }

    #[test]
    fn wrap_range() {
        assert_eq!(wrap(5.0, 0.0, 10.0), 5.0);
        assert_eq!(wrap(-1.0, 0.0, 10.0), 9.0);
        assert_eq!(wrap(10.0, 0.0, 10.0), 0.0);
        assert_eq!(wrap(190.0, -180.0, 180.0), -170.0);
    }
}
