//! Free functions of the OpenLayers helper modules (`ol/math`,
//! `ol/coordinate`, `ol/extent`, `ol/sphere`, `ol/proj`, `ol/easing`,
//! `ol/events/condition`, `unByKey`) over the pure ol-core / ol-proj code.
//!
//! One wasm module has one flat export namespace, so each function is
//! exported as `<module>_<name>` (for example `extent_getCenter`);
//! `rust/site/exports.json` maps the OpenLayers module paths onto these.
//! Coordinates and extents are JS arrays (typed arrays are accepted as
//! input); results are plain arrays. Functions that mutate their argument
//! in JS (`add`, `rotate`, `scale`, `extend`, `scaleFromCenter`) do so
//! here too and return it.
use crate::vector::geometry_arg;
use crate::{array_arg, coord_arg, get};
use js_sys::{Array, Function, Object, Reflect};
use ol_core::{coordinate as co, easing, extent as ex, math, sphere};
use ol_web::condition::{self, CondEvent};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

fn err(s: impl Into<String>) -> JsValue {
    JsValue::from_str(&s.into())
}

fn pair(c: [f64; 2]) -> JsValue {
    Array::of2(&c[0].into(), &c[1].into()).into()
}

fn ext_js(e: [f64; 4]) -> JsValue {
    Array::of4(&e[0].into(), &e[1].into(), &e[2].into(), &e[3].into()).into()
}

/// An extent argument; unlike `extent_arg` it accepts infinities (the
/// empty extent is `[Infinity, Infinity, -Infinity, -Infinity]`).
fn ext(v: &JsValue) -> Option<[f64; 4]> {
    let a = array_arg(v)?;
    if a.length() < 4 {
        return None;
    }
    let n = |i| a.get(i).as_f64();
    Some([n(0)?, n(1)?, n(2)?, n(3)?])
}

fn ext_or_err(v: &JsValue) -> Result<[f64; 4], JsValue> {
    ext(v).ok_or_else(|| err("expected an extent [minX, minY, maxX, maxY]"))
}

fn coord_or_err(v: &JsValue) -> Result<[f64; 2], JsValue> {
    coord_arg(v).ok_or_else(|| err("expected a coordinate [x, y]"))
}

fn set_index(target: &JsValue, i: u32, x: f64) {
    let _ = Reflect::set(target, &JsValue::from_f64(i as f64), &JsValue::from_f64(x));
}

/// Write `e` into `dest` when it is an array (OpenLayers `dest` argument)
/// and return it, else return a new array.
fn into_dest(dest: &JsValue, e: [f64; 4]) -> JsValue {
    if array_arg(dest).is_some() {
        for (i, x) in e.iter().enumerate() {
            set_index(dest, i as u32, *x);
        }
        return dest.clone();
    }
    ext_js(e)
}

// ---- ol/math ----

#[wasm_bindgen(js_name = math_clamp)]
pub fn math_clamp(value: f64, min: f64, max: f64) -> f64 {
    math::clamp(value, min, max)
}
#[wasm_bindgen(js_name = math_toDegrees)]
pub fn math_to_degrees(angle: f64) -> f64 {
    math::to_degrees(angle)
}
#[wasm_bindgen(js_name = math_toRadians)]
pub fn math_to_radians(angle: f64) -> f64 {
    math::to_radians(angle)
}
#[wasm_bindgen(js_name = math_modulo)]
pub fn math_modulo(a: f64, b: f64) -> f64 {
    math::modulo(a, b)
}
#[wasm_bindgen(js_name = math_lerp)]
pub fn math_lerp(a: f64, b: f64, x: f64) -> f64 {
    math::lerp(a, b, x)
}
#[wasm_bindgen(js_name = math_squaredDistance)]
pub fn math_squared_distance(x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    math::squared_distance(x1, y1, x2, y2)
}
#[wasm_bindgen(js_name = math_toFixed)]
pub fn math_to_fixed(n: f64, decimals: f64) -> f64 {
    math::to_fixed(n, decimals as i32)
}

// ---- ol/coordinate ----

fn digits(d: Option<u32>) -> usize {
    d.unwrap_or(0) as usize
}

