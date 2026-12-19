//! Interaction classes and `map.getInteractions()` of the facade.
//! Wrappers share an `InteractionCell` with the map's `InteractionSet`.
use crate::{get, next_id};
use js_sys::Array;
use ol_core::interaction::{
    DefaultOptions, DoubleClickZoom, DragPan, DragRotate, DragZoom, Interaction, KeyboardPan,
    KeyboardZoom, Kinetic, MouseWheelZoom, PinchRotate, PinchZoom,
};
use ol_web::logic::{InteractionCell, InteractionKind, InteractionSet};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use wasm_bindgen::prelude::*;

thread_local! {
    static INTERACTIONS: RefCell<HashMap<u32, Weak<InteractionCell>>> =
        RefCell::new(HashMap::new());
}

pub(crate) fn register(cell: &Rc<InteractionCell>) {
    INTERACTIONS.with(|m| {
        let mut m = m.borrow_mut();
        m.retain(|_, w| w.strong_count() > 0);
        m.insert(cell.id(), Rc::downgrade(cell));
    });
}

fn make_cell(
    kind: InteractionKind,
    i: Box<dyn Interaction>,
    options: &JsValue,
) -> Rc<InteractionCell> {
    let cell = Rc::new(InteractionCell::new(next_id(), kind, i));
    if let Some(a) = get(options, "active").as_bool() {
        cell.set_active(a);
    }
    register(&cell);
    cell
}

/// The cell behind a JS interaction object, or None for other values.
pub(crate) fn interaction_cell_of(o: &JsValue) -> Option<Rc<InteractionCell>> {
    get(o, "_id")
        .as_f64()
        .and_then(|id| INTERACTIONS.with(|m| m.borrow().get(&(id as u32)).and_then(Weak::upgrade)))
}

/// The default set; entries are registered so JS can reach them.
pub(crate) fn default_set(o: &DefaultOptions) -> Rc<InteractionSet> {
    let set = InteractionSet::with_defaults(o, next_id);
    for i in 0..set.len() {
        if let Some(c) = set.get(i) {
            register(&c);
        }
    }
    Rc::new(set)
}

fn num(o: &JsValue, k: &str) -> Option<f64> {
    get(o, k).as_f64()
}

fn build_drag_pan(o: &JsValue) -> Box<dyn Interaction> {
    let k = get(o, "kinetic");
    let kinetic = if k.is_undefined() {
        Some(Kinetic::new(-0.005, 0.05, 100.0))
    } else if k.is_object() {
        Some(Kinetic::new(
            num(&k, "decay").unwrap_or(-0.005),
            num(&k, "minVelocity").unwrap_or(0.05),
            num(&k, "delay").unwrap_or(100.0),
        ))
    } else {
        None
    };
    Box::new(DragPan::new(kinetic))
}

fn build_wheel(o: &JsValue) -> Box<dyn Interaction> {
    let mut i = MouseWheelZoom::new();
    i.duration = num(o, "duration").unwrap_or(i.duration);
    i.timeout = num(o, "timeout").unwrap_or(i.timeout);
    i.max_delta = num(o, "maxDelta").unwrap_or(i.max_delta);
    i.constrain_resolution = get(o, "constrainResolution").is_truthy();
    if let Some(a) = get(o, "useAnchor").as_bool() {
        i.set_mouse_anchor(a);
    }
    Box::new(i)
}

fn build_dbl(o: &JsValue) -> Box<dyn Interaction> {
    let mut i = DoubleClickZoom::new();
    i.delta = num(o, "delta").unwrap_or(i.delta);
    i.duration = num(o, "duration").unwrap_or(i.duration);
    Box::new(i)
}

fn build_pinch_zoom(o: &JsValue) -> Box<dyn Interaction> {
    let mut i = PinchZoom::new();
    i.duration = num(o, "duration").unwrap_or(i.duration);
    Box::new(i)
}

fn build_pinch_rotate(o: &JsValue) -> Box<dyn Interaction> {
    let mut i = PinchRotate::new();
    i.duration = num(o, "duration").unwrap_or(i.duration);
    i.threshold = num(o, "threshold").unwrap_or(i.threshold);
    Box::new(i)
}

