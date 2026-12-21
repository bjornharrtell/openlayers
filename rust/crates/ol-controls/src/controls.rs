//! The DOM controls: Zoom, Rotate, Attribution, ScaleLine, MousePosition,
//! FullScreen. Class names follow OpenLayers (see ol.css).
use crate::dom::{button, create, set_class, show, Listeners};
use crate::host::{Control, MapHost};
use crate::logic::{
    attributions_html, compass_transform, format_xy, initial_collapsed, rotate_hidden,
    unique_attributions,
};
use crate::scale::{self, ScaleOptions};
use ol_core::view::AnimateOptions;
use ol_web::logic::MapEventType;
use ol_web::MapEvent;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use wasm_bindgen::JsCast;

type Slot = Rc<RefCell<Weak<MapHost>>>;

fn slot() -> Slot {
    Rc::new(RefCell::new(Weak::new()))
}

fn host_of(s: &Slot) -> Option<Rc<MapHost>> {
    s.borrow().upgrade()
}

fn set_text_if(el: &web_sys::HtmlElement, cache: &RefCell<String>, html: &str, as_html: bool) {
    if *cache.borrow() != html {
        if as_html {
            el.set_inner_html(html);
        } else {
            el.set_text_content(Some(html));
        }
        *cache.borrow_mut() = html.to_string();
    }
}

/// Animate the view zoom by `delta` levels (`Zoom` buttons).
fn zoom_by(host: &MapHost, delta: f64, duration: f64) {
    host.view.update(|v| {
        let z = v.zoom() + delta;
        v.cancel_animations();
        v.animate(AnimateOptions {
            zoom: Some(z),
            duration,
            ..Default::default()
        });
    });
}

// ---- Zoom ----

pub struct Zoom {
    el: web_sys::HtmlElement,
    host: Slot,
    _l: Listeners,
}

impl Zoom {
    /// `delta` zoom levels per click, `duration` ms.
    pub fn new(delta: f64, duration: f64) -> Rc<Self> {
        let el = create("div", "ol-zoom ol-unselectable ol-control");
        let host = slot();
        let l = Listeners::default();
        for (cls, label, title, d) in [
            ("ol-zoom-in", "+", "Zoom in", delta),
            ("ol-zoom-out", "\u{2212}", "Zoom out", -delta),
        ] {
            let b = button(cls, label, title);
            let h = host.clone();
            l.add(&b, "click", move |e| {
                e.prevent_default();
                if let Some(h) = host_of(&h) {
                    zoom_by(&h, d, duration);
                }
            });
            let _ = el.append_child(&b);
        }
        Rc::new(Self { el, host, _l: l })
    }
}

impl Control for Zoom {
    fn element(&self) -> web_sys::HtmlElement {
        self.el.clone()
    }
    fn on_add(&self, host: &Rc<MapHost>) {
        *self.host.borrow_mut() = Rc::downgrade(host);
    }
    fn on_remove(&self) {
        *self.host.borrow_mut() = Weak::new();
    }
}

// ---- Rotate ----

pub struct Rotate {
    el: web_sys::HtmlElement,
    compass: web_sys::HtmlElement,
    host: Slot,
    auto_hide: bool,
    last: RefCell<String>,
    hidden: Cell<Option<bool>>,
    _l: Listeners,
}

impl Rotate {
    pub fn new(auto_hide: bool, label: &str, duration: f64) -> Rc<Self> {
        let el = create("div", "ol-rotate ol-unselectable ol-control");
        let compass = button("ol-rotate-reset", label, "Reset rotation");
        set_class(&compass, "ol-compass", true);
        let _ = el.append_child(&compass);
        let host = slot();
        let l = Listeners::default();
        let h = host.clone();
        l.add(&compass, "click", move |e| {
            e.prevent_default();
            if let Some(h) = host_of(&h) {
                h.view.update(|v| {
                    if v.rotation() != 0.0 {
                        v.cancel_animations();
                        v.animate(AnimateOptions {
                            rotation: Some(0.0),
                            duration,
                            ..Default::default()
                        });
                    }
                });
            }
        });
        let r = Rc::new(Self {
            el,
            compass,
            host,
            auto_hide,
            last: RefCell::new(String::new()),
            hidden: Cell::new(None),
            _l: l,
        });
        // Hidden until the first render when auto-hiding.
        set_class(&r.el, "ol-hidden", auto_hide);
        r
    }
}

