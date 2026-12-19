//! Select, Translate, Draw, Modify and Snap for the JS facade, over the
//! adapters in `ol_web::edit`. See PORT_STATUS.md (Edit interactions).
use crate::interactions::register;
use crate::vector::{feature_cell_arg, lookup, source_arg, style_def_arg, Feature, Reg};
use crate::{get, layer_cell_of, next_id, wrap_layer};
use js_sys::{Array, Function, Object, Reflect};
use ol_core::interaction::{Condition, InputEvent};
use ol_edit_draw::{Draw, DrawType, Modify, Snap};
use ol_edit_select::SelectMode;
use ol_render::style::FeatureStyle;
use ol_web::edit::cond::{self, CondFn, EventInfo};
use ol_web::edit::hit::{FeaturePred, LayerPred};
use ol_web::edit::{
    DrawShared, EditEvent, Emitter, FeatureList, ModifyShared, SelectShared, SnapShared,
    TranslateShared,
};
use ol_web::logic::{InteractionCell, InteractionKind};
use ol_web::vector::{FeatureCell, StyleDef};
use std::any::Any;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

fn err(s: impl Into<String>) -> JsValue {
    JsValue::from_str(&s.into())
}

fn set(o: &Object, k: &str, v: &JsValue) {
    let _ = Reflect::set(o, &JsValue::from_str(k), v);
}

fn pair(c: [f64; 2]) -> JsValue {
    Array::of2(&c[0].into(), &c[1].into()).into()
}

// ---- conditions ----

/// The JS object a condition function receives: OpenLayers-like fields at
/// the top level and under `originalEvent`.
fn event_object(info: &EventInfo) -> JsValue {
    let o = Object::new();
    let fill = |t: &Object| {
        set(t, "shiftKey", &info.mods.shift.into());
        set(t, "altKey", &info.mods.alt.into());
        set(t, "ctrlKey", &info.mods.ctrl.into());
        set(t, "metaKey", &info.mods.meta.into());
        set(t, "button", &JsValue::from_f64(info.button as f64));
        if let Some(k) = &info.key {
            set(t, "key", &JsValue::from_str(k));
        }
    };
    set(&o, "type", &JsValue::from_str(info.type_name));
    fill(&o);
    if let Some(p) = info.pixel {
        set(&o, "pixel", &pair(p));
        if let Some(c) = cond::coordinate_of(p) {
            set(&o, "coordinate", &pair(c));
        }
    }
    let orig = Object::new();
    set(&orig, "type", &JsValue::from_str(info.type_name));
    fill(&orig);
    set(&o, "originalEvent", &orig);
    o.into()
}

fn js_condition(f: Function) -> CondFn {
    Rc::new(move |e: &InputEvent| {
        let o = event_object(&cond::describe(e));
        match f.call1(&JsValue::NULL, &o) {
            Ok(v) => v.is_truthy(),
            Err(e) => {
                web_sys::console::error_1(&e);
                false
            }
        }
    })
}

/// Collects what must live as long as the interaction.
#[derive(Default)]
struct Keep {
    slots: Vec<Box<dyn Any>>,
    js: bool,
}

/// A condition option: a name or a function; `None` when undefined.
fn cond_arg(v: &JsValue, keep: &mut Keep) -> Result<Option<Condition>, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok(None);
    }
    if let Some(name) = crate::helpers::cond_name(v) {
        return cond::named_condition(&name)
            .map(Some)
            .ok_or_else(|| err(format!("unsupported condition: {name}")));
    }
    if let Some(f) = v.dyn_ref::<Function>() {
        let slot = cond::alloc(js_condition(f.clone()))
            .ok_or_else(|| err("too many function conditions (max 32)"))?;
        let c = slot.condition();
        keep.slots.push(Box::new(slot));
        keep.js = true;
        return Ok(Some(c));
    }
    Err(err("condition must be a name or a function"))
}

// ---- options ----

type LayersOpt = (Option<Vec<u32>>, Option<LayerPred>);