fn build_key_pan(o: &JsValue) -> Box<dyn Interaction> {
    let mut i = KeyboardPan::new();
    i.duration = num(o, "duration").unwrap_or(i.duration);
    i.pixel_delta = num(o, "pixelDelta").unwrap_or(i.pixel_delta);
    Box::new(i)
}

fn build_key_zoom(o: &JsValue) -> Box<dyn Interaction> {
    let mut i = KeyboardZoom::new();
    i.duration = num(o, "duration").unwrap_or(i.duration);
    i.delta = num(o, "delta").unwrap_or(i.delta);
    Box::new(i)
}

fn build_drag_rotate(o: &JsValue) -> Box<dyn Interaction> {
    let mut i = DragRotate::new();
    i.duration = num(o, "duration").unwrap_or(i.duration);
    Box::new(i)
}

fn build_drag_zoom(o: &JsValue) -> Box<dyn Interaction> {
    let mut i = DragZoom::new();
    i.duration = num(o, "duration").unwrap_or(i.duration);
    i.out = get(o, "out").is_truthy();
    i.min_area = num(o, "minArea").unwrap_or(i.min_area);
    Box::new(i)
}

macro_rules! interaction_class {
    ($name:ident, $js:literal, $kind:ident, $build:path) => {
        #[wasm_bindgen(js_name = $js)]
        pub struct $name {
            cell: Rc<InteractionCell>,
        }

        #[wasm_bindgen(js_class = $js)]
        impl $name {
            #[wasm_bindgen(constructor)]
            pub fn new(options: &JsValue) -> $name {
                $name {
                    cell: make_cell(InteractionKind::$kind, $build(options), options),
                }
            }
            #[wasm_bindgen(js_name = setActive)]
            pub fn set_active(&self, active: bool) {
                self.cell.set_active(active);
            }
            #[wasm_bindgen(js_name = getActive)]
            pub fn get_active(&self) -> bool {
                self.cell.is_active()
            }
            #[wasm_bindgen(getter, js_name = _id)]
            pub fn id(&self) -> u32 {
                self.cell.id()
            }
        }
    };
}

interaction_class!(DragPanJs, "DragPan", DragPan, build_drag_pan);
interaction_class!(
    MouseWheelZoomJs,
    "MouseWheelZoom",
    MouseWheelZoom,
    build_wheel
);
interaction_class!(
    DoubleClickZoomJs,
    "DoubleClickZoom",
    DoubleClickZoom,
    build_dbl
);
interaction_class!(PinchZoomJs, "PinchZoom", PinchZoom, build_pinch_zoom);
interaction_class!(
    PinchRotateJs,
    "PinchRotate",
    PinchRotate,
    build_pinch_rotate
);
interaction_class!(KeyboardPanJs, "KeyboardPan", KeyboardPan, build_key_pan);
interaction_class!(KeyboardZoomJs, "KeyboardZoom", KeyboardZoom, build_key_zoom);
interaction_class!(DragRotateJs, "DragRotate", DragRotate, build_drag_rotate);
interaction_class!(DragZoomJs, "DragZoom", DragZoom, build_drag_zoom);

/// A new JS object of the class for `cell`'s kind, sharing its state (no
/// `===` identity with the original object).
pub(crate) fn wrap_interaction(cell: Rc<InteractionCell>) -> JsValue {
    match cell.kind() {
        InteractionKind::DragPan => DragPanJs { cell }.into(),
        InteractionKind::MouseWheelZoom => MouseWheelZoomJs { cell }.into(),
        InteractionKind::DoubleClickZoom => DoubleClickZoomJs { cell }.into(),
        InteractionKind::PinchZoom => PinchZoomJs { cell }.into(),
        InteractionKind::PinchRotate => PinchRotateJs { cell }.into(),
        InteractionKind::KeyboardPan => KeyboardPanJs { cell }.into(),
        InteractionKind::KeyboardZoom => KeyboardZoomJs { cell }.into(),
        InteractionKind::DragRotate => DragRotateJs { cell }.into(),
        InteractionKind::DragZoom => DragZoomJs { cell }.into(),
        _ => crate::edit::wrap_edit(cell),
    }
}

