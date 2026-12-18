//! View model: center, resolution, rotation, with basic constraints.
use crate::extent::Extent;
use crate::Coordinate;

const MAX_RES: f64 = 156543.03392804097;

#[derive(Clone, Debug)]
pub struct View {
    center: Coordinate,
    resolution: f64,
    rotation: f64,
    pub min_resolution: f64,
    pub max_resolution: f64,
    /// Optional extent the center is clamped to.
    pub extent: Option<Extent>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            resolution: MAX_RES,
            rotation: 0.0,
            min_resolution: 0.0,
            max_resolution: MAX_RES,
            extent: None,
        }
    }
}

impl View {
    pub fn new(center: Coordinate, resolution: f64) -> Self {
        let mut v = Self::default();
        v.set_resolution(resolution);
        v.set_center(center);
        v
    }

    pub fn center(&self) -> Coordinate {
        self.center
    }
    pub fn resolution(&self) -> f64 {
        self.resolution
    }
    pub fn rotation(&self) -> f64 {
        self.rotation
    }

    pub fn set_center(&mut self, c: Coordinate) {
        self.center = match self.extent {
            Some(e) => [c[0].clamp(e[0], e[2]), c[1].clamp(e[1], e[3])],
            None => c,
        };
    }

    pub fn set_resolution(&mut self, r: f64) {
        self.resolution = r.clamp(self.min_resolution, self.max_resolution);
    }

    pub fn set_rotation(&mut self, r: f64) {
        self.rotation = r;
    }

    /// Zoom level relative to `max_resolution` (base 2).
    pub fn zoom(&self) -> f64 {
        (self.max_resolution / self.resolution).log2()
    }

    pub fn set_zoom(&mut self, z: f64) {
        self.set_resolution(self.max_resolution / 2f64.powf(z));
    }

    /// Pan by a pixel delta (screen space, y down): the map follows the pointer.
    pub fn pan_pixels(&mut self, dx: f64, dy: f64) {
        let (s, c) = self.rotation.sin_cos();
        let mx = (dx * c + dy * s) * self.resolution;
        let my = (dx * s - dy * c) * self.resolution;
        self.set_center([self.center[0] - mx, self.center[1] - my]);
    }

    /// Zoom by `factor` (>1 zooms in) keeping the point under pixel (px, py) fixed.
    pub fn zoom_at(&mut self, factor: f64, px: f64, py: f64, w: f64, h: f64) {
        let before = self.pixel_to_coordinate(px, py, w, h);
        self.set_resolution(self.resolution / factor);
        let after = self.pixel_to_coordinate(px, py, w, h);
        self.set_center([
            self.center[0] + before[0] - after[0],
            self.center[1] + before[1] - after[1],
        ]);
    }

    pub fn pixel_to_coordinate(&self, px: f64, py: f64, w: f64, h: f64) -> Coordinate {
        let dx = px - w / 2.0;
        let dy = py - h / 2.0;
        let (s, c) = self.rotation.sin_cos();
        [
            self.center[0] + (dx * c + dy * s) * self.resolution,
            self.center[1] + (dx * s - dy * c) * self.resolution,
        ]
    }

    /// Visible extent (bounding box when rotated) for a `w` x `h` viewport.
    pub fn calculate_extent(&self, w: f64, h: f64) -> Extent {
        let mut e = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for (x, y) in [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)] {
            let c = self.pixel_to_coordinate(x, y, w, h);
            e = [e[0].min(c[0]), e[1].min(c[1]), e[2].max(c[0]), e[3].max(c[1])];
        }
        e
    }

    /// Column-major 4x4 matrix mapping map coordinates to clip space.
    pub fn clip_matrix(&self, w: f64, h: f64) -> [f32; 16] {
        let (s, c) = self.rotation.sin_cos();
        let sx = 2.0 / (w * self.resolution);
        let sy = 2.0 / (h * self.resolution);
        let (cx, cy) = (self.center[0], self.center[1]);
        // clip = S * R^-1 * (p - center)
        let a = sx * c;
        let b = -sy * s;
        let cc = sx * s;
        let d = sy * c;
        let tx = -(a * cx + cc * cy);
        let ty = -(b * cx + d * cy);
        [
            a as f32, b as f32, 0.0, 0.0, cc as f32, d as f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0,
            tx as f32, ty as f32, 0.0, 1.0,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn resolution_constraints() {
        let mut v = View::default();
        v.min_resolution = 1.0;
        v.set_resolution(0.1);
        assert_eq!(v.resolution(), 1.0);
        v.set_resolution(1e9);
        assert_eq!(v.resolution(), v.max_resolution);
    }

    #[test]
    fn center_extent_constraint() {
        let mut v = View::default();
        v.extent = Some([-10.0, -10.0, 10.0, 10.0]);
        v.set_center([50.0, -50.0]);
        assert_eq!(v.center(), [10.0, -10.0]);
    }

    #[test]
    fn zoom_roundtrip() {
        let mut v = View::default();
        v.set_zoom(4.0);
        assert!(close(v.zoom(), 4.0));
    }

    #[test]
    fn pan_moves_opposite() {
        let mut v = View::new([0.0, 0.0], 2.0);
        v.pan_pixels(10.0, 0.0);
        assert_eq!(v.center(), [-20.0, 0.0]);
        v.pan_pixels(0.0, 5.0);
        assert_eq!(v.center(), [-20.0, 10.0]);
    }

    #[test]
    fn zoom_at_keeps_point() {
        let mut v = View::new([100.0, 200.0], 10.0);
        let before = v.pixel_to_coordinate(300.0, 100.0, 800.0, 600.0);
        v.zoom_at(2.0, 300.0, 100.0, 800.0, 600.0);
        let after = v.pixel_to_coordinate(300.0, 100.0, 800.0, 600.0);
        assert!(close(before[0], after[0]) && close(before[1], after[1]));
        assert!(close(v.resolution(), 5.0));
    }

    #[test]
    fn extent_unrotated() {
        let v = View::new([0.0, 0.0], 1.0);
        assert_eq!(v.calculate_extent(100.0, 50.0), [-50.0, -25.0, 50.0, 25.0]);
    }

    #[test]
    fn clip_matrix_center_maps_to_origin() {
        let v = View::new([10.0, 20.0], 2.0);
        let m = v.clip_matrix(100.0, 100.0);
        let x = m[0] * 10.0 + m[4] * 20.0 + m[12];
        let y = m[1] * 10.0 + m[5] * 20.0 + m[13];
        assert!(x.abs() < 1e-6 && y.abs() < 1e-6);
        // one pixel to the right maps to 2/w in clip space
        let x1 = m[0] * 12.0 + m[4] * 20.0 + m[12];
        assert!((x1 - 0.02).abs() < 1e-6);
    }
}
