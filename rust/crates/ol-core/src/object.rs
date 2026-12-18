//! Observable and BaseObject (ports of `ol/Observable.js` and `ol/Object.js`).
use crate::events::Event;
use crate::events::{EventTarget, ListenerKey};
use std::collections::HashMap;

/// Property value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    List(Vec<Value>),
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Number(v)
    }
}
impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::String(v.to_string())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::String(v)
    }
}

/// Payload of property change events.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectEventData {
    pub key: String,
    pub old_value: Option<Value>,
}

pub const CHANGE: &str = "change";
pub const PROPERTYCHANGE: &str = "propertychange";

/// Event type fired when property `key` changes.
pub fn change_event_type(key: &str) -> String {
    format!("change:{key}")
}

/// Revision counter plus `change` event dispatch.
pub struct Observable {
    revision: u64,
    pub target: EventTarget<ObjectEventData>,
}

impl Default for Observable {
    fn default() -> Self {
        Self::new()
    }
}

impl Observable {
    pub fn new() -> Self {
        Self {
            revision: 0,
            target: EventTarget::new(),
        }
    }

    /// Increase the revision counter and dispatch a `change` event.
    pub fn changed(&mut self) {
        self.revision += 1;
        self.target.dispatch(
            CHANGE,
            ObjectEventData {
                key: String::new(),
                old_value: None,
            },
        );
    }

    pub fn get_revision(&self) -> u64 {
        self.revision
    }

    pub fn on(
        &mut self,
        type_: &str,
        f: impl FnMut(&mut Event<ObjectEventData>) + 'static,
    ) -> ListenerKey {
        self.target.on(type_, f)
    }

    pub fn once(
        &mut self,
        type_: &str,
        f: impl FnMut(&mut Event<ObjectEventData>) + 'static,
    ) -> ListenerKey {
        self.target.once(type_, f)
    }

    pub fn un(&mut self, key: ListenerKey) -> bool {
        self.target.un(key)
    }
}

/// Observable with key/value properties. Changing a value dispatches
/// `change:<key>` then `propertychange`.
#[derive(Default)]
pub struct BaseObject {
    pub observable: Observable,
    values: HashMap<String, Value>,
}

impl BaseObject {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_properties(props: impl IntoIterator<Item = (String, Value)>) -> Self {
        let mut o = Self::new();
        o.set_properties(props, false);
        o
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn get_keys(&self) -> Vec<String> {
        let mut k: Vec<String> = self.values.keys().cloned().collect();
        k.sort();
        k
    }

    pub fn get_properties(&self) -> &HashMap<String, Value> {
        &self.values
    }

    pub fn has_properties(&self) -> bool {
        !self.values.is_empty()
    }

    /// Set a property; notifies listeners when the value changed (unless
    /// `silent`).
    pub fn set(&mut self, key: &str, value: impl Into<Value>, silent: bool) {
        let value = value.into();
        if silent {
            self.values.insert(key.to_string(), value);
            return;
        }
        let old = self.values.insert(key.to_string(), value.clone());
        if old.as_ref() != Some(&value) {
            self.notify(key, old);
        }
    }

    pub fn set_properties(
        &mut self,
        props: impl IntoIterator<Item = (String, Value)>,
        silent: bool,
    ) {
        for (k, v) in props {
            self.set(&k, v, silent);
        }
    }

    /// Remove a property, notifying listeners (unless `silent`).
    pub fn unset(&mut self, key: &str, silent: bool) -> Option<Value> {
        let old = self.values.remove(key)?;
        if !silent {
            self.notify(key, Some(old.clone()));
        }
        Some(old)
    }

    fn notify(&mut self, key: &str, old: Option<Value>) {
        let data = ObjectEventData {
            key: key.to_string(),
            old_value: old,
        };
        self.observable
            .target
            .dispatch(&change_event_type(key), data.clone());
        self.observable.target.dispatch(PROPERTYCHANGE, data);
    }

    pub fn on(
        &mut self,
        type_: &str,
        f: impl FnMut(&mut Event<ObjectEventData>) + 'static,
    ) -> ListenerKey {
        self.observable.on(type_, f)
    }

    pub fn un(&mut self, key: ListenerKey) -> bool {
        self.observable.un(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn changed_bumps_revision_and_fires() {
        let mut o = Observable::new();
        let n = Rc::new(RefCell::new(0));
        let c = n.clone();
        o.on(CHANGE, move |_| *c.borrow_mut() += 1);
        assert_eq!(o.get_revision(), 0);
        o.changed();
        o.changed();
        assert_eq!(o.get_revision(), 2);
        assert_eq!(*n.borrow(), 2);
    }

    #[test]
    fn set_get_and_events() {
        let mut o = BaseObject::new();
        let log = Rc::new(RefCell::new(Vec::<(String, String, Option<Value>)>::new()));
        let l1 = log.clone();
        o.on("change:k", move |e| {
            l1.borrow_mut().push((
                e.type_.clone(),
                e.data.key.clone(),
                e.data.old_value.clone(),
            ))
        });
        let l2 = log.clone();
        o.on(PROPERTYCHANGE, move |e| {
            l2.borrow_mut().push((
                e.type_.clone(),
                e.data.key.clone(),
                e.data.old_value.clone(),
            ))
        });
        o.set("k", 1.0, false);
        o.set("k", 1.0, false); // unchanged: no event
        o.set("k", 2.0, false);
        assert_eq!(o.get("k"), Some(&Value::Number(2.0)));
        let log = log.borrow();
        assert_eq!(log.len(), 4);
        assert_eq!(log[0], ("change:k".into(), "k".into(), None));
        assert_eq!(log[1].0, "propertychange");
        assert_eq!(log[2].2, Some(Value::Number(1.0)));
    }

    #[test]
    fn silent_and_unset() {
        let mut o = BaseObject::new();
        let n = Rc::new(RefCell::new(0));
        let c = n.clone();
        o.on(PROPERTYCHANGE, move |_| *c.borrow_mut() += 1);
        o.set("a", "x", true);
        assert_eq!(*n.borrow(), 0);
        assert_eq!(o.unset("a", false), Some(Value::from("x")));
        assert_eq!(*n.borrow(), 1);
        assert_eq!(o.unset("a", false), None);
        assert!(!o.has_properties());
    }

    #[test]
    fn keys_and_properties() {
        let o = BaseObject::with_properties([
            ("b".to_string(), true.into()),
            ("a".to_string(), Value::Null),
        ]);
        assert_eq!(o.get_keys(), vec!["a", "b"]);
        assert_eq!(o.get_properties().len(), 2);
    }
}
