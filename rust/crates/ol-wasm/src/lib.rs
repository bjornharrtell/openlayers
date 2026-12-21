//! JS-compatible facade. See PORT_STATUS.md for the surface and gaps.
//!   new Map({target, layers, view}); new View({center, zoom|resolution, rotation});
//!   new TileLayer({source: new XYZ({url})}); new VectorLayer({url}); fromLonLat([lon, lat]).
//! Construction is async internally (WebGPU adapter request): `new Map(opts)`
//! returns immediately and initialization continues in the background;
//! errors go to the console. See README for the limitation.
//! wasm32 only; an empty crate on native targets.
#![cfg(target_arch = "wasm32")]
mod collection;
mod color_fns;
mod control_api;
mod controls;
mod edit;
mod extent_fns;
mod flat;
mod formats;
mod geojson;
mod helpers;
mod interactions;
mod layer_opts;
mod map_api;
mod overlay_opts;
mod projection_class;
mod style_fns;
mod tilegrid;
mod tilejson;
mod transform_fns;
mod vector;
mod vtile;
mod wms;
pub use collection::JsCollection;
pub use color_fns::*;
pub use formats::{Gpx, Kml, Polyline, TopoJson, Wkb, Wkt};
pub use geojson::*;
pub use helpers::*;
use interactions::{initial_interactions, InteractionCollection};
use js_sys::{Array, Function, Object, Reflect};
use ol_controls::MapHost;
use ol_core::view::{AnimateOptions, View as CoreView};
use ol_web::logic::{
    FitRequest, InteractionSet, LayerCell, LayerKind, LayerProps, LayerSet, ListenerSet,
    MapEventType, ViewCell,
};
use ol_web::vector::SourceCell;
use ol_web::{EventSink, MapEvent, MapHandle};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
pub use tilegrid::*;
pub use tilejson::TileJsonSource;
pub use transform_fns::*;
pub use vector::*;
pub use vtile::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
pub use wms::*;

#[wasm_bindgen(start)]
fn start() {
    console_error_panic_hook::set_once();
}

fn get(o: &JsValue, k: &str) -> JsValue {
    Reflect::get(o, &JsValue::from_str(k)).unwrap_or(JsValue::UNDEFINED)
}

/// Tile source description shared by `XYZ`, `OSM`, `ImageTile` and
/// `StadiaMaps` (state is copied into the layer by `TileLayer`).
#[derive(Clone, Debug)]
pub(crate) struct TileSpec {
    url: String,
    min_zoom: u32,
    max_zoom: u32,
    tile_size: u32,
    attributions: String,
    wrap_x: bool,
    tile_pixel_ratio: u32,
    /// `projection` option (None: the view projection).
    projection: Option<String>,
    /// `tileGrid` option.
    grid: Option<ol_core::tilegrid::TileGrid>,
}

/// `tileSize`: a number or `[w, h]`; the grid is square (see
/// `ol_web::tile_presets::square_tile_size`).
fn tile_size_arg(v: &JsValue) -> Result<u32, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok(256);
    }
    let (w, h) = match (v.as_f64(), array_arg(v)) {
        (Some(n), _) => (n, n),
        (None, Some(a)) => (
            a.get(0).as_f64().unwrap_or(f64::NAN),
            a.get(1).as_f64().unwrap_or(f64::NAN),
        ),
        _ => return Err(JsValue::from_str("tileSize must be a number or [w, h]")),
    };
    ol_web::tile_presets::square_tile_size(w, h).map_err(|e| JsValue::from_str(&e))
}

impl TileSpec {
    /// Options common to all XYZ-like sources; `default_url` /
    /// `default_attributions` apply when the option is missing.
    fn from_options(
        options: &JsValue,
        default_url: &str,
        default_attributions: &str,
        default_max_zoom: u32,
    ) -> Result<TileSpec, JsValue> {
        let max_zoom = get(options, "maxZoom")
            .as_f64()
            .map_or(default_max_zoom, |z| z.max(0.0) as u32);
        let min_zoom = get(options, "minZoom")
            .as_f64()
            .map_or(0, |z| (z.max(0.0) as u32).min(max_zoom));
        let attr = get(options, "attributions");
        let grid = tilegrid::grid_of_option(&get(options, "tileGrid"))?;
        let projection = match get(options, "projection") {
            p if p.is_undefined() || p.is_null() => None,
            p => Some(
                helpers::proj_code(&p)
                    .ok_or_else(|| JsValue::from_str("projection must be a code or Projection"))?,
            ),
        };
        let (min_zoom, max_zoom, tile_size) = match &grid {
            Some(g) => (g.min_zoom, g.max_zoom, g.tile_size),
            None => (
                min_zoom,
                max_zoom,
                tile_size_arg(&get(options, "tileSize"))?,
            ),
        };
        Ok(TileSpec {
            url: get(options, "url")
                .as_string()
                .unwrap_or_else(|| default_url.to_string()),
            min_zoom,
            max_zoom,
            tile_size,
            projection,
            grid,
            attributions: if attr.is_undefined() {
                default_attributions.to_string()
            } else {
                attributions_arg(&attr)
            },
            wrap_x: get(options, "wrapX").as_bool().unwrap_or(true),
            tile_pixel_ratio: get(options, "tilePixelRatio")
                .as_f64()
                .map_or(1, |r| r.max(1.0) as u32),
        })
    }

    fn of_layer(cell: &LayerCell) -> TileSpec {
        TileSpec {
            url: cell.url(),
            min_zoom: cell.min_zoom(),
            max_zoom: cell.max_zoom(),
            tile_size: cell.tile_size(),
            attributions: cell.attributions(),
            wrap_x: true,
            tile_pixel_ratio: 1,
            projection: cell.projection_code(),
            grid: cell.custom_grid(),
        }
    }
}

macro_rules! tile_source_class {
    ($name:ident, $js:literal) => {
        #[wasm_bindgen(js_name = $js)]
        pub struct $name {
            spec: TileSpec,
        }
        #[wasm_bindgen(js_class = $js)]
        impl $name {
            /// Attribution HTML shown by the `Attribution` control.
            #[wasm_bindgen(getter)]
            pub fn attributions(&self) -> String {
                self.spec.attributions.clone()
            }
            #[wasm_bindgen(getter)]
            pub fn url(&self) -> String {
                self.spec.url.clone()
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
            #[wasm_bindgen(getter, js_name = wrapX)]
            pub fn wrap_x(&self) -> bool {
                self.spec.wrap_x
            }
            #[wasm_bindgen(getter, js_name = tilePixelRatio)]
            pub fn tile_pixel_ratio(&self) -> u32 {
                self.spec.tile_pixel_ratio
            }
            #[wasm_bindgen(js_name = getUrls)]
            pub fn get_urls(&self) -> Array {
                Array::of1(&JsValue::from_str(&self.spec.url))
            }
            #[wasm_bindgen(js_name = getAttributions)]
            pub fn get_attributions(&self) -> Array {
                Array::of1(&JsValue::from_str(&self.spec.attributions))
            }
        }
    };
}

tile_source_class!(Xyz, "XYZ");
tile_source_class!(Osm, "OSM");
tile_source_class!(ImageTile, "ImageTile");
tile_source_class!(StadiaMaps, "StadiaMaps");

#[wasm_bindgen(js_class = XYZ)]
impl Xyz {
    /// `new XYZ({url, minZoom, maxZoom = 42 (19 here), tileSize (number or
    /// square [w, h]), attributions, wrapX, tilePixelRatio, projection,
    /// tileGrid})`. `projection` must equal the view projection of the map
    /// (no reprojection: a mismatch is reported when the layer is rendered);
    /// without `tileGrid` the grid is the default one of the view projection
    /// extent. `tileGrid` is a `TileGrid`, `createXYZ(...)` or
    /// `createForProjection(...)` result. `crossOrigin` and load functions
    /// are ignored; a non-square `tileSize` throws.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<Xyz, JsValue> {
        Ok(Xyz {
            spec: TileSpec::from_options(options, "", "", 19)?,
        })
    }
}