impl Control for Rotate {
    fn element(&self) -> web_sys::HtmlElement {
        self.el.clone()
    }
    fn on_add(&self, host: &Rc<MapHost>) {
        *self.host.borrow_mut() = Rc::downgrade(host);
    }
    fn on_remove(&self) {
        *self.host.borrow_mut() = Weak::new();
    }
    fn render(&self, host: &MapHost) {
        let rot = host.view.read(|v| v.rotation());
        let hide = rotate_hidden(rot, self.auto_hide);
        if self.hidden.get() != Some(hide) {
            self.hidden.set(Some(hide));
            set_class(&self.el, "ol-hidden", hide);
        }
        let t = compass_transform(rot);
        if *self.last.borrow() != t {
            let _ = self.compass.style().set_property("transform", &t);
            *self.last.borrow_mut() = t;
        }
    }
}

// ---- Attribution ----

pub struct Attribution {
    el: web_sys::HtmlElement,
    list: web_sys::HtmlElement,
    toggle: web_sys::HtmlElement,
    collapsible: bool,
    collapsed_opt: Option<bool>,
    collapsed: Rc<Cell<Option<bool>>>,
    label: String,
    collapse_label: String,
    last: RefCell<String>,
    _l: Listeners,
}

impl Attribution {
    /// `collapsed`: None collapses on maps narrower than 600 px.
    pub fn new(
        collapsible: bool,
        collapsed: Option<bool>,
        label: &str,
        collapse_label: &str,
    ) -> Rc<Self> {
        let mut cls = String::from("ol-attribution ol-unselectable ol-control");
        if !collapsible {
            cls.push_str(" ol-uncollapsible");
        }
        let el = create("div", &cls);
        let list = create("ul", "");
        let toggle = button("", label, "Attributions");
        let _ = toggle.set_attribute("aria-expanded", "false");
        let _ = el.append_child(&list);
        let _ = el.append_child(&toggle);
        let state: Rc<Cell<Option<bool>>> = Rc::new(Cell::new(None));
        let l = Listeners::default();
        let (e2, t2, st) = (el.clone(), toggle.clone(), state.clone());
        let (lab, clab) = (label.to_string(), collapse_label.to_string());
        l.add(&toggle, "click", move |ev| {
            ev.prevent_default();
            let now = !st.get().unwrap_or(true);
            st.set(Some(now));
            set_class(&e2, "ol-collapsed", now);
            t2.set_text_content(Some(if now { &lab } else { &clab }));
            let _ = t2.set_attribute("aria-expanded", if now { "false" } else { "true" });
        });
        Rc::new(Self {
            el,
            list,
            toggle,
            collapsible,
            collapsed_opt: collapsed,
            collapsed: state,
            label: label.to_string(),
            collapse_label: collapse_label.to_string(),
            last: RefCell::new(String::new()),
            _l: l,
        })
    }
}

impl Control for Attribution {
    fn element(&self) -> web_sys::HtmlElement {
        self.el.clone()
    }
    fn render(&self, host: &MapHost) {
        let items = host
            .layers
            .ordered()
            .into_iter()
            .map(|c| (c.props().visible, c.attributions()));
        let list = unique_attributions(items);
        let html = attributions_html(&list);
        set_text_if(&self.list, &self.last, &html, true);
        show(&self.el, !list.is_empty());
        if self.collapsed.get().is_none() {
            if let Some(s) = host.size() {
                let c = self.collapsible && initial_collapsed(s[0], self.collapsed_opt);
                self.collapsed.set(Some(c));
                set_class(&self.el, "ol-collapsed", c);
                self.toggle.set_text_content(Some(if c {
                    &self.label
                } else {
                    &self.collapse_label
                }));
                let _ = self
                    .toggle
                    .set_attribute("aria-expanded", if c { "false" } else { "true" });
            }
        }
    }
}

// ---- ScaleLine ----