/// `add(coordinate, delta)`: adds in place and returns `coordinate`.
#[wasm_bindgen(js_name = coordinate_add)]
pub fn coordinate_add(c: &JsValue, delta: &JsValue) -> Result<JsValue, JsValue> {
    let (a, d) = (coord_or_err(c)?, coord_or_err(delta)?);
    set_index(c, 0, a[0] + d[0]);
    set_index(c, 1, a[1] + d[1]);
    Ok(c.clone())
}
#[wasm_bindgen(js_name = coordinate_distance)]
pub fn coordinate_distance(a: &JsValue, b: &JsValue) -> Result<f64, JsValue> {
    Ok(co::distance(coord_or_err(a)?, coord_or_err(b)?))
}
#[wasm_bindgen(js_name = coordinate_squaredDistance)]
pub fn coordinate_squared_distance(a: &JsValue, b: &JsValue) -> Result<f64, JsValue> {
    Ok(co::squared_distance(coord_or_err(a)?, coord_or_err(b)?))
}
#[wasm_bindgen(js_name = coordinate_format)]
pub fn coordinate_format(c: &JsValue, template: &str, fraction_digits: Option<u32>) -> String {
    match coord_arg(c) {
        Some(c) => co::format(c, template, digits(fraction_digits)),
        None => String::new(),
    }
}
#[wasm_bindgen(js_name = coordinate_toStringXY)]
pub fn coordinate_to_string_xy(c: &JsValue, fraction_digits: Option<u32>) -> String {
    match coord_arg(c) {
        Some(c) => co::to_string_xy(c, digits(fraction_digits)),
        None => String::new(),
    }
}
#[wasm_bindgen(js_name = coordinate_toStringHDMS)]
pub fn coordinate_to_string_hdms(c: &JsValue, fraction_digits: Option<u32>) -> String {
    match coord_arg(c) {
        Some(c) => co::to_string_hdms(c, digits(fraction_digits)),
        None => String::new(),
    }
}
#[wasm_bindgen(js_name = coordinate_degreesToStringHDMS)]
pub fn coordinate_degrees_to_string_hdms(
    hemispheres: &str,
    degrees: f64,
    fraction_digits: Option<u32>,
) -> String {
    co::degrees_to_string_hdms(hemispheres, degrees, digits(fraction_digits))
}
#[wasm_bindgen(js_name = coordinate_equals)]
pub fn coordinate_equals(a: &JsValue, b: &JsValue) -> bool {
    matches!((coord_arg(a), coord_arg(b)), (Some(a), Some(b)) if co::equals(a, b))
}
/// Rotates in place (counter-clockwise, radians) and returns `c`.
#[wasm_bindgen(js_name = coordinate_rotate)]
pub fn coordinate_rotate(c: &JsValue, angle: f64) -> Result<JsValue, JsValue> {
    let mut p = coord_or_err(c)?;
    co::rotate(&mut p, angle);
    set_index(c, 0, p[0]);
    set_index(c, 1, p[1]);
    Ok(c.clone())
}
/// Scales in place and returns `c`.
#[wasm_bindgen(js_name = coordinate_scale)]
pub fn coordinate_scale(c: &JsValue, k: f64) -> Result<JsValue, JsValue> {
    let mut p = coord_or_err(c)?;
    co::scale(&mut p, k);
    set_index(c, 0, p[0]);
    set_index(c, 1, p[1]);
    Ok(c.clone())
}
fn segment(v: &JsValue) -> Result<[[f64; 2]; 2], JsValue> {
    let a = array_arg(v).ok_or_else(|| err("expected a segment [[x1, y1], [x2, y2]]"))?;
    Ok([coord_or_err(&a.get(0))?, coord_or_err(&a.get(1))?])
}
#[wasm_bindgen(js_name = coordinate_closestOnSegment)]
pub fn coordinate_closest_on_segment(c: &JsValue, seg: &JsValue) -> Result<JsValue, JsValue> {
    Ok(pair(co::closest_on_segment(
        coord_or_err(c)?,
        segment(seg)?,
    )))
}
#[wasm_bindgen(js_name = coordinate_squaredDistanceToSegment)]
pub fn coordinate_squared_distance_to_segment(c: &JsValue, seg: &JsValue) -> Result<f64, JsValue> {
    Ok(co::squared_distance_to_segment(
        coord_or_err(c)?,
        segment(seg)?,
    ))
}
#[wasm_bindgen(js_name = coordinate_angleBetween)]
pub fn coordinate_angle_between(p0: &JsValue, pa: &JsValue, pb: &JsValue) -> Result<f64, JsValue> {
    Ok(co::angle_between(
        coord_or_err(p0)?,
        coord_or_err(pa)?,
        coord_or_err(pb)?,
    ))
}