#[wasm_bindgen(js_class = OSM)]
impl Osm {
    /// `new OSM({url, attributions, maxZoom = 19, minZoom, tileSize,
    /// wrapX})`: XYZ with the OpenStreetMap url and attribution.
    /// `crossOrigin` is ignored.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<Osm, JsValue> {
        let o = if options.is_object() {
            options.clone()
        } else {
            Object::new().into()
        };
        Ok(Osm {
            spec: TileSpec::from_options(
                &o,
                ol_web::tile_presets::OSM_URL,
                ol_web::tile_presets::OSM_ATTRIBUTION,
                19,
            )?,
        })
    }
}

#[wasm_bindgen(js_class = ImageTile)]
impl ImageTile {
    /// `new ImageTile({url, minZoom, maxZoom, tileSize, attributions,
    /// wrapX})` with a url template (`{z}/{x}/{y}`, `{-y}`, `{a-c}`).
    /// A `loader` function is not supported and throws.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<ImageTile, JsValue> {
        if get(options, "loader").is_truthy() {
            return Err(JsValue::from_str("ImageTile: `loader` is not supported"));
        }
        Ok(ImageTile {
            spec: TileSpec::from_options(options, "", "", 42)?,
        })
    }
}

#[wasm_bindgen(js_class = StadiaMaps)]
impl StadiaMaps {
    /// `new StadiaMaps({layer, retina, apiKey, url, minZoom, maxZoom})`.
    /// Layer names and provider zoom limits as in OpenLayers; `retina`
    /// uses `@2x` tiles when the provider has them (the grid tile stays
    /// 256 px).
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<StadiaMaps, JsValue> {
        let u = |k: &str| get(options, k).as_f64().map(|z| z.max(0.0) as u32);
        let p = ol_web::tile_presets::stadia(&ol_web::tile_presets::StadiaOptions {
            layer: get(options, "layer").as_string().unwrap_or_default(),
            retina: get(options, "retina").is_truthy(),
            api_key: get(options, "apiKey").as_string(),
            url: get(options, "url").as_string(),
            min_zoom: u("minZoom"),
            max_zoom: u("maxZoom"),
        })
        .map_err(|e| JsValue::from_str(&e))?;
        Ok(StadiaMaps {
            spec: TileSpec {
                url: p.url,
                min_zoom: p.min_zoom.min(p.max_zoom),
                max_zoom: p.max_zoom,
                tile_size: 256,
                attributions: p.attributions.join(" "),
                wrap_x: get(options, "wrapX").as_bool().unwrap_or(true),
                tile_pixel_ratio: p.tile_pixel_ratio,
                projection: None,
                grid: None,
            },
        })
    }
}

/// The tile source behind a `source` option of `TileLayer` / `setSource`:
/// a `TileWMS` (options from the source, url built per tile) or an
/// XYZ-like options object.
fn tile_spec_of(src: &JsValue) -> Result<TileSpec, JsValue> {
    if let Some(w) = wms::wms_source(src) {
        return Ok(wms::tile_spec(&w));
    }
    if let Some(t) = tilejson::tilejson_source(src) {
        return Ok(t.tile_spec());
    }
    TileSpec::from_options(src, "", "", 19)
}

/// The value as a JS array, or `None` when it is not one (`undefined`,
/// `null`, a string, ...). A `Collection` is read as a copy of its array.
/// `Array::from` throws on `undefined`, so optional
/// option values must go through this.
pub(crate) fn array_arg(v: &JsValue) -> Option<Array> {
    if Array::is_array(v) {
        return Some(v.clone().unchecked_into::<Array>());
    }
    if v.is_object() {
        if let Some(f) = get(v, "getArray").dyn_ref::<Function>() {
            if get(v, "getLength").is_function() {
                return f
                    .call0(v)
                    .ok()
                    .filter(Array::is_array)
                    .map(|a| a.unchecked_into());
            }
        }
    }
    None
}

/// `attributions`: a string or an array of strings (joined with a space).
fn attributions_arg(v: &JsValue) -> String {
    if let Some(s) = v.as_string() {
        return s;
    }
    if let Some(a) = array_arg(v) {
        return a
            .iter()
            .filter_map(|x| x.as_string())
            .collect::<Vec<_>>()
            .join(" ");
    }
    String::new()
}

thread_local! {
    static NEXT_ID: Cell<u32> = const { Cell::new(1) };
    static VIEWS: RefCell<HashMap<u32, Weak<ViewCell>>> = RefCell::new(HashMap::new());
    static LAYERS: RefCell<HashMap<u32, Weak<LayerCell>>> = RefCell::new(HashMap::new());
}

fn next_id() -> u32 {
    NEXT_ID.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    })
}

fn register_layer(cell: &Rc<LayerCell>) -> u32 {
    let id = next_id();
    LAYERS.with(|l| l.borrow_mut().insert(id, Rc::downgrade(cell)));
    id
}

/// The cell behind a JS layer object, or None when `o` is not a layer.
fn layer_cell_of(o: &JsValue) -> Option<Rc<LayerCell>> {
    get(o, "_id")
        .as_f64()
        .and_then(|id| LAYERS.with(|l| l.borrow().get(&(id as u32)).and_then(Weak::upgrade)))
}

/// A new JS layer object sharing `cell` (state is shared; `===` identity
/// with the original object is not preserved).
fn wrap_layer(cell: Rc<LayerCell>) -> JsValue {
    let id = register_layer(&cell);
    match cell.kind() {
        LayerKind::Xyz => TileLayer { cell, id }.into(),
        LayerKind::GeoJson => VectorLayer { cell, id }.into(),
        LayerKind::VectorTile => vtile::wrap(cell, id),
        LayerKind::Image => wms::ImageLayer::from_cell(cell, id).into(),
    }
}

fn layer_props(options: &JsValue) -> LayerProps {
    LayerProps {
        visible: get(options, "visible").as_bool().unwrap_or(true),
        opacity: get(options, "opacity").as_f64().unwrap_or(1.0),
    }
}

/// Layers share visibility/opacity state with the map that renders them.
/// Opacity is applied to the vector layer's fill/stroke alpha. The tile
/// layer stores it, but ol-render cannot yet apply a per-layer opacity to
/// tiles, so it has no visual effect there (visibility does work).
#[wasm_bindgen(js_name = TileLayer)]
pub struct TileLayer {
    cell: Rc<LayerCell>,
    id: u32,
}

