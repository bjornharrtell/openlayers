//! Pure image-layer helpers (no GPU): the draw order shared with tile
//! layers and the quad of one image. Tile layers and image layers are
//! drawn in the same stage, below all vector layers, ordered by z-index.
use crate::tiles::{clamp_opacity, TileLayerSpec};
use ol_core::extent::Extent;

/// One image layer (`ol/layer/Image`) as the renderer sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageLayerSpec {
    pub id: u32,
    /// Clamped to `0..=1` when drawn.
    pub opacity: f32,
    pub visible: bool,
    /// Draw order key (lower first).
    pub z: i32,
    /// Number of tile layers (in the `set_tile_layers` list) that precede
    /// this layer in the map's layer order; breaks z ties so that tile and
    /// image layers keep their list order.
    pub after_tiles: usize,
}

/// An entry of the shared tile/image stage (index into the given lists).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Tile(usize),
    Image(usize),
}

/// Layers to draw, bottom first: visible layers with non-zero opacity
/// sorted by z; at equal z in map layer order (see `after_tiles`).
pub fn stage_order(tiles: &[TileLayerSpec], images: &[ImageLayerSpec]) -> Vec<Stage> {
    // (z, position, sub index, stage)
    let mut v: Vec<(i32, usize, usize, Stage)> = Vec::new();
    for (i, t) in tiles.iter().enumerate() {
        if t.visible && clamp_opacity(t.opacity) > 0.0 {
            v.push((t.z, 2 * i + 1, 0, Stage::Tile(i)));
        }
    }
    for (j, im) in images.iter().enumerate() {
        if im.visible && clamp_opacity(im.opacity) > 0.0 {
            v.push((im.z, 2 * im.after_tiles, j, Stage::Image(j)));
        }
    }
    v.sort_by_key(|e| (e.0, e.1, e.2));
    v.into_iter().map(|e| e.3).collect()
}

/// Two triangles covering `e`, as `[x, y, u, v]` (v = 0 at the top edge).
pub fn image_quad(e: &Extent) -> [[f32; 4]; 6] {
    let v = |x: f64, y: f64, u: f32, vv: f32| [x as f32, y as f32, u, vv];
    [
        v(e[0], e[3], 0.0, 0.0),
        v(e[0], e[1], 0.0, 1.0),
        v(e[2], e[3], 1.0, 0.0),
        v(e[2], e[3], 1.0, 0.0),
        v(e[0], e[1], 0.0, 1.0),
        v(e[2], e[1], 1.0, 1.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use ol_core::tilegrid::TileGrid;

    fn t(id: u32, z: i32) -> TileLayerSpec {
        TileLayerSpec {
            id,
            opacity: 1.0,
            visible: true,
            z,
            grid: TileGrid::xyz(5),
        }
    }
    fn im(id: u32, z: i32, after_tiles: usize) -> ImageLayerSpec {
        ImageLayerSpec {
            id,
            opacity: 1.0,
            visible: true,
            z,
            after_tiles,
        }
    }

    #[test]
    fn z_orders_tiles_and_images() {
        let tiles = [t(1, 0), t(2, 5)];
        let images = [im(10, 3, 1)];
        assert_eq!(
            stage_order(&tiles, &images),
            vec![Stage::Tile(0), Stage::Image(0), Stage::Tile(1)]
        );
    }

    #[test]
    fn ties_keep_layer_list_order() {
        // List: tile0, image0, tile1, image1, all z = 0.
        let tiles = [t(1, 0), t(2, 0)];
        let images = [im(10, 0, 1), im(11, 0, 2)];
        assert_eq!(
            stage_order(&tiles, &images),
            vec![
                Stage::Tile(0),
                Stage::Image(0),
                Stage::Tile(1),
                Stage::Image(1)
            ]
        );
        // List: image0, tile0, image1 (images first).
        let tiles = [t(1, 0)];
        let images = [im(10, 0, 0), im(11, 0, 1)];
        assert_eq!(
            stage_order(&tiles, &images),
            vec![Stage::Image(0), Stage::Tile(0), Stage::Image(1)]
        );
        // Two images at the same position keep their order.
        let images = [im(10, 0, 0), im(11, 0, 0)];
        assert_eq!(
            stage_order(&[], &images),
            vec![Stage::Image(0), Stage::Image(1)]
        );
    }

    #[test]
    fn hidden_and_transparent_are_skipped() {
        let mut a = im(1, 0, 0);
        a.visible = false;
        let mut b = im(2, 0, 0);
        b.opacity = 0.0;
        let mut c = t(3, 0);
        c.opacity = 0.0;
        assert!(stage_order(&[c], &[a, b, im(4, 0, 0)]).len() == 1);
    }

    #[test]
    fn quad_covers_extent() {
        let q = image_quad(&[0.0, 10.0, 4.0, 20.0]);
        assert_eq!(q[0], [0.0, 20.0, 0.0, 0.0]);
        assert_eq!(q[1], [0.0, 10.0, 0.0, 1.0]);
        assert_eq!(q[5], [4.0, 10.0, 1.0, 1.0]);
    }
}