// ---- ol/extent ----

fn coords_arg(v: &JsValue) -> Result<Vec<[f64; 2]>, JsValue> {
    let a = array_arg(v).ok_or_else(|| err("expected an array of coordinates"))?;
    a.iter().map(|c| coord_or_err(&c)).collect()
}

#[wasm_bindgen(js_name = extent_boundingExtent)]
pub fn extent_bounding_extent(coordinates: &JsValue) -> Result<JsValue, JsValue> {
    Ok(ext_js(ex::bounding_extent(&coords_arg(coordinates)?)))
}
#[wasm_bindgen(js_name = extent_buffer)]
pub fn extent_buffer(e: &JsValue, value: f64, dest: &JsValue) -> Result<JsValue, JsValue> {
    Ok(into_dest(dest, ex::buffer(&ext_or_err(e)?, value)))
}
#[wasm_bindgen(js_name = extent_clone)]
pub fn extent_clone(e: &JsValue, dest: &JsValue) -> Result<JsValue, JsValue> {
    Ok(into_dest(dest, ext_or_err(e)?))
}
#[wasm_bindgen(js_name = extent_closestSquaredDistanceXY)]
pub fn extent_closest_squared_distance_xy(e: &JsValue, x: f64, y: f64) -> Result<f64, JsValue> {
    Ok(ex::closest_squared_distance_xy(&ext_or_err(e)?, x, y))
}
#[wasm_bindgen(js_name = extent_containsCoordinate)]
pub fn extent_contains_coordinate(e: &JsValue, c: &JsValue) -> Result<bool, JsValue> {
    Ok(ex::contains_coordinate(&ext_or_err(e)?, coord_or_err(c)?))
}
#[wasm_bindgen(js_name = extent_containsExtent)]
pub fn extent_contains_extent(a: &JsValue, b: &JsValue) -> Result<bool, JsValue> {
    Ok(ex::contains_extent(&ext_or_err(a)?, &ext_or_err(b)?))
}
#[wasm_bindgen(js_name = extent_containsXY)]
pub fn extent_contains_xy(e: &JsValue, x: f64, y: f64) -> Result<bool, JsValue> {
    Ok(ex::contains_xy(&ext_or_err(e)?, x, y))
}
#[wasm_bindgen(js_name = extent_createEmpty)]
pub fn extent_create_empty() -> JsValue {
    ext_js(ex::create_empty())
}
#[wasm_bindgen(js_name = extent_createOrUpdate)]
pub fn extent_create_or_update(
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    dest: &JsValue,
) -> JsValue {
    into_dest(dest, [min_x, min_y, max_x, max_y])
}
#[wasm_bindgen(js_name = extent_equals)]
pub fn extent_equals(a: &JsValue, b: &JsValue) -> bool {
    matches!((ext(a), ext(b)), (Some(a), Some(b)) if ex::equals(&a, &b))
}
/// Extends `a` in place by `b` and returns `a`.
#[wasm_bindgen(js_name = extent_extend)]
pub fn extent_extend(a: &JsValue, b: &JsValue) -> Result<JsValue, JsValue> {
    let mut e = ext_or_err(a)?;
    ex::extend(&mut e, &ext_or_err(b)?);
    Ok(into_dest(a, e))
}
#[wasm_bindgen(js_name = extent_getArea)]
pub fn extent_get_area(e: &JsValue) -> Result<f64, JsValue> {
    Ok(ex::get_area(&ext_or_err(e)?))
}
#[wasm_bindgen(js_name = extent_getBottomLeft)]
pub fn extent_get_bottom_left(e: &JsValue) -> Result<JsValue, JsValue> {
    Ok(pair(ex::get_bottom_left(&ext_or_err(e)?)))
}
#[wasm_bindgen(js_name = extent_getBottomRight)]
pub fn extent_get_bottom_right(e: &JsValue) -> Result<JsValue, JsValue> {
    Ok(pair(ex::get_bottom_right(&ext_or_err(e)?)))
}
#[wasm_bindgen(js_name = extent_getTopLeft)]
pub fn extent_get_top_left(e: &JsValue) -> Result<JsValue, JsValue> {
    Ok(pair(ex::get_top_left(&ext_or_err(e)?)))
}
#[wasm_bindgen(js_name = extent_getTopRight)]
pub fn extent_get_top_right(e: &JsValue) -> Result<JsValue, JsValue> {
    Ok(pair(ex::get_top_right(&ext_or_err(e)?)))
}
#[wasm_bindgen(js_name = extent_getCenter)]
pub fn extent_get_center(e: &JsValue) -> Result<JsValue, JsValue> {
    Ok(pair(ex::get_center(&ext_or_err(e)?)))
}
#[wasm_bindgen(js_name = extent_getEnlargedArea)]
pub fn extent_get_enlarged_area(a: &JsValue, b: &JsValue) -> Result<f64, JsValue> {
    Ok(ex::get_enlarged_area(&ext_or_err(a)?, &ext_or_err(b)?))
}
#[wasm_bindgen(js_name = extent_getForViewAndSize)]
pub fn extent_get_for_view_and_size(
    center: &JsValue,
    resolution: f64,
    rotation: f64,
    size: &JsValue,
    dest: &JsValue,
) -> Result<JsValue, JsValue> {
    Ok(into_dest(
        dest,
        ex::get_for_view_and_size(
            coord_or_err(center)?,
            resolution,
            rotation,
            coord_or_err(size)?,
        ),
    ))
}
#[wasm_bindgen(js_name = extent_getHeight)]
pub fn extent_get_height(e: &JsValue) -> Result<f64, JsValue> {
    Ok(ex::get_height(&ext_or_err(e)?))
}
#[wasm_bindgen(js_name = extent_getWidth)]
pub fn extent_get_width(e: &JsValue) -> Result<f64, JsValue> {
    Ok(ex::get_width(&ext_or_err(e)?))
}
#[wasm_bindgen(js_name = extent_getSize)]
pub fn extent_get_size(e: &JsValue) -> Result<JsValue, JsValue> {
    Ok(pair(ex::get_size(&ext_or_err(e)?)))
}
#[wasm_bindgen(js_name = extent_getMargin)]
pub fn extent_get_margin(e: &JsValue) -> Result<f64, JsValue> {
    Ok(ex::get_margin(&ext_or_err(e)?))
}
#[wasm_bindgen(js_name = extent_getIntersection)]
pub fn extent_get_intersection(
    a: &JsValue,
    b: &JsValue,
    dest: &JsValue,
) -> Result<JsValue, JsValue> {
    Ok(into_dest(
        dest,
        ex::get_intersection(&ext_or_err(a)?, &ext_or_err(b)?),
    ))
}
#[wasm_bindgen(js_name = extent_getIntersectionArea)]
pub fn extent_get_intersection_area(a: &JsValue, b: &JsValue) -> Result<f64, JsValue> {
    Ok(ex::get_intersection_area(&ext_or_err(a)?, &ext_or_err(b)?))
}
#[wasm_bindgen(js_name = extent_intersects)]
pub fn extent_intersects(a: &JsValue, b: &JsValue) -> Result<bool, JsValue> {
    Ok(ex::intersects(&ext_or_err(a)?, &ext_or_err(b)?))
}
#[wasm_bindgen(js_name = extent_isEmpty)]
pub fn extent_is_empty(e: &JsValue) -> Result<bool, JsValue> {
    Ok(ex::is_empty(&ext_or_err(e)?))
}
/// Scales in place about the center and returns `e`.
#[wasm_bindgen(js_name = extent_scaleFromCenter)]
pub fn extent_scale_from_center(e: &JsValue, value: f64) -> Result<JsValue, JsValue> {
    let mut x = ext_or_err(e)?;
    ex::scale_from_center(&mut x, value);
    Ok(into_dest(e, x))
}
/// `applyTransform(extent, transformFn, dest, stops)`: `transformFn` gets a
/// flat `[x0, y0, x1, y1, ...]` array twice (input and output) and a
/// dimension of 2, like in OpenLayers.
#[wasm_bindgen(js_name = extent_applyTransform)]
pub fn extent_apply_transform(
    e: &JsValue,
    transform_fn: &Function,
    dest: &JsValue,
    stops: Option<u32>,
) -> Result<JsValue, JsValue> {
    let e = ext_or_err(e)?;
    let mut failure = None;
    let out = ex::apply_transform(
        &e,
        |flat: &mut [f64]| {
            let a: Array = flat.iter().map(|x| JsValue::from_f64(*x)).collect();
            let r = transform_fn.call3(&JsValue::NULL, &a, &a, &JsValue::from_f64(2.0));
            let res = match r {
                Ok(v) if array_arg(&v).is_some() => v,
                Ok(_) => a.into(),
                Err(x) => {
                    failure = Some(x);
                    return;
                }
            };
            if let Some(ra) = array_arg(&res) {
                for (i, slot) in flat.iter_mut().enumerate() {
                    if let Some(v) = ra.get(i as u32).as_f64() {
                        *slot = v;
                    }
                }
            }
        },
        stops.map(|s| s as usize),
    );
    match failure {
        Some(f) => Err(f),
        None => Ok(into_dest(dest, out)),
    }
}

