//! Map, View, layer and source interface gaps found by the upstream parity
//! run: `map.render/renderSync/setView`, `View#setResolutions/setExtent/
//! setMaxResolution/setMinResolution/padding`, the `withZoom`-style View
//! helpers, `layer.dispose`, `source.getTileGrid`.
use crate::{
    extent_arg, get, ImageLayer, ImageTile, Map, Osm, StadiaMaps, TileLayer, VectorLayer,
    VectorTileLayer, View, Xyz,
};
use js_sys::{Array, Object};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(js_class = Map)]
impl Map {
    /// Requests a redraw on the next animation frame.
    pub fn render(&self) {
        if let Some(h) = self.handle.borrow().as_ref() {
            h.request_render();
        }
    }

    /// Re-measures the target, issues a draw of the current state now and
    /// renders controls and overlays. Limit: the GPU work is only
    /// submitted; it finishes asynchronously, so pixels are not readable
    /// on return, and before the WebGPU adapter is ready (the map starts
    /// asynchronously) only the controls and overlays are rendered. The
    /// `postrender` listeners of the map are not called.
    #[wasm_bindgen(js_name = renderSync)]
    pub fn render_sync(&self) {
        if self.disposed.get() {
            return;
        }
        if let Some(h) = self.handle.borrow().as_ref() {
            h.render_now();
        } else if let Some(t) = self.target_el.borrow().as_ref() {
            // Not initialised yet: the size is still known from the target.
            self.view.set_size([
                t.client_width().max(1) as f64,
                t.client_height().max(1) as f64,
            ]);
        }
        self.host.render_widgets();
    }

    /// Replaces the state of the map's view by the state of `view` (a copy:
    /// the map keeps its own view object, so later changes to `view` are not
    /// seen). `null`/`undefined` keeps the current view.
    #[wasm_bindgen(js_name = setView)]
    pub fn set_view(&self, view: &JsValue) -> Result<(), JsValue> {
        if view.is_null() || view.is_undefined() {
            return Ok(());
        }
        let id = get(view, "_id")
            .as_f64()
            .ok_or_else(|| JsValue::from_str("setView: not a view"))? as u32;
        let src = crate::VIEWS
            .with(|m| m.borrow().get(&id).and_then(std::rc::Weak::upgrade))
            .ok_or_else(|| JsValue::from_str("setView: not a view"))?;
        if std::rc::Rc::ptr_eq(&src, &self.view) {
            return Ok(());
        }
        let state = src.read(|v| v.clone());
        let size = self.view.size();
        self.view.update(|v| {
            *v = state;
            if let Some(s) = size {
                v.set_viewport_size([s[0] + 1.0, s[1]]);
                v.set_viewport_size(s);
            }
        });
        crate::ACTIVE_VIEW_CODE.with(|c| *c.borrow_mut() = crate::view_code(&self.view));
        Ok(())
    }
}

#[wasm_bindgen(js_class = View)]
impl View {
    /// Sets the explicit resolutions (`undefined` removes them); zoom limits
    /// follow their resolutions as in OpenLayers.
    #[wasm_bindgen(js_name = setResolutions)]
    pub fn set_resolutions(&self, list: &JsValue) {
        let l = crate::array_arg(list).map(|a| {
            (0..a.length())
                .filter_map(|i| a.get(i).as_f64())
                .collect::<Vec<f64>>()
        });
        self.cell.update(|v| {
            v.cancel_animations();
            v.set_resolutions(l)
        });
    }
    #[wasm_bindgen(js_name = setMaxResolution)]
    pub fn set_max_resolution(&self, r: f64) {
        self.cell.update(|v| v.set_max_resolution(r));
    }
    #[wasm_bindgen(js_name = setMinResolution)]
    pub fn set_min_resolution(&self, r: f64) {
        self.cell.update(|v| v.set_min_resolution(r));
    }
    /// New constraint extent, in user coordinates.
    #[wasm_bindgen(js_name = setExtent)]
    pub fn set_extent(&self, extent: &JsValue) {
        let code = crate::view_code(&self.cell);
        let e = extent_arg(extent).map(|e| ol_web::userproj::from_user_extent(e, &code));
        self.cell.update(|v| v.set_constraint_extent(e));
    }
    /// `get(key)` for the observable view properties: `center`,
    /// `resolution`, `rotation`, `minZoom`, `maxZoom`, `zoom`; else undefined.
    pub fn get(&self, key: &str) -> JsValue {
        match key {
            "center" => self.get_center().into(),
            "resolution" => self.get_resolution().into(),
            "rotation" => self.get_rotation().into(),
            "zoom" => self.get_zoom().into(),
            "minZoom" => self.get_min_zoom().into(),
            "maxZoom" => self.get_max_zoom().into(),
            _ => JsValue::UNDEFINED,
        }
    }
    /// `[top, right, bottom, left]` in css pixels.
    #[wasm_bindgen(getter)]
    pub fn padding(&self) -> Vec<f64> {
        self.cell.read(|v| v.padding().to_vec())
    }
    #[wasm_bindgen(setter)]
    pub fn set_padding(&self, p: &JsValue) {
        let p = match crate::array_arg(p) {
            Some(a) => {
                let n = |i| a.get(i).as_f64().unwrap_or(0.0);
                [n(0), n(1), n(2), n(3)]
            }
            None => [0.0; 4],
        };
        self.cell.update(|v| v.set_padding(p));
    }
}

