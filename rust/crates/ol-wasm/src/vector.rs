//! Vector facade: Feature, geometry classes, VectorSource and the style
//! classes. The state lives in `ol_web::vector` / `ol_web::style_spec`
//! (native tested); this file only converts JS values.
use super::{coord_arg, extent_arg, get};
use js_sys::{Array, Function, Object, Reflect};
use ol_geom::feature::Id;
use ol_geom::{Feature as CoreFeature, Geometry};
use ol_render::style::{
    CircleStyle, FeatureStyle, Fill as RFill, IconStyle, ImageStyle, RegularShape as RRegularShape,
    Stroke as RStroke, TextStyle,
};
use ol_web::geomjson::{
    coordinates, first_last_full, from_geojson, from_kind_coords_with_layout, type_name,
};
use ol_web::style_spec::{self, IconOpts, RegularShapeOpts, StrokeOpts, TextOpts};
use ol_web::vector::{FeatureCell, SourceCell, StyleDef, StyleGeometry};
use serde_json::Value;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use wasm_bindgen::prelude::*;

fn err(s: impl Into<String>) -> JsValue {
    JsValue::from_str(&s.into())
}

// ---- JS <-> JSON ----

pub(crate) fn js_to_json(v: &JsValue) -> Value {
    if v.is_undefined() {
        return Value::Null;
    }
    js_sys::JSON::stringify(v)
        .ok()
        .and_then(|s| s.as_string())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null)
}

pub(crate) fn json_to_js(v: &Value) -> JsValue {
    js_sys::JSON::parse(&v.to_string()).unwrap_or(JsValue::UNDEFINED)
}

// ---- typed registry: JS object `_id` -> shared Rust state ----

thread_local! {
    static REG: RefCell<HashMap<u32, Weak<dyn Any>>> = RefCell::new(HashMap::new());
    #[allow(clippy::type_complexity)]
    static FNS: RefCell<Vec<(u64, u32, String, Function)>> = const { RefCell::new(Vec::new()) };
    static LAYER_STYLES: RefCell<HashMap<usize, JsValue>> = RefCell::new(HashMap::new());
}

/// Shared state of a JS wrapper. The `_id` is assigned lazily, so wrappers
/// that are only handed to JS callbacks never enter the registry.
pub(crate) struct Reg<T: 'static> {
    rc: Rc<T>,
    id: Cell<u32>,
}

impl<T: 'static> Reg<T> {
    pub(crate) fn new(rc: Rc<T>) -> Self {
        Self {
            rc,
            id: Cell::new(0),
        }
    }
    pub(crate) fn rc(&self) -> &Rc<T> {
        &self.rc
    }
    pub(crate) fn id(&self) -> u32 {
        if self.id.get() == 0 {
            let id = super::next_id();
            let rc: Rc<dyn Any> = self.rc.clone();
            let w: Weak<dyn Any> = Rc::downgrade(&rc);
            REG.with(|r| r.borrow_mut().insert(id, w));
            self.id.set(id);
        }
        self.id.get()
    }
}

impl<T: 'static> Drop for Reg<T> {
    fn drop(&mut self) {
        if self.id.get() != 0 {
            REG.with(|r| r.borrow_mut().remove(&self.id.get()));
        }
    }
}

/// The shared state behind a JS wrapper object of type `T`.
pub(crate) fn lookup<T: 'static>(o: &JsValue) -> Option<Rc<T>> {
    if !o.is_object() {
        return None;
    }
    let id = get(o, "_id").as_f64()? as u32;
    let rc = REG.with(|r| r.borrow().get(&id).and_then(Weak::upgrade))?;
    rc.downcast::<T>().ok()
}

// ---- geometry ----

pub(crate) struct GeomHandle {
    geom: RefCell<Geometry>,
    owner: RefCell<Option<Weak<FeatureCell>>>,
}

impl GeomHandle {
    fn rc(g: Geometry, owner: Option<Weak<FeatureCell>>) -> Rc<Self> {
        Rc::new(Self {
            geom: RefCell::new(g),
            owner: RefCell::new(owner),
        })
    }
    fn set_coordinates(&self, c: &JsValue, layout: Option<&str>) -> Result<(), JsValue> {
        let kind = type_name(&self.geom.borrow());
        let g = from_kind_coords_with_layout(kind, &js_to_json(c), layout).map_err(err)?;
        self.replace(g);
        Ok(())
    }
    /// Replace the geometry; a feature owning this handle is updated.
    fn replace(&self, g: Geometry) {
        *self.geom.borrow_mut() = g.clone();
        let owner = self.owner.borrow().as_ref().and_then(Weak::upgrade);
        if let Some(f) = owner {
            f.set_geometry(Some(g));
        }
    }
    fn current(&self) -> Geometry {
        self.geom.borrow().clone()
    }
}