/// `layers`: an array of layers or a function `(layer) => boolean`.
fn layers_arg(v: &JsValue) -> Result<LayersOpt, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok((None, None));
    }
    if let Some(f) = v.dyn_ref::<Function>() {
        let f = f.clone();
        let p: LayerPred = Rc::new(move |l| {
            f.call1(&JsValue::NULL, &wrap_layer(l.clone()))
                .map(|v| v.is_truthy())
                .unwrap_or(false)
        });
        return Ok((None, Some(p)));
    }
    if let Some(list) = crate::array_arg(v) {
        let ids = list
            .iter()
            .map(|l| {
                layer_cell_of(&l)
                    .map(|c| c.uid())
                    .ok_or_else(|| err("layers must contain layers"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        return Ok((Some(ids), None));
    }
    Err(err("layers must be an array or a function"))
}

/// `filter(feature, layer)`.
fn filter_arg(v: &JsValue) -> Result<Option<FeaturePred>, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok(None);
    }
    let f = v
        .dyn_ref::<Function>()
        .ok_or_else(|| err("filter must be a function"))?
        .clone();
    Ok(Some(Rc::new(move |c, l| {
        f.call2(
            &JsValue::NULL,
            &Feature::from_cell(c.clone()).into(),
            &wrap_layer(l.clone()),
        )
        .map(|v| v.is_truthy())
        .unwrap_or(false)
    })))
}

/// The Select behind a Select, its collection, or None.
fn select_of(v: &JsValue) -> Option<Rc<SelectShared>> {
    if let Some(s) = lookup::<SelectShared>(v) {
        return Some(s);
    }
    let cell = crate::interactions::interaction_cell_of(v)?;
    cell.edit_handle()?
        .as_rc_any()
        .downcast::<SelectShared>()
        .ok()
}

/// `features`: a Select's `getFeatures()` collection (or the Select), or
/// an array of Features.
fn features_arg(v: &JsValue) -> Result<Option<FeatureList>, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok(None);
    }
    if let Some(s) = select_of(v) {
        return Ok(Some(FeatureList::Select(s)));
    }
    if let Some(list) = crate::array_arg(v) {
        let cells = list
            .iter()
            .map(|f| feature_cell_arg(&f))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(Some(FeatureList::Fixed(cells)));
    }
    Err(err(
        "features must be a Select's getFeatures() collection or an array of Features",
    ))
}

fn source_opt(o: &JsValue) -> Result<Option<Rc<ol_web::vector::SourceCell>>, JsValue> {
    let s = get(o, "source");
    if s.is_undefined() || s.is_null() {
        return Ok(None);
    }
    source_arg(&s)
        .map(Some)
        .ok_or_else(|| err("source must be a VectorSource"))
}

/// A static Style or array of Styles for sketches.
fn sketch_style(v: &JsValue) -> Result<Option<Vec<FeatureStyle>>, JsValue> {
    if v.is_undefined() {
        return Ok(None);
    }
    match style_def_arg(v)? {
        StyleDef::Static(s) => Ok(Some(s)),
        StyleDef::Func(_) => Err(err("style functions are not supported here; use Style(s)")),
    }
}

fn num(o: &JsValue, k: &str) -> Option<f64> {
    get(o, k).as_f64()
}

// ---- events and listeners ----

fn cells_array(cells: &[Rc<FeatureCell>]) -> Array {
    cells
        .iter()
        .map(|c| JsValue::from(Feature::from_cell(c.clone())))
        .collect()
}

fn event_to_js(e: &EditEvent) -> JsValue {
    let o = Object::new();
    set(&o, "type", &JsValue::from_str(e.type_name()));
    match e {
        EditEvent::Select {
            selected,
            deselected,
            pixel,
            coordinate,
        } => {
            set(&o, "selected", &cells_array(selected));
            set(&o, "deselected", &cells_array(deselected));
            let m = Object::new();
            set(&m, "type", &JsValue::from_str("singleclick"));
            set(&m, "pixel", &pair(*pixel));
            set(&m, "coordinate", &pair(*coordinate));
            set(&o, "mapBrowserEvent", &m);
        }
        EditEvent::Translate {
            features,
            coordinate,
            start_coordinate,
            delta,
            pixel,
            ..
        } => {
            set(&o, "features", &cells_array(features));
            set(&o, "coordinate", &pair(*coordinate));
            set(&o, "startCoordinate", &pair(*start_coordinate));
            set(&o, "delta", &pair(*delta));
            if pixel[0].is_finite() {
                set(&o, "pixel", &pair(*pixel));
            }
        }
        EditEvent::Draw { feature, .. } => {
            set(&o, "feature", &Feature::from_cell(feature.clone()).into());
        }
        EditEvent::Modify { features, .. } => {
            set(&o, "features", &cells_array(features));
        }
    }
    o.into()
}

