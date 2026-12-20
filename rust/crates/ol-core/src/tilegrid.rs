//! Tile grid for the XYZ scheme in EPSG:3857.
use crate::array::linear_find_nearest;
use crate::extent::Extent;
use crate::Coordinate;

pub const WORLD_HALF: f64 = 20037508.342789244;
pub const WORLD_EXTENT: Extent = [-WORLD_HALF, -WORLD_HALF, WORLD_HALF, WORLD_HALF];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileCoord {
    pub z: u32,
    pub x: u32,
    pub y: u32,
}

/// Inclusive range of tile x/y indices at one zoom level (cf. `ol/TileRange.js`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileRange {
    pub min_x: i64,
    pub max_x: i64,
    pub min_y: i64,
    pub max_y: i64,
}

impl TileRange {
    pub fn new(min_x: i64, max_x: i64, min_y: i64, max_y: i64) -> Self {
        Self {
            min_x,
            max_x,
            min_y,
            max_y,
        }
    }
    pub fn contains(&self, t: TileCoord) -> bool {
        self.contains_xy(t.x as i64, t.y as i64)
    }
    pub fn contains_xy(&self, x: i64, y: i64) -> bool {
        self.min_x <= x && x <= self.max_x && self.min_y <= y && y <= self.max_y
    }
    pub fn contains_tile_range(&self, o: &TileRange) -> bool {
        self.min_x <= o.min_x
            && o.max_x <= self.max_x
            && self.min_y <= o.min_y
            && o.max_y <= self.max_y
    }
    pub fn extend(&mut self, o: &TileRange) {
        self.min_x = self.min_x.min(o.min_x);
        self.max_x = self.max_x.max(o.max_x);
        self.min_y = self.min_y.min(o.min_y);
        self.max_y = self.max_y.max(o.max_y);
    }
    pub fn width(&self) -> i64 {
        self.max_x - self.min_x + 1
    }
    pub fn height(&self) -> i64 {
        self.max_y - self.min_y + 1
    }
    pub fn size(&self) -> [i64; 2] {
        [self.width(), self.height()]
    }
    pub fn intersects(&self, o: &TileRange) -> bool {
        self.min_x <= o.max_x
            && self.max_x >= o.min_x
            && self.min_y <= o.max_y
            && self.max_y >= o.min_y
    }
}

/// Options for `TileGrid::create_xyz` (cf. `ol/tilegrid.js` `createXYZ`).
#[derive(Clone, Debug)]
pub struct XyzOptions {
    pub extent: Extent,
    pub max_zoom: u32,
    pub min_zoom: u32,
    pub tile_size: u32,
    /// Zoom factor between levels.
    pub zoom_factor: f64,
}

impl Default for XyzOptions {
    fn default() -> Self {
        Self {
            extent: WORLD_EXTENT,
            max_zoom: 42,
            min_zoom: 0,
            tile_size: 256,
            zoom_factor: 2.0,
        }
    }
}

/// Tile grid with its origin at the top-left corner of `extent` and tile y
/// growing downward (XYZ scheme).
#[derive(Clone, Debug)]
pub struct TileGrid {
    pub extent: Extent,
    /// Top-left corner of tile (0, 0); tile y grows downward from it.
    pub origin: Coordinate,
    pub tile_size: u32,
    pub min_zoom: u32,
    pub max_zoom: u32,
    resolutions: Vec<f64>,
}

impl TileGrid {
    pub fn xyz(max_zoom: u32) -> Self {
        Self::create_xyz(XyzOptions {
            max_zoom,
            ..Default::default()
        })
    }

    pub fn create_xyz(o: XyzOptions) -> Self {
        let w = o.extent[2] - o.extent[0];
        let h = o.extent[3] - o.extent[1];
        let max_res = w.max(h) / o.tile_size as f64;
        let resolutions = (0..=o.max_zoom)
            .map(|z| max_res / o.zoom_factor.powi(z as i32))
            .collect();
        Self {
            extent: o.extent,
            origin: [o.extent[0], o.extent[3]],
            tile_size: o.tile_size,
            min_zoom: o.min_zoom,
            max_zoom: o.max_zoom,
            resolutions,
        }
    }