macro_rules! geometry_class {
    ($rust:ident, $js:ident, $kind:literal) => {
        #[wasm_bindgen(js_name = $js)]
        pub struct $rust {
            h: Reg<GeomHandle>,
        }

        #[wasm_bindgen(js_class = $js)]
        impl $rust {
            /// Coordinates in the map projection (EPSG:3857 by default).
            #[wasm_bindgen(constructor)]
            pub fn new(coordinates: &JsValue, layout: Option<String>) -> Result<$rust, JsValue> {
                let g = from_kind_coords_with_layout(
                    $kind,
                    &js_to_json(coordinates),
                    layout.as_deref(),
                )
                .map_err(err)?;
                Ok($rust {
                    h: Reg::new(GeomHandle::rc(g, None)),
                })
            }
            #[wasm_bindgen(getter, js_name = _id)]
            pub fn id(&self) -> u32 {
                self.h.id()
            }
            #[wasm_bindgen(js_name = getType)]
            pub fn get_type(&self) -> String {
                $kind.to_string()
            }
            #[wasm_bindgen(js_name = getCoordinates)]
            pub fn get_coordinates(&self) -> JsValue {
                json_to_js(&coordinates(&self.h.rc.geom.borrow()))
            }
            /// Replaces the coordinates; a geometry obtained from a feature
            /// updates that feature (index and redraw).
            #[wasm_bindgen(js_name = setCoordinates)]
            pub fn set_coordinates(
                &self,
                c: &JsValue,
                layout: Option<String>,
            ) -> Result<(), JsValue> {
                self.h.rc.set_coordinates(c, layout.as_deref())
            }
            #[wasm_bindgen(js_name = getExtent)]
            pub fn get_extent(&self) -> Array {
                extent_js(&self.h.rc.geom.borrow().extent())
            }
            /// An independent copy (not linked to a feature).
            #[wasm_bindgen(js_name = clone)]
            pub fn clone_geometry(&self) -> JsValue {
                wrap_geometry(self.h.rc.current(), None)
            }
            /// The closest point of the geometry to `point`.
            #[wasm_bindgen(js_name = getClosestPoint)]
            pub fn get_closest_point(&self, point: &JsValue) -> Result<JsValue, JsValue> {
                let p = coord_arg(point).ok_or_else(|| err("expected a coordinate"))?;
                Ok(self
                    .h
                    .rc
                    .current()
                    .closest_point(p)
                    .map_or(JsValue::UNDEFINED, pair_js))
            }
            #[wasm_bindgen(js_name = intersectsCoordinate)]
            pub fn intersects_coordinate(&self, c: &JsValue) -> bool {
                coord_arg(c).is_some_and(|c| self.h.rc.current().contains_xy(c[0], c[1]))
            }
            #[wasm_bindgen(js_name = intersectsExtent)]
            pub fn intersects_extent(&self, e: &JsValue) -> bool {
                extent_arg(e).is_some_and(|e| self.h.rc.current().intersects_extent(&e))
            }
            /// Transforms in place between projection codes (or
            /// Projections); unknown codes throw.
            pub fn transform(
                &self,
                source: &JsValue,
                destination: &JsValue,
            ) -> Result<(), JsValue> {
                let s = crate::helpers::proj_code(source)
                    .ok_or_else(|| err("bad source projection"))?;
                let d = crate::helpers::proj_code(destination)
                    .ok_or_else(|| err("bad destination projection"))?;
                let g = ol_web::geomjson::transform_geometry(&self.h.rc.current(), &s, &d)
                    .map_err(err)?;
                self.h.rc.replace(g);
                Ok(())
            }
            /// Moves in place by `(deltaX, deltaY)`.
            pub fn translate(&self, delta_x: f64, delta_y: f64) {
                self.h
                    .rc
                    .replace(self.h.rc.current().translate(delta_x, delta_y));
            }
            /// Rotates in place by `angle` radians about `anchor`.
            pub fn rotate(&self, angle: f64, anchor: &JsValue) -> Result<(), JsValue> {
                let a = coord_arg(anchor).ok_or_else(|| err("expected an anchor coordinate"))?;
                self.h.rc.replace(self.h.rc.current().rotate(angle, a));
                Ok(())
            }
            /// Scales in place about `anchor` (default: extent center).
            pub fn scale(&self, sx: f64, sy: Option<f64>, anchor: &JsValue) {
                let g = self.h.rc.current();
                let a =
                    coord_arg(anchor).unwrap_or_else(|| ol_core::extent::get_center(&g.extent()));
                self.h.rc.replace(g.scale(sx, sy.unwrap_or(sx), a));
            }
            /// A simplified copy (Douglas-Peucker, `tolerance` in map units).
            pub fn simplify(&self, tolerance: f64) -> JsValue {
                wrap_geometry(self.h.rc.current().simplify(tolerance), None)
            }
            #[wasm_bindgen(js_name = getFirstCoordinate)]
            pub fn get_first_coordinate(&self) -> JsValue {
                first_last_full(&self.h.rc.current()).map_or(JsValue::UNDEFINED, |(f, _)| {
                    f.into_iter()
                        .map(JsValue::from_f64)
                        .collect::<Array>()
                        .into()
                })
            }
            #[wasm_bindgen(js_name = getLastCoordinate)]
            pub fn get_last_coordinate(&self) -> JsValue {
                first_last_full(&self.h.rc.current()).map_or(JsValue::UNDEFINED, |(_, l)| {
                    l.into_iter()
                        .map(JsValue::from_f64)
                        .collect::<Array>()
                        .into()
                })
            }
            /// Planar length (map units); lines and polygon rings.
            #[wasm_bindgen(js_name = getLength)]
            pub fn get_length(&self) -> f64 {
                self.h.rc.current().length()
            }
            /// Planar area (map units squared).
            #[wasm_bindgen(js_name = getArea)]
            pub fn get_area(&self) -> f64 {
                self.h.rc.current().area()
            }
        }
    };
}

geometry_class!(PointGeom, Point, "Point");
geometry_class!(LineStringGeom, LineString, "LineString");
geometry_class!(PolygonGeom, Polygon, "Polygon");
geometry_class!(MultiPointGeom, MultiPoint, "MultiPoint");
geometry_class!(MultiLineStringGeom, MultiLineString, "MultiLineString");
geometry_class!(MultiPolygonGeom, MultiPolygon, "MultiPolygon");

mod geom_extra;
pub(crate) mod style_extra;

/// `ol/geom/Polygon.js#fromExtent`: rectangular Polygon covering `extent`.
#[wasm_bindgen(js_name = polygon_fromExtent)]
pub fn polygon_from_extent(extent: &JsValue) -> Result<PolygonGeom, JsValue> {
    let e = extent_arg(extent).ok_or_else(|| err("extent must be [minX, minY, maxX, maxY]"))?;
    let ring = ol_geom::geo_types::LineString::from(vec![
        (e[0], e[1]),
        (e[0], e[3]),
        (e[2], e[3]),
        (e[2], e[1]),
        (e[0], e[1]),
    ]);
    let g = Geometry::new(ol_geom::geo_types::Geometry::Polygon(
        ol_geom::geo_types::Polygon::new(ring, vec![]),
    ));
    Ok(PolygonGeom {
        h: Reg::new(GeomHandle::rc(g, None)),
    })
}

// ---- Circle geometry ----

pub(crate) struct CircleHandle {
    c: RefCell<ol_geom::Circle>,
}

/// `ol/geom/Circle`: center and radius. Used as a feature geometry it is
/// stored as a 64-gon (`Polygon.fromCircle`), so later changes to the
/// circle do not update that feature.
#[wasm_bindgen(js_name = CircleGeometry)]
pub struct CircleGeom {
    h: Reg<CircleHandle>,
}

impl CircleGeom {
    fn from_circle(c: ol_geom::Circle) -> CircleGeom {
        CircleGeom {
            h: Reg::new(Rc::new(CircleHandle { c: RefCell::new(c) })),
        }
    }
    fn get(&self) -> ol_geom::Circle {
        *self.h.rc.c.borrow()
    }
}

