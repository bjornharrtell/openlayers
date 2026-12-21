//! `ol/transform` free functions (exported as `transform_<name>`) and the
//! `ol/proj` helpers `getTransform`, `addCoordinateTransforms`,
//! `clearAllProjections`. Transforms are 6-element arrays modified in
//! place like in OpenLayers.
use crate::array_arg;
use crate::helpers::proj_code;
use js_sys::{Array, Function, Reflect};
use ol_core::transform as t;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

fn err(s: &str) -> JsValue {
    JsValue::from_str(s)
}

fn read(v: &JsValue) -> Result<t::Transform, JsValue> {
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

fn write(target: &JsValue, m: &t::Transform) -> JsValue {
    for (i, x) in m.iter().enumerate() {
        let _ = Reflect::set(target, &JsValue::from_f64(i as f64), &JsValue::from_f64(*x));
    }
    target.clone()
}

fn fresh(m: &t::Transform) -> Array {
    m.iter().map(|x| JsValue::from_f64(*x)).collect()
}

#[wasm_bindgen(js_name = transform_create)]
pub fn transform_create() -> Array {
    fresh(&t::create())
}

#[wasm_bindgen(js_name = transform_reset)]
pub fn transform_reset(m: &JsValue) -> JsValue {
    write(m, &t::create())
}

/// `multiply(t1, t2)`: result stored in and returned as `t1`.
#[wasm_bindgen(js_name = transform_multiply)]
pub fn transform_multiply(t1: &JsValue, t2: &JsValue) -> Result<JsValue, JsValue> {
    let mut a = read(t1)?;
    t::multiply(&mut a, &read(t2)?);
    Ok(write(t1, &a))
}

/// `apply(transform, coordinate)`: modifies and returns the coordinate.
#[wasm_bindgen(js_name = transform_apply)]
pub fn transform_apply(m: &JsValue, c: &JsValue) -> Result<JsValue, JsValue> {
    let a = array_arg(c).ok_or_else(|| err("expected a coordinate"))?;
    let (x, y) = (a.get(0).as_f64(), a.get(1).as_f64());
    let (x, y) = x
        .zip(y)
        .ok_or_else(|| err("expected a coordinate [x, y]"))?;
    let r = t::apply(&read(m)?, [x, y]);
    a.set(0, r[0].into());
    a.set(1, r[1].into());
    Ok(c.clone())
}

#[wasm_bindgen(js_name = transform_rotate)]
pub fn transform_rotate(m: &JsValue, angle: f64) -> Result<JsValue, JsValue> {
    let mut a = read(m)?;
    t::rotate(&mut a, angle);
    Ok(write(m, &a))
}

#[wasm_bindgen(js_name = transform_scale)]
pub fn transform_scale(m: &JsValue, x: f64, y: f64) -> Result<JsValue, JsValue> {
    let mut a = read(m)?;
    t::scale(&mut a, x, y);
    Ok(write(m, &a))
}

#[wasm_bindgen(js_name = transform_translate)]
pub fn transform_translate(m: &JsValue, dx: f64, dy: f64) -> Result<JsValue, JsValue> {
    let mut a = read(m)?;
    t::translate(&mut a, dx, dy);
    Ok(write(m, &a))
}

/// `compose(transform, dx1, dy1, sx, sy, angle, dx2, dy2)`.
#[wasm_bindgen(js_name = transform_compose)]
#[allow(clippy::too_many_arguments)]
pub fn transform_compose(
    m: &JsValue,
    dx1: f64,
    dy1: f64,
    sx: f64,
    sy: f64,
    angle: f64,
    dx2: f64,
    dy2: f64,
) -> JsValue {
    write(m, &t::compose(dx1, dy1, sx, sy, angle, dx2, dy2))
}

#[wasm_bindgen(js_name = transform_composeCssTransform)]
pub fn transform_compose_css_transform(
    dx1: f64,
    dy1: f64,
    sx: f64,
    sy: f64,
    angle: f64,
    dx2: f64,
    dy2: f64,
) -> String {
    t::compose_css_transform(dx1, dy1, sx, sy, angle, dx2, dy2)
}

/// `invert(transform)`: in place; throws when singular.
#[wasm_bindgen(js_name = transform_invert)]
pub fn transform_invert(m: &JsValue) -> Result<JsValue, JsValue> {
    let inv =
        t::inverse(&read(m)?).ok_or_else(|| err("Transformation matrix cannot be inverted"))?;
    Ok(write(m, &inv))
}

#[wasm_bindgen(js_name = transform_toString)]
pub fn transform_to_string(m: &JsValue) -> Result<String, JsValue> {
    Ok(t::to_string(&read(m)?))
}

// ---- ol/proj extras ----

fn code_or_err(v: &JsValue, what: &str) -> Result<String, JsValue> {
    proj_code(v).ok_or_else(|| JsValue::from_str(&format!("{what}: bad projection")))
}

fn pair(c: [f64; 2]) -> JsValue {
    Array::of2(&c[0].into(), &c[1].into()).into()
}

/// A JS function `[x, y] -> [x, y]` as a core transform; failures give NaN.
fn js_transform(f: Function) -> ol_proj::transform::TransformFn {
    Rc::new(move |c| {
        let out = f.call1(&JsValue::NULL, &pair(c)).unwrap_or(JsValue::NULL);
        match array_arg(&out) {
            Some(a) => [
                a.get(0).as_f64().unwrap_or(f64::NAN),
                a.get(1).as_f64().unwrap_or(f64::NAN),
            ],
            None => [f64::NAN, f64::NAN],
        }
    })
}

/// `getTransform(source, destination)`: a function `coordinate ->
/// coordinate` (a new array; further components are dropped).
#[wasm_bindgen(js_name = proj_getTransform)]
pub fn proj_get_transform(source: &JsValue, destination: &JsValue) -> Result<Function, JsValue> {
    let (s, d) = (
        code_or_err(source, "getTransform")?,
        code_or_err(destination, "getTransform")?,
    );
    let f = ol_proj::get_transform(&s, &d)
        .ok_or_else(|| JsValue::from_str(&format!("no transform from {s} to {d}")))?;
    let c =
        Closure::<dyn Fn(JsValue) -> JsValue>::new(move |v: JsValue| match crate::coord_arg(&v) {
            Some(p) => pair(f(p)),
            None => pair([f64::NAN, f64::NAN]),
        });
    Ok(c.into_js_value().unchecked_into())
}

/// `addCoordinateTransforms(source, destination, forward, inverse)`.
#[wasm_bindgen(js_name = proj_addCoordinateTransforms)]
pub fn proj_add_coordinate_transforms(
    source: &JsValue,
    destination: &JsValue,
    forward: &Function,
    inverse: &Function,
) -> Result<(), JsValue> {
    let s = code_or_err(source, "addCoordinateTransforms")?;
    let d = code_or_err(destination, "addCoordinateTransforms")?;
    ol_proj::add_custom_transform(&s, &d, js_transform(forward.clone()));
    ol_proj::add_custom_transform(&d, &s, js_transform(inverse.clone()));
    Ok(())
}

/// `clearAllProjections()`: restores the built-in projections and drops
/// user transforms.
#[wasm_bindgen(js_name = proj_clearAllProjections)]
pub fn proj_clear_all_projections() {
    ol_proj::clear();
}
