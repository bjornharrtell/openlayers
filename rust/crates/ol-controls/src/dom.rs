//! Small DOM helpers.
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

pub type Listener = Closure<dyn FnMut(web_sys::Event)>;

pub fn document() -> web_sys::Document {
    web_sys::window()
        .and_then(|w| w.document())
        .expect("document")
}

/// A new element with the given tag and class names.
pub fn create(tag: &str, class: &str) -> web_sys::HtmlElement {
    let e: web_sys::HtmlElement = document()
        .create_element(tag)
        .expect("create_element")
        .unchecked_into();
    e.set_class_name(class);
    e
}

/// A `<button type="button">`.
pub fn button(class: &str, label: &str, title: &str) -> web_sys::HtmlElement {
    let b = create("button", class);
    let _ = b.set_attribute("type", "button");
    let _ = b.set_attribute("title", title);
    b.set_text_content(Some(label));
    b
}

pub fn listen(
    target: &web_sys::EventTarget,
    name: &str,
    f: impl FnMut(web_sys::Event) + 'static,
) -> Listener {
    let c = Closure::wrap(Box::new(f) as Box<dyn FnMut(web_sys::Event)>);
    let _ = target.add_event_listener_with_callback(name, c.as_ref().unchecked_ref());
    c
}

/// Event listeners that are removed again on `clear` (and on drop), so a
/// widget can be moved between maps.
#[derive(Default)]
pub struct Listeners(std::cell::RefCell<Vec<(web_sys::EventTarget, String, Listener)>>);

impl Listeners {
    pub fn add(
        &self,
        target: &web_sys::EventTarget,
        name: &str,
        f: impl FnMut(web_sys::Event) + 'static,
    ) {
        let c = listen(target, name, f);
        self.0
            .borrow_mut()
            .push((target.clone(), name.to_string(), c));
    }
    pub fn clear(&self) {
        let all: Vec<_> = self.0.borrow_mut().drain(..).collect();
        for (t, n, c) in all {
            let _ = t.remove_event_listener_with_callback(&n, c.as_ref().unchecked_ref());
        }
    }
}

impl Drop for Listeners {
    fn drop(&mut self) {
        self.clear();
    }
}

pub fn set_class(el: &web_sys::Element, class: &str, on: bool) {
    let list = el.class_list();
    let _ = if on {
        list.add_1(class)
    } else {
        list.remove_1(class)
    };
}

pub fn show(el: &web_sys::HtmlElement, visible: bool) {
    let _ = el
        .style()
        .set_property("display", if visible { "" } else { "none" });
}