/// `defaults({dragPan, mouseWheelZoom, doubleClickZoom, pinchZoom,
/// pinchRotate, keyboard, altShiftDragRotate, shiftDragZoom, zoomDelta,
/// zoomDuration})`: an array of the default interactions (each flag
/// defaults to true). Pass it as `interactions` of `new Map`.
#[wasm_bindgen]
pub fn defaults(options: &JsValue) -> Array {
    let flag = |k: &str| get(options, k).as_bool().unwrap_or(true);
    let o = DefaultOptions {
        alt_shift_drag_rotate: flag("altShiftDragRotate"),
        double_click_zoom: flag("doubleClickZoom"),
        drag_pan: flag("dragPan"),
        pinch_rotate: flag("pinchRotate"),
        pinch_zoom: flag("pinchZoom"),
        keyboard: flag("keyboard"),
        mouse_wheel_zoom: flag("mouseWheelZoom"),
        shift_drag_zoom: flag("shiftDragZoom"),
        zoom_delta: num(options, "zoomDelta"),
        zoom_duration: num(options, "zoomDuration"),
    };
    let set = default_set(&o);
    (0..set.len())
        .filter_map(|i| set.get(i))
        .map(wrap_interaction)
        .collect()
}

/// Live view of a map's interaction list (`map.getInteractions()`).
/// Elements are new JS objects sharing interaction state, so use `remove`
/// with any object for the interaction rather than relying on `===`.
#[wasm_bindgen(js_name = InteractionCollection)]
pub struct InteractionCollection {
    pub(crate) set: Rc<InteractionSet>,
}

#[wasm_bindgen(js_class = InteractionCollection)]
impl InteractionCollection {
    #[wasm_bindgen(js_name = getArray)]
    pub fn get_array(&self) -> Array {
        (0..self.set.len())
            .filter_map(|i| self.set.get(i))
            .map(wrap_interaction)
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
            .map_or(JsValue::UNDEFINED, wrap_interaction)
    }
    /// Appends (it is dispatched to first); returns the new length. Throws
    /// if `i` is not an interaction or is already in the list.
    pub fn push(&self, i: &JsValue) -> Result<u32, JsValue> {
        self.insert_at(self.set.len() as u32, i)?;
        Ok(self.get_length())
    }
    #[wasm_bindgen(js_name = insertAt)]
    pub fn insert_at(&self, index: u32, i: &JsValue) -> Result<(), JsValue> {
        let c = interaction_cell_of(i).ok_or_else(|| JsValue::from_str("not an interaction"))?;
        if self.set.insert(index as usize, c) {
            Ok(())
        } else {
            Err(JsValue::from_str(
                "interaction is already in the collection",
            ))
        }
    }
    /// Removes the interaction; returns it, or undefined if it was absent.
    pub fn remove(&self, i: &JsValue) -> JsValue {
        match interaction_cell_of(i) {
            Some(c) if self.set.remove(&c) => wrap_interaction(c),
            _ => JsValue::UNDEFINED,
        }
    }
    #[wasm_bindgen(js_name = removeAt)]
    pub fn remove_at(&self, i: u32) -> JsValue {
        self.set
            .remove_at(i as usize)
            .map_or(JsValue::UNDEFINED, wrap_interaction)
    }
    pub fn clear(&self) {
        while self.set.remove_at(self.set.len().wrapping_sub(1)).is_some() {}
    }
}

/// Interactions of `new Map({interactions})`: exactly that list when given,
/// otherwise the defaults.
pub(crate) fn initial_interactions(opt: &JsValue) -> Result<Rc<InteractionSet>, String> {
    if opt.is_undefined() || opt.is_null() {
        return Ok(default_set(&DefaultOptions::default()));
    }
    let set = InteractionSet::new();
    if let Some(list) = crate::array_arg(opt) {
        for v in list.iter() {
            let c = interaction_cell_of(&v).ok_or("unsupported interaction")?;
            set.push(c);
        }
    }
    Ok(Rc::new(set))
}