fn add_listener(
    em: &Rc<Emitter>,
    allowed: &[&str],
    typ: &str,
    f: &Function,
    once: bool,
) -> Result<JsValue, JsValue> {
    if !allowed.contains(&typ) {
        return Err(err(format!(
            "unsupported event type: {typ} (supported: {})",
            allowed.join(", ")
        )));
    }
    let f2 = f.clone();
    let key = em.on_tagged(
        typ,
        Rc::new(move |e: &EditEvent| {
            if let Err(err) = f2.call1(&JsValue::NULL, &event_to_js(e)) {
                web_sys::console::error_1(&err);
            }
        }),
        once,
        Some(Rc::new(f.clone())),
    );
    let o = Object::new();
    set(&o, "type", &JsValue::from_str(typ));
    set(&o, "listener", f);
    set(&o, "key", &JsValue::from_f64(key as f64));
    let em2 = Rc::clone(em);
    crate::helpers::add_unlisten(&o, move || {
        em2.un(key);
    });
    Ok(o.into())
}

fn remove_listener(em: &Emitter, typ: &JsValue, f: &JsValue) {
    if let Some(k) = get(typ, "key").as_f64() {
        em.un(k as u32);
        return;
    }
    let (Some(name), Some(f)) = (typ.as_string(), f.dyn_ref::<Function>()) else {
        return;
    };
    let f = f.clone();
    let found = em.find(&name, &|t| {
        t.downcast_ref::<Function>()
            .is_some_and(|g| **g == *f.as_ref())
    });
    if let Some(k) = found {
        em.un(k);
    }
}

fn make_cell(
    kind: InteractionKind,
    options: &JsValue,
    cell: InteractionCell,
) -> Rc<InteractionCell> {
    let cell = Rc::new(cell);
    if let Some(a) = get(options, "active").as_bool() {
        cell.set_active(a);
    }
    let _ = kind;
    register(&cell);
    cell
}

macro_rules! edit_class {
    ($name:ident, $js:literal, $shared:ty, $events:expr) => {
        #[wasm_bindgen(js_name = $js)]
        pub struct $name {
            cell: Rc<InteractionCell>,
            sh: Rc<$shared>,
        }

        #[wasm_bindgen(js_class = $js)]
        impl $name {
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
            /// Returns a key `{type, listener, key}` for `un(key)`.
            pub fn on(&self, typ: &str, f: &Function) -> Result<JsValue, JsValue> {
                add_listener(&self.sh.emitter, $events, typ, f, false)
            }
            pub fn once(&self, typ: &str, f: &Function) -> Result<JsValue, JsValue> {
                add_listener(&self.sh.emitter, $events, typ, f, true)
            }
            /// `un(key)` or `un(type, listener)`.
            pub fn un(&self, typ: &JsValue, f: &JsValue) {
                remove_listener(&self.sh.emitter, typ, f)
            }
        }
    };
}

fn finish_keep(keep: Keep, set_js: impl FnOnce(bool), store: impl FnOnce(Vec<Box<dyn Any>>)) {
    set_js(keep.js);
    store(keep.slots);
}

// ---- SelectionCollection ----

/// Live view of a Select's selection (`select.getFeatures()`), like an
/// `ol/Collection` of features: `getArray/getLength/length/item/push/
/// remove/clear`. `push`/`remove`/`clear` change the selection without a
/// `select` event.
#[wasm_bindgen(js_name = SelectionCollection)]
pub struct SelectionCollection {
    r: Reg<SelectShared>,
}

impl SelectionCollection {
    fn cells(&self) -> Vec<Rc<FeatureCell>> {
        self.r
            .rc()
            .hit
            .layer_set()
            .map(|l| self.r.rc().cells(&l))
            .unwrap_or_default()
    }
}

