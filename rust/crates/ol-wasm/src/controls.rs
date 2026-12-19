//! Controls and overlays facade: `new Zoom()`, `new Rotate()`, ... and
//! `map.addControl/removeControl/addOverlay/removeOverlay`.
use crate::{coord_arg, get, next_id};
use js_sys::{Array, Function};
use ol_controls::logic::{format_template, Positioning};
use ol_controls::scale::{ScaleOptions, ScaleUnits};
use ol_controls::{AutoPan, Control, MapHost, Overlay as CoreOverlay};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

thread_local! {
    static CONTROLS: RefCell<HashMap<u32, Weak<dyn Control>>> = RefCell::new(HashMap::new());
    static OVERLAYS: RefCell<HashMap<u32, Weak<CoreOverlay>>> = RefCell::new(HashMap::new());
}

pub(crate) fn control_of(o: &JsValue) -> Option<Rc<dyn Control>> {
    let id = get(o, "_cid").as_f64()? as u32;
    CONTROLS.with(|c| c.borrow().get(&id).and_then(Weak::upgrade))
}

pub(crate) fn overlay_of(o: &JsValue) -> Option<Rc<CoreOverlay>> {
    let id = get(o, "_oid").as_f64()? as u32;
    OVERLAYS.with(|c| c.borrow().get(&id).and_then(Weak::upgrade))
}

fn register(c: Rc<dyn Control>) -> u32 {
    let id = next_id();
    CONTROLS.with(|m| m.borrow_mut().insert(id, Rc::downgrade(&c)));
    id
}

fn unregister(id: u32) {
    CONTROLS.with(|m| m.borrow_mut().remove(&id));
}

fn str_opt(o: &JsValue, k: &str, default: &str) -> String {
    get(o, k).as_string().unwrap_or_else(|| default.to_string())
}

fn bool_opt(o: &JsValue, k: &str) -> Option<bool> {
    get(o, k).as_bool()
}

macro_rules! control_class {
    ($name:ident, $js:literal, $inner:ty) => {
        #[wasm_bindgen(js_name = $js)]
        pub struct $name {
            inner: Rc<$inner>,
            id: u32,
        }
        impl Drop for $name {
            fn drop(&mut self) {
                unregister(self.id);
            }
        }
        #[wasm_bindgen(js_class = $js)]
        impl $name {
            #[wasm_bindgen(getter, js_name = _cid)]
            pub fn cid(&self) -> u32 {
                self.id
            }
            /// The DOM element of the control.
            #[wasm_bindgen(js_name = getElement)]
            pub fn get_element(&self) -> web_sys::HtmlElement {
                self.inner.element()
            }
        }
        impl $name {
            fn wrap(inner: Rc<$inner>) -> Self {
                let c: Rc<dyn Control> = inner.clone();
                Self {
                    id: register(c),
                    inner,
                }
            }
        }
    };
}

control_class!(Zoom, "Zoom", ol_controls::Zoom);
control_class!(Rotate, "Rotate", ol_controls::Rotate);
control_class!(Attribution, "Attribution", ol_controls::Attribution);
control_class!(ScaleLine, "ScaleLine", ol_controls::ScaleLine);
control_class!(MousePosition, "MousePosition", ol_controls::MousePosition);
control_class!(FullScreen, "FullScreen", ol_controls::FullScreen);

#[wasm_bindgen(js_class = Zoom)]
impl Zoom {
    /// `new Zoom({delta, duration})`.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Zoom {
        Zoom::wrap(ol_controls::Zoom::new(
            get(options, "delta").as_f64().unwrap_or(1.0),
            get(options, "duration").as_f64().unwrap_or(250.0),
        ))
    }
}

#[wasm_bindgen(js_class = Rotate)]
impl Rotate {
    /// `new Rotate({autoHide, label, duration})`; `autoHide` defaults true.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Rotate {
        Rotate::wrap(ol_controls::Rotate::new(
            bool_opt(options, "autoHide").unwrap_or(true),
            &str_opt(options, "label", "\u{21e7}"),
            get(options, "duration").as_f64().unwrap_or(250.0),
        ))
    }
}