    /// Default grid of a projection with the given `extent` (cf.
    /// `ol/tilegrid.js` `createForProjection`): origin at the top-left of
    /// the extent, zoom 0 resolution `max(width, height) / tile_size`.
    pub fn for_extent(extent: Extent, max_zoom: u32, min_zoom: u32, tile_size: u32) -> Self {
        Self::create_xyz(XyzOptions {
            extent,
            max_zoom,
            min_zoom: min_zoom.min(max_zoom),
            tile_size: tile_size.max(1),
            zoom_factor: 2.0,
        })
    }

    /// Grid with an explicit top-left `origin`, `resolutions` (descending,
    /// zoom 0 first), `tile_size` and optional `extent`. Without an extent
    /// the grid covers the area of one zoom 0 tile below/right of `origin`
    /// at the coarsest resolution.
    pub fn with_origin(
        origin: Coordinate,
        extent: Option<Extent>,
        tile_size: u32,
        resolutions: Vec<f64>,
        min_zoom: u32,
    ) -> Self {
        let tile_size = tile_size.max(1);
        let extent = extent.unwrap_or_else(|| {
            let w = tile_size as f64 * resolutions.first().copied().unwrap_or(1.0);
            [origin[0], origin[1] - w, origin[0] + w, origin[1]]
        });
        let max_zoom = resolutions.len().saturating_sub(1) as u32;
        Self {
            extent,
            origin,
            tile_size,
            min_zoom: min_zoom.min(max_zoom),
            max_zoom,
            resolutions,
        }
    }

    /// Grid with explicit resolutions (sorted descending), zoom 0 first.
    pub fn with_resolutions(extent: Extent, tile_size: u32, resolutions: Vec<f64>) -> Self {
        let max_zoom = resolutions.len().saturating_sub(1) as u32;
        Self {
            extent,
            origin: [extent[0], extent[3]],
            tile_size,
            min_zoom: 0,
            max_zoom,
            resolutions,
        }
    }

    pub fn resolutions(&self) -> &[f64] {
        &self.resolutions
    }

    /// Resolution (map units per pixel) at integer zoom `z`.
    pub fn resolution(&self, z: u32) -> f64 {
        self.resolutions[z as usize]
    }

    pub fn origin(&self) -> Coordinate {
        self.origin
    }

    /// Nearest zoom for a resolution, clamped to `min_zoom..=max_zoom`.
    pub fn zoom_for_resolution(&self, res: f64) -> u32 {
        let i = linear_find_nearest(&self.resolutions, res, 0) as u32;
        i.clamp(self.min_zoom, self.max_zoom)
    }

    /// Fractional zoom for a resolution, interpolated in log space.
    pub fn fractional_zoom_for_resolution(&self, res: f64) -> f64 {
        let r = &self.resolutions;
        let n = r.len();
        if n == 1 || res >= r[0] {
            return if res >= r[0] {
                self.min_zoom as f64
            } else {
                0.0
            };
        }
        if res <= r[n - 1] {
            return (n - 1) as f64;
        }
        let i = (1..n).find(|&i| r[i] <= res).unwrap();
        i as f64 - 1.0 + (r[i - 1] / res).ln() / (r[i - 1] / r[i]).ln()
    }

    /// Extent of a tile. Tile y grows downward (XYZ).
    pub fn tile_extent(&self, t: TileCoord) -> Extent {
        let size = self.tile_size as f64 * self.resolution(t.z);
        let minx = self.origin[0] + t.x as f64 * size;
        let maxy = self.origin[1] - t.y as f64 * size;
        [minx, maxy - size, minx + size, maxy]
    }

    /// Center of a tile.
    pub fn tile_coord_center(&self, t: TileCoord) -> Coordinate {
        crate::extent::get_center(&self.tile_extent(t))
    }

    /// Number of tiles `[columns, rows]` at zoom `z`.
    pub fn full_tile_range(&self, z: u32) -> TileRange {
        let size = self.tile_size as f64 * self.resolution(z);
        let cols = ((self.extent[2] - self.origin[0]) / size).ceil() as i64;
        let rows = ((self.origin[1] - self.extent[1]) / size).ceil() as i64;
        TileRange::new(0, cols - 1, 0, rows - 1)
    }