#[wasm_bindgen(js_class = CircleGeometry)]
impl CircleGeom {
    /// `new Circle(center, radius)`.
    #[wasm_bindgen(constructor)]
    pub fn new(center: &JsValue, radius: Option<f64>) -> Result<CircleGeom, JsValue> {
        let c = coord_arg(center).ok_or_else(|| err("expected a center coordinate"))?;
        Ok(CircleGeom::from_circle(ol_geom::Circle::new(
            c,
            radius.unwrap_or(0.0),
        )))
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.h.id()
    }
    #[wasm_bindgen(js_name = getType)]
    pub fn get_type(&self) -> String {
        "Circle".into()
    }
    #[wasm_bindgen(js_name = getCenter)]
    pub fn get_center(&self) -> JsValue {
        pair_js(self.get().center)
    }
    #[wasm_bindgen(js_name = setCenter)]
    pub fn set_center(&self, c: &JsValue) {
        if let Some(c) = coord_arg(c) {
            self.h.rc.c.borrow_mut().center = c;
        }
    }
    #[wasm_bindgen(js_name = getRadius)]
    pub fn get_radius(&self) -> f64 {
        self.get().radius
    }
    #[wasm_bindgen(js_name = setRadius)]
    pub fn set_radius(&self, r: f64) {
        self.h.rc.c.borrow_mut().radius = r;
    }
    #[wasm_bindgen(js_name = getExtent)]
    pub fn get_extent(&self) -> Array {
        extent_js(&self.get().extent())
    }
    #[wasm_bindgen(js_name = clone)]
    pub fn clone_circle(&self) -> CircleGeom {
        CircleGeom::from_circle(self.get())
    }
    #[wasm_bindgen(js_name = intersectsCoordinate)]
    pub fn intersects_coordinate(&self, c: &JsValue) -> bool {
        coord_arg(c).is_some_and(|c| self.get().contains_xy(c[0], c[1]))
    }
    #[wasm_bindgen(js_name = intersectsExtent)]
    pub fn intersects_extent(&self, e: &JsValue) -> bool {
        extent_arg(e).is_some_and(|e| self.get().intersects_extent(&e))
    }
    /// The point itself when inside the disc, else the closest point on
    /// the circumference.
    #[wasm_bindgen(js_name = getClosestPoint)]
    pub fn get_closest_point(&self, p: &JsValue) -> Result<JsValue, JsValue> {
        let p = coord_arg(p).ok_or_else(|| err("expected a coordinate"))?;
        let c = self.get();
        if c.contains_xy(p[0], p[1]) {
            return Ok(pair_js(p));
        }
        Ok(pair_js(ol_core::coordinate::closest_on_circle(
            p, c.center, c.radius,
        )))
    }
    /// In place; the radius becomes the distance of the transformed
    /// center and a point one radius to the east.
    pub fn transform(&self, source: &JsValue, destination: &JsValue) -> Result<(), JsValue> {
        let s = crate::helpers::proj_code(source).ok_or_else(|| err("bad source projection"))?;
        let d = crate::helpers::proj_code(destination)
            .ok_or_else(|| err("bad destination projection"))?;
        let f = ol_proj::get_transform(&s, &d)
            .ok_or_else(|| err(format!("no transform from {s} to {d}")))?;
        let c = self.get().transform(|p| {
            let o = f([p.x, p.y]);
            ol_geom::geo_types::Coord { x: o[0], y: o[1] }
        });
        *self.h.rc.c.borrow_mut() = c;
        Ok(())
    }
    pub fn translate(&self, dx: f64, dy: f64) {
        let c = self.get().translate(dx, dy);
        *self.h.rc.c.borrow_mut() = c;
    }
    /// The circle as a `Polygon` with `sides` vertices (default 32).
    #[wasm_bindgen(js_name = toPolygon)]
    pub fn to_polygon(&self, sides: Option<u32>) -> JsValue {
        let p = self.get().to_polygon(sides.unwrap_or(32) as usize);
        wrap_geometry(
            Geometry::new(ol_geom::geo_types::Geometry::Polygon(p)),
            None,
        )
    }
}

pub(crate) fn wrap_geometry(g: Geometry, owner: Option<Weak<FeatureCell>>) -> JsValue {
    let kind = type_name(&g);
    let h = Reg::new(GeomHandle::rc(g, owner));
    match kind {
        "Point" => PointGeom { h }.into(),
        "LineString" => LineStringGeom { h }.into(),
        "Polygon" => PolygonGeom { h }.into(),
        "MultiPoint" => MultiPointGeom { h }.into(),
        "MultiLineString" => MultiLineStringGeom { h }.into(),
        "MultiPolygon" => MultiPolygonGeom { h }.into(),
        // GeometryCollection: not exposed as a class.
        _ => JsValue::UNDEFINED,
    }
}

/// A plain array (upstream returns plain arrays, not typed arrays).
fn extent_js(e: &[f64; 4]) -> Array {
    e.iter().map(|v| JsValue::from_f64(*v)).collect()
}

fn pair_js(c: [f64; 2]) -> JsValue {
    Array::of2(&c[0].into(), &c[1].into()).into()
}

/// Number of polygon sides a `Circle` geometry becomes when it is given
/// to a feature (ol-render draws polygons only).
const CIRCLE_SIDES: usize = 64;

/// A geometry class instance, a `CircleGeometry` (as a polygon) or a
/// GeoJSON-like `{type, coordinates}`.
pub(crate) fn geometry_arg(v: &JsValue) -> Result<Option<Geometry>, JsValue> {
    if v.is_null() || v.is_undefined() {
        return Ok(None);
    }
    if let Some(h) = lookup::<GeomHandle>(v) {
        return Ok(Some(h.geom.borrow().clone()));
    }
    if let Some(c) = lookup::<CircleHandle>(v) {
        let circle = *c.c.borrow();
        return Ok(Some(Geometry::new(ol_geom::geo_types::Geometry::Polygon(
            circle.to_polygon(CIRCLE_SIDES),
        ))));
    }
    if get(v, "type").as_string().is_some() {
        return from_geojson(&js_to_json(v)).map(Some).map_err(err);
    }
    Err(err("geometry must be a geometry object or GeoJSON-like"))
}

// ---- Feature ----

fn id_to_js(id: Option<Id>) -> JsValue {
    match id {
        Some(Id::String(s)) => JsValue::from_str(&s),
        Some(Id::Number(n)) => JsValue::from_f64(n),
        None => JsValue::UNDEFINED,
    }
}

fn id_arg(v: &JsValue) -> Option<Id> {
    v.as_string()
        .map(Id::String)
        .or_else(|| v.as_f64().map(Id::Number))
}

#[wasm_bindgen(js_name = Feature)]
pub struct Feature {
    c: Reg<FeatureCell>,
}

impl Feature {
    pub(crate) fn from_cell(c: Rc<FeatureCell>) -> Feature {
        Feature { c: Reg::new(c) }
    }
}