#[wasm_bindgen(js_class = TileLayer)]
impl TileLayer {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<TileLayer, JsValue> {
        let spec = tile_spec_of(&get(options, "source"))?;
        let cell = Rc::new(LayerCell::new(
            LayerKind::Xyz,
            layer_props(options),
            spec.url.clone(),
            spec.max_zoom,
        ));
        if let Some(z) = get(options, "zIndex").as_f64() {
            cell.set_z_index(z as i32);
        }
        cell.set_tile_options(spec.min_zoom, spec.max_zoom, spec.tile_size);
        cell.set_projection_code(spec.projection.clone());
        cell.set_custom_grid(spec.grid.clone());
        cell.set_attributions(&spec.attributions);
        cell.set_wms(wms::wms_source(&get(options, "source")));
        tilejson::attach(&get(options, "source"), &cell);
        layer_opts::apply_options(&cell, options);
        Ok(TileLayer {
            id: register_layer(&cell),
            cell,
        })
    }
    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> String {
        "xyz".into()
    }
    #[wasm_bindgen(getter)]
    pub fn url(&self) -> String {
        self.cell.url()
    }
    #[wasm_bindgen(getter, js_name = maxZoom)]
    pub fn max_zoom(&self) -> u32 {
        self.cell.max_zoom()
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.id
    }
    /// A snapshot `XYZ` of the current source (not live); the live
    /// `TileWMS` for a WMS layer.
    #[wasm_bindgen(js_name = getSource)]
    pub fn get_source(&self) -> JsValue {
        match self.cell.wms() {
            Some(w) => wms::TileWMS::from_cell(w).into(),
            None => Xyz {
                spec: TileSpec::of_layer(&self.cell),
            }
            .into(),
        }
    }
    /// Takes the `url` of the given source. Applied by the map only until
    /// the first tile has loaded (see PORT_STATUS.md).
    #[wasm_bindgen(js_name = setSource)]
    pub fn set_source(&self, source: &JsValue) -> Result<(), JsValue> {
        let spec = tile_spec_of(source)?;
        self.cell.set_wms(wms::wms_source(source));
        if get(source, "url").as_string().is_some() {
            self.cell.set_url(&spec.url);
        }
        self.cell
            .set_tile_options(spec.min_zoom, spec.max_zoom, spec.tile_size);
        self.cell.set_projection_code(spec.projection.clone());
        self.cell.set_custom_grid(spec.grid.clone());
        self.cell.set_attributions(&spec.attributions);
        tilejson::attach(source, &self.cell);
        layer_opts::fire(&self.cell, "source", &JsValue::UNDEFINED);
        Ok(())
    }
    #[wasm_bindgen(js_name = getUrl)]
    pub fn get_url(&self) -> String {
        self.cell.url()
    }
    #[wasm_bindgen(js_name = setUrl)]
    pub fn set_url(&self, u: &str) {
        self.cell.set_url(u);
    }
    #[wasm_bindgen(js_name = getZIndex)]
    pub fn get_z_index(&self) -> i32 {
        self.cell.z_index()
    }
    #[wasm_bindgen(js_name = setZIndex)]
    pub fn set_z_index(&self, z: i32) {
        layer_opts::set_js(&self.cell, "zIndex", &z.into());
    }
    #[wasm_bindgen(js_name = setVisible)]
    pub fn set_visible(&self, v: bool) {
        layer_opts::set_js(&self.cell, "visible", &v.into());
    }
    #[wasm_bindgen(js_name = getVisible)]
    pub fn get_visible(&self) -> bool {
        self.cell.props().visible
    }
    #[wasm_bindgen(js_name = setOpacity)]
    pub fn set_opacity(&self, o: f64) {
        layer_opts::set_js(&self.cell, "opacity", &o.into());
    }
    #[wasm_bindgen(js_name = getOpacity)]
    pub fn get_opacity(&self) -> f64 {
        self.cell.props().opacity
    }
}

layer_opts::layer_common!(TileLayer);

impl Drop for TileLayer {
    fn drop(&mut self) {
        LAYERS.with(|l| l.borrow_mut().remove(&self.id));
    }
}

/// A vector layer: `new VectorLayer({source, style, opacity, visible,
/// zIndex})`, or the sugar `new VectorLayer({url})` which builds a
/// `VectorSource` with that url (GeoJSON, EPSG:4326 data).
#[wasm_bindgen(js_name = VectorLayer)]
pub struct VectorLayer {
    cell: Rc<LayerCell>,
    id: u32,
}

fn layer_key(c: &Rc<LayerCell>) -> usize {
    Rc::as_ptr(c) as usize
}

#[wasm_bindgen(js_class = VectorLayer)]
impl VectorLayer {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<VectorLayer, JsValue> {
        let cell = Rc::new(LayerCell::new(
            LayerKind::GeoJson,
            layer_props(options),
            String::new(),
            0,
        ));
        let src = get(options, "source");
        if !src.is_undefined() && !src.is_null() {
            let s = source_arg(&src)
                .ok_or_else(|| JsValue::from_str("source must be a VectorSource"))?;
            cell.set_source(Some(s));
        } else if let Some(u) = get(options, "url").as_string() {
            let s = SourceCell::new();
            s.set_url(&u);
            cell.set_source(Some(s));
        }
        let style = get(options, "style");
        if !style.is_undefined() {
            cell.set_style(style_def_arg(&style)?);
            remember_layer_style(layer_key(&cell), &style);
        }
        if let Some(z) = get(options, "zIndex").as_f64() {
            cell.set_z_index(z as i32);
        }
        layer_opts::apply_options(&cell, options);
        Ok(VectorLayer {
            id: register_layer(&cell),
            cell,
        })
    }
    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> String {
        "geojson".into()
    }
    #[wasm_bindgen(getter)]
    pub fn url(&self) -> String {
        self.get_url()
    }
    /// Url of the source (sugar; empty without a source).
    #[wasm_bindgen(js_name = getUrl)]
    pub fn get_url(&self) -> String {
        self.cell.source().map(|s| s.url()).unwrap_or_default()
    }
    /// Changes the source's GeoJSON url; an attached map reloads the data.
    /// Creates a source when the layer has none.
    #[wasm_bindgen(js_name = setUrl)]
    pub fn set_url(&self, u: &str) {
        match self.cell.source() {
            Some(s) => s.set_url(u),
            None => {
                let s = SourceCell::new();
                s.set_url(u);
                self.cell.set_source(Some(s));
            }
        }
    }
    #[wasm_bindgen(js_name = getSource)]
    pub fn get_source(&self) -> JsValue {
        self.cell
            .source()
            .map_or(JsValue::NULL, |s| VectorSource::from_cell(s).into())
    }
    #[wasm_bindgen(js_name = setSource)]
    pub fn set_source(&self, source: &JsValue) -> Result<(), JsValue> {
        if source.is_null() || source.is_undefined() {
            self.cell.set_source(None);
            return Ok(());
        }
        let s =
            source_arg(source).ok_or_else(|| JsValue::from_str("source must be a VectorSource"))?;
        self.cell.set_source(Some(s));
        layer_opts::fire(&self.cell, "source", &JsValue::UNDEFINED);
        Ok(())
    }
    /// A Style, an array of Styles, a function (feature, resolution) ->
    /// Style | Style[] | null, or null (nothing drawn); undefined resets
    /// to the default style.
    #[wasm_bindgen(js_name = setStyle)]
    pub fn set_style(&self, style: &JsValue) -> Result<(), JsValue> {
        if style.is_undefined() {
            self.cell.set_style(ol_web::vector::StyleDef::Static(
                ol_web::style_spec::default_style(),
            ));
        } else {
            self.cell.set_style(style_def_arg(style)?);
        }
        remember_layer_style(layer_key(&self.cell), style);
        Ok(())
    }
    /// The value given to the constructor or `setStyle` (undefined = the
    /// default style).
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
        layer_opts::set_js(&self.cell, "zIndex", &z.into());
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.id
    }
    #[wasm_bindgen(js_name = setVisible)]
    pub fn set_visible(&self, v: bool) {
        layer_opts::set_js(&self.cell, "visible", &v.into());
    }
    #[wasm_bindgen(js_name = getVisible)]
    pub fn get_visible(&self) -> bool {
        self.cell.props().visible
    }
    #[wasm_bindgen(js_name = setOpacity)]
    pub fn set_opacity(&self, o: f64) {
        layer_opts::set_js(&self.cell, "opacity", &o.into());
    }
    #[wasm_bindgen(js_name = getOpacity)]
    pub fn get_opacity(&self) -> f64 {
        self.cell.props().opacity
    }
}