pub struct ScaleLine {
    el: web_sys::HtmlElement,
    inner: web_sys::HtmlElement,
    opts: Cell<ScaleOptions>,
    bar: bool,
    steps: usize,
    text: bool,
    last_html: RefCell<String>,
    last_width: Cell<f64>,
    host: Slot,
    /// `render` option: replaces the default rendering and is called on
    /// every map postrender.
    hook: RefCell<Option<Rc<dyn Fn()>>>,
}

impl ScaleLine {
    /// `class_name` overrides the default `ol-scale-line` / `ol-scale-bar`.
    pub fn new(opts: ScaleOptions, bar: bool, steps: usize, text: bool) -> Rc<Self> {
        Self::with_class(opts, bar, steps, text, None)
    }

    pub fn with_class(
        opts: ScaleOptions,
        bar: bool,
        steps: usize,
        text: bool,
        class_name: Option<&str>,
    ) -> Rc<Self> {
        let (c, ci) = if bar {
            ("ol-scale-bar", "ol-scale-bar-inner")
        } else {
            ("ol-scale-line", "ol-scale-line-inner")
        };
        let c = class_name.unwrap_or(c);
        let ci = if class_name.is_some() {
            format!("{c}-inner")
        } else {
            ci.to_string()
        };
        let el = create("div", &format!("{c} ol-unselectable"));
        let inner = create("div", &ci);
        let _ = el.append_child(&inner);
        show(&el, false);
        Rc::new(Self {
            el,
            inner,
            opts: Cell::new(opts),
            bar,
            steps,
            text,
            last_html: RefCell::new(String::new()),
            last_width: Cell::new(-1.0),
            host: slot(),
            hook: RefCell::new(None),
        })
    }

    /// Replace the rendering by `f` (called on every map postrender).
    pub fn set_render_hook(&self, f: Rc<dyn Fn()>) {
        *self.hook.borrow_mut() = Some(f);
    }

    /// Sets the units and re-renders at once when on a map.
    pub fn set_units(&self, u: scale::ScaleUnits) {
        let mut o = self.opts.get();
        o.units = u;
        self.opts.set(o);
        self.last_html.borrow_mut().clear();
        if let Some(h) = host_of(&self.host) {
            self.render(&h);
        }
    }

    pub fn options(&self) -> ScaleOptions {
        self.opts.get()
    }

    /// The inner element holding the text (`innerElement_`).
    pub fn inner_element(&self) -> web_sys::HtmlElement {
        self.inner.clone()
    }
}

impl Control for ScaleLine {
    fn element(&self) -> web_sys::HtmlElement {
        self.el.clone()
    }
    fn on_add(&self, host: &Rc<MapHost>) {
        *self.host.borrow_mut() = Rc::downgrade(host);
    }
    fn on_remove(&self) {
        *self.host.borrow_mut() = Weak::new();
    }
    fn on_postrender(&self, host: &MapHost) {
        let f = self.hook.borrow().clone();
        match f {
            Some(f) => f(),
            None => self.render(host),
        }
    }
    fn render(&self, host: &MapHost) {
        if self.hook.borrow().is_some() {
            return;
        }
        let o = self.opts.get();
        let (c, r, code) = host
            .view
            .read(|v| (v.center(), v.resolution(), v.projection().code.clone()));
        let Some(proj) = ol_proj::get(&code) else {
            return;
        };
        let Some(step) = scale::compute(&proj, r, c, &o) else {
            show(&self.el, false);
            return;
        };
        let html = if self.bar {
            let ms = scale::scale_for_resolution(&proj, r, c, o.dpi);
            scale::bar_html(&step, self.steps, self.text, ms)
        } else {
            scale::line_text(&step)
        };
        set_text_if(&self.inner, &self.last_html, &html, self.bar);
        if self.last_width.get() != step.width {
            self.last_width.set(step.width);
            let _ = self
                .inner
                .style()
                .set_property("width", &format!("{}px", step.width));
        }
        show(&self.el, true);
    }
}

// ---- MousePosition ----

pub type CoordFormat = Box<dyn Fn([f64; 2]) -> String>;

pub struct MousePosition {
    el: web_sys::HtmlElement,
    format: CoordFormat,
    /// `projection` option: view coordinates are transformed to it first.
    target: Option<String>,
    placeholder: String,
}