#[wasm_bindgen(js_class = Feature)]
impl Feature {
    /// `new Feature({geometry, ...properties})` or `new Feature(geometry)`.
    /// The geometry is a geometry class instance or GeoJSON-like object in
    /// map coordinates.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<Feature, JsValue> {
        let mut f = CoreFeature::new();
        if lookup::<GeomHandle>(options).is_some() || lookup::<CircleHandle>(options).is_some() {
            f.geometry = geometry_arg(options)?;
        } else if options.is_object() {
            for k in Object::keys(options.unchecked_ref::<Object>()).iter() {
                let key = k.as_string().unwrap_or_default();
                let v = get(options, &key);
                if key == "geometry" {
                    f.geometry = geometry_arg(&v)?;
                } else {
                    f.set(&key, js_to_json(&v));
                }
            }
        }
        Ok(Feature::from_cell(FeatureCell::new(f)))
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.c.id()
    }
    #[wasm_bindgen(js_name = getId)]
    pub fn get_id(&self) -> JsValue {
        id_to_js(self.c.rc.id())
    }
    #[wasm_bindgen(js_name = setId)]
    pub fn set_id(&self, id: &JsValue) {
        self.c.rc.set_id(id_arg(id));
    }
    pub fn get(&self, key: &str) -> JsValue {
        if key == "geometry" {
            return self.get_geometry();
        }
        self.c
            .rc
            .get(key)
            .map_or(JsValue::UNDEFINED, |v| json_to_js(&v))
    }
    pub fn set(&self, key: &str, value: &JsValue) -> Result<(), JsValue> {
        if key == "geometry" {
            return self.set_geometry(value);
        }
        self.c.rc.set(key, js_to_json(value));
        Ok(())
    }
    pub fn unset(&self, key: &str) {
        self.c.rc.unset(key);
    }
    #[wasm_bindgen(js_name = getProperties)]
    pub fn get_properties(&self) -> JsValue {
        json_to_js(&Value::Object(self.c.rc.properties()))
    }
    #[wasm_bindgen(js_name = setProperties)]
    pub fn set_properties(&self, props: &JsValue) {
        if let Value::Object(m) = js_to_json(props) {
            for (k, v) in m {
                self.c.rc.set(&k, v);
            }
        }
    }
    /// A geometry object linked to this feature: editing it with
    /// `setCoordinates` updates the feature. (A new wrapper each call.)
    #[wasm_bindgen(js_name = getGeometry)]
    pub fn get_geometry(&self) -> JsValue {
        match self.c.rc.geometry() {
            Some(g) => wrap_geometry(g, Some(Rc::downgrade(&self.c.rc))),
            None => JsValue::UNDEFINED,
        }
    }
    #[wasm_bindgen(js_name = setGeometry)]
    pub fn set_geometry(&self, g: &JsValue) -> Result<(), JsValue> {
        self.c.rc.set_geometry(geometry_arg(g)?);
        Ok(())
    }
    /// A Style, an array of Styles, a function (feature, resolution) ->
    /// Style | Style[] | null, or null (feature is hidden). Overrides the
    /// layer style for this feature.
    #[wasm_bindgen(js_name = setStyle)]
    pub fn set_style(&self, style: &JsValue) -> Result<(), JsValue> {
        let def = if style.is_undefined() {
            None
        } else {
            Some(style_def_arg(style)?)
        };
        self.c.rc.set_own_style(def);
        Ok(())
    }
    /// Geometry type name (`RenderFeature#getType`), or undefined.
    #[wasm_bindgen(js_name = getType)]
    pub fn get_type(&self) -> JsValue {
        match self.c.rc.geometry() {
            Some(g) => JsValue::from_str(type_name(&g)),
            None => JsValue::UNDEFINED,
        }
    }
}

pub(crate) fn feature_cell_arg(v: &JsValue) -> Result<Rc<FeatureCell>, JsValue> {
    lookup::<FeatureCell>(v).ok_or_else(|| err("not a Feature"))
}

// ---- styles ----

fn color_arg(v: &JsValue) -> Result<Option<String>, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok(None);
    }
    if let Some(s) = v.as_string() {
        return Ok(Some(s));
    }
    if let Some(a) = crate::array_arg(v) {
        let n = |i| a.get(i).as_f64();
        if let (Some(r), Some(g), Some(b)) = (n(0), n(1), n(2)) {
            return Ok(Some(format!("rgba({r},{g},{b},{})", n(3).unwrap_or(1.0))));
        }
    }
    Err(err("color must be a CSS string or [r, g, b, a]"))
}

fn num(o: &JsValue, k: &str) -> Option<f64> {
    get(o, k).as_f64()
}

fn fill_arg(v: &JsValue) -> Result<Option<RFill>, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok(None);
    }
    if let Some(f) = lookup::<RFill>(v) {
        return Ok(Some((*f).clone()));
    }
    Err(err("fill must be a Fill"))
}

fn stroke_arg(v: &JsValue) -> Result<Option<RStroke>, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok(None);
    }
    if let Some(s) = lookup::<RStroke>(v) {
        return Ok(Some((*s).clone()));
    }
    Err(err("stroke must be a Stroke"))
}

#[wasm_bindgen(js_name = Fill)]
pub struct JsFill {
    r: Reg<RFill>,
}

#[wasm_bindgen(js_class = Fill)]
impl JsFill {
    /// `new Fill({color})`; color is a CSS string or `[r, g, b, a]`.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<JsFill, JsValue> {
        let c = color_arg(&get(options, "color"))?;
        let f = style_spec::fill(c.as_deref()).map_err(err)?;
        Ok(JsFill {
            r: Reg::new(Rc::new(f)),
        })
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.r.id()
    }
}

#[wasm_bindgen(js_name = Stroke)]
pub struct JsStroke {
    r: Reg<RStroke>,
}

#[wasm_bindgen(js_class = Stroke)]
impl JsStroke {
    /// `new Stroke({color, width, lineCap, lineJoin, lineDash,
    /// lineDashOffset, miterLimit})`.
    #[wasm_bindgen(constructor)]
    pub fn new(o: &JsValue) -> Result<JsStroke, JsValue> {
        let dash = get(o, "lineDash");
        let opts = StrokeOpts {
            color: color_arg(&get(o, "color"))?,
            width: num(o, "width"),
            line_cap: get(o, "lineCap").as_string(),
            line_join: get(o, "lineJoin").as_string(),
            line_dash: crate::array_arg(&dash)
                .map(|d| d.iter().filter_map(|x| x.as_f64()).collect()),
            line_dash_offset: num(o, "lineDashOffset"),
            miter_limit: num(o, "miterLimit"),
            offset: num(o, "offset"),
        };
        Ok(JsStroke {
            r: Reg::new(Rc::new(style_spec::stroke(&opts).map_err(err)?)),
        })
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.r.id()
    }
}

#[wasm_bindgen(js_name = Circle)]
pub struct JsCircle {
    r: Reg<RefCell<CircleStyle>>,
}