// ---- ol/sphere ----

fn radius_arg(v: Option<f64>) -> f64 {
    v.filter(|r| *r != 0.0 && r.is_finite())
        .unwrap_or(sphere::DEFAULT_RADIUS)
}

#[wasm_bindgen(js_name = sphere_getDistance)]
pub fn sphere_get_distance(
    c1: &JsValue,
    c2: &JsValue,
    radius: Option<f64>,
) -> Result<f64, JsValue> {
    Ok(sphere::get_distance(
        coord_or_err(c1)?,
        coord_or_err(c2)?,
        radius_arg(radius),
    ))
}
#[wasm_bindgen(js_name = sphere_offset)]
pub fn sphere_offset(
    c1: &JsValue,
    distance: f64,
    bearing: f64,
    radius: Option<f64>,
) -> Result<JsValue, JsValue> {
    Ok(pair(sphere::offset(
        coord_or_err(c1)?,
        distance,
        bearing,
        radius_arg(radius),
    )))
}

/// `(projection code, radius)` from SphereMetricOptions.
fn sphere_options(o: &JsValue) -> Result<(String, f64), JsValue> {
    let code = match get(o, "projection") {
        p if p.is_undefined() || p.is_null() => "EPSG:3857".to_string(),
        p => proj_code(&p).ok_or_else(|| err("projection must be a code or a Projection"))?,
    };
    Ok((code, radius_arg(get(o, "radius").as_f64())))
}

