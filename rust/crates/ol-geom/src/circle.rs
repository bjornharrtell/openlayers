//! Circle geometry (ol/geom/Circle) and polygon conversions.

use geo_types::{Coord, LineString, Polygon};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle {
    pub center: [f64; 2],
    pub radius: f64,
}

impl Circle {
    pub fn new(center: [f64; 2], radius: f64) -> Self {
        Self { center, radius }
    }
    pub fn extent(&self) -> [f64; 4] {
        let [x, y] = self.center;
        let r = self.radius;
        [x - r, y - r, x + r, y + r]
    }
    /// Inside or on the boundary.
    pub fn contains_xy(&self, x: f64, y: f64) -> bool {
        let dx = x - self.center[0];
        let dy = y - self.center[1];
        dx * dx + dy * dy <= self.radius * self.radius
    }
    pub fn intersects_extent(&self, e: &[f64; 4]) -> bool {
        let [cx, cy] = self.center;
        let nx = cx.clamp(e[0], e[2]);
        let ny = cy.clamp(e[1], e[3]);
        let (dx, dy) = (cx - nx, cy - ny);
        dx * dx + dy * dy <= self.radius * self.radius
    }
    /// As in JS: transforms the centre and a point on the x axis, the
    /// radius becomes the distance between the two results.
    pub fn transform<F: FnMut(Coord<f64>) -> Coord<f64>>(&self, mut f: F) -> Circle {
        let c = f(Coord {
            x: self.center[0],
            y: self.center[1],
        });
        let e = f(Coord {
            x: self.center[0] + self.radius,
            y: self.center[1],
        });
        Circle {
            center: [c.x, c.y],
            radius: ((e.x - c.x).powi(2) + (e.y - c.y).powi(2)).sqrt(),
        }
    }
    pub fn translate(&self, dx: f64, dy: f64) -> Circle {
        Circle::new([self.center[0] + dx, self.center[1] + dy], self.radius)
    }
    pub fn to_polygon(&self, sides: usize) -> Polygon<f64> {
        from_circle(self, sides)
    }
}

/// Regular polygon approximating the circle; first vertex at angle 0
/// (as in ol/geom/Polygon.fromCircle). `sides` is clamped to at least 3.
pub fn from_circle(c: &Circle, sides: usize) -> Polygon<f64> {
    let n = sides.max(3);
    let mut pts: Vec<Coord<f64>> = (0..n)
        .map(|i| {
            let a = 2.0 * std::f64::consts::PI * i as f64 / n as f64;
            Coord {
                x: c.center[0] + c.radius * a.cos(),
                y: c.center[1] + c.radius * a.sin(),
            }
        })
        .collect();
    pts.push(pts[0]);
    Polygon::new(LineString(pts), vec![])
}

/// Ring order as in ol/geom/Polygon.fromExtent.
pub fn polygon_from_extent(e: &[f64; 4]) -> Polygon<f64> {
    let [x0, y0, x1, y1] = *e;
    let c = |x, y| Coord { x, y };
    Polygon::new(
        LineString(vec![c(x0, y0), c(x0, y1), c(x1, y1), c(x1, y0), c(x0, y0)]),
        vec![],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extent_contains() {
        let c = Circle::new([1.0, 2.0], 3.0);
        assert_eq!(c.extent(), [-2.0, -1.0, 4.0, 5.0]);
        assert!(c.contains_xy(4.0, 2.0));
        assert!(!c.contains_xy(4.1, 2.0));
        assert!(c.intersects_extent(&[3.0, 0.0, 10.0, 1.0]));
        assert!(!c.intersects_extent(&[5.0, 6.0, 10.0, 8.0]));
    }

    #[test]
    fn transform_scales_radius() {
        let c = Circle::new([1.0, 1.0], 2.0).transform(|p| Coord {
            x: p.x * 3.0,
            y: p.y * 3.0,
        });
        assert_eq!(c.center, [3.0, 3.0]);
        assert!((c.radius - 6.0).abs() < 1e-12);
    }

    #[test]
    fn polygon_conversions() {
        let p = from_circle(&Circle::new([0.0, 0.0], 1.0), 4);
        assert_eq!(p.exterior().0.len(), 5);
        assert!((p.exterior().0[0].x - 1.0).abs() < 1e-12);
        assert!((p.exterior().0[1].y - 1.0).abs() < 1e-12);
        assert_eq!(p.exterior().0[0], p.exterior().0[4]);
        assert_eq!(
            from_circle(&Circle::new([0.0, 0.0], 1.0), 0)
                .exterior()
                .0
                .len(),
            4
        );
        let r = polygon_from_extent(&[0.0, 1.0, 2.0, 3.0]);
        assert_eq!(r.exterior().0[1], Coord { x: 0.0, y: 3.0 });
        assert_eq!(r.exterior().0[3], Coord { x: 2.0, y: 1.0 });
    }
}