#[wasm_bindgen(js_class = Circle)]
impl JsCircle {
    /// `new Circle({radius, fill, stroke})` (radius in pixels).
    #[wasm_bindgen(constructor)]
    pub fn new(o: &JsValue) -> Result<JsCircle, JsValue> {
        let c = style_spec::circle(
            num(o, "radius"),
            fill_arg(&get(o, "fill"))?,
            stroke_arg(&get(o, "stroke"))?,
        )
        .map_err(err)?;
        Ok(JsCircle {
            r: Reg::new(Rc::new(RefCell::new(c))),
        })
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.r.id()
    }
}

#[wasm_bindgen(js_name = RegularShape)]
pub struct JsRegularShape {
    r: Reg<RefCell<RRegularShape>>,
}

#[wasm_bindgen(js_class = RegularShape)]
impl JsRegularShape {
    /// `new RegularShape({points, radius, radius2, angle, rotation, fill,
    /// stroke})`; `radius2` makes a star.
    #[wasm_bindgen(constructor)]
    pub fn new(o: &JsValue) -> Result<JsRegularShape, JsValue> {
        let opts = RegularShapeOpts {
            points: num(o, "points"),
            radius: num(o, "radius"),
            radius2: num(o, "radius2"),
            angle: num(o, "angle"),
            rotation: num(o, "rotation"),
            fill: fill_arg(&get(o, "fill"))?,
            stroke: stroke_arg(&get(o, "stroke"))?,
        };
        Ok(JsRegularShape {
            r: Reg::new(Rc::new(RefCell::new(
                style_spec::regular_shape(&opts).map_err(err)?,
            ))),
        })
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.r.id()
    }
}

#[derive(Clone)]
pub(crate) enum ImageHandle {
    Circle(Rc<RefCell<CircleStyle>>),
    RegularShape(Rc<RefCell<RRegularShape>>),
    Icon(Rc<RefCell<IconStyle>>),
}

impl ImageHandle {
    fn snapshot(&self) -> ImageStyle {
        match self {
            ImageHandle::Circle(c) => ImageStyle::Circle(c.borrow().clone()),
            ImageHandle::RegularShape(r) => ImageStyle::RegularShape(r.borrow().clone()),
            ImageHandle::Icon(i) => ImageStyle::Icon(i.borrow().clone()),
        }
    }
    fn to_js(&self) -> JsValue {
        match self {
            ImageHandle::Circle(c) => JsCircle {
                r: Reg::new(c.clone()),
            }
            .into(),
            ImageHandle::RegularShape(r) => JsRegularShape {
                r: Reg::new(r.clone()),
            }
            .into(),
            ImageHandle::Icon(i) => JsIcon {
                r: Reg::new(i.clone()),
            }
            .into(),
        }
    }
}

fn image_handle(v: &JsValue) -> Result<Option<ImageHandle>, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok(None);
    }
    if let Some(c) = lookup::<RefCell<CircleStyle>>(v) {
        return Ok(Some(ImageHandle::Circle(c)));
    }
    if let Some(r) = lookup::<RefCell<RRegularShape>>(v) {
        return Ok(Some(ImageHandle::RegularShape(r)));
    }
    if let Some(i) = lookup::<RefCell<IconStyle>>(v) {
        return Ok(Some(ImageHandle::Icon(i)));
    }
    Err(err("image must be a Circle, RegularShape or Icon"))
}

fn nums(v: &JsValue) -> Option<Vec<f64>> {
    if let Some(n) = v.as_f64() {
        return Some(vec![n]);
    }
    crate::array_arg(v).map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
}

fn opt_str(o: &JsValue, k: &str) -> Option<String> {
    get(o, k).as_string()
}

fn opt_bool(o: &JsValue, k: &str) -> Option<bool> {
    get(o, k).as_bool()
}

/// OL `text` option: a string, or a rich text array `[text, font, text,
/// font, ...]`, which is flattened to the concatenated plain text (the
/// per-run fonts are ignored).
fn text_value(v: &JsValue) -> Option<String> {
    if let Some(s) = v.as_string() {
        return Some(s);
    }
    crate::array_arg(v).map(|a| {
        a.iter()
            .enumerate()
            .filter(|(i, _)| i % 2 == 0)
            .filter_map(|(_, x)| x.as_string())
            .collect()
    })
}

fn text_opts(o: &JsValue) -> Result<TextOpts, JsValue> {
    Ok(TextOpts {
        text: text_value(&get(o, "text")),
        font: opt_str(o, "font"),
        offset_x: num(o, "offsetX"),
        offset_y: num(o, "offsetY"),
        scale: nums(&get(o, "scale")),
        rotation: num(o, "rotation"),
        rotate_with_view: opt_bool(o, "rotateWithView"),
        text_align: opt_str(o, "textAlign"),
        text_baseline: opt_str(o, "textBaseline"),
        placement: opt_str(o, "placement"),
        max_angle: num(o, "maxAngle"),
        overflow: opt_bool(o, "overflow"),
        fill: fill_arg(&get(o, "fill"))?,
        stroke: stroke_arg(&get(o, "stroke"))?,
        background_fill: fill_arg(&get(o, "backgroundFill"))?,
        background_stroke: stroke_arg(&get(o, "backgroundStroke"))?,
        padding: nums(&get(o, "padding")),
    })
}

#[wasm_bindgen(js_name = Text)]
pub struct JsText {
    r: Reg<RefCell<TextStyle>>,
}

#[wasm_bindgen(js_class = Text)]
impl JsText {
    /// `new Text({text, font, offsetX, offsetY, scale, rotation, textAlign,
    /// textBaseline, placement, fill, stroke, backgroundFill,
    /// backgroundStroke, padding, maxAngle, overflow})`. Labels are drawn
    /// with Canvas2D; no declutter; `placement: 'line'` draws a straight
    /// label along one segment.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<JsText, JsValue> {
        let t = if options.is_object() {
            style_spec::text(&text_opts(options)?).map_err(err)?
        } else {
            TextStyle::default()
        };
        Ok(JsText {
            r: Reg::new(Rc::new(RefCell::new(t))),
        })
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.r.id()
    }
    /// Replaces the text. A `Style` built with this Text sees the new text
    /// the next time styles are evaluated (not retroactively in layers
    /// whose styles are already cached).
    #[wasm_bindgen(js_name = setText)]
    pub fn set_text(&self, text: &JsValue) {
        self.r.rc.borrow_mut().text = text_value(text).unwrap_or_default();
    }
    #[wasm_bindgen(js_name = getText)]
    pub fn get_text(&self) -> String {
        self.r.rc.borrow().text.clone()
    }
    #[wasm_bindgen(js_name = getFont)]
    pub fn get_font(&self) -> String {
        self.r.rc.borrow().font.clone()
    }
    #[wasm_bindgen(js_name = setFont)]
    pub fn set_font(&self, font: &str) {
        self.r.rc.borrow_mut().font = font.to_string();
    }
}

#[wasm_bindgen(js_name = Icon)]
pub struct JsIcon {
    r: Reg<RefCell<IconStyle>>,
}

