//! Additional `ol/extent`, `ol/math`, `ol/coordinate`, `ol/transform` and
//! `ol/format/Polyline` free functions (exported flat as `<module>_<name>`).
//! Pure logic lives in ol-core / ol-format; this file only converts
//! arguments. Functions that mutate their argument in JS do so here too.
use crate::helpers::proj_code;
use crate::{array_arg, coord_arg};
use js_sys::{Array, Function, Reflect};
use ol_core::{coordinate as co, extent as ex, math};
use wasm_bindgen::prelude::*;

fn err(s: &str) -> JsValue {
    JsValue::from_str(s)
}

fn pair(c: [f64; 2]) -> JsValue {
    Array::of2(&c[0].into(), &c[1].into()).into()
}

fn ext_js(e: [f64; 4]) -> JsValue {
    Array::of4(&e[0].into(), &e[1].into(), &e[2].into(), &e[3].into()).into()
}

fn ext(v: &JsValue) -> Result<[f64; 4], JsValue> {
    let a = array_arg(v).filter(|a| a.length() >= 4);
    let a = a.ok_or_else(|| err("expected an extent [minX, minY, maxX, maxY]"))?;
    let n = |i| a.get(i).as_f64();
    match (n(0), n(1), n(2), n(3)) {
        (Some(a), Some(b), Some(c), Some(d)) => Ok([a, b, c, d]),
        _ => Err(err("expected an extent [minX, minY, maxX, maxY]")),
    }
}

fn coord(v: &JsValue) -> Result<[f64; 2], JsValue> {
    coord_arg(v).ok_or_else(|| err("expected a coordinate [x, y]"))
}

fn set_index(target: &JsValue, i: u32, x: f64) {
    let _ = Reflect::set(target, &JsValue::from_f64(i as f64), &JsValue::from_f64(x));
}

fn write_ext(target: &JsValue, e: [f64; 4]) {
    for (i, x) in e.iter().enumerate() {
        set_index(target, i as u32, *x);
    }
}

/// Create a new extent or update `dest` (when it is an array).
fn into_dest(dest: &JsValue, e: [f64; 4]) -> JsValue {
    if array_arg(dest).is_some() {
        write_ext(dest, e);
        return dest.clone();
    }
    ext_js(e)
}

fn coords(v: &JsValue) -> Result<Vec<[f64; 2]>, JsValue> {
    let a = array_arg(v).ok_or_else(|| err("expected an array of coordinates"))?;
    a.iter().map(|c| coord(&c)).collect()
}

fn rings(v: &JsValue) -> Result<Vec<Vec<[f64; 2]>>, JsValue> {
    let a = array_arg(v).ok_or_else(|| err("expected an array of rings"))?;
    a.iter().map(|r| coords(&r)).collect()
}

/// `(extent, canWrapX)` of a projection (a code or an object with
/// `getCode()`); `canWrapX` is `global && extent`, like upstream.
fn proj_wrap_info(p: &JsValue) -> Result<([f64; 4], bool), JsValue> {
    let code = proj_code(p).ok_or_else(|| err("expected a projection"))?;
    let p = ol_proj::get(&code).ok_or_else(|| err(&format!("unknown projection: {code}")))?;
    let e = p.extent().unwrap_or([0.0; 4]);
    Ok((e, p.is_global() && p.extent().is_some()))
}

// ---- ol/extent ----

#[wasm_bindgen(js_name = extent_coordinateRelationship)]
pub fn extent_coordinate_relationship(e: &JsValue, c: &JsValue) -> Result<u32, JsValue> {
    Ok(u32::from(ex::coordinate_relationship(&ext(e)?, coord(c)?)))
}

#[wasm_bindgen(js_name = extent_intersectsSegment)]
pub fn extent_intersects_segment(
    e: &JsValue,
    start: &JsValue,
    end: &JsValue,
) -> Result<bool, JsValue> {
    Ok(ex::intersects_segment(&ext(e)?, coord(start)?, coord(end)?))
}