#[wasm_bindgen(js_name = sphere_getLength)]
pub fn sphere_get_length(geometry: &JsValue, options: &JsValue) -> Result<f64, JsValue> {
    let (code, radius) = sphere_options(options)?;
    match geometry_arg(geometry)? {
        Some(g) => ol_web::geomjson::sphere_length(&g, &code, radius).map_err(err),
        None => Ok(0.0),
    }
}
#[wasm_bindgen(js_name = sphere_getArea)]
pub fn sphere_get_area(geometry: &JsValue, options: &JsValue) -> Result<f64, JsValue> {
    let (code, radius) = sphere_options(options)?;
    match geometry_arg(geometry)? {
        Some(g) => ol_web::geomjson::sphere_area(&g, &code, radius).map_err(err),
        None => Ok(0.0),
    }
}

// ---- ol/proj ----

/// A projection code from a string or an object with `getCode()`.
pub(crate) fn proj_code(v: &JsValue) -> Option<String> {
    if let Some(s) = v.as_string() {
        return Some(s);
    }
    if !v.is_object() {
        return None;
    }
    if let Some(f) = get(v, "getCode").dyn_ref::<Function>() {
        return f.call0(v).ok().and_then(|c| c.as_string());
    }
    get(v, "code").as_string()
}

fn registered(code: &str) -> Result<ol_proj::Projection, JsValue> {
    ol_proj::get(code).ok_or_else(|| err(format!("unknown projection: {code}")))
}

fn proj_arg(v: &JsValue) -> Result<ol_proj::Projection, JsValue> {
    let code = proj_code(v).ok_or_else(|| err("expected a projection code or Projection"))?;
    registered(&code)
}

fn extent_or_null(e: Option<[f64; 4]>) -> JsValue {
    e.map_or(JsValue::NULL, ext_js)
}

/// A registered projection (`get(code)`) or `new Projection({...})`
/// (exported to JS as `Projection`; the old name `ProjectionInfo` is gone).
/// Coordinates are transformed with `transform`.
#[wasm_bindgen(js_name = Projection)]
pub struct JsProjection {
    pub(crate) p: ol_proj::Projection,
}

