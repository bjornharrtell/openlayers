//! `ol/Collection` facade over `ol_core::collection::Collection`.
//!
//! Elements are JS values compared with `===`. Listeners are kept on the JS
//! side and run after the mutation completed (events are queued by the core
//! collection and delivered when no Rust borrow is held), so a listener may
//! read or modify the collection. Events: `add` / `remove` with
//! `{type, element, index}` and `change:length` with `{type}`.
//!
//! Facade array arguments (`layers`, `controls`, `interactions`,
//! `features`) accept a Collection by reading it with `getArray()` once
//! (see `array_arg`); later changes are not mirrored into the map.
use crate::helpers::add_unlisten;
use js_sys::{Array, Function, Object, Reflect};
use ol_core::collection::{Collection as Core, CollectionError, ADD, REMOVE};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::prelude::*;

type Queue = Rc<RefCell<Vec<(&'static str, JsValue, usize)>>>;
type Listeners = Rc<RefCell<Vec<(u32, String, Function)>>>;

fn err_of(e: CollectionError) -> JsValue {
    JsValue::from_str(&match e {
        CollectionError::IndexOutOfBounds(i) => format!("index {i} out of bounds"),
        CollectionError::Duplicate => "Duplicate item added to a unique collection".to_string(),
    })
}

#[wasm_bindgen(js_name = Collection)]
pub struct JsCollection {
    core: RefCell<Core<JsValue>>,
    queue: Queue,
    listeners: Listeners,
    next_key: Cell<u32>,
}

impl JsCollection {
    fn deliver(&self) {
        let events: Vec<_> = self.queue.borrow_mut().drain(..).collect();
        for (typ, element, index) in events {
            let o = Object::new();
            let set = |k: &str, v: &JsValue| {
                let _ = Reflect::set(&o, &JsValue::from_str(k), v);
            };
            set("type", &JsValue::from_str(typ));
            set("element", &element);
            set("index", &JsValue::from_f64(index as f64));
            let fs: Vec<Function> = self
                .listeners
                .borrow()
                .iter()
                .filter(|l| l.1 == typ)
                .map(|l| l.2.clone())
                .collect();
            for f in fs {
                let _ = f.call1(&JsValue::NULL, &o);
            }
            // `change:length` follows every add / remove.
            let o2 = Object::new();
            let _ = Reflect::set(&o2, &"type".into(), &"change:length".into());
            let fs: Vec<Function> = self
                .listeners
                .borrow()
                .iter()
                .filter(|l| l.1 == "change:length")
                .map(|l| l.2.clone())
                .collect();
            for f in fs {
                let _ = f.call1(&JsValue::NULL, &o2);
            }
        }
    }
}

#[wasm_bindgen(js_class = Collection)]
impl JsCollection {
    /// `new Collection(array?, {unique})`.
    #[wasm_bindgen(constructor)]
    pub fn new(array: &JsValue, options: &JsValue) -> Result<JsCollection, JsValue> {
        let items: Vec<JsValue> = crate::array_arg(array)
            .map(|a| a.iter().collect())
            .unwrap_or_default();
        let unique = crate::get(options, "unique").is_truthy();
        let mut core = Core::new(items, unique).map_err(err_of)?;
        let queue: Queue = Rc::new(RefCell::new(Vec::new()));
        for (t, name) in [(ADD, "add"), (REMOVE, "remove")] {
            let q = queue.clone();
            core.on(t, move |e| {
                q.borrow_mut()
                    .push((name, e.data.element.clone(), e.data.index))
            });
        }
        Ok(JsCollection {
            core: RefCell::new(core),
            queue,
            listeners: Rc::new(RefCell::new(Vec::new())),
            next_key: Cell::new(1),
        })
    }

    #[wasm_bindgen(js_name = getArray)]
    pub fn get_array(&self) -> Array {
        self.core.borrow().get_array().iter().collect()
    }
    #[wasm_bindgen(js_name = getLength)]
    pub fn get_length(&self) -> u32 {
        self.core.borrow().len() as u32
    }
    pub fn item(&self, index: u32) -> JsValue {
        self.core
            .borrow()
            .item(index as usize)
            .cloned()
            .unwrap_or(JsValue::UNDEFINED)
    }
    /// Appends; returns the new length.
    pub fn push(&self, elem: &JsValue) -> Result<u32, JsValue> {
        let r = self.core.borrow_mut().push(elem.clone());
        self.deliver();
        r.map(|n| n as u32).map_err(err_of)
    }
    pub fn pop(&self) -> JsValue {
        let r = self.core.borrow_mut().pop();
        self.deliver();
        r.unwrap_or(JsValue::UNDEFINED)
    }
    #[wasm_bindgen(js_name = insertAt)]
    pub fn insert_at(&self, index: u32, elem: &JsValue) -> Result<(), JsValue> {
        let r = self
            .core
            .borrow_mut()
            .insert_at(index as usize, elem.clone());
        self.deliver();
        r.map_err(err_of)
    }
    #[wasm_bindgen(js_name = removeAt)]
    pub fn remove_at(&self, index: u32) -> JsValue {
        let r = self.core.borrow_mut().remove_at(index as usize);
        self.deliver();
        r.unwrap_or(JsValue::UNDEFINED)
    }
    /// Removes the first occurrence; returns it or `undefined`.
    pub fn remove(&self, elem: &JsValue) -> JsValue {
        let r = self.core.borrow_mut().remove(elem);
        self.deliver();
        r.unwrap_or(JsValue::UNDEFINED)
    }
    #[wasm_bindgen(js_name = setAt)]
    pub fn set_at(&self, index: u32, elem: &JsValue) -> Result<(), JsValue> {
        let r = self.core.borrow_mut().set_at(index as usize, elem.clone());
        self.deliver();
        r.map_err(err_of)
    }
    pub fn clear(&self) {
        self.core.borrow_mut().clear();
        self.deliver();
    }
    /// Appends an array (or Collection); returns this.
    pub fn extend(&self, items: &JsValue) -> Result<(), JsValue> {
        let list = crate::array_arg(items).ok_or_else(|| JsValue::from_str("expected an array"))?;
        for i in list.iter() {
            self.push(&i)?;
        }
        Ok(())
    }
    #[wasm_bindgen(js_name = forEach)]
    pub fn for_each(&self, f: &Function) -> Result<(), JsValue> {
        for (i, e) in self.get_array().iter().enumerate() {
            f.call2(&JsValue::NULL, &e, &JsValue::from_f64(i as f64))?;
        }
        Ok(())
    }
    /// `on('add' | 'remove' | 'change:length', listener)`; returns a key
    /// usable with `unByKey`.
    pub fn on(&self, typ: &str, f: &Function) -> JsValue {
        let k = self.next_key.get();
        self.next_key.set(k + 1);
        self.listeners
            .borrow_mut()
            .push((k, typ.to_string(), f.clone()));
        let o = Object::new();
        let _ = Reflect::set(&o, &"type".into(), &JsValue::from_str(typ));
        let _ = Reflect::set(&o, &"listener".into(), f);
        let ls = self.listeners.clone();
        add_unlisten(&o, move || ls.borrow_mut().retain(|l| l.0 != k));
        o.into()
    }
    pub fn un(&self, typ: &str, f: &Function) {
        self.listeners
            .borrow_mut()
            .retain(|l| !(l.1 == typ && l.2 == *f));
    }
}
