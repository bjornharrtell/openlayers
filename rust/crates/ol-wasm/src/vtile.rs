//! Vector tile facade: `MVT` format, `VectorTileSource`, `VectorTileLayer`.
//! State lives in `ol_web::vector_tiles` (native tested); this file only
//! converts JS values.
use super::{
    array_arg, attributions_arg, get, layer_key, layer_props, register_layer, tile_size_arg, LAYERS,
};
use crate::vector::{lookup, remember_layer_style, remembered_layer_style, style_def_arg, Reg};
use js_sys::{Array, Function};
use ol_core::tilegrid::TileCoord;
use ol_web::logic::{LayerCell, LayerKind};
use ol_web::vector::StyleDef;
use ol_web::vector_tiles::{self as vt, MvtOptions, VtEntry, VtSpec};
use std::rc::Rc;
use wasm_bindgen::prelude::*;

/// `new MVT({layers, layerName, idProperty, featureClass})`.
/// `featureClass` is ignored: features are always `Feature`-like wrappers.
#[wasm_bindgen(js_name = MVT)]
pub struct Mvt {
    r: Reg<MvtOptions>,
}

#[wasm_bindgen(js_class = MVT)]
impl Mvt {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Mvt {
        let layers = array_arg(&get(options, "layers"))
            .map(|a| a.iter().filter_map(|x| x.as_string()).collect::<Vec<_>>());
        let o = MvtOptions {
            layers,
            layer_name: get(options, "layerName").as_string(),
            id_property: get(options, "idProperty").as_string(),
        };
        Mvt {
            r: Reg::new(Rc::new(o)),
        }
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.r.id()
    }
}

/// `new VectorTileSource({url | urls, format, maxZoom, minZoom, tileSize,
/// attributions, projection, tileUrlFunction})`. `tileUrlFunction` gets
/// `([z, x, y], 1, undefined)`. The tile grid is the default XYZ grid of
/// the view projection (`tileSize` 512 default); `projection` must equal
/// the view's (tiles are not reprojected).
#[wasm_bindgen(js_name = VectorTileSource)]
pub struct VectorTileSource {
    spec: VtSpec,
    /// The constructor options, so a layer can rebuild the spec from them.
    options: JsValue,
}

/// The options object behind a `VectorTileSource` wrapper (or `src` itself
/// when it is a plain options object).
fn source_options(src: &JsValue) -> JsValue {
    let o = get(src, "_options");
    if o.is_undefined() || o.is_null() {
        src.clone()
    } else {
        o
    }
}

fn spec_of(o: &JsValue) -> Result<VtSpec, JsValue> {
    let mut s = VtSpec::default();
    if let Some(u) = get(o, "url").as_string() {
        s.urls.push(u);
    }
    if let Some(a) = array_arg(&get(o, "urls")) {
        s.urls.extend(a.iter().filter_map(|x| x.as_string()));
    }
    if let Some(f) = get(o, "tileUrlFunction").dyn_ref::<Function>() {
        let f = f.clone();
        s.url_fn = Some(Rc::new(move |t: TileCoord| {
            let c = Array::of3(
                &JsValue::from_f64(t.z as f64),
                &JsValue::from_f64(t.x as f64),
                &JsValue::from_f64(t.y as f64),
            );
            f.call2(&JsValue::NULL, &c, &JsValue::from_f64(1.0))
                .ok()
                .and_then(|v| v.as_string())
        }));
    }
    let fmt = get(o, "format");
    if !fmt.is_undefined() && !fmt.is_null() {
        let m = lookup::<MvtOptions>(&fmt)
            .ok_or_else(|| JsValue::from_str("VectorTileSource: format must be an MVT"))?;
        s.format = (*m).clone();
    }
    if let Some(z) = get(o, "maxZoom").as_f64() {
        s.max_zoom = z.max(0.0) as u32;
    }
    if let Some(z) = get(o, "minZoom").as_f64() {
        s.min_zoom = z.max(0.0) as u32;
    }
    s.min_zoom = s.min_zoom.min(s.max_zoom);
    let ts = get(o, "tileSize");
    // An explicit `tileGrid` (createXYZ(), TileGrid) supplies the tile size;
    // only square, XYZ-like grids are supported (other fields are ignored).
    let grid = crate::tilegrid::grid_of_option(&get(o, "tileGrid"))?;
    s.tile_size = if let Some(g) = grid.filter(|_| ts.is_undefined() || ts.is_null()) {
        g.tile_size
    } else if ts.is_undefined() || ts.is_null() {
        512
    } else {
        tile_size_arg(&ts)?
    };
    let attr = get(o, "attributions");
    if !attr.is_undefined() {
        s.attributions = attributions_arg(&attr);
    }
    let p = get(o, "projection");
    if !p.is_undefined() && !p.is_null() {
        s.projection = Some(
            crate::helpers::proj_code(&p)
                .ok_or_else(|| JsValue::from_str("projection must be a code or Projection"))?,
        );
    }
    Ok(s)
}

#[wasm_bindgen(js_class = VectorTileSource)]
impl VectorTileSource {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<VectorTileSource, JsValue> {
        Ok(VectorTileSource {
            spec: spec_of(options)?,
            options: options.clone(),
        })
    }
    #[wasm_bindgen(getter, js_name = _options)]
    pub fn options(&self) -> JsValue {
        self.options.clone()
    }
    #[wasm_bindgen(getter)]
    pub fn attributions(&self) -> String {
        self.spec.attributions.clone()
    }
    #[wasm_bindgen(js_name = getUrls)]
    pub fn get_urls(&self) -> Array {
        self.spec
            .urls
            .iter()
            .map(|u| JsValue::from_str(u))
            .collect()
    }
    #[wasm_bindgen(getter, js_name = maxZoom)]
    pub fn max_zoom(&self) -> u32 {
        self.spec.max_zoom
    }
    #[wasm_bindgen(getter, js_name = minZoom)]
    pub fn min_zoom(&self) -> u32 {
        self.spec.min_zoom
    }
    #[wasm_bindgen(getter, js_name = tileSize)]
    pub fn tile_size(&self) -> u32 {
        self.spec.tile_size
    }
}