#[wasm_bindgen(js_class = Icon)]
impl JsIcon {
    /// `new Icon({src, anchor, anchorXUnits, anchorYUnits, anchorOrigin,
    /// color, opacity, scale, rotation, size, offset, width, height,
    /// displacement, crossOrigin, imgSize})`. `src` is a URL or data URI;
    /// decoded by the browser. Until the image loads the icon is skipped.
    #[wasm_bindgen(constructor)]
    pub fn new(o: &JsValue) -> Result<JsIcon, JsValue> {
        let opts = IconOpts {
            src: opt_str(o, "src"),
            anchor: nums(&get(o, "anchor")),
            anchor_x_units: opt_str(o, "anchorXUnits"),
            anchor_y_units: opt_str(o, "anchorYUnits"),
            anchor_origin: opt_str(o, "anchorOrigin"),
            color: color_arg(&get(o, "color"))?,
            opacity: num(o, "opacity"),
            scale: nums(&get(o, "scale")),
            rotation: num(o, "rotation"),
            rotate_with_view: opt_bool(o, "rotateWithView"),
            size: nums(&get(o, "size")),
            offset: nums(&get(o, "offset")),
            width: num(o, "width"),
            height: num(o, "height"),
            displacement: nums(&get(o, "displacement")),
            cross_origin: opt_str(o, "crossOrigin"),
            img_size: nums(&get(o, "imgSize")),
        };
        Ok(JsIcon {
            r: Reg::new(Rc::new(RefCell::new(style_spec::icon(&opts).map_err(err)?))),
        })
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.r.id()
    }
    #[wasm_bindgen(js_name = getSrc)]
    pub fn get_src(&self) -> String {
        self.r.rc.borrow().src.clone()
    }
    #[wasm_bindgen(js_name = getOpacity)]
    pub fn get_opacity(&self) -> f64 {
        self.r.rc.borrow().opacity as f64
    }
}

/// State behind a JS `Style`: the style plus the shared `Text` and `Image`
/// it was built with, so `style.getText().setText(..)` and
/// `style.getImage().setRadius(..)` are seen by later evaluations.
pub(crate) struct StyleCell {
    style: RefCell<FeatureStyle>,
    image: RefCell<Option<ImageHandle>>,
    text: RefCell<Option<Rc<RefCell<TextStyle>>>>,
    /// The `geometry` option as given (geometry, property name, function).
    geometry: RefCell<JsValue>,
}

/// Style `geometry` option -> resolver; null/undefined = none.
fn style_geometry_arg(v: &JsValue) -> Result<Option<StyleGeometry>, JsValue> {
    if v.is_null() || v.is_undefined() {
        return Ok(None);
    }
    if let Some(name) = v.as_string() {
        return Ok(Some(StyleGeometry::Property(name)));
    }
    if let Some(f) = v.dyn_ref::<Function>() {
        let f = f.clone();
        return Ok(Some(StyleGeometry::Func(Rc::new(move |cell| {
            let feature = Feature::from_cell(cell.clone());
            match f.call1(&JsValue::NULL, &feature.into()) {
                Ok(out) => match geometry_arg(&out) {
                    Ok(g) => g,
                    Err(e) => {
                        web_sys::console::error_1(&e);
                        None
                    }
                },
                Err(e) => {
                    web_sys::console::error_1(&e);
                    None
                }
            }
        }))));
    }
    Ok(geometry_arg(v)?.map(StyleGeometry::Static))
}

impl StyleCell {
    fn snapshot(&self) -> FeatureStyle {
        let mut s = self.style.borrow().clone();
        if let Ok(Some(g)) = style_geometry_arg(&self.geometry.borrow()) {
            s.geometry_src = Some(g.into_source());
        }
        if let Some(i) = &*self.image.borrow() {
            s.image = Some(i.snapshot());
        }
        if let Some(t) = &*self.text.borrow() {
            s.text = Some(t.borrow().clone());
        }
        s
    }
}

fn text_handle(v: &JsValue) -> Result<Option<Rc<RefCell<TextStyle>>>, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok(None);
    }
    lookup::<RefCell<TextStyle>>(v)
        .map(Some)
        .ok_or_else(|| err("text must be a Text"))
}

#[wasm_bindgen(js_name = Style)]
pub struct JsStyle {
    r: Reg<StyleCell>,
}

#[wasm_bindgen(js_class = Style)]
impl JsStyle {
    /// `new Style({fill, stroke, image, text, zIndex})`; `image` is a
    /// Circle, RegularShape or Icon, `text` a Text.
    #[wasm_bindgen(constructor)]
    pub fn new(o: &JsValue) -> Result<JsStyle, JsValue> {
        let image = image_handle(&get(o, "image"))?;
        let s = FeatureStyle {
            fill: fill_arg(&get(o, "fill"))?,
            stroke: stroke_arg(&get(o, "stroke"))?,
            image: image.as_ref().map(ImageHandle::snapshot),
            text: None,
            z_index: num(o, "zIndex").map(|z| z as i32),
            geometry: None,
            geometry_src: None,
        };
        let geometry = get(o, "geometry");
        style_geometry_arg(&geometry)?;
        if !get(o, "renderer").is_undefined() && !get(o, "renderer").is_null() {
            warn_renderer_once();
        }
        Ok(JsStyle {
            r: Reg::new(Rc::new(StyleCell {
                geometry: RefCell::new(geometry),
                style: RefCell::new(s),
                image: RefCell::new(image),
                text: RefCell::new(text_handle(&get(o, "text"))?),
            })),
        })
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.r.id()
    }
    #[wasm_bindgen(js_name = getZIndex)]
    pub fn get_z_index(&self) -> Option<i32> {
        self.r.rc.style.borrow().z_index
    }
    /// The geometry option as given: a geometry, a property name, a
    /// function, or null.
    #[wasm_bindgen(js_name = getGeometry)]
    pub fn get_geometry(&self) -> JsValue {
        let g = self.r.rc.geometry.borrow().clone();
        if g.is_undefined() {
            JsValue::NULL
        } else {
            g
        }
    }
    /// The geometry function: `feature -> geometry | undefined`. For a
    /// static geometry or a property name a function returning it.
    #[wasm_bindgen(js_name = getGeometryFunction)]
    pub fn get_geometry_function(&self) -> JsValue {
        let g = self.r.rc.geometry.borrow().clone();
        if g.is_instance_of::<Function>() {
            return g;
        }
        if g.is_null() || g.is_undefined() {
            return Function::new_with_args("feature", "return feature.getGeometry();").into();
        }
        if let Some(name) = g.as_string() {
            let f = Function::new_with_args("name", "return function (f) { return f.get(name); };");
            return f
                .call1(&JsValue::NULL, &JsValue::from_str(&name))
                .unwrap_or(JsValue::NULL);
        }
        Function::new_with_args("g", "return function () { return g; };")
            .call1(&JsValue::NULL, &g)
            .unwrap_or(JsValue::NULL)
    }
    /// Replaces the geometry option; applies when styles are next
    /// evaluated (layer restyle or the feature's next change).
    #[wasm_bindgen(js_name = setGeometry)]
    pub fn set_geometry(&self, g: &JsValue) -> Result<(), JsValue> {
        style_geometry_arg(g)?;
        *self.r.rc.geometry.borrow_mut() = g.clone();
        Ok(())
    }
    /// The Text shared with this Style (or null). `setText` on it changes
    /// the label the next time styles are evaluated (a layer restyles on
    /// `layer.changed()`/`setStyle`, a feature on its next change).
    #[wasm_bindgen(js_name = getText)]
    pub fn get_text(&self) -> JsValue {
        match &*self.r.rc.text.borrow() {
            Some(t) => JsText {
                r: Reg::new(t.clone()),
            }
            .into(),
            None => JsValue::NULL,
        }
    }
    #[wasm_bindgen(js_name = setText)]
    pub fn set_text(&self, text: &JsValue) -> Result<(), JsValue> {
        *self.r.rc.text.borrow_mut() = text_handle(text)?;
        Ok(())
    }
    /// The image style shared with this Style (or null), so mutators like
    /// `style.getImage().setRadius(...)` apply on the next style evaluation.
    #[wasm_bindgen(js_name = getImage)]
    pub fn get_image(&self) -> JsValue {
        match &*self.r.rc.image.borrow() {
            Some(h) => h.to_js(),
            None => JsValue::NULL,
        }
    }
    #[wasm_bindgen(js_name = setImage)]
    pub fn set_image(&self, image: &JsValue) -> Result<(), JsValue> {
        let h = image_handle(image)?;
        self.r.rc.style.borrow_mut().image = h.as_ref().map(ImageHandle::snapshot);
        *self.r.rc.image.borrow_mut() = h;
        Ok(())
    }
}

