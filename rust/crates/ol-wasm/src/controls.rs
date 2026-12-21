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
            pub(crate) inner: Rc<$inner>,
            pub(crate) id: u32,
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
            pub(crate) fn wrap(inner: Rc<$inner>) -> Self {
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
control_class!(ZoomToExtent, "ZoomToExtent", ol_controls::ZoomToExtent);

#[wasm_bindgen(js_class = ZoomToExtent)]
impl ZoomToExtent {
    /// `new ZoomToExtent({extent, label, tipLabel, duration})`; `extent`
    /// (user coordinates) defaults to the view projection extent.
    /// `className` is ignored.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> ZoomToExtent {
        let extent = crate::array_arg(&get(options, "extent")).and_then(|a| {
            let n = |i| a.get(i).as_f64();
            Some([n(0)?, n(1)?, n(2)?, n(3)?])
        });
        ZoomToExtent::wrap(ol_controls::ZoomToExtent::new(
            extent,
            &str_opt(options, "label", "E"),
            &str_opt(options, "tipLabel", "Fit to extent"),
            get(options, "duration").as_f64().unwrap_or(0.0),
        ))
    }
}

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
        let inner = ol_controls::ScaleLine::with_class(
            o,
            bool_opt(options, "bar").unwrap_or(false),
            get(options, "steps").as_f64().unwrap_or(4.0) as usize,
            bool_opt(options, "text").unwrap_or(false),
            get(options, "className").as_string().as_deref(),
        );
        crate::control_api::scale_render_option(&inner, get(options, "render"));
        ScaleLine::wrap(inner)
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
    /// template like `"{x}, {y}"`. `projection` is any registered code or
    /// `Projection`; view coordinates are transformed from the view
    /// projection to it (default: view coordinates, or the user projection
    /// when `useGeographic()` is active).
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> MousePosition {
        // `projection` option (code or Projection); like OpenLayers the
        // default is the user projection when one is set.
        let target = crate::helpers::proj_code(&get(options, "projection"))
            .or_else(ol_web::userproj::user_projection);
        let lonlat = matches!(target.as_deref(), Some("EPSG:4326" | "CRS:84"));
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
            target,
            &str_opt(options, "placeholder", "\u{a0}"),
        ))
    }
}

#[wasm_bindgen(js_class = FullScreen)]
impl FullScreen {
    /// `new FullScreen({label, labelActive, tipLabel, className,
    /// activeClassName, inactiveClassName})`; labels are strings or
    /// elements (default `\u26F6` / `\u00d7`).
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> FullScreen {
        let node = |k: &str, d: &str| -> web_sys::Node {
            let v = get(options, k);
            match v.dyn_into::<web_sys::Node>() {
                Ok(n) => n,
                Err(v) => ol_controls::text_node(&v.as_string().unwrap_or_else(|| d.to_string())),
            }
        };
        FullScreen::wrap(ol_controls::FullScreen::new(
            ol_controls::FullScreenOptions {
                label: node("label", "\u{26f6}"),
                label_active: node("labelActive", "\u{00d7}"),
                tip_label: str_opt(options, "tipLabel", "Toggle full-screen"),
                class_name: str_opt(options, "className", "ol-full-screen"),
                active_class: get(options, "activeClassName").as_string(),
                inactive_class: get(options, "inactiveClassName").as_string(),
            },
        ))
    }
}

/// An HTML element positioned at a map coordinate.
#[wasm_bindgen(js_name = Overlay)]
pub struct Overlay {
    pub(crate) inner: Rc<CoreOverlay>,
    pub(crate) id: u32,
}

impl Drop for Overlay {
    fn drop(&mut self) {
        OVERLAYS.with(|m| m.borrow_mut().remove(&self.id));
        crate::overlay_opts::forget(self.id);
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
    /// autoPan: true | {margin, animation: {duration}}})`. Without
    /// `element` the overlay holds an empty `div`.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<Overlay, JsValue> {
        let given = get(options, "element");
        let el: web_sys::HtmlElement = if given.is_undefined() || given.is_null() {
            web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.create_element("div").ok())
                .and_then(|e| e.dyn_into().ok())
                .ok_or_else(|| JsValue::from_str("Overlay: no document"))?
        } else {
            given
                .dyn_into()
                .map_err(|_| JsValue::from_str("Overlay: element must be an HTMLElement"))?
        };
        let positioning = Positioning::from_name(&str_opt(options, "positioning", "top-left"))
            .unwrap_or_default();
        let inner = CoreOverlay::new(
            el,
            coord_arg(&get(options, "position"))
                .map(|c| ol_web::userproj::from_user_coordinate(c, &crate::active_view_code())),
            offset_arg(&get(options, "offset")),
            positioning,
            auto_pan_arg(&get(options, "autoPan")),
        );
        let id = next_id();
        OVERLAYS.with(|m| m.borrow_mut().insert(id, Rc::downgrade(&inner)));
        crate::overlay_opts::init(id, &inner, options);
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
        self.inner
            .position()
            .map(|p| ol_web::userproj::to_user_coordinate(p, &crate::active_view_code()).to_vec())
    }
    /// `setPosition(undefined)` hides the overlay.
    #[wasm_bindgen(js_name = setPosition)]
    pub fn set_position(&self, p: &JsValue) {
        let old = self.inner.position();
        self.inner.set_position(
            coord_arg(p)
                .map(|c| ol_web::userproj::from_user_coordinate(c, &crate::active_view_code())),
        );
        if old != self.inner.position() {
            crate::overlay_opts::fire(self.id, "change:position");
        }
    }
    #[wasm_bindgen(js_name = getOffset)]
    pub fn get_offset(&self) -> Vec<f64> {
        self.inner.offset().to_vec()
    }
    #[wasm_bindgen(js_name = setOffset)]
    pub fn set_offset(&self, o: &JsValue) {
        self.inner.set_offset(offset_arg(o));
        crate::overlay_opts::fire(self.id, "change:offset");
    }
    #[wasm_bindgen(js_name = setPositioning)]
    pub fn set_positioning(&self, p: &str) {
        if let Some(p) = Positioning::from_name(p) {
            self.inner.set_positioning(p);
            crate::overlay_opts::fire(self.id, "change:positioning");
        }
    }
}