#[wasm_bindgen(js_class = SelectionCollection)]
impl SelectionCollection {
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.r.id()
    }
    #[wasm_bindgen(js_name = getArray)]
    pub fn get_array(&self) -> Array {
        cells_array(&self.cells())
    }
    #[wasm_bindgen(js_name = getLength)]
    pub fn get_length(&self) -> u32 {
        self.cells().len() as u32
    }
    #[wasm_bindgen(getter)]
    pub fn length(&self) -> u32 {
        self.get_length()
    }
    pub fn item(&self, i: u32) -> JsValue {
        self.cells()
            .get(i as usize)
            .map_or(JsValue::UNDEFINED, |c| Feature::from_cell(c.clone()).into())
    }
    /// Selects the feature (it must be in a layer of the map the Select is
    /// on); returns the new length. Throws otherwise.
    pub fn push(&self, f: &JsValue) -> Result<u32, JsValue> {
        let c = feature_cell_arg(f)?;
        if !self.r.rc().push(&c) {
            return Err(err(
                "cannot select the feature (not in a layer of the map, or already selected)",
            ));
        }
        Ok(self.get_length())
    }
    /// Deselects the feature; returns it, or undefined if it was not selected.
    pub fn remove(&self, f: &JsValue) -> JsValue {
        match feature_cell_arg(f) {
            Ok(c) if self.r.rc().remove(&c) => Feature::from_cell(c).into(),
            _ => JsValue::UNDEFINED,
        }
    }
    pub fn clear(&self) {
        self.r.rc().clear();
    }
}

// ---- Select ----

edit_class!(SelectJs, "Select", SelectShared, &["select"]);

#[wasm_bindgen(js_class = Select)]
impl SelectJs {
    /// `new Select({condition, multi, layers, filter, hitTolerance, style,
    /// toggleCondition, addCondition, removeCondition, active})`.
    /// `condition`: `'singleClick'` (default), `'click'`, `'pointerMove'`,
    /// `'altKeyOnly'` or another named condition or a function (these
    /// filter single clicks). `style`: Style, array, function or `null`
    /// (no highlight); default is the OpenLayers select style.
    #[wasm_bindgen(constructor)]
    pub fn new(o: &JsValue) -> Result<SelectJs, JsValue> {
        let mut keep = Keep::default();
        let c = get(o, "condition");
        let (mode, extra) = if let Some(name) = crate::helpers::cond_name(&c) {
            cond::select_condition(&name)
                .ok_or_else(|| err(format!("unsupported condition: {name}")))?
        } else {
            (SelectMode::SingleClick, cond_arg(&c, &mut keep)?)
        };
        let (ids, lpred) = layers_arg(&get(o, "layers"))?;
        let sh = SelectShared::new(mode, ids, lpred, filter_arg(&get(o, "filter"))?);
        {
            let mut s = sh.sel.borrow_mut();
            s.condition = extra;
            s.multi = get(o, "multi").is_truthy();
            s.hit_tolerance = num(o, "hitTolerance").unwrap_or(0.0);
            if let Some(c) = cond_arg(&get(o, "toggleCondition"), &mut keep)? {
                s.toggle_condition = c;
            }
            if let Some(c) = cond_arg(&get(o, "addCondition"), &mut keep)? {
                s.add_condition = c;
            }
            if let Some(c) = cond_arg(&get(o, "removeCondition"), &mut keep)? {
                s.remove_condition = c;
            }
        }
        let style = get(o, "style");
        if style.is_null() {
            sh.set_style(None);
        } else if !style.is_undefined() {
            sh.set_style(Some(style_def_arg(&style)?));
        }
        finish_keep(
            keep,
            |j| sh.js_cond.set(j),
            |k| sh.keep.borrow_mut().extend(k),
        );
        let cell = make_cell(
            InteractionKind::Select,
            o,
            sh.cell(next_id(), InteractionKind::Select),
        );
        Ok(SelectJs { cell, sh })
    }

    /// The live selection (see `SelectionCollection`).
    #[wasm_bindgen(js_name = getFeatures)]
    pub fn get_features(&self) -> SelectionCollection {
        SelectionCollection {
            r: Reg::new(self.sh.clone()),
        }
    }
}

// ---- Translate ----

edit_class!(
    TranslateJs,
    "Translate",
    TranslateShared,
    &["translatestart", "translating", "translateend"]
);