/// `new VectorTileLayer({source, style, declutter, opacity, visible,
/// zIndex, renderMode, background})`. `declutter`, `renderMode` and
/// `background` are accepted and ignored. Drawn with the vector layers by
/// z-index.
#[wasm_bindgen(js_name = VectorTileLayer)]
pub struct VectorTileLayer {
    cell: Rc<LayerCell>,
    entry: Rc<VtEntry>,
    id: u32,
}

impl VectorTileLayer {
    fn apply(&self, spec: VtSpec) {
        self.cell
            .set_tile_options(spec.min_zoom, spec.max_zoom, spec.tile_size);
        self.cell.set_attributions(&spec.attributions);
        self.cell.set_projection_code(spec.projection.clone());
        self.cell.set_url(&spec.key());
        self.entry.layer.set_spec(spec);
    }
}

#[wasm_bindgen(js_class = VectorTileLayer)]
impl VectorTileLayer {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<VectorTileLayer, JsValue> {
        let src = get(options, "source");
        let spec = if src.is_undefined() || src.is_null() {
            VtSpec::default()
        } else {
            spec_of(&source_options(&src))?
        };
        let cell = Rc::new(LayerCell::new(
            LayerKind::VectorTile,
            layer_props(options),
            spec.key(),
            spec.max_zoom,
        ));
        let entry = VtEntry::new(spec.clone());
        let l = VectorTileLayer {
            id: register_layer(&cell),
            cell,
            entry,
        };
        l.apply(spec);
        vt::register(l.cell.uid(), l.entry.clone());
        if let Some(z) = get(options, "zIndex").as_f64() {
            l.cell.set_z_index(z as i32);
        }
        crate::layer_opts::apply_options(&l.cell, options);
        let style = get(options, "style");
        if !style.is_undefined() {
            l.entry.set_style(style_def_arg(&style)?);
            remember_layer_style(layer_key(&l.cell), &style);
        }
        Ok(l)
    }
    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> String {
        "vectortile".into()
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.id
    }
    /// A snapshot `VectorTileSource` of the current source (not live).
    #[wasm_bindgen(js_name = getSource)]
    pub fn get_source(&self) -> VectorTileSource {
        VectorTileSource {
            spec: self.entry.layer.spec(),
            options: JsValue::UNDEFINED,
        }
    }
    #[wasm_bindgen(js_name = setSource)]
    pub fn set_source(&self, source: &JsValue) -> Result<(), JsValue> {
        self.apply(spec_of(&source_options(source))?);
        crate::layer_opts::fire(&self.cell, "source", &JsValue::UNDEFINED);
        Ok(())
    }
    /// A Style, array, function (feature, resolution) or null; undefined
    /// resets to the default style. Tiles are styled again.
    #[wasm_bindgen(js_name = setStyle)]
    pub fn set_style(&self, style: &JsValue) -> Result<(), JsValue> {
        if style.is_undefined() {
            self.entry
                .set_style(StyleDef::Static(ol_web::style_spec::default_style()));
        } else {
            self.entry.set_style(style_def_arg(style)?);
        }
        remember_layer_style(layer_key(&self.cell), style);
        // Wake the frame loop's layer signature.
        self.cell.set_opacity(self.cell.props().opacity);
        Ok(())
    }
    #[wasm_bindgen(js_name = getStyle)]
    pub fn get_style(&self) -> JsValue {
        remembered_layer_style(layer_key(&self.cell))
    }
    #[wasm_bindgen(js_name = getZIndex)]
    pub fn get_z_index(&self) -> i32 {
        self.cell.z_index()
    }
    #[wasm_bindgen(js_name = setZIndex)]
    pub fn set_z_index(&self, z: i32) {
        crate::layer_opts::set_js(&self.cell, "zIndex", &z.into());
    }
    #[wasm_bindgen(js_name = setVisible)]
    pub fn set_visible(&self, v: bool) {
        crate::layer_opts::set_js(&self.cell, "visible", &v.into());
    }
    #[wasm_bindgen(js_name = getVisible)]
    pub fn get_visible(&self) -> bool {
        self.cell.props().visible
    }
    #[wasm_bindgen(js_name = setOpacity)]
    pub fn set_opacity(&self, o: f64) {
        crate::layer_opts::set_js(&self.cell, "opacity", &o.into());
    }
    #[wasm_bindgen(js_name = getOpacity)]
    pub fn get_opacity(&self) -> f64 {
        self.cell.props().opacity
    }
    #[wasm_bindgen(js_name = setDeclutter)]
    pub fn set_declutter(&self, _d: &JsValue) {}
    #[wasm_bindgen(js_name = getDeclutter)]
    pub fn get_declutter(&self) -> bool {
        false
    }
}

crate::layer_opts::layer_common!(VectorTileLayer);

impl Drop for VectorTileLayer {
    fn drop(&mut self) {
        // The entry stays registered: a map may still render the cell.
        LAYERS.with(|l| l.borrow_mut().remove(&self.id));
    }
}

/// A JS layer object for a vector tile `cell` (`getLayers`, callbacks).
pub(crate) fn wrap(cell: Rc<LayerCell>, id: u32) -> JsValue {
    match vt::entry(cell.uid()) {
        Some(entry) => VectorTileLayer { cell, entry, id }.into(),
        None => JsValue::UNDEFINED,
    }
}