/// Map side: the controls given in options, or the defaults.
pub(crate) fn initial_controls(
    host: &Rc<MapHost>,
    list: &JsList,
    option: &JsValue,
) -> Result<(), JsValue> {
    if option.is_undefined() || option.is_null() {
        for c in [
            Zoom::wrap(ol_controls::Zoom::new(1.0, 250.0)).into(),
            Rotate::wrap(ol_controls::Rotate::new(true, "\u{21e7}", 250.0)).into(),
            Attribution::wrap(ol_controls::Attribution::new(true, None, "i", "\u{203a}")).into(),
        ] as [JsValue; 3]
        {
            add_control(host, list, &c)?;
        }
        return Ok(());
    }
    if let Some(items) = crate::array_arg(option) {
        for c in items.iter() {
            add_control(host, list, &c)?;
        }
    }
    Ok(())
}

/// The JS objects of the controls (or overlays) of a map, in order, so
/// `getControls()` / `getOverlays()` return the objects that were added.
pub(crate) type JsList = Rc<RefCell<Vec<JsValue>>>;

pub(crate) fn add_control(host: &Rc<MapHost>, list: &JsList, c: &JsValue) -> Result<(), JsValue> {
    let inner = control_of(c).ok_or_else(|| JsValue::from_str("not a control"))?;
    if !host.controls().iter().any(|x| Rc::ptr_eq(x, &inner)) {
        list.borrow_mut().push(c.clone());
    }
    host.add_control(inner);
    Ok(())
}

pub(crate) fn remove_control(host: &Rc<MapHost>, list: &JsList, c: &JsValue) -> bool {
    let Some(inner) = control_of(c) else {
        return false;
    };
    list.borrow_mut()
        .retain(|j| control_of(j).is_none_or(|x| !Rc::ptr_eq(&x, &inner)));
    crate::control_api::detached(&inner);
    host.remove_control(&inner)
}

pub(crate) fn add_overlay(host: &Rc<MapHost>, list: &JsList, o: &JsValue) -> Result<(), JsValue> {
    let inner = overlay_of(o).ok_or_else(|| JsValue::from_str("not an overlay"))?;
    if !host.overlays().iter().any(|x| Rc::ptr_eq(x, &inner)) {
        list.borrow_mut().push(o.clone());
    }
    host.add_overlay(inner);
    Ok(())
}

pub(crate) fn remove_overlay(host: &Rc<MapHost>, list: &JsList, o: &JsValue) -> bool {
    let Some(inner) = overlay_of(o) else {
        return false;
    };
    list.borrow_mut()
        .retain(|j| overlay_of(j).is_none_or(|x| !Rc::ptr_eq(&x, &inner)));
    host.remove_overlay(&inner)
}

macro_rules! js_collection {
    ($name:ident, $js:literal, $add:ident, $remove:ident, $what:literal) => {
        /// Live list of the map's
        #[doc = $what]
        /// like `ol/Collection`: `getArray/getLength/length/item/push/
        /// remove/clear/extend`. No events; `insertAt` appends.
        #[wasm_bindgen(js_name = $js)]
        pub struct $name {
            pub(crate) host: Rc<MapHost>,
            pub(crate) list: JsList,
        }
        #[wasm_bindgen(js_class = $js)]
        impl $name {
            #[wasm_bindgen(js_name = getArray)]
            pub fn get_array(&self) -> Array {
                self.list.borrow().iter().cloned().collect()
            }
            #[wasm_bindgen(js_name = getLength)]
            pub fn get_length(&self) -> u32 {
                self.list.borrow().len() as u32
            }
            #[wasm_bindgen(getter)]
            pub fn length(&self) -> u32 {
                self.get_length()
            }
            pub fn item(&self, i: u32) -> JsValue {
                self.list
                    .borrow()
                    .get(i as usize)
                    .cloned()
                    .unwrap_or(JsValue::UNDEFINED)
            }
            /// Appends; returns the new length.
            pub fn push(&self, v: &JsValue) -> Result<u32, JsValue> {
                $add(&self.host, &self.list, v)?;
                Ok(self.get_length())
            }
            #[wasm_bindgen(js_name = insertAt)]
            pub fn insert_at(&self, _index: u32, v: &JsValue) -> Result<(), JsValue> {
                $add(&self.host, &self.list, v)
            }
            pub fn extend(&self, items: &JsValue) -> Result<(), JsValue> {
                if let Some(a) = crate::array_arg(items) {
                    for v in a.iter() {
                        $add(&self.host, &self.list, &v)?;
                    }
                }
                Ok(())
            }
            /// Returns the removed object, or undefined.
            pub fn remove(&self, v: &JsValue) -> JsValue {
                if $remove(&self.host, &self.list, v) {
                    v.clone()
                } else {
                    JsValue::UNDEFINED
                }
            }
            pub fn clear(&self) {
                let all: Vec<JsValue> = self.list.borrow().clone();
                for v in all {
                    $remove(&self.host, &self.list, &v);
                }
            }
        }
    };
}

js_collection!(
    ControlCollection,
    "ControlCollection",
    add_control,
    remove_control,
    "controls"
);
js_collection!(
    OverlayCollection,
    "OverlayCollection",
    add_overlay,
    remove_overlay,
    "overlays"
);