/// `getDifference(extent1, extent2)`: an array of 0 to 4 extents.
#[wasm_bindgen(js_name = extent_getDifference)]
pub fn extent_get_difference(a: &JsValue, b: &JsValue) -> Result<Array, JsValue> {
    Ok(ex::get_difference(&ext(a)?, &ext(b)?)
        .into_iter()
        .map(ext_js)
        .collect())
}

#[wasm_bindgen(js_name = extent_subtractExtents)]
pub fn extent_subtract_extents(base: &JsValue, subtract: &JsValue) -> Result<Array, JsValue> {
    let subs: Vec<[f64; 4]> = array_arg(subtract)
        .ok_or_else(|| err("expected an array of extents"))?
        .iter()
        .map(|e| ext(&e))
        .collect::<Result<_, _>>()?;
    Ok(ex::subtract_extents(&ext(base)?, &subs)
        .into_iter()
        .map(ext_js)
        .collect())
}

/// `wrapX(extent, projection)`: modifies `extent` in place and returns it.
#[wasm_bindgen(js_name = extent_wrapX)]
pub fn extent_wrap_x(e: &JsValue, projection: &JsValue) -> Result<JsValue, JsValue> {
    let mut x = ext(e)?;
    let (pe, can) = proj_wrap_info(projection)?;
    ex::wrap_x(&mut x, &pe, can);
    write_ext(e, x);
    Ok(e.clone())
}

/// `wrapAndSliceX(extent, projection, multiWorld)`.
#[wasm_bindgen(js_name = extent_wrapAndSliceX)]
pub fn extent_wrap_and_slice_x(
    e: &JsValue,
    projection: &JsValue,
    multi_world: Option<bool>,
) -> Result<Array, JsValue> {
    let mut x = ext(e)?;
    let (pe, can) = proj_wrap_info(projection)?;
    let out = ex::wrap_and_slice_x(&mut x, &pe, can, multi_world.unwrap_or(false));
    if can && x[0].is_finite() && x[2].is_finite() {
        write_ext(e, x);
    }
    // Upstream returns the same extent instance when nothing is sliced.
    if out.len() == 1 && out[0] == x && can {
        return Ok(Array::of1(e));
    }
    if !can {
        return Ok(Array::of1(e));
    }
    Ok(out.into_iter().map(ext_js).collect())
}

#[wasm_bindgen(js_name = extent_getWorldOffsets)]
pub fn extent_get_world_offsets(
    e: &JsValue,
    target: &JsValue,
    world_width: Option<f64>,
) -> Result<Array, JsValue> {
    Ok(ex::get_world_offsets(&ext(e)?, &ext(target)?, world_width)
        .into_iter()
        .map(JsValue::from_f64)
        .collect())
}

#[wasm_bindgen(js_name = extent_approximatelyEquals)]
pub fn extent_approximately_equals(
    a: &JsValue,
    b: &JsValue,
    tolerance: f64,
) -> Result<bool, JsValue> {
    Ok(ex::approximately_equals(&ext(a)?, &ext(b)?, tolerance))
}

#[wasm_bindgen(js_name = extent_createOrUpdateEmpty)]
pub fn extent_create_or_update_empty(dest: &JsValue) -> JsValue {
    into_dest(dest, ex::create_empty())
}

#[wasm_bindgen(js_name = extent_createOrUpdateFromCoordinate)]
pub fn extent_create_or_update_from_coordinate(
    c: &JsValue,
    dest: &JsValue,
) -> Result<JsValue, JsValue> {
    Ok(into_dest(
        dest,
        ex::create_or_update_from_coordinate(coord(c)?),
    ))
}

#[wasm_bindgen(js_name = extent_createOrUpdateFromCoordinates)]
pub fn extent_create_or_update_from_coordinates(
    c: &JsValue,
    dest: &JsValue,
) -> Result<JsValue, JsValue> {
    Ok(into_dest(
        dest,
        ex::create_or_update_from_coordinates(&coords(c)?),
    ))
}

#[wasm_bindgen(js_name = extent_createOrUpdateFromRings)]
pub fn extent_create_or_update_from_rings(r: &JsValue, dest: &JsValue) -> Result<JsValue, JsValue> {
    Ok(into_dest(dest, ex::create_or_update_from_rings(&rings(r)?)))
}