layer_opts::layer_common!(VectorLayer);

impl Drop for VectorLayer {
    fn drop(&mut self) {
        LAYERS.with(|l| l.borrow_mut().remove(&self.id));
    }
}

/// A view that is live-linked to any map using it: both JS objects share
/// one `ViewCell`, and the map redraws when its revision changes.
#[wasm_bindgen(js_name = View)]
pub struct View {
    cell: Rc<ViewCell>,
    id: u32,
}

fn wrap_view(cell: Rc<ViewCell>) -> View {
    let id = next_id();
    VIEWS.with(|v| v.borrow_mut().insert(id, Rc::downgrade(&cell)));
    View { cell, id }
}

impl Drop for View {
    fn drop(&mut self) {
        VIEWS.with(|v| v.borrow_mut().remove(&self.id));
    }
}

/// `projection` option of View: a code, or a `Projection` from `get`.
/// Unknown projections throw; EPSG:3857 is the default.
fn view_projection_of(options: &JsValue) -> Result<ol_core::view::ViewProjection, JsValue> {
    let p = get(options, "projection");
    if p.is_undefined() || p.is_null() {
        return Ok(ol_core::view::ViewProjection::web_mercator());
    }
    let code = helpers::proj_code(&p)
        .ok_or_else(|| JsValue::from_str("View: projection must be a code or Projection"))?;
    let proj = ol_proj::get(&code).ok_or_else(|| {
        JsValue::from_str(&format!(
            "View: unknown projection {code} (register it with addProj4Definition)"
        ))
    })?;
    Ok(ol_web::userproj::view_projection(&proj))
}

/// Current view projection code of a view cell.
fn view_code(cell: &ViewCell) -> String {
    cell.read(|v| v.projection().code.clone())
}

fn to_user_xy(c: [f64; 2], code: &str) -> Vec<f64> {
    ol_web::userproj::to_user_coordinate(c, code).to_vec()
}

fn from_user_xy(c: [f64; 2], code: &str) -> [f64; 2] {
    ol_web::userproj::from_user_coordinate(c, code)
}

thread_local! {
    /// View projection of the most recently created map; used by overlays,
    /// which are not tied to a view until added.
    static ACTIVE_VIEW_CODE: RefCell<String> = RefCell::new("EPSG:3857".to_string());
}

pub(crate) fn active_view_code() -> String {
    ACTIVE_VIEW_CODE.with(|c| c.borrow().clone())
}

fn view_from_options(options: &JsValue) -> Result<CoreView, JsValue> {
    let mut v = CoreView::with_projection(view_projection_of(options)?);
    let code = v.projection().code.clone();
    let flag = |k: &str| get(options, k).is_truthy();
    let opt_bool = |k: &str| get(options, k).as_bool();
    let list = {
        let r = get(options, "resolutions");
        array_arg(&r).map(|a| {
            (0..a.length())
                .filter_map(|i| a.get(i).as_f64())
                .collect::<Vec<f64>>()
        })
    };
    let constrain_rotation = {
        let c = get(options, "constrainRotation");
        match (c.as_bool(), c.as_f64()) {
            (Some(false), _) => Some(ol_core::view::ConstrainRotation::Off),
            (_, Some(n)) if n != 0.0 => Some(ol_core::view::ConstrainRotation::Steps(n)),
            (Some(true), _) => Some(ol_core::view::ConstrainRotation::SnapZero),
            _ => None,
        }
    };
    v.apply_constraint_options(&ol_core::view::ConstraintOptions {
        // In user coordinates when a user projection is set.
        extent: extent_arg(&get(options, "extent"))
            .map(|e| ol_web::userproj::from_user_extent(e, &code)),
        constrain_only_center: flag("constrainOnlyCenter"),
        smooth_extent_constraint: opt_bool("smoothExtentConstraint"),
        show_full_extent: flag("showFullExtent"),
        multi_world: flag("multiWorld"),
        resolutions: list,
        zoom_factor: get(options, "zoomFactor").as_f64(),
        max_resolution: get(options, "maxResolution").as_f64(),
        min_resolution: get(options, "minResolution").as_f64(),
        min_zoom: get(options, "minZoom").as_f64(),
        max_zoom: get(options, "maxZoom").as_f64(),
        constrain_resolution: flag("constrainResolution"),
        enable_rotation: opt_bool("enableRotation"),
        constrain_rotation,
    });
    let resolution = match (
        get(options, "resolution").as_f64(),
        get(options, "zoom").as_f64(),
    ) {
        (Some(r), _) => r,
        (None, Some(z)) => v.resolution_for_zoom(z),
        _ => v.max_resolution,
    };
    let center = match array_arg(&get(options, "center")) {
        Some(c) => from_user_xy(
            [
                c.get(0).as_f64().unwrap_or(0.0),
                c.get(1).as_f64().unwrap_or(0.0),
            ],
            &code,
        ),
        None => [0.0, 0.0],
    };
    v.set_resolution(resolution);
    v.set_center(center);
    v.set_rotation(get(options, "rotation").as_f64().unwrap_or(0.0));
    Ok(v)
}

fn extent_arg(e: &JsValue) -> Option<[f64; 4]> {
    let a = array_arg(e)?;
    if a.length() != 4 {
        return None;
    }
    let n = |i| a.get(i).as_f64().filter(|x| x.is_finite());
    Some([n(0)?, n(1)?, n(2)?, n(3)?])
}

/// `padding` as `[top, right, bottom, left]`.
fn padding_arg(p: &JsValue) -> [f64; 4] {
    let Some(a) = array_arg(p) else {
        return [0.0; 4];
    };
    let n = |i| a.get(i).as_f64().unwrap_or(0.0);
    [n(0), n(1), n(2), n(3)]
}

fn coord_arg(c: &JsValue) -> Option<[f64; 2]> {
    let a = array_arg(c)?;
    Some([a.get(0).as_f64()?, a.get(1).as_f64()?])
}

fn easing_by_name(n: &str) -> fn(f64) -> f64 {
    match n {
        "linear" => ol_core::easing::linear,
        "easeIn" => ol_core::easing::ease_in,
        "easeOut" => ol_core::easing::ease_out,
        "upAndDown" => ol_core::easing::up_and_down,
        _ => ol_core::easing::in_and_out,
    }
}

/// The `easing` option: a name or a function `t -> progress` (called in the
/// frame loop; it must not call back into the view). A function that
/// throws or returns a non-number gives `t` (linear) for that frame.
fn easing_option(v: &JsValue) -> (fn(f64) -> f64, Option<ol_core::view::CustomEasing>) {
    if let Some(f) = v.dyn_ref::<Function>() {
        let f = f.clone();
        let c = ol_core::view::CustomEasing(Rc::new(move |t| {
            match f.call1(&JsValue::NULL, &JsValue::from_f64(t)) {
                Ok(r) => r.as_f64().unwrap_or(t),
                Err(e) => {
                    web_sys::console::error_1(&e);
                    t
                }
            }
        }));
        return (ol_core::easing::in_and_out, Some(c));
    }
    (easing_by_name(&v.as_string().unwrap_or_default()), None)
}

