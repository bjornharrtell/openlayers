//! `ol/color` free functions over `ol_core::color`, exported flat as
//! `color_<name>`. Colors are `[r, g, b, a]` arrays or CSS strings (the
//! subset `ol_core::color::from_string` parses; no canvas fallback).
use crate::array_arg;
use js_sys::Array;
use ol_core::color::{self, Color};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

fn color_arg(v: &JsValue) -> Result<Color, JsValue> {
    if let Some(s) = v.as_string() {
        return color::from_string(&s).map_err(|e| js_sys::Error::new(&e.to_string()).into());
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
    // Like upstream: an array is returned as is (same instance).
    if Array::is_array(c) {
        return Ok(c.clone().unchecked_into());
    }
    Ok(color_js(color_arg(c)?))
}

/// `rgbaToLcha(color)`.
#[wasm_bindgen(js_name = color_rgbaToLcha)]
pub fn color_rgba_to_lcha(c: &JsValue) -> Result<Array, JsValue> {
    Ok(color_js(color::rgba_to_lcha(&color_arg(c)?)))
}

/// `lchaToRgba(color)`.
#[wasm_bindgen(js_name = color_lchaToRgba)]
pub fn color_lcha_to_rgba(c: &JsValue) -> Result<Array, JsValue> {
    Ok(color_js(color::lcha_to_rgba(&color_arg(c)?)))
}

/// `withAlpha(color)`: arrays of length 4 are returned unchanged.
#[wasm_bindgen(js_name = color_withAlpha)]
pub fn color_with_alpha(c: &JsValue) -> Result<Array, JsValue> {
    if let Some(a) = array_arg(c) {
        if a.length() == 4 {
            return Ok(a);
        }
    }
    Ok(color_js(color::with_alpha(&color_arg(c)?)))
}

/// `asString(color)`: `rgba(r,g,b,a)` (strings are normalized too).
#[wasm_bindgen(js_name = color_asString)]
pub fn color_as_string(c: &JsValue) -> Result<String, JsValue> {
    if let Some(s) = c.as_string() {
        return Ok(s);
    }
    Ok(color::to_string(&color_arg(c)?))
}

#[wasm_bindgen(js_name = color_fromString)]
pub fn color_from_string(s: &str) -> Result<Array, JsValue> {
    color::from_string(s)
        .map(color_js)
        .map_err(|e| js_sys::Error::new(&e.to_string()).into())
}

#[wasm_bindgen(js_name = color_toString)]
pub fn color_to_string(c: &JsValue) -> Result<String, JsValue> {
    Ok(color::to_string(&color_arg(c)?))
}

#[wasm_bindgen(js_name = color_isStringColor)]
pub fn color_is_string_color(s: &str) -> bool {
    color::is_string_color(s)
}
