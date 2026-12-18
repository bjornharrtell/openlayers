//! Pure logic for the cached vector overlay: the view-to-quad transform
//! and the settle (debounce) decision. No GPU; native-testable.

/// View state an overlay was (or is to be) drawn for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewState {
    pub center: [f64; 2],
    pub resolution: f64,
    pub rotation: f64,
}

/// Column-major 4x4 matrix (as used by the WGSL `mat4x4`) that maps the
/// overlay quad, given in clip space of the view it was rasterized for
/// (`raster`), to clip space of the `current` view. Viewport is `w` x `h`
/// device pixels. Returns identity for a zero-sized viewport or a
/// non-positive resolution.
pub fn overlay_matrix(raster: &ViewState, current: &ViewState, w: f64, h: f64) -> [f32; 16] {
    const ID: [f32; 16] = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    if w <= 0.0 || h <= 0.0 || raster.resolution <= 0.0 || current.resolution <= 0.0 {
        return ID;
    }
    // Map -> pixel is P = M(theta) * (map - center) / res with
    // M = [[c, s], [s, -c]], which is its own inverse.
    let (sr, cr) = raster.rotation.sin_cos();
    let (sc, cc) = current.rotation.sin_cos();
    let k = raster.resolution / current.resolution;
    // A = k * Mc * Mr
    let a00 = k * (cc * cr + sc * sr);
    let a01 = k * (cc * sr - sc * cr);
    let a10 = k * (sc * cr - cc * sr);
    let a11 = k * (sc * sr + cc * cr);
    // Translation in pixels: Mc * (cr_center - cc_center) / res_c
    let dx = (raster.center[0] - current.center[0]) / current.resolution;
    let dy = (raster.center[1] - current.center[1]) / current.resolution;
    let tx = cc * dx + sc * dy;
    let ty = sc * dx - cc * dy;
    // Clip x = 2px/w - 1, clip y = 1 - 2py/h.
    let m00 = a00;
    let m01 = -a01 * h / w;
    let m10 = -a10 * w / h;
    let m11 = a11;
    let ox = 2.0 * tx / w;
    let oy = -2.0 * ty / h;
    let mut m = ID;
    m[0] = m00 as f32;
    m[1] = m10 as f32;
    m[4] = m01 as f32;
    m[5] = m11 as f32;
    m[12] = ox as f32;
    m[13] = oy as f32;
    m
}

/// Debounce for re-rasterization.
#[derive(Debug, Default)]
pub struct Settle {
    raster_key: Option<[f64; 6]>,
    last_key: Option<[f64; 6]>,
    last_change_ms: f64,
}

/// Quiet time after the last view change before re-rasterizing.
pub const SETTLE_MS: f64 = 120.0;

impl Settle {
    /// Decide whether to rasterize now. `key` is (center x, y, resolution,
    /// rotation, w, h). Rasterizes immediately when nothing was drawn yet,
    /// when `dirty` (data/style), or when the size changed; otherwise only
    /// once the view has been unchanged for `SETTLE_MS`.
    pub fn should_rasterize(&mut self, key: [f64; 6], now_ms: f64, dirty: bool) -> bool {
        if self.last_key != Some(key) {
            self.last_key = Some(key);
            self.last_change_ms = now_ms;
        }
        let size_changed = self
            .raster_key
            .is_none_or(|r| r[4] != key[4] || r[5] != key[5]);
        let go = dirty
            || size_changed
            || (self.raster_key != Some(key) && now_ms - self.last_change_ms >= SETTLE_MS);
        if go {
            self.raster_key = Some(key);
        }
        go
    }