#[wasm_bindgen(js_class = View)]
impl View {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<View, JsValue> {
        Ok(wrap_view(Rc::new(ViewCell::new(view_from_options(
            options,
        )?))))
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.id
    }
    #[wasm_bindgen(getter)]
    pub fn center(&self) -> Array {
        self.get_center()
    }
    #[wasm_bindgen(getter)]
    pub fn resolution(&self) -> f64 {
        self.get_resolution()
    }
    #[wasm_bindgen(getter)]
    pub fn rotation(&self) -> f64 {
        self.get_rotation()
    }
    /// Center in the user projection when `useGeographic()` is active,
    /// else in the view projection.
    #[wasm_bindgen(js_name = getCenter)]
    pub fn get_center(&self) -> Array {
        let code = view_code(&self.cell);
        let c = to_user_xy(self.cell.read(|v| v.center()), &code);
        Array::of2(&c[0].into(), &c[1].into())
    }
    #[wasm_bindgen(js_name = setCenter)]
    pub fn set_center(&self, c: &JsValue) {
        if let Some(c) = coord_arg(c) {
            let c = from_user_xy(c, &view_code(&self.cell));
            self.cell.update(|v| {
                v.cancel_animations();
                v.set_center(c)
            });
        }
    }
    /// The view projection as `ProjectionInfo`.
    #[wasm_bindgen(js_name = getProjection)]
    pub fn get_projection(&self) -> JsValue {
        helpers::proj_get(&JsValue::from_str(&view_code(&self.cell)))
    }
    #[wasm_bindgen(js_name = getResolution)]
    pub fn get_resolution(&self) -> f64 {
        self.cell.read(|v| v.resolution())
    }
    #[wasm_bindgen(js_name = setResolution)]
    pub fn set_resolution(&self, r: f64) {
        self.cell.update(|v| {
            v.cancel_animations();
            v.set_resolution(r)
        });
    }
    #[wasm_bindgen(js_name = getZoom)]
    pub fn get_zoom(&self) -> f64 {
        self.cell.read(|v| v.zoom())
    }
    #[wasm_bindgen(js_name = setZoom)]
    pub fn set_zoom(&self, z: f64) {
        self.cell.update(|v| {
            v.cancel_animations();
            v.set_zoom(z)
        });
    }
    #[wasm_bindgen(js_name = getRotation)]
    pub fn get_rotation(&self) -> f64 {
        self.cell.read(|v| v.rotation())
    }
    #[wasm_bindgen(js_name = setRotation)]
    pub fn set_rotation(&self, r: f64) {
        self.cell.update(|v| {
            v.cancel_animations();
            v.set_rotation(r)
        });
    }
    #[wasm_bindgen(js_name = getAnimating)]
    pub fn get_animating(&self) -> bool {
        self.cell.read(|v| v.is_animating())
    }
    #[wasm_bindgen(js_name = cancelAnimations)]
    pub fn cancel_animations(&self) {
        self.cell.update(|v| v.cancel_animations());
    }

    #[wasm_bindgen(js_name = getMinZoom)]
    pub fn get_min_zoom(&self) -> f64 {
        self.cell.read(|v| v.min_zoom())
    }
    #[wasm_bindgen(js_name = getMinResolution)]
    pub fn get_min_resolution(&self) -> f64 {
        self.cell.read(|v| v.min_resolution_limit())
    }
    #[wasm_bindgen(js_name = getMaxResolution)]
    pub fn get_max_resolution(&self) -> f64 {
        self.cell.read(|v| v.max_resolution_limit())
    }
    /// The explicit `resolutions` option, or undefined.
    #[wasm_bindgen(js_name = getResolutions)]
    pub fn get_resolutions(&self) -> Option<Array> {
        self.cell.read(|v| {
            v.resolutions()
                .map(|l| l.iter().map(|x| JsValue::from_f64(*x)).collect())
        })
    }
    /// Whether the view has a center and resolution.
    #[wasm_bindgen(js_name = isDef)]
    pub fn is_def(&self) -> bool {
        true
    }
    #[wasm_bindgen(js_name = getConstrainedZoom)]
    pub fn get_constrained_zoom(&self, z: f64) -> f64 {
        self.cell.read(|v| v.constrained_zoom(z))
    }
    #[wasm_bindgen(js_name = getConstrainedResolution)]
    pub fn get_constrained_resolution(&self, r: f64, direction: Option<i32>) -> f64 {
        self.cell
            .read(|v| v.constrained_resolution(r, direction.unwrap_or(0)))
    }
    #[wasm_bindgen(js_name = getConstrainedCenter)]
    pub fn get_constrained_center(&self, c: &JsValue) -> Option<Vec<f64>> {
        let code = view_code(&self.cell);
        let c = from_user_xy(coord_arg(c)?, &code);
        Some(to_user_xy(
            self.cell.read(|v| v.constrained_center(c)),
            &code,
        ))
    }
    #[wasm_bindgen(js_name = getResolutionForZoom)]
    pub fn get_resolution_for_zoom(&self, z: f64) -> f64 {
        self.cell.read(|v| v.resolution_for_zoom(z))
    }
    #[wasm_bindgen(js_name = getZoomForResolution)]
    pub fn get_zoom_for_resolution(&self, r: f64) -> f64 {
        self.cell.read(|v| v.zoom_for_resolution(r))
    }
    #[wasm_bindgen(js_name = getMaxZoom)]
    pub fn get_max_zoom(&self) -> f64 {
        self.cell.read(|v| v.max_zoom())
    }
    /// Re-applies the resolution constraint to the current resolution.
    #[wasm_bindgen(js_name = setMinZoom)]
    pub fn set_min_zoom(&self, z: f64) {
        self.cell.update(|v| v.set_min_zoom(z));
    }
    #[wasm_bindgen(js_name = setMaxZoom)]
    pub fn set_max_zoom(&self, z: f64) {
        self.cell.update(|v| v.set_max_zoom(z));
    }
    /// Snap resolutions to integer zoom levels (also affects wheel zoom).
    #[wasm_bindgen(js_name = setConstrainResolution)]
    pub fn set_constrain_resolution(&self, on: bool) {
        self.cell.update(|v| v.set_constrain_resolution(on));
    }
    #[wasm_bindgen(js_name = getConstrainResolution)]
    pub fn get_constrain_resolution(&self) -> bool {
        self.cell.read(|v| v.constrain_resolution())
    }

    /// Extent of the view for `size` (`[w, h]` css px), or for the size of
    /// the map showing it when omitted. Undefined when neither is known.
    #[wasm_bindgen(js_name = calculateExtent)]
    pub fn calculate_extent(&self, size: &JsValue) -> Option<Vec<f64>> {
        let s = if size.is_undefined() || size.is_null() {
            self.cell.size()?
        } else {
            coord_arg(size)?
        };
        let code = view_code(&self.cell);
        let e = self.cell.read(|v| v.calculate_extent(s[0], s[1]));
        Some(ol_web::userproj::to_user_extent(e, &code).to_vec())
    }
    /// `calculateExtent()` for the attached map's size.
    #[wasm_bindgen(js_name = getExtent)]
    pub fn get_extent(&self) -> Option<Vec<f64>> {
        self.calculate_extent(&JsValue::UNDEFINED)
    }

    /// `fit(extent, {padding: [top, right, bottom, left], maxZoom,
    /// duration})`. Extents only (no geometry argument). If the map size is
    /// not known yet the (latest) request is applied once it is. With
    /// `duration` > 0 the view animates to the result.
    pub fn fit(&self, extent: &JsValue, options: &JsValue) -> Result<(), JsValue> {
        let extent = extent_arg(extent)
            .ok_or_else(|| JsValue::from_str("fit: extent must be [minX, minY, maxX, maxY]"))?;
        let extent = ol_web::userproj::from_user_extent(extent, &view_code(&self.cell));
        self.cell.fit(FitRequest {
            extent,
            padding: padding_arg(&get(options, "padding")),
            max_zoom: get(options, "maxZoom").as_f64(),
            duration: get(options, "duration").as_f64().unwrap_or(0.0),
        });
        Ok(())
    }

