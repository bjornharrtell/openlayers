//! `ol/color` free functions over `ol_core::color`, exported flat as
//! `color_<name>`. Colors are `[r, g, b, a]` arrays or CSS strings (the
//! subset `ol_core::color::from_string` parses; no canvas fallback).
use crate::array_arg;
use js_sys::Array;
use ol_core::color::{self, Color};
use wasm_bindgen::prelude::*;

fn color_arg(v: &JsValue) -> Result<Color, JsValue> {
    if let Some(s) = v.as_string() {
        return color::from_string(&s).map_err(|e| JsValue::from_str(&e.to_string()));
    }
    if let Some(a) = array_arg(v) {
        let n = |i| a.get(i).as_f64();
        if let (Some(r), Some(g), Some(b)) = (n(0), n(1), n(2)) {
            return Ok([r, g, b, n(3).unwrap_or(1.0)]);
        }
    }
    Err(JsValue::from_str("expected a color string or [r, g, b, a]"))
}

fn color_js(c: Color) -> Array {
    Array::of4(&c[0].into(), &c[1].into(), &c[2].into(), &c[3].into())
}

/// `asArray(color)`: a new `[r, g, b, a]` array.
#[wasm_bindgen(js_name = color_asArray)]
pub fn color_as_array(c: &JsValue) -> Result<Array, JsValue> {
    Ok(color_js(color_arg(c)?))
}

/// `asString(color)`: `rgba(r,g,b,a)` (strings are normalized too).
#[wasm_bindgen(js_name = color_asString)]
pub fn color_as_string(c: &JsValue) -> Result<String, JsValue> {
    Ok(color::to_string(&color_arg(c)?))
}

#[wasm_bindgen(js_name = color_fromString)]
pub fn color_from_string(s: &str) -> Result<Array, JsValue> {
    color::from_string(s)
        .map(color_js)
        .map_err(|e| JsValue::from_str(&e.to_string()))
}

#[wasm_bindgen(js_name = color_toString)]
pub fn color_to_string(c: &JsValue) -> Result<String, JsValue> {
    Ok(color::to_string(&color_arg(c)?))
}

#[wasm_bindgen(js_name = color_isStringColor)]
pub fn color_is_string_color(s: &str) -> bool {
    color::is_string_color(s)
}