fn warn_renderer_once() {
    thread_local! { static WARNED: Cell<bool> = const { Cell::new(false) }; }
    if !WARNED.with(|w| w.replace(true)) {
        web_sys::console::warn_1(&JsValue::from_str(
            "Style `renderer` is not supported and is ignored",
        ));
    }
}

/// A Style, an array of Styles.
pub(crate) fn styles_arg(v: &JsValue) -> Result<Vec<FeatureStyle>, JsValue> {
    if let Some(a) = crate::array_arg(v) {
        return a.iter().map(|s| one_style(&s)).collect();
    }
    Ok(vec![one_style(v)?])
}

fn one_style(v: &JsValue) -> Result<FeatureStyle, JsValue> {
    lookup::<StyleCell>(v)
        .map(|s| s.snapshot())
        .ok_or_else(|| err("expected a Style"))
}

/// Style, Style[], function or null (not drawn).
pub(crate) fn style_def_arg(v: &JsValue) -> Result<StyleDef, JsValue> {
    if v.is_null() {
        return Ok(StyleDef::Static(Vec::new()));
    }
    if let Some(f) = v.dyn_ref::<Function>() {
        let f = f.clone();
        return Ok(StyleDef::Func(Rc::new(move |cell, res| {
            let feature = Feature::from_cell(cell.clone());
            let out = match f.call2(&JsValue::NULL, &feature.into(), &JsValue::from_f64(res)) {
                Ok(v) => v,
                Err(e) => {
                    web_sys::console::error_1(&e);
                    return None;
                }
            };
            if out.is_null() || out.is_undefined() {
                return None;
            }
            if crate::flat::is_flat(&out) {
                return match crate::flat::flat_from_function(&out, cell, res) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        web_sys::console::error_1(&e);
                        None
                    }
                };
            }
            match styles_arg(&out) {
                Ok(s) => Some(s),
                Err(e) => {
                    web_sys::console::error_1(&e);
                    None
                }
            }
        })));
    }
    if crate::flat::is_flat(v) {
        return crate::flat::flat_style_def(v);
    }
    styles_arg(v).map(StyleDef::Static)
}

pub(crate) fn remember_layer_style(layer: usize, v: &JsValue) {
    LAYER_STYLES.with(|m| m.borrow_mut().insert(layer, v.clone()));
}

pub(crate) fn remembered_layer_style(layer: usize) -> JsValue {
    LAYER_STYLES.with(|m| {
        m.borrow()
            .get(&layer)
            .cloned()
            .unwrap_or(JsValue::UNDEFINED)
    })
}

// ---- VectorSource ----

#[wasm_bindgen(js_name = VectorSource)]
pub struct VectorSource {
    s: Reg<SourceCell>,
}

pub(crate) fn source_arg(v: &JsValue) -> Option<Rc<SourceCell>> {
    lookup::<SourceCell>(v)
}

impl VectorSource {
    pub(crate) fn from_cell(c: Rc<SourceCell>) -> VectorSource {
        VectorSource { s: Reg::new(c) }
    }

    fn add_listener(&self, typ: &str, f: &Function, once: bool) -> Result<JsValue, JsValue> {
        if ![
            "addfeature",
            "removefeature",
            "changefeature",
            "clear",
            "change",
        ]
        .contains(&typ)
        {
            return Err(err(format!("unsupported event type: {typ}")));
        }
        let key = Rc::new(Cell::new(0u32));
        let (weak, f2, kc) = (Rc::downgrade(&self.s.rc), f.clone(), key.clone());
        let listener = Rc::new(move |t: &str, cell: Option<Rc<FeatureCell>>| {
            if once {
                if let Some(s) = weak.upgrade() {
                    s.un(kc.get());
                    forget_fn(s.id(), kc.get());
                }
            }
            let ev = Object::new();
            let _ = Reflect::set(&ev, &"type".into(), &JsValue::from_str(t));
            if let Some(c) = cell {
                let _ = Reflect::set(&ev, &"feature".into(), &Feature::from_cell(c).into());
            }
            if let Err(e) = f2.call1(&JsValue::NULL, &ev) {
                web_sys::console::error_1(&e);
            }
        });
        let k = self.s.rc.on(typ, listener);
        key.set(k);
        FNS.with(|l| {
            l.borrow_mut()
                .push((self.s.rc.id(), k, typ.to_string(), f.clone()))
        });
        let o = Object::new();
        let set = |k: &str, v: &JsValue| {
            let _ = Reflect::set(&o, &JsValue::from_str(k), v);
        };
        set("type", &JsValue::from_str(typ));
        set("listener", f);
        set("key", &JsValue::from_f64(k as f64));
        let (src, sid) = (self.s.rc.clone(), self.s.rc.id());
        crate::helpers::add_unlisten(&o, move || {
            src.un(k);
            forget_fn(sid, k);
        });
        Ok(o.into())
    }
}