    /// Tile containing `c` at zoom `z`. Points on a tile edge belong to the
    /// tile to the right / below (`reverse` flips this to left / above).
    /// The result is not clipped to the grid, so x and y can be out of range.
    pub fn tile_for_coordinate_and_z(&self, c: Coordinate, z: u32, reverse: bool) -> (i64, i64) {
        self.tile_for_coordinate_and_resolution(c, self.resolution(z), reverse)
    }

    pub fn tile_for_coordinate_and_resolution(
        &self,
        c: Coordinate,
        res: f64,
        reverse: bool,
    ) -> (i64, i64) {
        let size = self.tile_size as f64 * res;
        let fx = (c[0] - self.origin[0]) / size;
        let fy = (self.origin[1] - c[1]) / size;
        let f = |v: f64| if reverse { v.ceil() - 1.0 } else { v.floor() };
        (f(fx) as i64, f(fy) as i64)
    }

    /// Tile range covering `extent` at zoom `z`, not clipped to the grid.
    pub fn tile_range_for_extent_and_z(&self, extent: &Extent, z: u32) -> TileRange {
        let (min_x, min_y) = self.tile_for_coordinate_and_z([extent[0], extent[3]], z, false);
        let (max_x, max_y) = self.tile_for_coordinate_and_z([extent[2], extent[1]], z, true);
        TileRange::new(min_x, max_x, min_y, max_y)
    }

    /// Tiles at zoom `z` covering `extent`, clipped to the grid.
    pub fn tiles_in_extent(&self, extent: &Extent, z: u32) -> Vec<TileCoord> {
        let full = self.full_tile_range(z);
        let size = self.tile_size as f64 * self.resolution(z);
        let cl = |v: f64, max: i64| (v.floor() as i64).clamp(0, max);
        let x0 = cl((extent[0] - self.origin[0]) / size, full.max_x);
        let x1 = cl((extent[2] - self.origin[0]) / size, full.max_x);
        let y0 = cl((self.origin[1] - extent[3]) / size, full.max_y);
        let y1 = cl((self.origin[1] - extent[1]) / size, full.max_y);
        let mut out = Vec::new();
        for y in y0..=y1 {
            for x in x0..=x1 {
                out.push(TileCoord {
                    z,
                    x: x as u32,
                    y: y as u32,
                });
            }
        }
        out
    }
}

/// Expand an XYZ url template: `{z}`, `{x}`, `{y}`, `{-y}` (TMS row) and
/// one `{a-c}` / `{1-3}` range, from which a server is chosen by tile.
pub fn expand_url(template: &str, t: TileCoord) -> String {
    let tms_y = (1i64 << t.z.min(62)) - 1 - t.y as i64;
    let mut s = template
        .replace("{z}", &t.z.to_string())
        .replace("{x}", &t.x.to_string())
        .replace("{-y}", &tms_y.to_string())
        .replace("{y}", &t.y.to_string());
    if let Some((start, end, a, b)) = find_range(&s) {
        let n = (b as u32 - a as u32) + 1;
        let pick = (t.x.wrapping_add(t.y)) % n;
        let c = char::from_u32(a as u32 + pick).unwrap_or(a);
        s.replace_range(start..end, &c.to_string());
    }
    s
}