#[wasm_bindgen(js_class = Projection)]
impl JsProjection {
    /// `setExtent(extent)`: updates the registered projection (what
    /// `get(code)` and later maps see). `null` clears it.
    #[wasm_bindgen(js_name = setExtent)]
    pub fn set_extent(&mut self, extent: &JsValue) {
        let e = crate::projection_class::ext(extent);
        crate::projection_class::update(&mut self.p, |p| p.with_extent(e));
    }
    #[wasm_bindgen(js_name = setWorldExtent)]
    pub fn set_world_extent(&mut self, extent: &JsValue) {
        let e = crate::projection_class::ext(extent);
        crate::projection_class::update(&mut self.p, |p| p.with_world_extent(e));
    }
    #[wasm_bindgen(js_name = getCode)]
    pub fn get_code(&self) -> String {
        self.p.code().to_string()
    }
    #[wasm_bindgen(js_name = getUnits)]
    pub fn get_units(&self) -> String {
        self.p.units().name().to_string()
    }
    #[wasm_bindgen(js_name = getExtent)]
    pub fn get_extent(&self) -> JsValue {
        extent_or_null(self.p.extent())
    }
    #[wasm_bindgen(js_name = getWorldExtent)]
    pub fn get_world_extent(&self) -> JsValue {
        extent_or_null(self.p.world_extent())
    }
    #[wasm_bindgen(js_name = getMetersPerUnit)]
    pub fn get_meters_per_unit(&self) -> Option<f64> {
        self.p.meters_per_unit()
    }
    #[wasm_bindgen(js_name = isGlobal)]
    pub fn is_global(&self) -> bool {
        self.p.is_global()
    }
    #[wasm_bindgen(js_name = getAxisOrientation)]
    pub fn get_axis_orientation(&self) -> String {
        self.p.axis_orientation().to_string()
    }
    #[wasm_bindgen(js_name = getPointResolution)]
    pub fn get_point_resolution(&self, resolution: f64, point: &JsValue) -> Result<f64, JsValue> {
        Ok(crate::projection_class::point_resolution(
            &self.p,
            resolution,
            coord_or_err(point)?,
            None,
        ))
    }
}

/// `get(code)`: the registered projection, or `null`.
#[wasm_bindgen(js_name = proj_get)]
pub fn proj_get(projection: &JsValue) -> JsValue {
    match proj_code(projection).and_then(|c| ol_proj::get(&c)) {
        Some(p) => JsProjection { p }.into(),
        None => JsValue::NULL,
    }
}

/// Copies the components after x, y unchanged (OpenLayers keeps them).
fn with_rest(src: &JsValue, xy: [f64; 2]) -> JsValue {
    let out = Array::of2(&xy[0].into(), &xy[1].into());
    if let Some(a) = array_arg(src) {
        for i in 2..a.length() {
            out.push(&a.get(i));
        }
    }
    out.into()
}

fn convert(c: &JsValue, src: &str, dst: &str) -> Result<JsValue, JsValue> {
    let p = coord_or_err(c)?;
    let f = ol_proj::get_transform(src, dst)
        .ok_or_else(|| err(format!("no transform from {src} to {dst}")))?;
    Ok(with_rest(c, f(p)))
}