    /// `animate({center, zoom, resolution, rotation, duration, easing})`.
    /// `easing` is a name ("linear", "easeIn", "easeOut", "inAndOut",
    /// "upAndDown") or a function `t -> progress` (see `easing_*`). Steps advance only while the view is
    /// attached to a running map; the end state matches OpenLayers.
    pub fn animate(&self, options: &JsValue) {
        let (easing, custom_easing) = easing_option(&get(options, "easing"));
        let code = view_code(&self.cell);
        let opts = AnimateOptions {
            center: coord_arg(&get(options, "center")).map(|c| from_user_xy(c, &code)),
            resolution: get(options, "resolution").as_f64(),
            zoom: get(options, "zoom").as_f64(),
            rotation: get(options, "rotation").as_f64(),
            anchor: coord_arg(&get(options, "anchor")).map(|c| from_user_xy(c, &code)),
            duration: get(options, "duration").as_f64().unwrap_or(1000.0),
            easing,
            custom_easing,
        };
        self.cell.update(|v| v.animate(opts));
    }
}

type Listeners = Rc<RefCell<ListenerSet<Function>>>;

/// Live view of a map's layer list (`map.getLayers()`): changes go to the
/// map. Elements are new JS objects sharing layer state, so use `remove`
/// with any object for the layer rather than relying on `===`.
#[wasm_bindgen(js_name = LayerCollection)]
pub struct LayerCollection {
    set: Rc<LayerSet>,
}

#[wasm_bindgen(js_class = LayerCollection)]
impl LayerCollection {
    #[wasm_bindgen(js_name = getArray)]
    pub fn get_array(&self) -> Array {
        (0..self.set.len())
            .filter_map(|i| self.set.get(i))
            .map(wrap_layer)
            .collect()
    }
    #[wasm_bindgen(js_name = getLength)]
    pub fn get_length(&self) -> u32 {
        self.set.len() as u32
    }
    #[wasm_bindgen(getter)]
    pub fn length(&self) -> u32 {
        self.get_length()
    }
    pub fn item(&self, i: u32) -> JsValue {
        self.set
            .get(i as usize)
            .map_or(JsValue::UNDEFINED, wrap_layer)
    }
    /// Appends; returns the new length. Throws if `layer` is not a layer or
    /// is already in the list.
    pub fn push(&self, layer: &JsValue) -> Result<u32, JsValue> {
        self.insert_at(self.set.len() as u32, layer)?;
        Ok(self.get_length())
    }
    #[wasm_bindgen(js_name = insertAt)]
    pub fn insert_at(&self, index: u32, layer: &JsValue) -> Result<(), JsValue> {
        let c = layer_cell_of(layer).ok_or_else(|| JsValue::from_str("not a layer"))?;
        if self.set.insert(index as usize, c) {
            Ok(())
        } else {
            Err(JsValue::from_str("layer is already in the collection"))
        }
    }
    /// Removes the layer; returns it, or undefined if it was not present.
    pub fn remove(&self, layer: &JsValue) -> JsValue {
        match layer_cell_of(layer) {
            Some(c) if self.set.remove(&c) => wrap_layer(c),
            _ => JsValue::UNDEFINED,
        }
    }
    #[wasm_bindgen(js_name = removeAt)]
    pub fn remove_at(&self, i: u32) -> JsValue {
        self.set
            .remove_at(i as usize)
            .map_or(JsValue::UNDEFINED, wrap_layer)
    }
    pub fn clear(&self) {
        while self.set.remove_at(self.set.len().wrapping_sub(1)).is_some() {}
    }
}

#[wasm_bindgen(js_name = Map)]
pub struct Map {
    handle: Rc<RefCell<Option<MapHandle>>>,
    view: Rc<ViewCell>,
    layers: Rc<LayerSet>,
    interactions: Rc<InteractionSet>,
    /// The target as given by JS (id string or element), for `getTarget`.
    target: Rc<RefCell<JsValue>>,
    target_el: Rc<RefCell<Option<web_sys::HtmlElement>>>,
    host: Rc<MapHost>,
    controls: controls::JsList,
    overlays: controls::JsList,
    listeners: Listeners,
    disposed: Rc<Cell<bool>>,
}

fn resolve_target(t: &JsValue) -> Result<Option<web_sys::HtmlElement>, String> {
    if t.is_undefined() || t.is_null() {
        return Ok(None);
    }
    if let Some(id) = t.as_string() {
        return web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id(&id))
            .ok_or_else(|| "target element not found".to_string())?
            .dyn_into()
            .map(Some)
            .map_err(|_| "target is not an HTMLElement".to_string());
    }
    t.clone()
        .dyn_into()
        .map(Some)
        .map_err(|_| "target must be an element or id".to_string())
}

type Parsed = (
    Option<web_sys::HtmlElement>,
    Rc<LayerSet>,
    Rc<ViewCell>,
    Rc<InteractionSet>,
);

fn parse(options: &JsValue) -> Result<Parsed, String> {
    let target = resolve_target(&get(options, "target"))?;
    let layers = Rc::new(LayerSet::new());
    if let Some(ls) = array_arg(&get(options, "layers")) {
        for l in ls.iter() {
            let cell = layer_cell_of(&l).ok_or("unsupported layer")?;
            layers.push(cell);
        }
    }
    let v = get(options, "view");
    let existing = get(&v, "_id")
        .as_f64()
        .and_then(|id| VIEWS.with(|m| m.borrow().get(&(id as u32)).and_then(Weak::upgrade)));
    let cell = match existing {
        Some(c) => c,
        None => Rc::new(ViewCell::new(
            view_from_options(&v).map_err(|e| e.as_string().unwrap_or_default())?,
        )),
    };
    ACTIVE_VIEW_CODE.with(|c| *c.borrow_mut() = view_code(&cell));
    let interactions = initial_interactions(&get(options, "interactions"))?;
    Ok((target, layers, cell, interactions))
}

/// `originalEvent` of a pointer-derived map event.
fn detail_object(d: &ol_web::PointerDetail) -> JsValue {
    let o = Object::new();
    let set = |k: &str, v: &JsValue| {
        let _ = Reflect::set(&o, &JsValue::from_str(k), v);
    };
    set("shiftKey", &d.shift.into());
    set("altKey", &d.alt.into());
    set("ctrlKey", &d.ctrl.into());
    set("metaKey", &d.meta.into());
    set("button", &JsValue::from_f64(d.button as f64));
    set("pointerType", &JsValue::from_str(&d.pointer_type));
    set("isPrimary", &d.primary.into());
    o.into()
}

fn make_sink(listeners: Listeners, host: Rc<MapHost>) -> EventSink {
    Rc::new(move |e: MapEvent| {
        host.handle_event(&e);
        let fs: Vec<Function> = listeners.borrow_mut().take_for(e.typ);
        if fs.is_empty() {
            return;
        }
        let ev = Object::new();
        let set = |k: &str, v: &JsValue| {
            let _ = Reflect::set(&ev, &JsValue::from_str(k), v);
        };
        set("type", &JsValue::from_str(e.typ.name()));
        if let Some(c) = e.coordinate {
            let c = to_user_xy(c, &view_code(&host.view));
            set("coordinate", &Array::of2(&c[0].into(), &c[1].into()));
        }
        if let Some(p) = e.pixel {
            set("pixel", &Array::of2(&p[0].into(), &p[1].into()));
            set("originalEvent", &detail_object(&e.detail));
        }
        for f in fs {
            if let Err(err) = f.call1(&JsValue::NULL, &ev) {
                web_sys::console::error_1(&err);
            }
        }
    })
}

