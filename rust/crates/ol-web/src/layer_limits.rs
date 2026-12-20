//! Layer options that decide what is drawn (pure logic, native tests):
//! the in-view test of `ol/layer/Layer.js`, extent intersection for tiles
//! and images, the scissor rectangle of a layer `extent`, and the
//! `background` option.
//!
//! Rotation: the scissor is a framebuffer rectangle. For a rotated view the
//! scissor is the bounding box of the rotated extent (so content may show
//! outside the extent in the corners); the background quad is exact. The
//! axis-aligned case (rotation 0) is exact.
use ol_core::extent::Extent;
use ol_core::tilegrid::{TileCoord, TileGrid};
use ol_core::view::View;
use std::rc::Rc;

/// `minResolution` / `maxResolution` / `minZoom` / `maxZoom` / `extent` of
/// a layer. Defaults: no limits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerLimits {
    pub min_resolution: f64,
    pub max_resolution: f64,
    pub min_zoom: f64,
    pub max_zoom: f64,
    pub extent: Option<Extent>,
}

impl Default for LayerLimits {
    fn default() -> Self {
        Self {
            min_resolution: 0.0,
            max_resolution: f64::INFINITY,
            min_zoom: f64::NEG_INFINITY,
            max_zoom: f64::INFINITY,
            extent: None,
        }
    }
}

/// `Layer.js` `inView`: visible, `minResolution <= resolution <
/// maxResolution` and `minZoom < zoom <= maxZoom`. `zoom` is the view zoom
/// (`View::zoom`, base 2 from the view's max resolution).
pub fn in_view(visible: bool, l: &LayerLimits, resolution: f64, zoom: f64) -> bool {
    if !visible {
        return false;
    }
    if resolution < l.min_resolution || resolution >= l.max_resolution {
        return false;
    }
    zoom > l.min_zoom && zoom <= l.max_zoom
}

/// Whether tile extent `t` overlaps the layer extent with a non-zero area
/// (tiles that only touch the edge draw nothing inside it).
pub fn extent_overlaps(t: &Extent, layer: &Extent) -> bool {
    t[0] < layer[2] && t[2] > layer[0] && t[1] < layer[3] && t[3] > layer[1]
}

/// Keep the tiles that overlap `extent` (all when `None`).
pub fn filter_tiles(
    grid: &TileGrid,
    tiles: Vec<TileCoord>,
    extent: Option<&Extent>,
) -> Vec<TileCoord> {
    match extent {
        None => tiles,
        Some(e) => tiles
            .into_iter()
            .filter(|t| extent_overlaps(&grid.tile_extent(*t), e))
            .collect(),
    }
}

/// The part of `view_extent` an image layer needs: its intersection with
/// the layer extent; `None` when they do not overlap.
pub fn image_request_extent(view_extent: &Extent, layer: Option<&Extent>) -> Option<Extent> {
    let Some(l) = layer else {
        return Some(*view_extent);
    };
    if !extent_overlaps(view_extent, l) {
        return None;
    }
    Some([
        view_extent[0].max(l[0]),
        view_extent[1].max(l[1]),
        view_extent[2].min(l[2]),
        view_extent[3].min(l[3]),
    ])
}

/// Hit-test gate: whether `coord` is inside the layer extent (always when
/// the layer has none).
pub fn coord_in_extent(extent: Option<&Extent>, coord: [f64; 2]) -> bool {
    extent.is_none_or(|e| ol_core::extent::contains_xy(e, coord[0], coord[1]))
}

