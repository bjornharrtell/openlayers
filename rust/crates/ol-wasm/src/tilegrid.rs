//! `ol/tilegrid`: `TileGrid`, `createXYZ`, `createForProjection` as plain
//! descriptions. An XYZ source reads them back through the getters, so a
//! layer's grid may differ from the default EPSG:3857 one.
use crate::{array_arg, get};
use ol_core::tilegrid::TileGrid as CoreGrid;
use wasm_bindgen::prelude::*;

fn ext_js_opt(e: Option<[f64; 4]>) -> JsValue {
    match e {
        Some(e) => {
            js_sys::Array::of4(&e[0].into(), &e[1].into(), &e[2].into(), &e[3].into()).into()
        }
        None => JsValue::NULL,
    }
}

fn err(s: impl Into<String>) -> JsValue {
    JsValue::from_str(&s.into())
}

/// `new TileGrid({extent, origin, resolutions, tileSize, minZoom})`.
/// `origin` is the top-left corner; `tileSize` is a number (square).
#[wasm_bindgen(js_name = TileGrid)]
pub struct TileGrid {
    pub(crate) grid: CoreGrid,
}

pub(crate) fn extent_of(v: &JsValue) -> Option<[f64; 4]> {
    let a = array_arg(v)?;
    let n = |i| a.get(i).as_f64().filter(|x| x.is_finite());
    Some([n(0)?, n(1)?, n(2)?, n(3)?])
}

fn tile_size_of(v: &JsValue) -> Result<u32, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok(256);
    }
    let (w, h) = match (v.as_f64(), array_arg(v)) {
        (Some(n), _) => (n, n),
        (None, Some(a)) => (
            a.get(0).as_f64().unwrap_or(f64::NAN),
            a.get(1).as_f64().unwrap_or(f64::NAN),
        ),
        _ => return Err(err("tileSize must be a number or [w, h]")),
    };
    ol_web::tile_presets::square_tile_size(w, h).map_err(err)
}

/// Build a core grid from TileGrid-like options.
pub(crate) fn grid_from_options(o: &JsValue) -> Result<CoreGrid, JsValue> {
    let res: Vec<f64> = array_arg(&get(o, "resolutions"))
        .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
        .unwrap_or_default();
    if res.is_empty() {
        return Err(err("TileGrid: `resolutions` is required"));
    }
    if res.windows(2).any(|w| w[1] >= w[0]) {
        return Err(err("TileGrid: `resolutions` must be strictly descending"));
    }
    let extent = extent_of(&get(o, "extent"));
    let origin = match array_arg(&get(o, "origin")) {
        Some(a) => [
            a.get(0).as_f64().unwrap_or(f64::NAN),
            a.get(1).as_f64().unwrap_or(f64::NAN),
        ],
        None => match extent {
            Some(e) => [e[0], e[3]],
            None => return Err(err("TileGrid: `origin` or `extent` is required")),
        },
    };
    if !origin[0].is_finite() || !origin[1].is_finite() {
        return Err(err("TileGrid: bad origin"));
    }
    let min_zoom = get(o, "minZoom").as_f64().map_or(0, |z| z.max(0.0) as u32);
    Ok(CoreGrid::with_origin(
        origin,
        extent,
        tile_size_of(&get(o, "tileSize"))?,
        res,
        min_zoom,
    ))
}

