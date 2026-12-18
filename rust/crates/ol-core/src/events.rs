//! Event and event target (port of `ol/events/Event.js` and the listener
//! parts of `ol/events/Target.js`).
//!
//! `Event<D>` carries a type string and a payload `D`. Listeners receive
//! `&mut Event<D>` and may call `stop_propagation` / `prevent_default`.
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Event<D = ()> {
    pub type_: String,
    pub data: D,
    propagation_stopped: bool,
    default_prevented: bool,
}

impl<D> Event<D> {
    pub fn new(type_: impl Into<String>, data: D) -> Self {
        Self {
            type_: type_.into(),
            data,
            propagation_stopped: false,
            default_prevented: false,
        }
    }
    pub fn stop_propagation(&mut self) {
        self.propagation_stopped = true;
    }
    pub fn prevent_default(&mut self) {
        self.default_prevented = true;
    }
    pub fn is_propagation_stopped(&self) -> bool {
        self.propagation_stopped
    }
    pub fn is_default_prevented(&self) -> bool {
        self.default_prevented
    }
}

/// Handle returned by `on` / `once`, used with `un`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ListenerKey(u64);

type Listener<D> = Box<dyn FnMut(&mut Event<D>)>;

struct Entry<D> {
    key: ListenerKey,
    once: bool,
    // `None` only while the listener is being called.
    f: Option<Listener<D>>,
}

/// Dispatches events to listeners registered per event type.
pub struct EventTarget<D = ()> {
    next_key: u64,
    listeners: HashMap<String, Vec<Entry<D>>>,
    disposed: bool,
}

impl<D> Default for EventTarget<D> {
    fn default() -> Self {
        Self {
            next_key: 0,
            listeners: HashMap::new(),
            disposed: false,
        }
    }
}

impl<D> EventTarget<D> {
    pub fn new() -> Self {
        Self::default()
    }

    fn add(&mut self, type_: &str, once: bool, f: Listener<D>) -> ListenerKey {
        let key = ListenerKey(self.next_key);
        self.next_key += 1;
        self.listeners
            .entry(type_.to_string())
            .or_default()
            .push(Entry {
                key,
                once,
                f: Some(f),
            });
        key
    }

    pub fn on(&mut self, type_: &str, f: impl FnMut(&mut Event<D>) + 'static) -> ListenerKey {
        self.add(type_, false, Box::new(f))
    }

    pub fn once(&mut self, type_: &str, f: impl FnMut(&mut Event<D>) + 'static) -> ListenerKey {
        self.add(type_, true, Box::new(f))
    }

    /// Remove a listener. Returns whether it was registered.
    pub fn un(&mut self, key: ListenerKey) -> bool {
        let mut found = false;
        for v in self.listeners.values_mut() {
            let n = v.len();
            v.retain(|e| e.key != key);
            found |= v.len() != n;
        }
        self.listeners.retain(|_, v| !v.is_empty());
        found
    }

    pub fn has_listener(&self, type_: Option<&str>) -> bool {
        match type_ {
            Some(t) => self.listeners.get(t).is_some_and(|v| !v.is_empty()),
            None => !self.listeners.is_empty(),
        }
    }

    pub fn listener_count(&self, type_: &str) -> usize {
        self.listeners.get(type_).map_or(0, Vec::len)
    }

    /// Dispatch an event. Returns `false` if a listener prevented the default
    /// action or stopped propagation (matching `ol/events/Target.js`).
    pub fn dispatch_event(&mut self, event: &mut Event<D>) -> bool {
        if self.disposed {
            return false;
        }
        let keys: Vec<ListenerKey> = match self.listeners.get(&event.type_) {
            Some(v) => v.iter().map(|e| e.key).collect(),
            None => return true,
        };
        let mut propagate = true;
        for key in keys {
            let Some(list) = self.listeners.get_mut(&event.type_) else {
                break;
            };
            let Some(idx) = list.iter().position(|e| e.key == key) else {
                continue; // removed by an earlier listener
            };
            let once = list[idx].once;
            let Some(mut f) = list[idx].f.take() else {
                continue;
            };
            if once {
                list.remove(idx);
            }
            f(event);
            if !once {
                if let Some(list) = self.listeners.get_mut(&event.type_) {
                    if let Some(e) = list.iter_mut().find(|e| e.key == key) {
                        e.f = Some(f);
                    }
                }
            }
            if event.default_prevented || event.propagation_stopped {
                propagate = false;
                break;
            }
        }
        propagate
    }

    /// Convenience: build and dispatch an event of `type_`.
    pub fn dispatch(&mut self, type_: &str, data: D) -> bool {
        self.dispatch_event(&mut Event::new(type_, data))
    }

    pub fn clear_listeners(&mut self) {
        self.listeners.clear();
    }

    /// Remove all listeners and ignore further dispatches.
    pub fn dispose(&mut self) {
        self.clear_listeners();
        self.disposed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    #[test]
    fn dispatch_calls_listeners_in_order() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut t = EventTarget::<()>::new();
        for i in 0..3 {
            let l = log.clone();
            t.on("foo", move |_| l.borrow_mut().push(i));
        }
        assert!(t.dispatch("foo", ()));
        assert_eq!(*log.borrow(), vec![0, 1, 2]);
        assert!(t.dispatch("bar", ()));
        assert_eq!(log.borrow().len(), 3);
    }

    #[test]
    fn once_and_un() {
        let n = Rc::new(Cell::new(0));
        let mut t = EventTarget::<()>::new();
        let a = n.clone();
        t.once("x", move |_| a.set(a.get() + 1));
        let b = n.clone();
        let k = t.on("x", move |_| b.set(b.get() + 10));
        t.dispatch("x", ());
        t.dispatch("x", ());
        assert_eq!(n.get(), 21);
        assert!(t.un(k));
        assert!(!t.un(k));
        t.dispatch("x", ());
        assert_eq!(n.get(), 21);
        assert!(!t.has_listener(Some("x")));
    }

    #[test]
    fn stop_propagation_and_prevent_default() {
        let n = Rc::new(Cell::new(0));
        let mut t = EventTarget::<()>::new();
        t.on("x", |e| e.stop_propagation());
        let a = n.clone();
        t.on("x", move |_| a.set(1));
        assert!(!t.dispatch("x", ()));
        assert_eq!(n.get(), 0);
        let mut t = EventTarget::<()>::new();
        t.on("y", |e| e.prevent_default());
        let mut ev = Event::new("y", ());
        assert!(!t.dispatch_event(&mut ev));
        assert!(ev.is_default_prevented());
    }

    #[test]
    fn payload_and_dispose() {
        let got = Rc::new(Cell::new(0));
        let g = got.clone();
        let mut t = EventTarget::<i32>::new();
        t.on("p", move |e| g.set(e.data));
        t.dispatch("p", 42);
        assert_eq!(got.get(), 42);
        t.dispose();
        t.dispatch("p", 7);
        assert_eq!(got.get(), 42);
    }
}
