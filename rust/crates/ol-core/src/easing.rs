//! Easing functions (port of `ol/easing.js`).

pub fn ease_in(t: f64) -> f64 {
    t.powi(3)
}

pub fn ease_out(t: f64) -> f64 {
    1.0 - ease_in(1.0 - t)
}

pub fn in_and_out(t: f64) -> f64 {
    3.0 * t * t - 2.0 * t * t * t
}

pub fn linear(t: f64) -> f64 {
    t
}

pub fn up_and_down(t: f64) -> f64 {
    if t < 0.5 {
        in_and_out(2.0 * t)
    } else {
        1.0 - in_and_out(2.0 * (t - 0.5))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints() {
        for f in [ease_in, ease_out, in_and_out, linear] {
            assert_eq!(f(0.0), 0.0);
            assert_eq!(f(1.0), 1.0);
        }
        assert_eq!(up_and_down(0.0), 0.0);
        assert_eq!(up_and_down(0.5), 1.0);
        assert_eq!(up_and_down(1.0), 0.0);
    }

    #[test]
    fn midpoints() {
        assert_eq!(ease_in(0.5), 0.125);
        assert_eq!(ease_out(0.5), 0.875);
        assert_eq!(in_and_out(0.5), 0.5);
        assert_eq!(linear(0.3), 0.3);
    }
}