    /// True while the drawn overlay is stale for the last seen view, so the
    /// host should schedule another frame to let it settle.
    pub fn pending(&self) -> bool {
        self.raster_key != self.last_key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vs(c: [f64; 2], r: f64, rot: f64) -> ViewState {
        ViewState {
            center: c,
            resolution: r,
            rotation: rot,
        }
    }

    fn apply(m: &[f32; 16], x: f32, y: f32) -> [f32; 2] {
        [m[0] * x + m[4] * y + m[12], m[1] * x + m[5] * y + m[13]]
    }

    fn near(a: [f32; 2], b: [f32; 2]) {
        assert!(
            (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4,
            "{a:?} vs {b:?}"
        );
    }

    #[test]
    fn identity_when_unchanged() {
        let v = vs([5.0, 7.0], 2.0, 0.3);
        let m = overlay_matrix(&v, &v, 200.0, 100.0);
        near(apply(&m, 0.5, -0.25), [0.5, -0.25]);
        near(apply(&m, -1.0, 1.0), [-1.0, 1.0]);
    }

    #[test]
    fn pan_moves_quad_opposite() {
        // Current center is 10 map units right: content shifts left 10 px
        // at res 1 in a 100 px wide view = -0.2 clip.
        let r = vs([0.0, 0.0], 1.0, 0.0);
        let c = vs([10.0, 0.0], 1.0, 0.0);
        let m = overlay_matrix(&r, &c, 100.0, 100.0);
        near(apply(&m, 0.0, 0.0), [-0.2, 0.0]);
        // Current center 10 up: content moves down in clip (-y).
        let c = vs([0.0, 10.0], 1.0, 0.0);
        let m = overlay_matrix(&r, &c, 100.0, 100.0);
        near(apply(&m, 0.0, 0.0), [0.0, -0.2]);
    }

    #[test]
    fn zoom_in_scales_up() {
        let r = vs([0.0, 0.0], 2.0, 0.0);
        let c = vs([0.0, 0.0], 1.0, 0.0);
        let m = overlay_matrix(&r, &c, 100.0, 50.0);
        near(apply(&m, 0.5, 0.5), [1.0, 1.0]);
    }

    #[test]
    fn matches_to_pixel_with_rotation() {
        // A map point drawn at raster pixel must land at its current pixel.
        let r = vs([100.0, 50.0], 2.0, 0.4);
        let c = vs([130.0, 20.0], 1.5, 0.9);
        let (w, h) = (300.0f64, 200.0f64);
        let pix = |v: &ViewState, p: [f64; 2]| {
            let (s, co) = v.rotation.sin_cos();
            let a = (p[0] - v.center[0]) / v.resolution;
            let b = (p[1] - v.center[1]) / v.resolution;
            [w / 2.0 + co * a + s * b, h / 2.0 + s * a - co * b]
        };
        let ndc = |p: [f64; 2]| [(2.0 * p[0] / w - 1.0) as f32, (1.0 - 2.0 * p[1] / h) as f32];
        let p = [120.0, 70.0];
        let m = overlay_matrix(&r, &c, w, h);
        near(
            apply(&m, ndc(pix(&r, p))[0], ndc(pix(&r, p))[1]),
            ndc(pix(&c, p)),
        );
    }

    #[test]
    fn degenerate_is_identity() {
        let v = vs([0.0, 0.0], 1.0, 0.0);
        let m = overlay_matrix(&v, &v, 0.0, 10.0);
        assert_eq!(m[0], 1.0);
        assert_eq!(m[12], 0.0);
    }

    #[test]
    fn settle_debounces() {
        let mut s = Settle::default();
        let k = |x: f64| [x, 0.0, 1.0, 0.0, 100.0, 100.0];
        assert!(s.should_rasterize(k(0.0), 0.0, false)); // first draw
        assert!(!s.should_rasterize(k(1.0), 10.0, false)); // moving
        assert!(s.pending());
        assert!(!s.should_rasterize(k(2.0), 100.0, false));
        assert!(!s.should_rasterize(k(2.0), 200.0, false)); // 100 ms quiet
        assert!(s.should_rasterize(k(2.0), 221.0, false)); // settled
        assert!(!s.pending());
        assert!(!s.should_rasterize(k(2.0), 500.0, false)); // nothing to do
    }

    #[test]
    fn dirty_and_resize_rasterize_now() {
        let mut s = Settle::default();
        let k = [0.0, 0.0, 1.0, 0.0, 100.0, 100.0];
        assert!(s.should_rasterize(k, 0.0, false));
        assert!(s.should_rasterize(k, 1.0, true));
        let k2 = [5.0, 0.0, 1.0, 0.0, 120.0, 100.0];
        assert!(s.should_rasterize(k2, 2.0, false));
    }
}
