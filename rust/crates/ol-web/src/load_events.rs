//! Source load events (`tileloadstart/end/error`, `imageloadstart/end/error`):
//! a small listener set the planner results are dispatched to. Pure.
use ol_core::tilegrid::TileCoord;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadEventType {
    TileStart,
    TileEnd,
    TileError,
    ImageStart,
    ImageEnd,
    ImageError,
}

impl LoadEventType {
    pub fn name(self) -> &'static str {
        match self {
            Self::TileStart => "tileloadstart",
            Self::TileEnd => "tileloadend",
            Self::TileError => "tileloaderror",
            Self::ImageStart => "imageloadstart",
            Self::ImageEnd => "imageloadend",
            Self::ImageError => "imageloaderror",
        }
    }
    pub fn from_name(n: &str) -> Option<Self> {
        Some(match n {
            "tileloadstart" => Self::TileStart,
            "tileloadend" => Self::TileEnd,
            "tileloaderror" => Self::TileError,
            "imageloadstart" => Self::ImageStart,
            "imageloadend" => Self::ImageEnd,
            "imageloaderror" => Self::ImageError,
            _ => return None,
        })
    }
}

/// One dispatched event.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadEvent {
    pub typ: LoadEventType,
    pub url: String,
    /// `[z, x, y]` for tile events.
    pub tile: Option<[u32; 3]>,
}

type Listener = Rc<dyn Fn(&LoadEvent)>;

/// Signature of a `tileUrlFunction(tileCoord, pixelRatio, projectionCode)`.
pub type UrlFnType = dyn Fn(TileCoord, f64, &str) -> Option<String>;

/// A custom `tileUrlFunction`. It
/// runs inside the tile planner (the map state is borrowed), so it must
/// not call back into the map. Compared by identity.
#[derive(Clone)]
pub struct UrlFn(pub Rc<UrlFnType>);

impl PartialEq for UrlFn {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.0, &o.0)
    }
}

impl std::fmt::Debug for UrlFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UrlFn")
    }
}

/// What a source shares with the layers using it besides its url: the load
/// events and an optional `tileUrlFunction`. Any change bumps `rev`.
#[derive(Default)]
pub struct SourceHooks {
    events: Rc<LoadEvents>,
    url_fn: RefCell<Option<UrlFn>>,
    rev: Cell<u64>,
}

impl SourceHooks {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }
    pub fn events(&self) -> &Rc<LoadEvents> {
        &self.events
    }
    pub fn url_fn(&self) -> Option<UrlFn> {
        self.url_fn.borrow().clone()
    }
    pub fn set_url_fn(&self, f: Option<UrlFn>) {
        *self.url_fn.borrow_mut() = f;
        self.rev.set(self.rev.get() + 1);
    }
    pub fn rev(&self) -> u64 {
        self.rev.get()
    }
}

/// Listeners by key. Dispatch runs on a snapshot, so a listener may
/// register or remove listeners.
#[derive(Default)]
pub struct LoadEvents {
    items: RefCell<Vec<(u32, LoadEventType, Listener)>>,
    next: Cell<u32>,
}

impl LoadEvents {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }
    pub fn on(&self, typ: LoadEventType, f: Listener) -> u32 {
        self.next.set(self.next.get() + 1);
        let k = self.next.get();
        self.items.borrow_mut().push((k, typ, f));
        k
    }
    pub fn un(&self, key: u32) {
        self.items.borrow_mut().retain(|e| e.0 != key);
    }
    pub fn has_listener(&self, typ: LoadEventType) -> bool {
        self.items.borrow().iter().any(|e| e.1 == typ)
    }
    pub fn emit(&self, ev: &LoadEvent) {
        let ls: Vec<Listener> = self
            .items
            .borrow()
            .iter()
            .filter(|e| e.1 == ev.typ)
            .map(|e| e.2.clone())
            .collect();
        for l in ls {
            l(ev);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hooks_url_fn_bumps_rev() {
        let h = SourceHooks::new();
        assert_eq!((h.rev(), h.url_fn().is_none()), (0, true));
        h.set_url_fn(Some(UrlFn(Rc::new(|_, _, _| None))));
        assert_eq!((h.rev(), h.url_fn().is_some()), (1, true));
    }

    #[test]
    fn names_roundtrip() {
        for t in [
            LoadEventType::TileStart,
            LoadEventType::TileEnd,
            LoadEventType::TileError,
            LoadEventType::ImageStart,
            LoadEventType::ImageEnd,
            LoadEventType::ImageError,
        ] {
            assert_eq!(LoadEventType::from_name(t.name()), Some(t));
        }
        assert_eq!(LoadEventType::from_name("change"), None);
    }

    #[test]
    fn dispatch_by_type_and_unlisten() {
        let ev = LoadEvents::new();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s = seen.clone();
        let k = ev.on(
            LoadEventType::TileEnd,
            Rc::new(move |e: &LoadEvent| s.borrow_mut().push(e.url.clone())),
        );
        let e = |typ| LoadEvent {
            typ,
            url: "u".into(),
            tile: None,
        };
        ev.emit(&e(LoadEventType::TileStart));
        assert!(seen.borrow().is_empty());
        assert!(ev.has_listener(LoadEventType::TileEnd));
        ev.emit(&e(LoadEventType::TileEnd));
        assert_eq!(seen.borrow().len(), 1);
        ev.un(k);
        ev.emit(&e(LoadEventType::TileEnd));
        assert_eq!(seen.borrow().len(), 1);
        assert!(!ev.has_listener(LoadEventType::TileEnd));
    }

    #[test]
    fn listener_may_unlisten_itself() {
        let ev = LoadEvents::new();
        let key = Rc::new(Cell::new(0));
        let (e2, k2) = (ev.clone(), key.clone());
        key.set(ev.on(
            LoadEventType::ImageEnd,
            Rc::new(move |_: &LoadEvent| e2.un(k2.get())),
        ));
        let e = LoadEvent {
            typ: LoadEventType::ImageEnd,
            url: String::new(),
            tile: None,
        };
        ev.emit(&e);
        assert!(!ev.has_listener(LoadEventType::ImageEnd));
    }
}