impl MousePosition {
    pub fn new(format: Option<CoordFormat>, target: Option<String>, placeholder: &str) -> Rc<Self> {
        let el = create("div", "ol-mouse-position");
        el.set_text_content(Some(placeholder));
        Rc::new(Self {
            el,
            format: format.unwrap_or_else(|| Box::new(|c| format_xy(c, 0))),
            target,
            placeholder: placeholder.to_string(),
        })
    }
}

impl Control for MousePosition {
    fn element(&self) -> web_sys::HtmlElement {
        self.el.clone()
    }
    fn on_remove(&self) {
        self.el.set_text_content(Some(&self.placeholder));
    }
    fn on_event(&self, e: &MapEvent, host: &MapHost) {
        if e.typ != MapEventType::PointerMove {
            return;
        }
        if let Some(c) = e.coordinate {
            let c = match &self.target {
                Some(t) => {
                    let view = host.view.read(|v| v.projection().code.clone());
                    ol_proj::transform(c, &view, t).unwrap_or(c)
                }
                None => c,
            };
            self.el.set_text_content(Some(&(self.format)(c)));
        }
    }
}

// ---- ZoomToExtent ----

pub struct ZoomToExtent {
    el: web_sys::HtmlElement,
    host: Slot,
    extent: Option<[f64; 4]>,
    duration: f64,
    _l: Listeners,
}

fn zoom_to_extent(host: &Slot, extent: Option<[f64; 4]>, duration: f64) {
    if let Some(h) = host_of(host) {
        let extent = match extent {
            // The extent is in user coordinates.
            Some(e) => {
                let code = h.view.read(|v| v.projection().code.clone());
                ol_web::userproj::from_user_extent(e, &code)
            }
            None => h
                .view
                .read(|v| v.projection_extent())
                .unwrap_or(ol_core::tilegrid::WORLD_EXTENT),
        };
        h.view.fit(ol_web::logic::FitRequest {
            extent,
            padding: [0.0; 4],
            max_zoom: None,
            duration,
        });
    }
}

impl ZoomToExtent {
    /// `extent` (user coordinates) defaults to the view projection extent
    /// (EPSG:3857 world when the view has none); `duration` ms, 0 = at once.
    pub fn new(extent: Option<[f64; 4]>, label: &str, tip: &str, duration: f64) -> Rc<Self> {
        let el = create("div", "ol-zoom-extent ol-unselectable ol-control");
        let b = button("", label, tip);
        let _ = el.append_child(&b);
        let host = slot();
        let l = Listeners::default();
        let h = host.clone();
        l.add(&b, "click", move |e| {
            e.prevent_default();
            zoom_to_extent(&h, extent, duration);
        });
        Rc::new(Self {
            el,
            host,
            extent,
            duration,
            _l: l,
        })
    }

    /// `handleZoomToExtent`: what the button does.
    pub fn handle_zoom_to_extent(&self) {
        zoom_to_extent(&self.host, self.extent, self.duration);
    }
}

impl Control for ZoomToExtent {
    fn element(&self) -> web_sys::HtmlElement {
        self.el.clone()
    }
    fn on_add(&self, host: &Rc<MapHost>) {
        *self.host.borrow_mut() = Rc::downgrade(host);
    }
    fn on_remove(&self) {
        *self.host.borrow_mut() = Weak::new();
    }
}

// ---- FullScreen ----

pub struct FullScreen {
    el: web_sys::HtmlElement,
    btn: web_sys::HtmlElement,
    host: Slot,
    label: web_sys::Node,
    label_active: web_sys::Node,
    active_class: Vec<String>,
    inactive_class: Vec<String>,
    doc_listeners: Listeners,
    _l: Listeners,
}

/// `FullScreen` options with the label nodes already built.
pub struct FullScreenOptions {
    pub label: web_sys::Node,
    pub label_active: web_sys::Node,
    pub tip_label: String,
    /// `className`, default `ol-full-screen`.
    pub class_name: String,
    /// Space separated; default `<className>-true`.
    pub active_class: Option<String>,
    /// Space separated; default `<className>-false`.
    pub inactive_class: Option<String>,
}

/// A text node (`document.createTextNode`).
pub fn text_node(s: &str) -> web_sys::Node {
    crate::dom::document().create_text_node(s).into()
}