/// `fromLonLat(coordinate, projection = 'EPSG:3857')`.
#[wasm_bindgen(js_name = fromLonLat)]
pub fn from_lon_lat(c: &JsValue, projection: &JsValue) -> Result<JsValue, JsValue> {
    let dst = proj_code(projection).unwrap_or_else(|| "EPSG:3857".into());
    convert(c, "EPSG:4326", &dst)
}
/// `toLonLat(coordinate, projection = 'EPSG:3857')`.
#[wasm_bindgen(js_name = proj_toLonLat)]
pub fn proj_to_lon_lat(c: &JsValue, projection: &JsValue) -> Result<JsValue, JsValue> {
    let src = proj_code(projection).unwrap_or_else(|| "EPSG:3857".into());
    convert(c, &src, "EPSG:4326")
}
#[wasm_bindgen(js_name = proj_transform)]
pub fn proj_transform(
    c: &JsValue,
    source: &JsValue,
    destination: &JsValue,
) -> Result<JsValue, JsValue> {
    let s = proj_code(source).ok_or_else(|| err("transform: bad source projection"))?;
    let d = proj_code(destination).ok_or_else(|| err("transform: bad destination projection"))?;
    convert(c, &s, &d)
}
/// `transformExtent(extent, source, destination, stops)`.
#[wasm_bindgen(js_name = proj_transformExtent)]
pub fn proj_transform_extent(
    e: &JsValue,
    source: &JsValue,
    destination: &JsValue,
    stops: Option<u32>,
) -> Result<JsValue, JsValue> {
    let s = proj_code(source).ok_or_else(|| err("transformExtent: bad source projection"))?;
    let d =
        proj_code(destination).ok_or_else(|| err("transformExtent: bad destination projection"))?;
    let f = ol_proj::get_transform(&s, &d)
        .ok_or_else(|| err(format!("no transform from {s} to {d}")))?;
    Ok(ext_js(ol_proj::transform_extent(
        ext_or_err(e)?,
        &*f,
        stops.unwrap_or(1) as usize,
    )))
}
/// `getPointResolution(projection, resolution, point, units)`.
#[wasm_bindgen(js_name = proj_getPointResolution)]
pub fn proj_get_point_resolution(
    projection: &JsValue,
    resolution: f64,
    point: &JsValue,
    units: Option<String>,
) -> Result<f64, JsValue> {
    let u = match units.as_deref() {
        None => None,
        Some(n) => {
            Some(ol_proj::Units::from_name(n).ok_or_else(|| err(format!("unknown units: {n}")))?)
        }
    };
    Ok(crate::projection_class::point_resolution(
        &proj_arg(projection)?,
        resolution,
        coord_or_err(point)?,
        u,
    ))
}
/// `useGeographic()`: coordinates at the facade boundary are lon/lat.
#[wasm_bindgen(js_name = proj_useGeographic)]
pub fn proj_use_geographic() {
    ol_web::userproj::use_geographic();
}
/// `setUserProjection(projection)`.
#[wasm_bindgen(js_name = proj_setUserProjection)]
pub fn proj_set_user_projection(projection: &JsValue) -> Result<(), JsValue> {
    let code = proj_code(projection).ok_or_else(|| err("expected a projection code"))?;
    ol_web::userproj::set_user_projection(&code).map_err(err)
}
#[wasm_bindgen(js_name = proj_clearUserProjection)]
pub fn proj_clear_user_projection() {
    ol_web::userproj::clear_user_projection();
}
/// `getUserProjection()`: the projection, or `null`.
#[wasm_bindgen(js_name = proj_getUserProjection)]
pub fn proj_get_user_projection() -> JsValue {
    match ol_web::userproj::user_projection() {
        Some(c) => proj_get(&JsValue::from_str(&c)),
        None => JsValue::NULL,
    }
}
/// `toUserCoordinate(coordinate, sourceProjection)`.
#[wasm_bindgen(js_name = proj_toUserCoordinate)]
pub fn proj_to_user_coordinate(c: &JsValue, source: &JsValue) -> Result<JsValue, JsValue> {
    let s = proj_code(source).ok_or_else(|| err("bad source projection"))?;
    Ok(with_rest(
        c,
        ol_web::userproj::to_user_coordinate(coord_or_err(c)?, &s),
    ))
}
/// `fromUserCoordinate(coordinate, destProjection)`.
#[wasm_bindgen(js_name = proj_fromUserCoordinate)]
pub fn proj_from_user_coordinate(c: &JsValue, dest: &JsValue) -> Result<JsValue, JsValue> {
    let d = proj_code(dest).ok_or_else(|| err("bad destination projection"))?;
    Ok(with_rest(
        c,
        ol_web::userproj::from_user_coordinate(coord_or_err(c)?, &d),
    ))
}
#[wasm_bindgen(js_name = proj_toUserExtent)]
pub fn proj_to_user_extent(e: &JsValue, source: &JsValue) -> Result<JsValue, JsValue> {
    let s = proj_code(source).ok_or_else(|| err("bad source projection"))?;
    Ok(ext_js(ol_web::userproj::to_user_extent(ext_or_err(e)?, &s)))
}
#[wasm_bindgen(js_name = proj_fromUserExtent)]
pub fn proj_from_user_extent(e: &JsValue, dest: &JsValue) -> Result<JsValue, JsValue> {
    let d = proj_code(dest).ok_or_else(|| err("bad destination projection"))?;
    Ok(ext_js(ol_web::userproj::from_user_extent(
        ext_or_err(e)?,
        &d,
    )))
}
/// `addProjection(projection)`: registers a `Projection` (from `get` or
/// `new Projection`) under its code, replacing any earlier entry.
#[wasm_bindgen(js_name = proj_addProjection)]
pub fn proj_add_projection(projection: &crate::helpers::JsProjection) {
    crate::projection_class::add_projection(projection)
}
/// Registers a projection from a proj4 definition string (the Rust
/// replacement of `proj4.defs(code, def)` + `register(proj4)`):
/// `addProj4Definition('EPSG:21781', '+proj=somerc ...', {extent})`.
#[wasm_bindgen(js_name = proj_addProj4Definition)]
pub fn proj_add_proj4_definition(
    code: &str,
    definition: &str,
    options: &JsValue,
) -> Result<JsProjection, JsValue> {
    let opts = ol_proj::ProjOptions {
        extent: ext(&get(options, "extent")),
        world_extent: ext(&get(options, "worldExtent")),
        global: get(options, "global").is_truthy(),
        axis_orientation: get(options, "axisOrientation").as_string(),
    };
    ol_proj::add_proj4_def(code, definition, opts)
        .map(|p| JsProjection { p })
        .map_err(err)
}