#[wasm_bindgen(js_class = Translate)]
impl TranslateJs {
    /// `new Translate({features, layers, filter, hitTolerance, condition,
    /// active})`. `features`: a Select's `getFeatures()` collection (or the
    /// Select) or an array of Features; without it any hit feature moves.
    #[wasm_bindgen(constructor)]
    pub fn new(o: &JsValue) -> Result<TranslateJs, JsValue> {
        let mut keep = Keep::default();
        let (ids, lpred) = layers_arg(&get(o, "layers"))?;
        let sh = TranslateShared::new(
            features_arg(&get(o, "features"))?,
            ids,
            lpred,
            filter_arg(&get(o, "filter"))?,
            num(o, "hitTolerance").unwrap_or(0.0),
        );
        if let Some(c) = cond_arg(&get(o, "condition"), &mut keep)? {
            sh.tr.borrow_mut().condition = c;
        }
        finish_keep(
            keep,
            |j| sh.js_cond.set(j),
            |k| sh.keep.borrow_mut().extend(k),
        );
        let cell = make_cell(
            InteractionKind::Translate,
            o,
            sh.cell(next_id(), InteractionKind::Translate),
        );
        Ok(TranslateJs { cell, sh })
    }
}

// ---- Draw ----

edit_class!(
    DrawJs,
    "Draw",
    DrawShared,
    &["drawstart", "drawend", "drawabort"]
);

fn draw_type(s: &str) -> Result<DrawType, JsValue> {
    Ok(match s {
        "Point" => DrawType::Point,
        "LineString" => DrawType::LineString,
        "Polygon" => DrawType::Polygon,
        "Circle" => DrawType::Circle,
        "MultiPoint" => DrawType::MultiPoint,
        _ => return Err(err(format!("unsupported draw type: {s}"))),
    })
}

#[wasm_bindgen(js_class = Draw)]
impl DrawJs {
    /// `new Draw({source, type, minPoints, maxPoints, freehand, style,
    /// snapTolerance, finishCondition, condition, freehandCondition,
    /// active})`. `type`: Point, LineString, Polygon, Circle (a 32-sided
    /// polygon), MultiPoint. `source` is required (`features` is not
    /// supported).
    #[wasm_bindgen(constructor)]
    pub fn new(o: &JsValue) -> Result<DrawJs, JsValue> {
        let t = get(o, "type")
            .as_string()
            .ok_or_else(|| err("Draw: type is required"))?;
        if !get(o, "features").is_undefined() {
            return Err(err("Draw: `features` is not supported, use `source`"));
        }
        let source = source_opt(o)?.ok_or_else(|| err("Draw: source is required"))?;
        let mut keep = Keep::default();
        let mut d = Draw::new(draw_type(&t)?);
        d.min_points = num(o, "minPoints").map(|n| n as usize);
        d.max_points = num(o, "maxPoints").map(|n| n as usize);
        d.freehand = get(o, "freehand").is_truthy();
        if let Some(n) = num(o, "snapTolerance") {
            d.snap_tolerance = n;
        }
        if let Some(c) = cond_arg(&get(o, "condition"), &mut keep)? {
            d.condition = c;
        }
        if let Some(c) = cond_arg(&get(o, "finishCondition"), &mut keep)? {
            d.finish_condition = c;
        }
        if let Some(c) = cond_arg(&get(o, "freehandCondition"), &mut keep)? {
            d.freehand_condition = c;
        }
        let sh = DrawShared::new(d, Some(source));
        if let Some(s) = sketch_style(&get(o, "style"))? {
            *sh.style.borrow_mut() = s;
        }
        finish_keep(
            keep,
            |j| sh.js_cond.set(j),
            |k| sh.keep.borrow_mut().extend(k),
        );
        let cell = make_cell(
            InteractionKind::Draw,
            o,
            sh.cell(next_id(), InteractionKind::Draw),
        );
        sh.set_active(cell.is_active());
        Ok(DrawJs { cell, sh })
    }

    /// Aborts the current drawing (fires `drawabort`).
    #[wasm_bindgen(js_name = abortDrawing)]
    pub fn abort_drawing(&self) {
        self.sh.abort_drawing();
        ol_web::edit::run_deferred();
    }

    #[wasm_bindgen(js_name = removeLastPoint)]
    pub fn remove_last_point(&self) {
        self.sh.remove_last_point();
        ol_web::edit::run_deferred();
    }

    /// Finishes with the vertices placed so far (needs a map).
    #[wasm_bindgen(js_name = finishDrawing)]
    pub fn finish_drawing(&self) {
        self.sh.finish_drawing();
        ol_web::edit::run_deferred();
    }
}

