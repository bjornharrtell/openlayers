//! Inertial deceleration for map movement (port of `ol/Kinetic.js`).
//!
//! Time is passed in explicitly (milliseconds) so the logic is pure.

#[derive(Clone, Debug)]
pub struct Kinetic {
    decay: f64,
    min_velocity: f64,
    delay: f64,
    /// Samples of (x, y, time ms).
    points: Vec<(f64, f64, f64)>,
    angle: f64,
    initial_velocity: f64,
}

impl Kinetic {
    /// `decay`: rate of decay (negative). `min_velocity`: pixels/ms.
    /// `delay`: only samples younger than this (ms) are used for the velocity.
    pub fn new(decay: f64, min_velocity: f64, delay: f64) -> Self {
        Self {
            decay,
            min_velocity,
            delay,
            points: Vec::new(),
            angle: 0.0,
            initial_velocity: 0.0,
        }
    }

    pub fn begin(&mut self) {
        self.points.clear();
        self.angle = 0.0;
        self.initial_velocity = 0.0;
    }

    pub fn update(&mut self, x: f64, y: f64, time: f64) {
        self.points.push((x, y, time));
    }

    /// Whether a kinetic animation should run, given the release time `now`.
    pub fn end(&mut self, now: f64) -> bool {
        if self.points.len() < 2 {
            return false;
        }
        let delay = now - self.delay;
        let last = self.points.len() - 1;
        if self.points[last].2 < delay {
            // The pointer stopped before being released.
            return false;
        }
        let mut first = last - 1;
        while first > 0 && self.points[first].2 > delay {
            first -= 1;
        }
        let duration = self.points[last].2 - self.points[first].2;
        // At least one frame, to avoid dividing by zero.
        if duration < 1000.0 / 60.0 {
            return false;
        }
        let dx = self.points[last].0 - self.points[first].0;
        let dy = self.points[last].1 - self.points[first].1;
        self.angle = dy.atan2(dx);
        self.initial_velocity = (dx * dx + dy * dy).sqrt() / duration;
        self.initial_velocity > self.min_velocity
    }

    /// Total distance travelled (pixels).
    pub fn distance(&self) -> f64 {
        (self.min_velocity - self.initial_velocity) / self.decay
    }

    /// Angle of the movement (radians).
    pub fn angle(&self) -> f64 {
        self.angle
    }

    pub fn initial_velocity(&self) -> f64 {
        self.initial_velocity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k() -> Kinetic {
        Kinetic::new(-0.005, 0.05, 100.0)
    }

    #[test]
    fn needs_two_points() {
        let mut k = k();
        k.begin();
        assert!(!k.end(0.0));
        k.update(0.0, 0.0, 0.0);
        assert!(!k.end(0.0));
    }

    #[test]
    fn fast_drag_gives_velocity_angle_distance() {
        let mut k = k();
        k.begin();
        k.update(0.0, 0.0, 0.0);
        k.update(30.0, 40.0, 50.0);
        assert!(k.end(60.0));
        assert!((k.initial_velocity() - 1.0).abs() < 1e-12);
        assert!((k.angle() - 40f64.atan2(30.0)).abs() < 1e-12);
        assert!((k.distance() - (0.05 - 1.0) / -0.005).abs() < 1e-9);
    }

    #[test]
    fn stale_last_point_cancels() {
        let mut k = k();
        k.update(0.0, 0.0, 0.0);
        k.update(100.0, 0.0, 50.0);
        assert!(!k.end(200.0));
    }

    #[test]
    fn too_short_duration_cancels() {
        let mut k = k();
        k.update(0.0, 0.0, 0.0);
        k.update(100.0, 0.0, 10.0);
        assert!(!k.end(10.0));
    }

    #[test]
    fn slow_drag_below_min_velocity() {
        let mut k = k();
        k.update(0.0, 0.0, 0.0);
        k.update(1.0, 0.0, 50.0);
        assert!(!k.end(50.0));
    }

    #[test]
    fn sample_window_ignores_old_points() {
        let mut k = k();
        // slow start far outside the 100 ms window, then a fast flick
        k.update(0.0, 0.0, 0.0);
        k.update(1.0, 0.0, 400.0);
        k.update(2.0, 0.0, 450.0);
        k.update(62.0, 0.0, 500.0);
        assert!(k.end(500.0));
        // the walk stops at the first sample not newer than the cutoff (t=400)
        assert!((k.initial_velocity() - 61.0 / 100.0).abs() < 1e-12);
    }

    #[test]
    fn begin_resets() {
        let mut k = k();
        k.update(0.0, 0.0, 0.0);
        k.update(50.0, 0.0, 50.0);
        k.begin();
        assert!(!k.end(50.0));
        assert_eq!(k.initial_velocity(), 0.0);
    }
}