/// Scissor `[x, y, w, h]` in framebuffer pixels (origin top left) covering
/// `extent` for a `css_w` x `css_h` viewport drawn into a `fb_w` x `fb_h`
/// framebuffer, clamped to it. `None` when nothing of it is on screen.
pub fn scissor_rect(view: &View, extent: &Extent, css: [f64; 2], fb: [u32; 2]) -> Option<[u32; 4]> {
    let (sx, sy) = (fb[0] as f64 / css[0], fb[1] as f64 / css[1]);
    let (mut x0, mut y0, mut x1, mut y1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for c in [
        [extent[0], extent[1]],
        [extent[2], extent[1]],
        [extent[2], extent[3]],
        [extent[0], extent[3]],
    ] {
        let p = view.coordinate_to_pixel(c, css[0], css[1]);
        x0 = x0.min(p[0] * sx);
        x1 = x1.max(p[0] * sx);
        y0 = y0.min(p[1] * sy);
        y1 = y1.max(p[1] * sy);
    }
    if !(x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite()) {
        return None;
    }
    // Round outwards so edge pixels are kept; clamp to the framebuffer.
    let (fw, fh) = (fb[0] as f64, fb[1] as f64);
    let (x0, x1) = (x0.floor().clamp(0.0, fw), x1.ceil().clamp(0.0, fw));
    let (y0, y1) = (y0.floor().clamp(0.0, fh), y1.ceil().clamp(0.0, fh));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some([x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
}

/// `background` option: nothing, a CSS color, or a function of the
/// resolution returning a CSS color (or nothing).
#[derive(Clone, Default)]
pub enum Background {
    #[default]
    None,
    Color(String),
    Func(Rc<dyn Fn(f64) -> Option<String>>),
}

impl Background {
    /// The straight RGBA to paint at `resolution`; `None` for no background
    /// or an unparsable color.
    pub fn resolve(&self, resolution: f64) -> Option<[f32; 4]> {
        let s = match self {
            Background::None => return None,
            Background::Color(c) => c.clone(),
            Background::Func(f) => f(resolution)?,
        };
        ol_render::style::parse_color(&s).ok()
    }
}

/// All stored layer options.
#[derive(Clone, Default)]
pub struct LayerOpts {
    pub limits: LayerLimits,
    pub background: Background,
    /// `className`: stored only (all layers share the map canvas).
    pub class_name: String,
    /// `preload`: stored only (tiles of lower zooms are always used as
    /// fallbacks, never preloaded further).
    pub preload: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_view_resolution_range() {
        let l = LayerLimits {
            min_resolution: 10.0,
            max_resolution: 100.0,
            ..Default::default()
        };
        assert!(!in_view(true, &l, 9.9, 5.0));
        assert!(in_view(true, &l, 10.0, 5.0));
        assert!(in_view(true, &l, 99.9, 5.0));
        assert!(!in_view(true, &l, 100.0, 5.0));
        assert!(!in_view(false, &LayerLimits::default(), 10.0, 5.0));
    }

    #[test]
    fn in_view_zoom_range() {
        let l = LayerLimits {
            min_zoom: 3.0,
            max_zoom: 6.0,
            ..Default::default()
        };
        assert!(!in_view(true, &l, 1.0, 3.0));
        assert!(in_view(true, &l, 1.0, 3.5));
        assert!(in_view(true, &l, 1.0, 6.0));
        assert!(!in_view(true, &l, 1.0, 6.1));
        assert!(in_view(true, &LayerLimits::default(), 1.0, -50.0));
    }

    #[test]
    fn zoom_from_view() {
        let mut v = View::default();
        v.set_zoom(4.0);
        let l = LayerLimits {
            min_zoom: 3.0,
            max_zoom: 4.0,
            ..Default::default()
        };
        assert!(in_view(true, &l, v.resolution(), v.zoom()));
        v.set_zoom(2.0);
        assert!(!in_view(true, &l, v.resolution(), v.zoom()));
    }

    #[test]
    fn overlap_needs_area() {
        let l = [0.0, 0.0, 10.0, 10.0];
        assert!(extent_overlaps(&[5.0, 5.0, 15.0, 15.0], &l));
        assert!(!extent_overlaps(&[10.0, 0.0, 20.0, 10.0], &l));
        assert!(!extent_overlaps(&[11.0, 0.0, 20.0, 10.0], &l));
    }

    #[test]
    fn tiles_filtered_by_extent() {
        let grid = TileGrid::for_extent(
            [
                -20037508.342789244,
                -20037508.342789244,
                20037508.342789244,
                20037508.342789244,
            ],
            5,
            0,
            256,
        );
        let all = grid.tiles_in_extent(&[-1.0e7, -1.0e7, 1.0e7, 1.0e7], 2);
        assert!(all.len() > 1);
        assert_eq!(filter_tiles(&grid, all.clone(), None), all);
        // Only the north-east quadrant of the world.
        let ne = [0.0, 0.0, 2.0e7, 2.0e7];
        let kept = filter_tiles(&grid, all.clone(), Some(&ne));
        assert!(!kept.is_empty() && kept.len() < all.len());
        for t in kept {
            assert!(extent_overlaps(&grid.tile_extent(t), &ne));
        }
    }

    #[test]
    fn image_extent_intersection() {
        let v = [0.0, 0.0, 10.0, 10.0];
        assert_eq!(image_request_extent(&v, None), Some(v));
        assert_eq!(
            image_request_extent(&v, Some(&[5.0, -5.0, 20.0, 5.0])),
            Some([5.0, 0.0, 10.0, 5.0])
        );
        assert_eq!(
            image_request_extent(&v, Some(&[20.0, 0.0, 30.0, 5.0])),
            None
        );
    }

    #[test]
    fn hit_gate() {
        assert!(coord_in_extent(None, [1e9, 1e9]));
        let e = [0.0, 0.0, 10.0, 10.0];
        assert!(coord_in_extent(Some(&e), [5.0, 5.0]));
        assert!(!coord_in_extent(Some(&e), [11.0, 5.0]));
    }

    fn view_at(center: [f64; 2], res: f64, rot: f64) -> View {
        let mut v = View::default();
        v.set_resolution(res);
        v.set_center(center);
        v.set_rotation(rot);
        v
    }

    #[test]
    fn scissor_axis_aligned() {
        // 200 x 100 css px, dpr 2, 1 unit per css px, center at origin.
        let v = view_at([0.0, 0.0], 1.0, 0.0);
        let r = scissor_rect(&v, &[-50.0, -25.0, 50.0, 25.0], [200.0, 100.0], [400, 200]);
        // css x 50..150, y 25..75 -> device 100..300, 50..150.
        assert_eq!(r, Some([100, 50, 200, 100]));
    }

    #[test]
    fn scissor_clamped_and_empty() {
        let v = view_at([0.0, 0.0], 1.0, 0.0);
        let r = scissor_rect(
            &v,
            &[-1000.0, -1000.0, 1000.0, 1000.0],
            [200.0, 100.0],
            [200, 100],
        );
        assert_eq!(r, Some([0, 0, 200, 100]));
        let off = scissor_rect(&v, &[500.0, 0.0, 600.0, 10.0], [200.0, 100.0], [200, 100]);
        assert_eq!(off, None);
    }

    #[test]
    fn scissor_rotated_is_bounding_box() {
        let v = view_at([0.0, 0.0], 1.0, std::f64::consts::FRAC_PI_2);
        let r = scissor_rect(&v, &[-50.0, -25.0, 50.0, 25.0], [200.0, 100.0], [200, 100]).unwrap();
        // Rotated by 90 degrees the 100 x 50 extent covers 50 x 100 px.
        assert_eq!(r[2], 50);
        assert_eq!(r[3], 100);
    }

    #[test]
    fn background_resolution() {
        assert_eq!(Background::None.resolve(1.0), None);
        assert_eq!(
            Background::Color("#ff0000".into()).resolve(1.0),
            Some([1.0, 0.0, 0.0, 1.0])
        );
        let f = Background::Func(Rc::new(|r| {
            (r > 10.0).then(|| "rgba(0,0,0,0.5)".to_string())
        }));
        assert_eq!(f.resolve(1.0), None);
        assert_eq!(f.resolve(20.0).map(|c| c[3]), Some(0.5));
        assert_eq!(Background::Color("nonsense!".into()).resolve(1.0), None);
    }
}