#[wasm_bindgen(js_class = Attribution)]
impl Attribution {
    /// `new Attribution({collapsible, collapsed, label, collapseLabel})`.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Attribution {
        Attribution::wrap(ol_controls::Attribution::new(
            bool_opt(options, "collapsible").unwrap_or(true),
            bool_opt(options, "collapsed"),
            &str_opt(options, "label", "i"),
            &str_opt(options, "collapseLabel", "\u{203a}"),
        ))
    }
}

#[wasm_bindgen(js_class = ScaleLine)]
impl ScaleLine {
    /// `new ScaleLine({units, bar, steps, text, minWidth, maxWidth, dpi})`;
    /// `units`: metric (default), imperial, nautical, us, degrees.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> ScaleLine {
        let units = ScaleUnits::from_name(&str_opt(options, "units", "metric"))
            .unwrap_or(ScaleUnits::Metric);
        let o = ScaleOptions {
            units,
            min_width: get(options, "minWidth").as_f64().unwrap_or(64.0),
            max_width: get(options, "maxWidth").as_f64(),
            dpi: get(options, "dpi").as_f64(),
        };
        ScaleLine::wrap(ol_controls::ScaleLine::new(
            o,
            bool_opt(options, "bar").unwrap_or(false),
            get(options, "steps").as_f64().unwrap_or(4.0) as usize,
            bool_opt(options, "text").unwrap_or(false),
        ))
    }
    #[wasm_bindgen(js_name = setUnits)]
    pub fn set_units(&self, units: &str) {
        if let Some(u) = ScaleUnits::from_name(units) {
            self.inner.set_units(u);
        }
    }
}

#[wasm_bindgen(js_class = MousePosition)]
impl MousePosition {
    /// `new MousePosition({coordinateFormat, projection, digits,
    /// placeholder})`. `coordinateFormat(coord)` returns a string, or is a
    /// template like `"{x}, {y}"`. `projection: 'EPSG:4326'` shows lon/lat
    /// (default: view coordinates, EPSG:3857).
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> MousePosition {
        let lonlat = matches!(
            str_opt(options, "projection", "").as_str(),
            "EPSG:4326" | "CRS:84"
        );
        let digits = get(options, "digits")
            .as_f64()
            .unwrap_or(if lonlat { 4.0 } else { 0.0 }) as usize;
        let f = get(options, "coordinateFormat");
        let format: Option<ol_controls::CoordFormat> = if let Some(t) = f.as_string() {
            Some(Box::new(move |c| format_template(&t, c, digits)))
        } else if let Some(func) = f.dyn_ref::<Function>() {
            let func = func.clone();
            Some(Box::new(move |c| {
                func.call1(&JsValue::NULL, &Array::of2(&c[0].into(), &c[1].into()))
                    .ok()
                    .and_then(|v| v.as_string())
                    .unwrap_or_default()
            }))
        } else {
            Some(Box::new(move |c| ol_controls::logic::format_xy(c, digits)))
        };
        MousePosition::wrap(ol_controls::MousePosition::new(
            format,
            lonlat,
            &str_opt(options, "placeholder", "\u{a0}"),
        ))
    }
}

#[wasm_bindgen(js_class = FullScreen)]
impl FullScreen {
    /// `new FullScreen({label, labelActive})`.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> FullScreen {
        FullScreen::wrap(ol_controls::FullScreen::new(
            &str_opt(options, "label", "\u{2922}"),
            &str_opt(options, "labelActive", "\u{00d7}"),
        ))
    }
}

/// An HTML element positioned at a map coordinate.
#[wasm_bindgen(js_name = Overlay)]
pub struct Overlay {
    inner: Rc<CoreOverlay>,
    id: u32,
}

impl Drop for Overlay {
    fn drop(&mut self) {
        OVERLAYS.with(|m| m.borrow_mut().remove(&self.id));
    }
}

fn auto_pan_arg(v: &JsValue) -> Option<AutoPan> {
    if v.is_truthy() {
        let d = AutoPan::default();
        let anim = get(v, "animation");
        Some(AutoPan {
            margin: get(v, "margin").as_f64().unwrap_or(d.margin),
            duration: get(&anim, "duration").as_f64().unwrap_or(d.duration),
        })
    } else {
        None
    }
}