// ---- Modify ----

edit_class!(
    ModifyJs,
    "Modify",
    ModifyShared,
    &["modifystart", "modifyend"]
);

#[wasm_bindgen(js_class = Modify)]
impl ModifyJs {
    /// `new Modify({source|features, deleteCondition, condition,
    /// pixelTolerance, style, active})`. `features` restricts editing to
    /// those features (a Select's collection stays live).
    #[wasm_bindgen(constructor)]
    pub fn new(o: &JsValue) -> Result<ModifyJs, JsValue> {
        let source = source_opt(o)?;
        let features = features_arg(&get(o, "features"))?;
        if source.is_none() && features.is_none() {
            return Err(err("Modify: source or features is required"));
        }
        let mut keep = Keep::default();
        let mut m = Modify::new();
        if let Some(n) = num(o, "pixelTolerance") {
            m.pixel_tolerance = n;
        }
        if let Some(c) = cond_arg(&get(o, "deleteCondition"), &mut keep)? {
            m.delete_condition = c;
        }
        if let Some(c) = cond_arg(&get(o, "condition"), &mut keep)? {
            m.condition = c;
        }
        let sh = ModifyShared::new(m, source, features);
        if let Some(s) = sketch_style(&get(o, "style"))? {
            *sh.style.borrow_mut() = s;
        }
        finish_keep(
            keep,
            |j| sh.js_cond.set(j),
            |k| sh.keep.borrow_mut().extend(k),
        );
        let cell = make_cell(
            InteractionKind::Modify,
            o,
            sh.cell(next_id(), InteractionKind::Modify),
        );
        sh.set_active(cell.is_active());
        Ok(ModifyJs { cell, sh })
    }
}

// ---- Snap ----

/// No events; `on` is not offered.
#[wasm_bindgen(js_name = Snap)]
pub struct SnapJs {
    cell: Rc<InteractionCell>,
    sh: Rc<SnapShared>,
}

#[wasm_bindgen(js_class = Snap)]
impl SnapJs {
    /// `new Snap({source|features, edge, vertex, pixelTolerance, active})`.
    /// Without `source`/`features` it snaps to all visible vector layers.
    /// Draw and Modify of the same map look it up while it is active, so
    /// its position in the interaction list does not matter.
    #[wasm_bindgen(constructor)]
    pub fn new(o: &JsValue) -> Result<SnapJs, JsValue> {
        let mut s = Snap::new();
        if let Some(b) = get(o, "edge").as_bool() {
            s.edge = b;
        }
        if let Some(b) = get(o, "vertex").as_bool() {
            s.vertex = b;
        }
        if let Some(n) = num(o, "pixelTolerance") {
            s.pixel_tolerance = n;
        }
        let sh = SnapShared::new(s, source_opt(o)?, features_arg(&get(o, "features"))?);
        let cell = make_cell(
            InteractionKind::Snap,
            o,
            sh.cell(next_id(), InteractionKind::Snap),
        );
        Ok(SnapJs { cell, sh })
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
    #[wasm_bindgen(getter)]
    pub fn edge(&self) -> bool {
        self.sh.snap.borrow().edge
    }
    #[wasm_bindgen(getter)]
    pub fn vertex(&self) -> bool {
        self.sh.snap.borrow().vertex
    }
}

/// A JS wrapper for an edit interaction cell (shares its state).
pub(crate) fn wrap_edit(cell: Rc<InteractionCell>) -> JsValue {
    let Some(h) = cell.edit_handle() else {
        return JsValue::UNDEFINED;
    };
    let any = h.as_rc_any();
    macro_rules! w {
        ($t:ty, $w:ident) => {
            match any.downcast::<$t>() {
                Ok(sh) => $w { cell, sh }.into(),
                Err(_) => JsValue::UNDEFINED,
            }
        };
    }
    match cell.kind() {
        InteractionKind::Select => w!(SelectShared, SelectJs),
        InteractionKind::Translate => w!(TranslateShared, TranslateJs),
        InteractionKind::Draw => w!(DrawShared, DrawJs),
        InteractionKind::Modify => w!(ModifyShared, ModifyJs),
        InteractionKind::Snap => w!(SnapShared, SnapJs),
        _ => JsValue::UNDEFINED,
    }
}