fn classes(s: &str) -> Vec<String> {
    s.split(' ')
        .filter(|c| !c.is_empty())
        .map(String::from)
        .collect()
}

fn set_active_class(btn: &web_sys::Element, active: bool, on: &[String], off: &[String]) {
    let list = btn.class_list();
    let (rm, add) = if active { (off, on) } else { (on, off) };
    for c in rm {
        let _ = list.remove_1(c);
    }
    for c in add {
        let _ = list.add_1(c);
    }
}

fn swap_label(btn: &web_sys::HtmlElement, new: &web_sys::Node, old: &web_sys::Node) {
    if old.parent_node().is_some_and(|p| p == *btn.as_ref()) {
        let _ = btn.replace_child(new, old);
    }
}

impl FullScreen {
    pub fn new(o: FullScreenOptions) -> Rc<Self> {
        let el = create(
            "div",
            &format!("{} ol-unselectable ol-control", o.class_name),
        );
        let btn = create("button", "");
        let _ = btn.set_attribute("type", "button");
        let _ = btn.set_attribute("title", &o.tip_label);
        let _ = btn.append_child(&o.label);
        let active_class = classes(
            &o.active_class
                .unwrap_or_else(|| format!("{}-true", o.class_name)),
        );
        let inactive_class = classes(
            &o.inactive_class
                .unwrap_or_else(|| format!("{}-false", o.class_name)),
        );
        set_active_class(&btn, false, &active_class, &inactive_class);
        let _ = el.append_child(&btn);
        let host = slot();
        let l = Listeners::default();
        let h = host.clone();
        l.add(&btn, "click", move |e| {
            e.prevent_default();
            let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
                return;
            };
            if doc.fullscreen_element().is_some() {
                doc.exit_fullscreen();
            } else if let Some(t) = host_of(&h).and_then(|h| h.target()) {
                let el: &web_sys::Element = t.unchecked_ref();
                if let Err(err) = el.request_fullscreen() {
                    web_sys::console::warn_1(&err);
                }
            }
        });
        Rc::new(Self {
            el,
            btn,
            host,
            label: o.label,
            label_active: o.label_active,
            active_class,
            inactive_class,
            doc_listeners: Listeners::default(),
            _l: l,
        })
    }

    /// The button (`button_`).
    pub fn button(&self) -> web_sys::HtmlElement {
        self.btn.clone()
    }
    /// The inactive label node (`labelNode_`).
    pub fn label_node(&self) -> web_sys::Node {
        self.label.clone()
    }
    /// The active label node (`labelActiveNode_`).
    pub fn label_active_node(&self) -> web_sys::Node {
        self.label_active.clone()
    }

    fn update(&self) {
        let active = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.fullscreen_element())
            .is_some();
        apply(
            &self.btn,
            active,
            (&self.active_class, &self.inactive_class),
            (&self.label, &self.label_active),
        );
    }
}

fn apply(
    btn: &web_sys::HtmlElement,
    active: bool,
    (on, off): (&[String], &[String]),
    (label, label_active): (&web_sys::Node, &web_sys::Node),
) {
    set_active_class(btn, active, on, off);
    if active {
        swap_label(btn, label_active, label);
    } else {
        swap_label(btn, label, label_active);
    }
}

impl Control for FullScreen {
    fn element(&self) -> web_sys::HtmlElement {
        self.el.clone()
    }
    fn on_add(&self, host: &Rc<MapHost>) {
        *self.host.borrow_mut() = Rc::downgrade(host);
        if let Some(d) = web_sys::window().and_then(|w| w.document()) {
            let (b, lb, la) = (
                self.btn.clone(),
                self.label.clone(),
                self.label_active.clone(),
            );
            let (on, off) = (self.active_class.clone(), self.inactive_class.clone());
            let d2 = d.clone();
            self.doc_listeners.add(&d, "fullscreenchange", move |_| {
                let active = d2.fullscreen_element().is_some();
                apply(&b, active, (&on, &off), (&lb, &la));
            });
        }
        self.update();
    }
    fn on_remove(&self) {
        *self.host.borrow_mut() = Weak::new();
        self.doc_listeners.clear();
    }
}