#[wasm_bindgen(js_name = extent_createOrUpdateFromFlatCoordinates)]
pub fn extent_create_or_update_from_flat_coordinates(
    flat: &JsValue,
    offset: u32,
    end: u32,
    stride: u32,
    dest: &JsValue,
) -> Result<JsValue, JsValue> {
    let f = flat_arg(flat)?;
    Ok(into_dest(
        dest,
        ex::create_or_update_from_flat_coordinates(
            &f,
            offset as usize,
            (end as usize).min(f.len()),
            stride.max(1) as usize,
        ),
    ))
}

fn flat_arg(v: &JsValue) -> Result<Vec<f64>, JsValue> {
    let a = array_arg(v).ok_or_else(|| err("expected an array of numbers"))?;
    Ok(a.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect())
}

/// `extendCoordinate(extent, coordinate)`: in place.
#[wasm_bindgen(js_name = extent_extendCoordinate)]
pub fn extent_extend_coordinate(e: &JsValue, c: &JsValue) -> Result<(), JsValue> {
    let mut x = ext(e)?;
    ex::extend_coordinate(&mut x, coord(c)?);
    write_ext(e, x);
    Ok(())
}

#[wasm_bindgen(js_name = extent_extendCoordinates)]
pub fn extent_extend_coordinates(e: &JsValue, c: &JsValue) -> Result<JsValue, JsValue> {
    let mut x = ext(e)?;
    ex::extend_coordinates(&mut x, &coords(c)?);
    write_ext(e, x);
    Ok(e.clone())
}

#[wasm_bindgen(js_name = extent_extendRings)]
pub fn extent_extend_rings(e: &JsValue, r: &JsValue) -> Result<JsValue, JsValue> {
    let mut x = ext(e)?;
    ex::extend_rings(&mut x, &rings(r)?);
    write_ext(e, x);
    Ok(e.clone())
}

#[wasm_bindgen(js_name = extent_extendFlatCoordinates)]
pub fn extent_extend_flat_coordinates(
    e: &JsValue,
    flat: &JsValue,
    offset: u32,
    end: u32,
    stride: u32,
) -> Result<JsValue, JsValue> {
    let mut x = ext(e)?;
    let f = flat_arg(flat)?;
    ex::extend_flat_coordinates(
        &mut x,
        &f,
        offset as usize,
        (end as usize).min(f.len()),
        stride.max(1) as usize,
    );
    write_ext(e, x);
    Ok(e.clone())
}

#[wasm_bindgen(js_name = extent_extendXY)]
pub fn extent_extend_xy(e: &JsValue, x: f64, y: f64) -> Result<(), JsValue> {
    let mut v = ext(e)?;
    ex::extend_xy(&mut v, x, y);
    write_ext(e, v);
    Ok(())
}

/// `forEachCorner(extent, callback)`: first truthy callback result or `false`.
#[wasm_bindgen(js_name = extent_forEachCorner)]
pub fn extent_for_each_corner(e: &JsValue, callback: &Function) -> Result<JsValue, JsValue> {
    let x = ext(e)?;
    let corners = [
        ex::get_bottom_left(&x),
        ex::get_bottom_right(&x),
        ex::get_top_right(&x),
        ex::get_top_left(&x),
    ];
    for c in corners {
        let v = callback.call1(&JsValue::NULL, &pair(c))?;
        if v.is_truthy() {
            return Ok(v);
        }
    }
    Ok(JsValue::FALSE)
}

#[wasm_bindgen(js_name = extent_getCorner)]
pub fn extent_get_corner(e: &JsValue, corner: &str) -> Result<JsValue, JsValue> {
    let c = match corner {
        "bottom-left" => ex::Corner::BottomLeft,
        "bottom-right" => ex::Corner::BottomRight,
        "top-left" => ex::Corner::TopLeft,
        "top-right" => ex::Corner::TopRight,
        _ => return Err(err("Invalid corner")),
    };
    Ok(pair(ex::get_corner(&ext(e)?, c)))
}