fn transform(f: impl Fn(&JsValue) -> JsValue + 'static) -> JsValue {
    Closure::<dyn Fn(JsValue) -> JsValue>::new(move |o: JsValue| f(&o)).into_js_value()
}

fn copy_options(o: &JsValue) -> Object {
    Object::assign(&Object::new(), &Object::from(o.clone()))
}

fn set(o: &Object, k: &str, v: &JsValue) {
    let _ = js_sys::Reflect::set(o, &JsValue::from_str(k), v);
}

fn nums(o: &JsValue, k: &str) -> Option<Vec<f64>> {
    crate::array_arg(&get(o, k)).map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
}

/// `ol/View#withZoom(z)`: a transform setting `zoom`.
#[wasm_bindgen(js_name = view_withZoom)]
pub fn with_zoom(z: f64) -> JsValue {
    transform(move |o| {
        let c = copy_options(o);
        set(&c, "zoom", &z.into());
        c.into()
    })
}

/// `withExtentCenter()`: sets `center` from `extent` and drops `extent`.
#[wasm_bindgen(js_name = view_withExtentCenter)]
pub fn with_extent_center() -> JsValue {
    transform(|o| match extent_arg(&get(o, "extent")) {
        Some(e) => {
            let c = copy_options(o);
            let center = Array::of2(&((e[0] + e[2]) / 2.0).into(), &((e[1] + e[3]) / 2.0).into());
            set(&c, "center", &center);
            let _ = js_sys::Reflect::delete_property(&c, &"extent".into());
            c.into()
        }
        None => o.clone(),
    })
}

fn with_resolutions(num: u32, higher: bool) -> JsValue {
    transform(move |o| {
        let Some(mut list) = nums(o, "resolutions").filter(|l| !l.is_empty()) else {
            return o.clone();
        };
        if higher {
            let last = list[list.len() - 1];
            (0..num).for_each(|i| list.push(last / 2f64.powi(i as i32 + 1)));
        } else {
            let first = list[0];
            (0..num).for_each(|i| list.insert(0, first * 2f64.powi(i as i32 + 1)));
        }
        let c = copy_options(o);
        set(
            &c,
            "resolutions",
            &list
                .iter()
                .map(|x| JsValue::from_f64(*x))
                .collect::<Array>(),
        );
        c.into()
    })
}

/// `withHigherResolutions(num)`: appends `num` halved resolutions.
#[wasm_bindgen(js_name = view_withHigherResolutions)]
pub fn with_higher_resolutions(num: u32) -> JsValue {
    with_resolutions(num, true)
}

/// `withLowerResolutions(num)`: prepends `num` doubled resolutions.
#[wasm_bindgen(js_name = view_withLowerResolutions)]
pub fn with_lower_resolutions(num: u32) -> JsValue {
    with_resolutions(num, false)
}

/// `addCommon()`: registers EPSG:3857 and EPSG:4326 again. They are built
/// in here and restored by `clearAllProjections()`, so this is a no-op.
#[wasm_bindgen(js_name = proj_addCommon)]
pub fn proj_add_common() {}

#[wasm_bindgen(js_class = TileLayer)]
impl TileLayer {
    #[wasm_bindgen(js_name = getUseInterimTilesOnError)]
    pub fn get_use_interim_tiles_on_error(&self) -> bool {
        crate::layer_opts::get_js(&self.cell, "useInterimTilesOnError")
            .as_bool()
            .unwrap_or(true)
    }
    /// Stored only: lower zoom tiles are always shown while loading.
    #[wasm_bindgen(js_name = setUseInterimTilesOnError)]
    pub fn set_use_interim_tiles_on_error(&self, v: bool) {
        crate::layer_opts::set_js(&self.cell, "useInterimTilesOnError", &v.into());
    }
}

macro_rules! tile_grid_getter {
    ($($ty:ident = $js:literal),*) => {$(
        #[wasm_bindgen(js_class = $js)]
        impl $ty {
            /// The grid of the source (the explicit `tileGrid`, else the
            /// default grid of the EPSG:3857 extent).
            #[wasm_bindgen(js_name = getTileGrid)]
            pub fn get_tile_grid(&self) -> crate::tilegrid::TileGrid {
                crate::tilegrid::TileGrid {
                    grid: self.spec.grid.clone().unwrap_or_else(|| {
                        ol_core::tilegrid::TileGrid::for_extent(
                            ol_core::tilegrid::WORLD_EXTENT,
                            self.spec.max_zoom,
                            self.spec.min_zoom,
                            self.spec.tile_size,
                        )
                    }),
                }
            }
        }
    )*};
}
tile_grid_getter!(
    Xyz = "XYZ",
    Osm = "OSM",
    ImageTile = "ImageTile",
    StadiaMaps = "StadiaMaps"
);

macro_rules! layer_dispose {
    ($($ty:ident = $js:literal),*) => {$(
        #[wasm_bindgen(js_class = $js)]
        impl $ty {
            /// No-op: a layer owns no GPU or DOM resources of its own (the
            /// map releases them when the layer is removed or the map is
            /// disposed), so there is nothing to release here.
            pub fn dispose(&self) {}
        }
    )*};
}
layer_dispose!(
    TileLayer = "TileLayer",
    VectorLayer = "VectorLayer",
    ImageLayer = "ImageLayer",
    VectorTileLayer = "VectorTileLayer"
);
