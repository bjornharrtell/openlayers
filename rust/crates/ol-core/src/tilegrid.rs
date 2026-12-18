//! Tile grid for the XYZ scheme in EPSG:3857.
use crate::extent::Extent;

pub const WORLD_HALF: f64 = 20037508.342789244;
pub const WORLD_EXTENT: Extent = [-WORLD_HALF, -WORLD_HALF, WORLD_HALF, WORLD_HALF];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileCoord {
    pub z: u32,
    pub x: u32,
    pub y: u32,
}

#[derive(Clone, Debug)]
pub struct TileGrid {
    pub extent: Extent,
    pub tile_size: u32,
    pub max_zoom: u32,
}

impl TileGrid {
    pub fn xyz(max_zoom: u32) -> Self {
        Self {
            extent: WORLD_EXTENT,
            tile_size: 256,
            max_zoom,
        }
    }

    /// Resolution (map units per pixel) at integer zoom `z`.
    pub fn resolution(&self, z: u32) -> f64 {
        (self.extent[2] - self.extent[0]) / self.tile_size as f64 / (1u64 << z) as f64
    }

    /// Nearest zoom for a resolution, clamped to `0..=max_zoom`.
    pub fn zoom_for_resolution(&self, res: f64) -> u32 {
        let z = (self.resolution(0) / res).log2().round();
        z.clamp(0.0, self.max_zoom as f64) as u32
    }

    /// Extent of a tile. Tile y grows downward (XYZ).
    pub fn tile_extent(&self, t: TileCoord) -> Extent {
        let size = self.tile_size as f64 * self.resolution(t.z);
        let minx = self.extent[0] + t.x as f64 * size;
        let maxy = self.extent[3] - t.y as f64 * size;
        [minx, maxy - size, minx + size, maxy]
    }

    /// Tiles at zoom `z` covering `extent`, clipped to the grid.
    pub fn tiles_in_extent(&self, extent: &Extent, z: u32) -> Vec<TileCoord> {
        let n = 1i64 << z;
        let size = self.tile_size as f64 * self.resolution(z);
        let cl = |v: f64| (v.floor() as i64).clamp(0, n - 1);
        let x0 = cl((extent[0] - self.extent[0]) / size);
        let x1 = cl((extent[2] - self.extent[0]) / size);
        let y0 = cl((self.extent[3] - extent[3]) / size);
        let y1 = cl((self.extent[3] - extent[1]) / size);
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

pub fn expand_url(template: &str, t: TileCoord) -> String {
    template
        .replace("{z}", &t.z.to_string())
        .replace("{x}", &t.x.to_string())
        .replace("{y}", &t.y.to_string())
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
    fn url() {
        let u = expand_url("https://x/{z}/{x}/{y}.png", TileCoord { z: 3, x: 4, y: 5 });
        assert_eq!(u, "https://x/3/4/5.png");
    }
}