#[wasm_bindgen(js_name = extent_getRotatedViewport)]
pub fn extent_get_rotated_viewport(
    center: &JsValue,
    resolution: f64,
    rotation: f64,
    size: &JsValue,
) -> Result<Array, JsValue> {
    let v = ex::get_rotated_viewport(coord(center)?, resolution, rotation, coord(size)?);
    Ok(v.iter().map(|x| JsValue::from_f64(*x)).collect())
}

#[wasm_bindgen(js_name = extent_returnOrUpdate)]
pub fn extent_return_or_update(e: &JsValue, dest: &JsValue) -> Result<JsValue, JsValue> {
    if array_arg(dest).is_some() {
        return Ok(into_dest(dest, ext(e)?));
    }
    Ok(e.clone())
}

// ---- ol/math ----

#[wasm_bindgen(js_name = math_round)]
pub fn math_round(n: f64, decimals: f64) -> f64 {
    math::round(n, decimals as i32)
}
#[wasm_bindgen(js_name = math_floor)]
pub fn math_floor(n: f64, decimals: f64) -> f64 {
    math::floor(n, decimals as i32)
}
#[wasm_bindgen(js_name = math_ceil)]
pub fn math_ceil(n: f64, decimals: f64) -> f64 {
    math::ceil(n, decimals as i32)
}
#[wasm_bindgen(js_name = math_wrap)]
pub fn math_wrap(n: f64, min: f64, max: f64) -> f64 {
    math::wrap(n, min, max)
}
#[wasm_bindgen(js_name = math_squaredSegmentDistance)]
pub fn math_squared_segment_distance(x: f64, y: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    math::squared_segment_distance(x, y, x1, y1, x2, y2)
}
/// `solveLinearSystem(mat)`: `null` when singular. Modifies `mat` like JS.
#[wasm_bindgen(js_name = math_solveLinearSystem)]
pub fn math_solve_linear_system(mat: &JsValue) -> Result<JsValue, JsValue> {
    let rows = array_arg(mat).ok_or_else(|| err("expected a matrix"))?;
    let mut m: Vec<Vec<f64>> = rows
        .iter()
        .map(|r| flat_arg(&r))
        .collect::<Result<_, _>>()?;
    Ok(match math::solve_linear_system(&mut m) {
        Some(x) => x
            .into_iter()
            .map(JsValue::from_f64)
            .collect::<Array>()
            .into(),
        None => JsValue::NULL,
    })
}

// ---- ol/coordinate ----

/// `closestOnCircle(coordinate, circle)`; `circle` has `getCenter()` and
/// `getRadius()`.
#[wasm_bindgen(js_name = coordinate_closestOnCircle)]
pub fn coordinate_closest_on_circle(c: &JsValue, circle: &JsValue) -> Result<JsValue, JsValue> {
    let call = |name: &str| -> Result<JsValue, JsValue> {
        let f = Reflect::get(circle, &JsValue::from_str(name))?;
        f.dyn_into::<Function>()
            .map_err(|_| err("expected a Circle geometry"))?
            .call0(circle)
    };
    let center = coord(&call("getCenter")?)?;
    let radius = call("getRadius")?
        .as_f64()
        .ok_or_else(|| err("expected a Circle geometry"))?;
    Ok(pair(co::closest_on_circle(coord(c)?, center, radius)))
}

/// `wrapX(coordinate, projection)`: modifies `coordinate` in place.
#[wasm_bindgen(js_name = coordinate_wrapX)]
pub fn coordinate_wrap_x(c: &JsValue, projection: &JsValue) -> Result<JsValue, JsValue> {
    let mut p = coord(c)?;
    let (pe, can) = proj_wrap_info(projection)?;
    co::wrap_x(&mut p, &pe, can);
    set_index(c, 0, p[0]);
    Ok(c.clone())
}

/// `wrapXNearest(coordinate, projection, referenceX)`.
#[wasm_bindgen(js_name = coordinate_wrapXNearest)]
pub fn coordinate_wrap_x_nearest(
    c: &JsValue,
    projection: &JsValue,
    reference_x: f64,
) -> Result<JsValue, JsValue> {
    let mut p = coord(c)?;
    let (pe, can) = proj_wrap_info(projection)?;
    co::wrap_x_nearest(&mut p, &pe, can, reference_x);
    set_index(c, 0, p[0]);
    Ok(c.clone())
}