/// `{a-c}` or `{0-3}` (single characters, ascending): byte range and ends.
fn find_range(s: &str) -> Option<(usize, usize, char, char)> {
    let mut from = 0;
    while let Some(i) = s[from..].find('{') {
        let start = from + i;
        let rest = &s[start..];
        let end = rest.find('}')? + start + 1;
        let inner: Vec<char> = s[start + 1..end - 1].chars().collect();
        if inner.len() == 3
            && inner[1] == '-'
            && inner[0].is_ascii_alphanumeric()
            && inner[2].is_ascii_alphanumeric()
            && inner[0] <= inner[2]
        {
            return Some((start, end, inner[0], inner[2]));
        }
        from = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolutions() {
        let g = TileGrid::xyz(19);
        assert!((g.resolution(0) - 156543.03392804097).abs() < 1e-6);
        assert_eq!(g.zoom_for_resolution(g.resolution(5)), 5);
        assert_eq!(g.zoom_for_resolution(1e-9), 19);
        assert_eq!(g.zoom_for_resolution(1e9), 0);
    }

    #[test]
    fn extents() {
        let g = TileGrid::xyz(19);
        assert_eq!(g.tile_extent(TileCoord { z: 0, x: 0, y: 0 }), WORLD_EXTENT);
        let e = g.tile_extent(TileCoord { z: 1, x: 1, y: 0 });
        assert_eq!(e, [0.0, 0.0, WORLD_HALF, WORLD_HALF]);
    }

    #[test]
    fn coverage() {
        let g = TileGrid::xyz(19);
        assert_eq!(g.tiles_in_extent(&WORLD_EXTENT, 1).len(), 4);
        let t = g.tiles_in_extent(&[1.0, 1.0, 2.0, 2.0], 2);
        assert_eq!(t, vec![TileCoord { z: 2, x: 2, y: 1 }]);
    }

    #[test]
    fn create_xyz_options() {
        let g = TileGrid::create_xyz(XyzOptions {
            max_zoom: 3,
            tile_size: 512,
            ..Default::default()
        });
        assert_eq!(g.resolutions().len(), 4);
        assert!((g.resolution(0) - 2.0 * WORLD_HALF / 512.0).abs() < 1e-9);
        assert!((g.resolution(1) * 2.0 - g.resolution(0)).abs() < 1e-9);
        let w = TileGrid::create_xyz(XyzOptions {
            extent: [0.0, 0.0, 100.0, 50.0],
            max_zoom: 1,
            tile_size: 10,
            ..Default::default()
        });
        assert_eq!(w.resolution(0), 10.0);
    }

    #[test]
    fn explicit_resolutions_and_fractional_zoom() {
        let g = TileGrid::with_resolutions([0.0, 0.0, 1000.0, 1000.0], 100, vec![10.0, 5.0, 1.0]);
        assert_eq!(g.zoom_for_resolution(4.0), 1);
        assert_eq!(g.zoom_for_resolution(100.0), 0);
        assert_eq!(g.zoom_for_resolution(0.1), 2);
        assert_eq!(g.fractional_zoom_for_resolution(10.0), 0.0);
        assert_eq!(g.fractional_zoom_for_resolution(1.0), 2.0);
        let z = g.fractional_zoom_for_resolution(
            (10.0f64 * 5.0).sqrt() / 1.0 * 0.0 + (10.0f64 * 5.0).sqrt(),
        );
        assert!((z - 0.5).abs() < 1e-9);
    }

    #[test]
    fn grid_for_non_mercator_extents() {
        // EPSG:4326: 360 x 180 degrees, zoom 0 resolution 360 / 256.
        let g = TileGrid::for_extent([-180.0, -90.0, 180.0, 90.0], 5, 0, 256);
        assert!((g.resolution(0) - 360.0 / 256.0).abs() < 1e-12);
        assert_eq!(g.origin(), [-180.0, 90.0]);
        // Zoom 0 is 1 column x 1 row of 256px at 1.40625 deg: rows cover 180 only.
        assert_eq!(g.full_tile_range(0), TileRange::new(0, 0, 0, 0));
        assert_eq!(g.full_tile_range(1), TileRange::new(0, 1, 0, 0));
        let e = g.tile_extent(TileCoord { z: 1, x: 1, y: 0 });
        assert_eq!(e, [0.0, -90.0, 180.0, 90.0]);
        // EPSG:27700-like extent, not symmetric about 0.
        let ext = [-238375.0, 0.0, 900000.0, 1376256.0];
        let g = TileGrid::for_extent(ext, 4, 0, 256);
        assert!((g.resolution(0) - 1376256.0 / 256.0).abs() < 1e-9);
        assert_eq!(g.origin(), [-238375.0, 1376256.0]);
        let t = g.tile_for_coordinate_and_z([-238374.0, 1376255.0], 3, false);
        assert_eq!(t, (0, 0));
    }

    #[test]
    fn explicit_origin_grid() {
        let g = TileGrid::with_origin([100.0, 500.0], None, 100, vec![4.0, 2.0, 1.0], 0);
        assert_eq!(g.extent, [100.0, 100.0, 500.0, 500.0]);
        assert_eq!(
            g.tile_extent(TileCoord { z: 1, x: 1, y: 1 }),
            [300.0, 100.0, 500.0, 300.0]
        );
        let g = TileGrid::with_origin(
            [0.0, 1000.0],
            Some([0.0, 0.0, 1000.0, 1000.0]),
            100,
            vec![10.0, 5.0],
            1,
        );
        assert_eq!(g.min_zoom, 1);
        assert_eq!(g.full_tile_range(1), TileRange::new(0, 1, 0, 1));
        assert_eq!(g.tiles_in_extent(&[0.0, 501.0, 499.0, 1000.0], 1).len(), 1);
    }

    #[test]
    fn coordinate_to_tile() {
        let g = TileGrid::xyz(5);
        assert_eq!(
            g.tile_for_coordinate_and_z([-WORLD_HALF + 1.0, WORLD_HALF - 1.0], 2, false),
            (0, 0)
        );
        assert_eq!(g.tile_for_coordinate_and_z([1.0, -1.0], 1, false), (1, 1));
        assert_eq!(g.tile_for_coordinate_and_z([0.0, 0.0], 1, false), (1, 1));
        assert_eq!(g.tile_for_coordinate_and_z([0.0, 0.0], 1, true), (0, 0));
        assert_eq!(
            g.tile_for_coordinate_and_z([-WORLD_HALF - 1.0, 0.0], 1, false)
                .0,
            -1
        );
    }

    #[test]
    fn tile_ranges() {
        let g = TileGrid::xyz(5);
        assert_eq!(g.full_tile_range(2), TileRange::new(0, 3, 0, 3));
        assert_eq!(
            g.tile_range_for_extent_and_z(&WORLD_EXTENT, 1),
            TileRange::new(0, 1, 0, 1)
        );
        let r = g.tile_range_for_extent_and_z(&[0.0, 0.0, WORLD_HALF, WORLD_HALF], 1);
        assert_eq!(r, TileRange::new(1, 1, 0, 0));
        assert_eq!(r.size(), [1, 1]);
        let mut a = TileRange::new(1, 2, 1, 2);
        assert!(a.contains_xy(2, 1));
        assert!(!a.contains(TileCoord { z: 0, x: 3, y: 1 }));
        assert!(a.intersects(&TileRange::new(2, 5, 2, 5)));
        assert!(!a.intersects(&TileRange::new(3, 5, 3, 5)));
        a.extend(&TileRange::new(0, 0, 0, 0));
        assert_eq!(a, TileRange::new(0, 2, 0, 2));
        assert!(a.contains_tile_range(&TileRange::new(1, 1, 1, 1)));
    }

    #[test]
    fn tile_center() {
        let g = TileGrid::xyz(5);
        let c = g.tile_coord_center(TileCoord { z: 1, x: 1, y: 0 });
        assert_eq!(c, [WORLD_HALF / 2.0, WORLD_HALF / 2.0]);
    }

    #[test]
    fn url() {
        let u = expand_url("https://x/{z}/{x}/{y}.png", TileCoord { z: 3, x: 4, y: 5 });
        assert_eq!(u, "https://x/3/4/5.png");
    }

    #[test]
    fn url_tms_and_server_range() {
        let t = TileCoord { z: 3, x: 4, y: 5 };
        assert_eq!(
            expand_url("https://x/{z}/{x}/{-y}.png", t),
            "https://x/3/4/2.png"
        );
        assert_eq!(
            expand_url("https://{a-c}.x/{z}/{x}/{y}", t),
            "https://a.x/3/4/5"
        );
        let t2 = TileCoord { z: 3, x: 5, y: 5 };
        assert_eq!(expand_url("https://{a-c}.x/{x}", t2), "https://b.x/5");
        assert_eq!(expand_url("https://s{1-2}.x/{x}", t2), "https://s1.x/5");
        assert_eq!(expand_url("https://x/{z}", t), "https://x/3");
    }
}