thread_local! {
    /// Handles of live maps, so a map keeps running after JS drops the
    /// wrapper (garbage collection frees it) until `dispose()`.
    static LIVE_MAPS: RefCell<Vec<Rc<RefCell<Option<MapHandle>>>>> = const { RefCell::new(Vec::new()) };
}

#[wasm_bindgen(js_class = Map)]
impl Map {
    /// `new Map({target, layers, view})`: initialization (WebGPU adapter
    /// request) continues asynchronously; errors are logged to the console.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<Map, JsValue> {
        let (target_el, layers, view, interactions) =
            parse(options).map_err(|e| JsValue::from_str(&e))?;
        let target_el = Rc::new(RefCell::new(target_el));
        let listeners: Listeners = Rc::new(RefCell::new(ListenerSet::default()));
        let handle = Rc::new(RefCell::new(None));
        // A map must outlive its JS wrapper (cases do `new Map(...)` and drop
        // the reference): keep the handle in a registry until `dispose`.
        LIVE_MAPS.with(|l| l.borrow_mut().push(handle.clone()));
        let disposed = Rc::new(Cell::new(false));
        let host = MapHost::new(view.clone(), layers.clone(), target_el.clone());
        let controls_list: controls::JsList = Rc::new(RefCell::new(Vec::new()));
        controls::initial_controls(&host, &controls_list, &get(options, "controls"))?;
        interactions
            .edit_env()
            .set_context(Some(layers.clone()), Some(view.clone()));
        let is = interactions.clone();
        let (h, d, te, v, sink, ls) = (
            handle.clone(),
            disposed.clone(),
            target_el.clone(),
            view.clone(),
            make_sink(listeners.clone(), host.clone()),
            layers.clone(),
        );
        let initial = te.borrow().clone();
        wasm_bindgen_futures::spawn_local(async move {
            match ol_web::create_map(initial, ls, v, is, sink).await {
                Ok(m) if d.get() => m.dispose(),
                Ok(m) => {
                    // The target may have changed while initializing.
                    m.set_target(te.borrow().clone());
                    *h.borrow_mut() = Some(m);
                }
                Err(e) => web_sys::console::error_1(&JsValue::from_str(&e)),
            }
        });
        Ok(Map {
            handle,
            view,
            layers,
            interactions,
            target: Rc::new(RefCell::new(get(options, "target"))),
            target_el,
            host,
            controls: controls_list,
            overlays: Rc::new(RefCell::new(Vec::new())),
            listeners,
            disposed,
        })
    }

    /// The live view; shares state with this map.
    #[wasm_bindgen(js_name = getView)]
    pub fn get_view(&self) -> View {
        wrap_view(self.view.clone())
    }

    /// The live layer list (insertion order; drawn by zIndex, ties in
    /// list order).
    #[wasm_bindgen(js_name = getLayers)]
    pub fn get_layers(&self) -> LayerCollection {
        LayerCollection {
            set: self.layers.clone(),
        }
    }

    /// The live interaction list (dispatched last to first).
    #[wasm_bindgen(js_name = getInteractions)]
    pub fn get_interactions(&self) -> InteractionCollection {
        InteractionCollection {
            set: self.interactions.clone(),
        }
    }

    #[wasm_bindgen(js_name = addInteraction)]
    pub fn add_interaction(&self, i: &JsValue) -> Result<(), JsValue> {
        self.get_interactions().push(i).map(|_| ())
    }

    /// Returns the removed interaction, or undefined if it was not in the map.
    #[wasm_bindgen(js_name = removeInteraction)]
    pub fn remove_interaction(&self, i: &JsValue) -> JsValue {
        self.get_interactions().remove(i)
    }

    #[wasm_bindgen(js_name = addLayer)]
    pub fn add_layer(&self, layer: &JsValue) -> Result<(), JsValue> {
        self.get_layers().push(layer).map(|_| ())
    }

    /// Returns the removed layer, or undefined if it was not in the map.
    #[wasm_bindgen(js_name = removeLayer)]
    pub fn remove_layer(&self, layer: &JsValue) -> JsValue {
        self.get_layers().remove(layer)
    }

    /// Css pixel of a map coordinate, or undefined before the map size is
    /// known.
    #[wasm_bindgen(js_name = getPixelFromCoordinate)]
    pub fn get_pixel_from_coordinate(&self, c: &JsValue) -> Option<Vec<f64>> {
        let (c, s) = (coord_arg(c)?, self.view.size()?);
        let c = from_user_xy(c, &view_code(&self.view));
        Some(
            self.view
                .read(|v| v.coordinate_to_pixel(c, s[0], s[1]))
                .to_vec(),
        )
    }

    #[wasm_bindgen(js_name = getCoordinateFromPixel)]
    pub fn get_coordinate_from_pixel(&self, p: &JsValue) -> Option<Vec<f64>> {
        let (p, s) = (coord_arg(p)?, self.view.size()?);
        let c = self
            .view
            .read(|v| v.pixel_to_coordinate(p[0], p[1], s[0], s[1]));
        Some(to_user_xy(c, &view_code(&self.view)))
    }

    #[wasm_bindgen(js_name = getTarget)]
    pub fn get_target(&self) -> JsValue {
        self.target.borrow().clone()
    }

    /// Accepts an element, an element id, or null/undefined to detach.
    #[wasm_bindgen(js_name = setTarget)]
    pub fn set_target(&self, t: &JsValue) -> Result<(), JsValue> {
        let el = resolve_target(t).map_err(|e| JsValue::from_str(&e))?;
        *self.target.borrow_mut() = t.clone();
        *self.target_el.borrow_mut() = el.clone();
        if let Some(h) = self.handle.borrow().as_ref() {
            h.set_target(el);
        }
        self.host.sync();
        Ok(())
    }

    /// Adds a control (`new Zoom()`, ...). Throws if `c` is not a control.
    #[wasm_bindgen(js_name = addControl)]
    pub fn add_control(&self, c: &JsValue) -> Result<(), JsValue> {
        controls::add_control(&self.host, &self.controls, c)
    }

    /// The live control list (`getArray/getLength/item/push/remove/clear/
    /// extend`; no events).
    #[wasm_bindgen(js_name = getControls)]
    pub fn get_controls(&self) -> controls::ControlCollection {
        controls::ControlCollection {
            host: self.host.clone(),
            list: self.controls.clone(),
        }
    }

    /// The live overlay list.
    #[wasm_bindgen(js_name = getOverlays)]
    pub fn get_overlays(&self) -> controls::OverlayCollection {
        // drop overlays removed through `overlay.setMap(null)`
        let live = self.host.overlays();
        self.overlays.borrow_mut().retain(|j| {
            controls::overlay_of(j).is_some_and(|x| live.iter().any(|l| Rc::ptr_eq(l, &x)))
        });
        controls::OverlayCollection {
            host: self.host.clone(),
            list: self.overlays.clone(),
        }
    }

    /// Css pixel of a DOM event (or an object with `clientX/clientY`, or
    /// with an `originalEvent`) relative to the map element.
    #[wasm_bindgen(js_name = getEventPixel)]
    pub fn get_event_pixel(&self, event: &JsValue) -> Option<Vec<f64>> {
        let src = if get(event, "originalEvent").is_object() {
            get(event, "originalEvent")
        } else {
            event.clone()
        };
        let (x, y) = (
            get(&src, "clientX").as_f64()?,
            get(&src, "clientY").as_f64()?,
        );
        let el = self.target_el.borrow().clone()?;
        let r = el.get_bounding_client_rect();
        Some(ol_web::logic::relative_pos([x, y], [r.left(), r.top()]).to_vec())
    }

    /// `getCoordinateFromPixel(getEventPixel(event))`.
    #[wasm_bindgen(js_name = getEventCoordinate)]
    pub fn get_event_coordinate(&self, event: &JsValue) -> Option<Vec<f64>> {
        let p = self.get_event_pixel(event)?;
        self.get_coordinate_from_pixel(&Array::of2(&p[0].into(), &p[1].into()))
    }

    /// Returns whether the control was on the map.
    #[wasm_bindgen(js_name = removeControl)]
    pub fn remove_control(&self, c: &JsValue) -> bool {
        controls::remove_control(&self.host, &self.controls, c)
    }

    #[wasm_bindgen(js_name = addOverlay)]
    pub fn add_overlay(&self, o: &JsValue) -> Result<(), JsValue> {
        controls::add_overlay(&self.host, &self.overlays, o)
    }

    #[wasm_bindgen(js_name = removeOverlay)]
    pub fn remove_overlay(&self, o: &JsValue) -> bool {
        controls::remove_overlay(&self.host, &self.overlays, o)
    }

    /// `[width, height]` in css pixels, or undefined before the map is ready.
    #[wasm_bindgen(js_name = getSize)]
    pub fn get_size(&self) -> Option<Vec<f64>> {
        self.handle.borrow().as_ref().map(|h| h.size().to_vec())
    }

    #[wasm_bindgen(js_name = updateSize)]
    pub fn update_size(&self) {
        if let Some(h) = self.handle.borrow().as_ref() {
            h.update_size();
        }
    }

    #[wasm_bindgen(js_name = getCenter)]
    pub fn get_center(&self) -> Vec<f64> {
        self.view.read(|v| v.center().to_vec())
    }

    #[wasm_bindgen(js_name = getResolution)]
    pub fn get_resolution(&self) -> f64 {
        self.view.read(|v| v.resolution())
    }

    /// Events: moveend, movestart, click, singleclick, dblclick,
    /// pointermove, pointerdrag, postrender, rendercomplete, loadstart,
    /// loadend. The listener receives `{type, coordinate, pixel,
    /// originalEvent: {shiftKey, altKey, ctrlKey, metaKey, button,
    /// pointerType, isPrimary}}` (the last three groups for pointer events
    /// only). Returns a key `{type, listener, key, unlisten}` for
    /// `un(key)` / `unByKey`.
    pub fn on(&self, typ: &str, f: &Function) -> Result<JsValue, JsValue> {
        self.add_listener(typ, f, false)
    }

    /// Like `on`, removed after the first call.
    pub fn once(&self, typ: &str, f: &Function) -> Result<JsValue, JsValue> {
        self.add_listener(typ, f, true)
    }

    /// `un(key)` or `un(type, listener)`; removes the first match.
    pub fn un(&self, typ: &JsValue, f: &JsValue) -> Result<(), JsValue> {
        if let Some(k) = get(typ, "key").as_f64() {
            self.listeners.borrow_mut().remove_key(k as u32);
            return Ok(());
        }
        let name = typ
            .as_string()
            .ok_or_else(|| JsValue::from_str("un: expected a key or an event type"))?;
        let t = event_type(&name)?;
        if let Some(f) = f.dyn_ref::<Function>() {
            self.listeners.borrow_mut().remove_fn(t, f);
        }
        Ok(())
    }
}