#[wasm_bindgen(js_name = coordinate_getWorldsAway)]
pub fn coordinate_get_worlds_away(
    c: &JsValue,
    projection: &JsValue,
    source_extent_width: Option<f64>,
) -> Result<f64, JsValue> {
    let (pe, can) = proj_wrap_info(projection)?;
    Ok(co::get_worlds_away(
        coord(c)?,
        &pe,
        can,
        source_extent_width,
    ))
}

// ---- ol/transform ----

fn tr_read(v: &JsValue) -> Result<[f64; 6], JsValue> {
    let a = array_arg(v).ok_or_else(|| err("expected a transform array of 6 numbers"))?;
    let mut out = [0.0; 6];
    for (i, o) in out.iter_mut().enumerate() {
        *o = a
            .get(i as u32)
            .as_f64()
            .ok_or_else(|| err("expected a transform array of 6 numbers"))?;
    }
    Ok(out)
}

fn tr_write(target: &JsValue, m: &[f64; 6]) -> JsValue {
    for (i, x) in m.iter().enumerate() {
        set_index(target, i as u32, *x);
    }
    target.clone()
}

#[wasm_bindgen(js_name = transform_makeScale)]
pub fn transform_make_scale(target: &JsValue, x: f64, y: f64) -> JsValue {
    tr_write(target, &[x, 0.0, 0.0, y, 0.0, 0.0])
}

/// `makeInverse(target, source)`; throws when singular.
#[wasm_bindgen(js_name = transform_makeInverse)]
pub fn transform_make_inverse(target: &JsValue, source: &JsValue) -> Result<JsValue, JsValue> {
    let inv = ol_core::transform::inverse(&tr_read(source)?)
        .ok_or_else(|| err("Transformation matrix cannot be inverted"))?;
    Ok(tr_write(target, &inv))
}