fn offset_arg(v: &JsValue) -> [f64; 2] {
    coord_arg(v).unwrap_or([0.0, 0.0])
}

#[wasm_bindgen(js_class = Overlay)]
impl Overlay {
    /// `new Overlay({element, position, offset: [x, y], positioning,
    /// autoPan: true | {margin, animation: {duration}}})`.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<Overlay, JsValue> {
        let el: web_sys::HtmlElement = get(options, "element")
            .dyn_into()
            .map_err(|_| JsValue::from_str("Overlay: element must be an HTMLElement"))?;
        let positioning = Positioning::from_name(&str_opt(options, "positioning", "top-left"))
            .unwrap_or_default();
        let inner = CoreOverlay::new(
            el,
            coord_arg(&get(options, "position")),
            offset_arg(&get(options, "offset")),
            positioning,
            auto_pan_arg(&get(options, "autoPan")),
        );
        let id = next_id();
        OVERLAYS.with(|m| m.borrow_mut().insert(id, Rc::downgrade(&inner)));
        Ok(Overlay { inner, id })
    }
    #[wasm_bindgen(getter, js_name = _oid)]
    pub fn oid(&self) -> u32 {
        self.id
    }
    #[wasm_bindgen(js_name = getElement)]
    pub fn get_element(&self) -> web_sys::HtmlElement {
        self.inner.content()
    }
    #[wasm_bindgen(js_name = getPosition)]
    pub fn get_position(&self) -> Option<Vec<f64>> {
        self.inner.position().map(|p| p.to_vec())
    }
    /// `setPosition(undefined)` hides the overlay.
    #[wasm_bindgen(js_name = setPosition)]
    pub fn set_position(&self, p: &JsValue) {
        self.inner.set_position(coord_arg(p));
    }
    #[wasm_bindgen(js_name = getOffset)]
    pub fn get_offset(&self) -> Vec<f64> {
        self.inner.offset().to_vec()
    }
    #[wasm_bindgen(js_name = setOffset)]
    pub fn set_offset(&self, o: &JsValue) {
        self.inner.set_offset(offset_arg(o));
    }
    #[wasm_bindgen(js_name = setPositioning)]
    pub fn set_positioning(&self, p: &str) {
        if let Some(p) = Positioning::from_name(p) {
            self.inner.set_positioning(p);
        }
    }
}

/// Map side: the controls given in options, or the defaults.
pub(crate) fn initial_controls(host: &Rc<MapHost>, option: &JsValue) -> Result<(), JsValue> {
    if option.is_undefined() || option.is_null() {
        host.add_control(ol_controls::Zoom::new(1.0, 250.0));
        host.add_control(ol_controls::Rotate::new(true, "\u{21e7}", 250.0));
        host.add_control(ol_controls::Attribution::new(true, None, "i", "\u{203a}"));
        return Ok(());
    }
    if let Some(list) = crate::array_arg(option) {
        for c in list.iter() {
            add_control(host, &c)?;
        }
    }
    Ok(())
}

pub(crate) fn add_control(host: &Rc<MapHost>, c: &JsValue) -> Result<(), JsValue> {
    let c = control_of(c).ok_or_else(|| JsValue::from_str("not a control"))?;
    host.add_control(c);
    Ok(())
}

pub(crate) fn remove_control(host: &Rc<MapHost>, c: &JsValue) -> bool {
    control_of(c).is_some_and(|c| host.remove_control(&c))
}

pub(crate) fn add_overlay(host: &Rc<MapHost>, o: &JsValue) -> Result<(), JsValue> {
    let o = overlay_of(o).ok_or_else(|| JsValue::from_str("not an overlay"))?;
    host.add_overlay(o);
    Ok(())
}

pub(crate) fn remove_overlay(host: &Rc<MapHost>, o: &JsValue) -> bool {
    overlay_of(o).is_some_and(|o| host.remove_overlay(&o))
}