fn event_type(typ: &str) -> Result<MapEventType, JsValue> {
    MapEventType::from_name(typ)
        .ok_or_else(|| JsValue::from_str(&format!("unsupported event type: {typ}")))
}

impl Map {
    fn hits(
        &self,
        pixel: &JsValue,
        options: &JsValue,
    ) -> Vec<(Rc<ol_web::vector::FeatureCell>, Rc<LayerCell>)> {
        let Some(p) = coord_arg(pixel) else {
            return Vec::new();
        };
        let tol = get(options, "hitTolerance").as_f64().unwrap_or(0.0);
        let filter = get(options, "layerFilter");
        let accept = |l: &Rc<LayerCell>| match filter.dyn_ref::<Function>() {
            Some(f) => f
                .call1(&JsValue::NULL, &wrap_layer(l.clone()))
                .map(|v| v.is_truthy())
                .unwrap_or(false),
            None => true,
        };
        ol_web::logic::hit_layers(&self.layers, &self.view, p, tol, &accept)
    }

    fn add_listener(&self, typ: &str, f: &Function, once: bool) -> Result<JsValue, JsValue> {
        let t = event_type(typ)?;
        let key = self.listeners.borrow_mut().add(t, f.clone(), once);
        let o = Object::new();
        let set = |k: &str, v: &JsValue| {
            let _ = Reflect::set(&o, &JsValue::from_str(k), v);
        };
        set("type", &JsValue::from_str(typ));
        set("listener", f);
        set("key", &JsValue::from_f64(key as f64));
        let ls = self.listeners.clone();
        helpers::add_unlisten(&o, move || {
            ls.borrow_mut().remove_key(key);
        });
        Ok(o.into())
    }
}

#[wasm_bindgen(js_class = Map)]
impl Map {
    /// Calls `callback(feature, layer)` for each feature at the css `pixel`,
    /// topmost first (layers by zIndex, features by style z-order), until it
    /// returns a truthy value, which is returned. `options`:
    /// `{layerFilter(layer), hitTolerance}` (px). Hit areas follow the
    /// style (symbol radius, stroke width, fill) plus the tolerance.
    #[wasm_bindgen(js_name = forEachFeatureAtPixel)]
    pub fn for_each_feature_at_pixel(
        &self,
        pixel: &JsValue,
        callback: &Function,
        options: &JsValue,
    ) -> JsValue {
        for (f, l) in self.hits(pixel, options) {
            let r = callback.call2(
                &JsValue::NULL,
                &Feature::from_cell(f).into(),
                &wrap_layer(l),
            );
            match r {
                Ok(v) if v.is_truthy() => return v,
                Ok(_) => {}
                Err(e) => {
                    web_sys::console::error_1(&e);
                    break;
                }
            }
        }
        JsValue::UNDEFINED
    }

    /// All features at `pixel`, topmost first (same options).
    #[wasm_bindgen(js_name = getFeaturesAtPixel)]
    pub fn get_features_at_pixel(&self, pixel: &JsValue, options: &JsValue) -> Array {
        let mut seen: Vec<*const ol_web::vector::FeatureCell> = Vec::new();
        let out = Array::new();
        for (f, _) in self.hits(pixel, options) {
            if !seen.contains(&Rc::as_ptr(&f)) {
                seen.push(Rc::as_ptr(&f));
                out.push(&Feature::from_cell(f).into());
            }
        }
        out
    }

    #[wasm_bindgen(js_name = hasFeatureAtPixel)]
    pub fn has_feature_at_pixel(&self, pixel: &JsValue, options: &JsValue) -> bool {
        !self.hits(pixel, options).is_empty()
    }

    /// Stops the frame loop, removes DOM and map listeners and the canvas.
    /// Idempotent. The Rust closures are freed in a microtask so disposing
    /// from inside an event callback is safe.
    pub fn dispose(&self) {
        self.disposed.set(true);
        LIVE_MAPS.with(|l| l.borrow_mut().retain(|x| !Rc::ptr_eq(x, &self.handle)));
        self.host.dispose();
        self.listeners.borrow_mut().clear();
        let h = self.handle.borrow_mut().take();
        if let Some(h) = h {
            h.dispose();
            wasm_bindgen_futures::spawn_local(async move { drop(h) });
        }
    }
}
