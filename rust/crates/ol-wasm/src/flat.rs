//! Flat style facade: converts a JS flat style object (or rule array) to
//! JSON once, parses it through `ol_web::flat_style` (cached by JSON text)
//! and yields a `StyleDef`. Expression-free styles become a `Static`
//! style; others a `Func` evaluated per feature and resolution, so the
//! existing style cache in `ol_web::vector` is reused.
use crate::vector::{js_to_json, lookup, StyleCell};
use ol_render::style::FeatureStyle;
use ol_web::flat_expr::{zoom_for_resolution, Ctx};
use ol_web::flat_style::{FlatCache, FlatStyle};
use ol_web::geomjson::type_name;
use ol_web::vector::{FeatureCell, StyleDef};
use serde_json::Map;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

thread_local! {
    static CACHE: RefCell<FlatCache> = RefCell::new(FlatCache::default());
    static WARNED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

fn is_plain(v: &JsValue) -> bool {
    v.is_object() && !v.is_function() && lookup::<StyleCell>(v).is_none()
}

/// A flat style object, or a non-empty array of flat style objects/rules
/// (anything that is not a `Style` instance).
pub(crate) fn is_flat(v: &JsValue) -> bool {
    if let Some(a) = crate::array_arg(v) {
        return a.length() > 0 && a.iter().all(|i| is_plain(&i) && !i.is_function());
    }
    is_plain(v)
}

/// Parse (cached) a flat style; unsupported keys are logged once.
pub(crate) fn parse_flat(v: &JsValue) -> Result<Rc<FlatStyle>, JsValue> {
    let json = js_to_json(v);
    let (fs, _) = CACHE
        .with(|c| c.borrow_mut().get_or_parse(&json))
        .map_err(|e| JsValue::from_str(&format!("Invalid flat style: {e}")))?;
    for w in &fs.warnings {
        let fresh = WARNED.with(|s| s.borrow_mut().insert(w.clone()));
        if fresh {
            web_sys::console::warn_1(&JsValue::from_str(w));
        }
    }
    Ok(fs)
}

pub(crate) fn eval_flat(fs: &FlatStyle, cell: &FeatureCell, res: f64) -> Vec<FeatureStyle> {
    if let Some(c) = fs.constant() {
        return c.clone();
    }
    let props = cell.properties();
    let id = cell.id();
    let gtype = cell
        .geometry()
        .map(|g| type_name(&g).to_string())
        .unwrap_or_default();
    let vars = Map::new();
    fs.evaluate(&Ctx {
        properties: &props,
        id: id.as_ref(),
        geometry_type: &gtype,
        resolution: res,
        zoom: zoom_for_resolution(res),
        variables: &vars,
    })
}

/// `style` option / `setStyle` value that is a flat style.
pub(crate) fn flat_style_def(v: &JsValue) -> Result<StyleDef, JsValue> {
    let fs = parse_flat(v)?;
    if let Some(c) = fs.constant() {
        return Ok(StyleDef::Static(c.clone()));
    }
    Ok(StyleDef::Func(Rc::new(move |cell, res| {
        Some(eval_flat(&fs, cell, res))
    })))
}

/// Result of a style function that returned a flat style.
pub(crate) fn flat_from_function(
    out: &JsValue,
    cell: &FeatureCell,
    res: f64,
) -> Result<Vec<FeatureStyle>, JsValue> {
    let fs = parse_flat(out)?;
    Ok(eval_flat(&fs, cell, res))
}