#[wasm_bindgen(js_class = TileGrid)]
impl TileGrid {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<TileGrid, JsValue> {
        Ok(TileGrid {
            grid: grid_from_options(options)?,
        })
    }
    #[wasm_bindgen(js_name = getResolutions)]
    pub fn get_resolutions(&self) -> Vec<f64> {
        self.grid.resolutions().to_vec()
    }
    #[wasm_bindgen(js_name = getResolution)]
    pub fn get_resolution(&self, z: u32) -> f64 {
        self.grid.resolution(z.min(self.grid.max_zoom))
    }
    #[wasm_bindgen(js_name = getOrigin)]
    pub fn get_origin(&self, _z: Option<u32>) -> Vec<f64> {
        self.grid.origin().to_vec()
    }
    #[wasm_bindgen(js_name = getExtent)]
    pub fn get_extent(&self) -> JsValue {
        ext_js_opt(Some(self.grid.extent))
    }
    #[wasm_bindgen(js_name = getTileSize)]
    pub fn get_tile_size(&self, _z: Option<u32>) -> u32 {
        self.grid.tile_size
    }
    #[wasm_bindgen(js_name = getMinZoom)]
    pub fn get_min_zoom(&self) -> u32 {
        self.grid.min_zoom
    }
    #[wasm_bindgen(js_name = getMaxZoom)]
    pub fn get_max_zoom(&self) -> u32 {
        self.grid.max_zoom
    }
    #[wasm_bindgen(js_name = getZForResolution)]
    pub fn get_z_for_resolution(&self, resolution: f64) -> u32 {
        self.grid.zoom_for_resolution(resolution)
    }
    /// `getTileCoordForCoordAndZ(coord, z)` as `[z, x, y]`.
    #[wasm_bindgen(js_name = getTileCoordForCoordAndZ)]
    pub fn get_tile_coord_for_coord_and_z(&self, coord: &JsValue, z: u32) -> Option<Vec<f64>> {
        let a = array_arg(coord)?;
        let c = [a.get(0).as_f64()?, a.get(1).as_f64()?];
        let (x, y) = self
            .grid
            .tile_for_coordinate_and_z(c, z.min(self.grid.max_zoom), false);
        Some(vec![z as f64, x as f64, y as f64])
    }
    /// `getTileCoordExtent([z, x, y])`.
    #[wasm_bindgen(js_name = getTileCoordExtent)]
    pub fn get_tile_coord_extent(&self, tile: &JsValue) -> Option<Vec<f64>> {
        let a = array_arg(tile)?;
        let t = ol_core::tilegrid::TileCoord {
            z: a.get(0).as_f64()? as u32,
            x: a.get(1).as_f64()? as u32,
            y: a.get(2).as_f64()? as u32,
        };
        (t.z <= self.grid.max_zoom).then(|| self.grid.tile_extent(t).to_vec())
    }
}

/// `createXYZ({extent, maxZoom, minZoom, tileSize, maxResolution?})`; the
/// extent defaults to the EPSG:3857 world, or the extent of `projection`.
#[wasm_bindgen(js_name = tilegrid_createXYZ)]
pub fn create_xyz(options: &JsValue) -> Result<TileGrid, JsValue> {
    let proj_extent = crate::helpers::proj_code(&get(options, "projection"))
        .and_then(|c| ol_proj::get(&c))
        .and_then(|p| p.extent());
    let extent = extent_of(&get(options, "extent"))
        .or(proj_extent)
        .unwrap_or(ol_core::tilegrid::WORLD_EXTENT);
    let max_zoom = get(options, "maxZoom")
        .as_f64()
        .map_or(42, |z| z.max(0.0) as u32);
    let min_zoom = get(options, "minZoom")
        .as_f64()
        .map_or(0, |z| z.max(0.0) as u32);
    Ok(TileGrid {
        grid: CoreGrid::for_extent(
            extent,
            max_zoom,
            min_zoom,
            tile_size_of(&get(options, "tileSize"))?,
        ),
    })
}

/// `createForProjection(projection, maxZoom, tileSize)`: the default grid of
/// the projection extent.
#[wasm_bindgen(js_name = tilegrid_createForProjection)]
pub fn create_for_projection(
    projection: &JsValue,
    max_zoom: Option<u32>,
    tile_size: &JsValue,
) -> Result<TileGrid, JsValue> {
    let code = crate::helpers::proj_code(projection).ok_or_else(|| err("bad projection"))?;
    let p = ol_proj::get(&code).ok_or_else(|| err(format!("unknown projection: {code}")))?;
    let extent = p.extent().ok_or_else(|| err("projection has no extent"))?;
    Ok(TileGrid {
        grid: CoreGrid::for_extent(extent, max_zoom.unwrap_or(42), 0, tile_size_of(tile_size)?),
    })
}

/// Grid fields of a `tileGrid` option value (a `TileGrid` from this module).
pub(crate) fn grid_of_option(v: &JsValue) -> Result<Option<CoreGrid>, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok(None);
    }
    let call = |name: &str| -> JsValue {
        match get(v, name).dyn_ref::<js_sys::Function>() {
            Some(f) => f.call0(v).unwrap_or(JsValue::UNDEFINED),
            None => JsValue::UNDEFINED,
        }
    };
    let o = js_sys::Object::new();
    let set = |k: &str, val: JsValue| {
        let _ = js_sys::Reflect::set(&o, &JsValue::from_str(k), &val);
    };
    // `getResolutions()` returns a Float64Array; the options reader wants an Array.
    set(
        "resolutions",
        js_sys::Array::from(&call("getResolutions")).into(),
    );
    set("origin", call("getOrigin"));
    set("extent", call("getExtent"));
    set("tileSize", call("getTileSize"));
    set("minZoom", call("getMinZoom"));
    grid_from_options(&o).map(Some)
}