// ---- ol/easing ----

#[wasm_bindgen(js_name = easing_easeIn)]
pub fn easing_ease_in(t: f64) -> f64 {
    easing::ease_in(t)
}
#[wasm_bindgen(js_name = easing_easeOut)]
pub fn easing_ease_out(t: f64) -> f64 {
    easing::ease_out(t)
}
#[wasm_bindgen(js_name = easing_inAndOut)]
pub fn easing_in_and_out(t: f64) -> f64 {
    easing::in_and_out(t)
}
#[wasm_bindgen(js_name = easing_linear)]
pub fn easing_linear(t: f64) -> f64 {
    easing::linear(t)
}
#[wasm_bindgen(js_name = easing_upAndDown)]
pub fn easing_up_and_down(t: f64) -> f64 {
    easing::up_and_down(t)
}

// ---- ol/events/condition ----

fn flag(src: &JsValue, key: &str) -> bool {
    get(src, key).is_truthy()
}

fn cond_event(e: &JsValue) -> CondEvent {
    let orig = get(e, "originalEvent");
    let src = if orig.is_object() { &orig } else { e };
    let target = get(src, "target");
    let editable = target.is_object()
        && ol_web::logic::is_editable_target(
            &get(&target, "tagName").as_string().unwrap_or_default(),
            flag(&target, "isContentEditable"),
        );
    CondEvent {
        typ: get(e, "type").as_string().unwrap_or_default(),
        shift: flag(src, "shiftKey"),
        alt: flag(src, "altKey"),
        ctrl: flag(src, "ctrlKey"),
        meta: flag(src, "metaKey"),
        button: get(src, "button").as_f64().unwrap_or(0.0) as i32,
        pointer_type: get(src, "pointerType").as_string().unwrap_or_default(),
        primary: get(src, "isPrimary").as_bool(),
        target_editable: editable,
    }
}

fn is_mac() -> bool {
    let nav = get(&js_sys::global(), "navigator");
    get(&nav, "platform")
        .as_string()
        .is_some_and(|p| p.contains("Mac"))
}

/// The name of a condition given as a string or as one of the
/// `ol/events/condition` functions (they carry a `_condName` property), so
/// interactions can use the native condition instead of calling JS.
pub(crate) fn cond_name(v: &JsValue) -> Option<String> {
    if let Some(s) = v.as_string() {
        return Some(s);
    }
    if v.is_function() {
        return get(v, "_condName").as_string();
    }
    None
}

/// Evaluates the `ol/events/condition` predicate `name` on a map event
/// (`{type, originalEvent: {shiftKey, ...}}`). The JS condition functions
/// of `ol/events/condition` are wrappers around this.
#[wasm_bindgen(js_name = condition_eval)]
pub fn condition_eval(name: &str, event: &JsValue) -> Result<bool, JsValue> {
    condition::eval(name, &cond_event(event), is_mac())
        .ok_or_else(|| err(format!("unsupported condition: {name}")))
}

// ---- unByKey ----

/// Adds the `unlisten()` function used by `unByKey` to a listener key.
pub(crate) fn add_unlisten(key: &Object, f: impl Fn() + 'static) {
    let c = Closure::<dyn Fn()>::new(f).into_js_value();
    let _ = Reflect::set(key, &JsValue::from_str("unlisten"), &c);
}

/// `unByKey(key | key[])`: removes listeners registered with `on`/`once`.
#[wasm_bindgen(js_name = events_unByKey)]
pub fn events_un_by_key(key: &JsValue) {
    if let Some(list) = array_arg(key) {
        for k in list.iter() {
            events_un_by_key(&k);
        }
        return;
    }
    if let Some(f) = get(key, "unlisten").dyn_ref::<Function>() {
        let _ = f.call0(key);
    }
}