fn forget_fn(src: u64, key: u32) {
    FNS.with(|l| l.borrow_mut().retain(|e| !(e.0 == src && e.1 == key)));
}

fn cells_to_js(cells: Vec<Rc<FeatureCell>>) -> Array {
    cells
        .into_iter()
        .map(|c| JsValue::from(Feature::from_cell(c)))
        .collect()
}

#[wasm_bindgen(js_class = VectorSource)]
impl VectorSource {
    /// `new VectorSource({features, url, format})`. `url` loads GeoJSON;
    /// coordinates are read as EPSG:4326 and converted to EPSG:3857 unless
    /// `format: {dataProjection, featureProjection}` (or those keys on the
    /// options) say otherwise. Features given in `features` are used as
    /// they are (map projection).
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<VectorSource, JsValue> {
        let s = SourceCell::new();
        let format = get(options, "format");
        let proj = |k: &str| {
            crate::helpers::proj_code(&get(&format, k))
                .or_else(|| crate::helpers::proj_code(&get(options, k)))
        };
        let (d, f) = s.projections();
        s.set_projections(&proj("dataProjection").unwrap_or(d), &f);
        // An explicit feature projection is pinned; otherwise it follows the
        // view projection of the map the source ends up in (lazily).
        if let Some(fp) = proj("featureProjection") {
            s.set_feature_projection(Some(&fp));
        }
        if let Some(fc) = crate::formats::format_of(&format) {
            s.set_format(Some((fc.kind.clone(), fc.reader())));
        }
        if let Some(u) = get(options, "url").as_string() {
            s.set_url(&u);
        }
        let fs = get(options, "features");
        if let Some(list) = crate::array_arg(&fs) {
            let cells = list
                .iter()
                .map(|f| feature_cell_arg(&f))
                .collect::<Result<Vec<_>, _>>()?;
            s.add_features(&cells);
        }
        Ok(VectorSource::from_cell(s))
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.s.id()
    }
    #[wasm_bindgen(js_name = getUrl)]
    pub fn get_url(&self) -> String {
        self.s.rc.url()
    }
    /// Changes the url; an attached map reloads the data.
    #[wasm_bindgen(js_name = setUrl)]
    pub fn set_url(&self, u: &str) {
        self.s.rc.set_url(u);
    }
    #[wasm_bindgen(js_name = addFeature)]
    pub fn add_feature(&self, f: &JsValue) -> Result<(), JsValue> {
        self.s.rc.add_feature(&feature_cell_arg(f)?);
        Ok(())
    }
    #[wasm_bindgen(js_name = addFeatures)]
    pub fn add_features(&self, fs: &JsValue) -> Result<(), JsValue> {
        let list = crate::array_arg(fs)
            .ok_or_else(|| JsValue::from_str("addFeatures expects an array of features"))?;
        let cells = list
            .iter()
            .map(|f| feature_cell_arg(&f))
            .collect::<Result<Vec<_>, _>>()?;
        self.s.rc.add_features(&cells);
        Ok(())
    }
    #[wasm_bindgen(js_name = removeFeature)]
    pub fn remove_feature(&self, f: &JsValue) -> Result<(), JsValue> {
        self.s.rc.remove_feature(&feature_cell_arg(f)?);
        Ok(())
    }
    pub fn clear(&self) {
        self.s.rc.clear();
    }
    #[wasm_bindgen(js_name = getFeatures)]
    pub fn get_features(&self) -> Array {
        cells_to_js(self.s.rc.features())
    }
    #[wasm_bindgen(js_name = getFeatureById)]
    pub fn get_feature_by_id(&self, id: &JsValue) -> JsValue {
        id_arg(id)
            .and_then(|i| self.s.rc.feature_by_id(&i))
            .map_or(JsValue::UNDEFINED, |c| Feature::from_cell(c).into())
    }
    #[wasm_bindgen(js_name = getFeaturesInExtent)]
    pub fn get_features_in_extent(&self, extent: &JsValue) -> Result<Array, JsValue> {
        let e = extent_arg(extent).ok_or_else(|| err("extent must be [minX, minY, maxX, maxY]"))?;
        Ok(cells_to_js(self.s.rc.features_in_extent(e)))
    }
    /// The closest feature to `coordinate`; `filter(feature)` may reject
    /// features.
    #[wasm_bindgen(js_name = getClosestFeatureToCoordinate)]
    pub fn get_closest_feature_to_coordinate(
        &self,
        coordinate: &JsValue,
        filter: &JsValue,
    ) -> JsValue {
        let Some(c) = coord_arg(coordinate) else {
            return JsValue::UNDEFINED;
        };
        let found = match filter.dyn_ref::<Function>() {
            Some(f) => self.s.rc.closest_feature_filtered(c, &|cell| {
                let feature = Feature::from_cell(cell.clone());
                match f.call1(&JsValue::NULL, &feature.into()) {
                    Ok(v) => v.is_truthy(),
                    Err(e) => {
                        web_sys::console::error_1(&e);
                        false
                    }
                }
            }),
            None => self.s.rc.closest_feature(c),
        };
        found.map_or(JsValue::UNDEFINED, |c| Feature::from_cell(c).into())
    }
    /// Extent of the features, or `[Infinity, Infinity, -Infinity,
    /// -Infinity]` when empty.
    #[wasm_bindgen(js_name = getExtent)]
    pub fn get_extent(&self) -> Vec<f64> {
        self.s.rc.extent().to_vec()
    }
    /// Events: addfeature, removefeature, changefeature, clear, change. The
    /// listener gets `{type, feature}` (feature only for the first three).
    /// Returns a key `{type, listener, key}`.
    pub fn on(&self, typ: &str, f: &Function) -> Result<JsValue, JsValue> {
        self.add_listener(typ, f, false)
    }
    pub fn once(&self, typ: &str, f: &Function) -> Result<JsValue, JsValue> {
        self.add_listener(typ, f, true)
    }
    /// `un(key)` or `un(type, listener)`.
    pub fn un(&self, typ: &JsValue, f: &JsValue) {
        if let Some(k) = get(typ, "key").as_f64() {
            self.s.rc.un(k as u32);
            forget_fn(self.s.rc.id(), k as u32);
            return;
        }
        let Some(name) = typ.as_string() else {
            return;
        };
        let id = self.s.rc.id();
        let key = FNS.with(|l| {
            l.borrow()
                .iter()
                .find(|e| e.0 == id && e.2 == name && **e.3 == *f)
                .map(|e| e.1)
        });
        if let Some(k) = key {
            self.s.rc.un(k);
            forget_fn(id, k);
        }
    }
}
