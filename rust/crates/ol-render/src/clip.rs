//! Per-frame draw options of one layer (pure data, no GPU): hidden by the
//! in-view test, scissor rectangle of the layer `extent`, and the
//! `background` color painted under the layer.

/// How the renderer draws one layer this frame. The default draws the
/// layer unrestricted with no background.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayerClip {
    /// Draw nothing (layer out of its resolution/zoom range, or its extent
    /// is off screen).
    pub hidden: bool,
    /// Scissor rectangle `[x, y, w, h]` in framebuffer pixels, origin at the
    /// top left, already clamped to the framebuffer.
    pub scissor: Option<[u32; 4]>,
    /// Layer extent `[minx, miny, maxx, maxy]` in map units, used to paint
    /// the background exactly (also when the view is rotated).
    pub extent: Option<[f64; 4]>,
    /// Straight RGBA painted under the layer (inside the extent). Tile and
    /// vector tile layers only.
    pub background: Option<[f32; 4]>,
}

/// Two triangles covering `extent` as `[x, y]` pairs.
pub fn extent_quad(e: &[f64; 4]) -> [[f32; 2]; 6] {
    let p = |x: f64, y: f64| [x as f32, y as f32];
    [
        p(e[0], e[3]),
        p(e[0], e[1]),
        p(e[2], e[3]),
        p(e[2], e[3]),
        p(e[0], e[1]),
        p(e[2], e[1]),
    ]
}

/// Premultiplied color of `c` scaled by `opacity` (0..=1).
pub fn premultiplied(c: [f32; 4], opacity: f32) -> [f32; 4] {
    let a = c[3] * opacity.clamp(0.0, 1.0);
    [c[0] * a, c[1] * a, c[2] * a, a]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_unrestricted() {
        let c = LayerClip::default();
        assert!(!c.hidden && c.scissor.is_none() && c.background.is_none());
    }

    #[test]
    fn premultiply_scales_alpha() {
        assert_eq!(
            premultiplied([1.0, 0.5, 0.0, 0.5], 0.5),
            [0.25, 0.125, 0.0, 0.25]
        );
        assert_eq!(premultiplied([1.0, 1.0, 1.0, 1.0], 2.0)[3], 1.0);
    }

    #[test]
    fn quad_covers_extent() {
        let q = extent_quad(&[0.0, 1.0, 2.0, 3.0]);
        assert_eq!(q[0], [0.0, 3.0]);
        assert_eq!(q[5], [2.0, 1.0]);
    }
}