#[wasm_bindgen(js_name = transform_set)]
pub fn transform_set(t: &JsValue, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> JsValue {
    tr_write(t, &[a, b, c, d, e, f])
}

#[wasm_bindgen(js_name = transform_setFromArray)]
pub fn transform_set_from_array(t1: &JsValue, t2: &JsValue) -> Result<JsValue, JsValue> {
    Ok(tr_write(t1, &tr_read(t2)?))
}

#[wasm_bindgen(js_name = transform_determinant)]
pub fn transform_determinant(m: &JsValue) -> Result<f64, JsValue> {
    Ok(ol_core::transform::determinant(&tr_read(m)?))
}

#[wasm_bindgen(js_name = transform_fromString)]
pub fn transform_from_string(s: &str) -> Array {
    // Like upstream `substring(7, len - 1).split(',').map(parseFloat)`.
    let inner = s.get(7..s.len().saturating_sub(1)).unwrap_or("");
    inner
        .split(',')
        .map(|p| JsValue::from_f64(js_parse_float(p)))
        .collect()
}

fn js_parse_float(s: &str) -> f64 {
    let t = s.trim_start();
    let mut end = 0;
    for (i, _) in t.char_indices().chain(std::iter::once((t.len(), ' '))) {
        if i > 0 && t[..i].parse::<f64>().is_ok() {
            end = i;
        }
    }
    t[..end].parse::<f64>().unwrap_or(f64::NAN)
}

#[wasm_bindgen(js_name = transform_equivalent)]
pub fn transform_equivalent(a: &str, b: &str) -> bool {
    const PREC: [f64; 6] = [1e5, 1e5, 1e5, 1e5, 2.0, 2.0];
    let (x, y) = (transform_from_string(a), transform_from_string(b));
    (0..6).all(|i| {
        let d = x.get(i).as_f64().unwrap_or(f64::NAN) - y.get(i).as_f64().unwrap_or(f64::NAN);
        math::js_round(d * PREC[i as usize]) == 0.0
    })
}

// ---- ol/format/Polyline ----

use ol_format::polyline as pl;

fn numbers(v: &JsValue) -> Result<Vec<f64>, JsValue> {
    flat_arg(v)
}

fn opt_factor(v: &JsValue) -> Option<f64> {
    v.as_f64()
}

#[wasm_bindgen(js_name = format_Polyline_encodeDeltas)]
pub fn polyline_encode_deltas(
    numbers_arg: &JsValue,
    stride: u32,
    factor: &JsValue,
) -> Result<String, JsValue> {
    let n = numbers(numbers_arg)?;
    Ok(pl::encode_deltas_js(
        &n,
        stride as usize,
        opt_factor(factor),
    ))
}

#[wasm_bindgen(js_name = format_Polyline_decodeDeltas)]
pub fn polyline_decode_deltas(encoded: &str, stride: u32, factor: &JsValue) -> Array {
    pl::decode_deltas_js(encoded, stride as usize, opt_factor(factor))
        .into_iter()
        .map(JsValue::from_f64)
        .collect()
}

#[wasm_bindgen(js_name = format_Polyline_encodeFloats)]
pub fn polyline_encode_floats(numbers_arg: &JsValue, factor: &JsValue) -> Result<String, JsValue> {
    Ok(pl::encode_floats(
        &numbers(numbers_arg)?,
        opt_factor(factor),
    ))
}

#[wasm_bindgen(js_name = format_Polyline_decodeFloats)]
pub fn polyline_decode_floats(encoded: &str, factor: &JsValue) -> Array {
    pl::decode_floats(encoded, opt_factor(factor))
        .into_iter()
        .map(JsValue::from_f64)
        .collect()
}

#[wasm_bindgen(js_name = format_Polyline_encodeSignedIntegers)]
pub fn polyline_encode_signed_integers(numbers_arg: &JsValue) -> Result<String, JsValue> {
    Ok(pl::encode_signed_integers(&numbers(numbers_arg)?))
}

#[wasm_bindgen(js_name = format_Polyline_decodeSignedIntegers)]
pub fn polyline_decode_signed_integers(encoded: &str) -> Array {
    pl::decode_signed_integers(encoded)
        .into_iter()
        .map(JsValue::from_f64)
        .collect()
}

#[wasm_bindgen(js_name = format_Polyline_encodeUnsignedIntegers)]
pub fn polyline_encode_unsigned_integers(numbers_arg: &JsValue) -> Result<String, JsValue> {
    Ok(pl::encode_unsigned_integers(&numbers(numbers_arg)?))
}

#[wasm_bindgen(js_name = format_Polyline_decodeUnsignedIntegers)]
pub fn polyline_decode_unsigned_integers(encoded: &str) -> Array {
    pl::decode_unsigned_integers(encoded)
        .into_iter()
        .map(JsValue::from_f64)
        .collect()
}

#[wasm_bindgen(js_name = format_Polyline_encodeUnsignedInteger)]
pub fn polyline_encode_unsigned_integer(num: f64) -> String {
    pl::encode_unsigned_integer(num)
}

// ---- ol/proj/proj4 ----

thread_local! {
    static LOOKUP: std::cell::RefCell<Option<Function>> = const { std::cell::RefCell::new(None) };
}

/// `setProjectionCodeLookup(func)`: stored only (the facade has no
/// `fromProjectionCode`, which is what calls it upstream).
#[wasm_bindgen(js_name = proj4_setProjectionCodeLookup)]
pub fn proj4_set_projection_code_lookup(func: &JsValue) {
    let f = func.dyn_ref::<Function>().cloned();
    LOOKUP.with(|l| *l.borrow_mut() = f);
}

/// `getProjectionCodeLookup()`: the function set, or a default that
/// rejects (upstream's default fetches from spatialreference.org).
#[wasm_bindgen(js_name = proj4_getProjectionCodeLookup)]
pub fn proj4_get_projection_code_lookup() -> JsValue {
    if let Some(f) = LOOKUP.with(|l| l.borrow().clone()) {
        return f.into();
    }
    Function::new_with_args(
        "code",
        "return Promise.reject(new Error('projection code lookup is not available in the facade: ' + code));",
    )
    .into()
}
