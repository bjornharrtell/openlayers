//! Event conditions for the edit interactions: named conditions and JS
//! function conditions.
//!
//! ol-core conditions are plain `fn(&InputEvent) -> bool` pointers, which
//! cannot capture a JS function. JS conditions are therefore registered in a
//! small table of [`MAX_JS_CONDITIONS`] slots, each with its own static
//! trampoline `fn`; a [`CondSlot`] frees its slot when dropped.
use ol_core::interaction::*;
use ol_core::view::View;
use ol_core::{Coordinate, Size};
use ol_edit_select::SelectMode;
use std::cell::RefCell;
use std::rc::Rc;

/// A condition evaluated on an event.
pub type CondFn = Rc<dyn Fn(&InputEvent) -> bool>;

/// Maximum number of live JS function conditions (per thread).
pub const MAX_JS_CONDITIONS: usize = 32;

/// The ol-core condition with this `ol/events/condition` name. `click`,
/// `singleClick` and `pointerMove` are the trigger of an interaction, not a
/// filter, so they accept every event here. `doubleClick` is unsupported.
pub fn named_condition(name: &str) -> Option<Condition> {
    Some(match name {
        "always" | "click" | "singleClick" | "pointerMove" => always,
        "never" => ol_edit_select::select::never,
        "noModifierKeys" => no_modifier_keys,
        "altKeyOnly" => ol_edit_select::select::alt_key_only,
        "shiftKeyOnly" => shift_key_only,
        "altShiftKeysOnly" => alt_shift_keys_only,
        "platformModifierKey" | "platformModifierKeyOnly" => platform_modifier_key,
        "mouseOnly" => mouse_only,
        "primaryAction" => primary_action,
        "mouseActionButton" => mouse_action_button,
        "targetNotEditable" => target_not_editable,
        _ => return None,
    })
}

/// The Select trigger mode and extra filter for a named `condition`.
/// `click`, `singleClick` and `pointerMove` choose the mode, `altKeyOnly`
/// the alt-click mode; any other name filters single clicks.
pub fn select_condition(name: &str) -> Option<(SelectMode, Option<Condition>)> {
    Some(match name {
        "click" => (SelectMode::Click, None),
        "singleClick" => (SelectMode::SingleClick, None),
        "pointerMove" => (SelectMode::PointerMove, None),
        "altKeyOnly" => (SelectMode::AltClick, None),
        other => (SelectMode::SingleClick, Some(named_condition(other)?)),
    })
}

thread_local! {
    static SLOTS: RefCell<Vec<Option<CondFn>>> = RefCell::new(vec![None; MAX_JS_CONDITIONS]);
    static VIEW: RefCell<Option<(View, Size)>> = const { RefCell::new(None) };
}

fn call(k: usize, e: &InputEvent) -> bool {
    let f = SLOTS.with(|s| s.borrow()[k].clone());
    f.is_some_and(|f| f(e))
}

fn tramp<const K: usize>(e: &InputEvent) -> bool {
    call(K, e)
}

const TABLE: [Condition; MAX_JS_CONDITIONS] = [
    tramp::<0>,
    tramp::<1>,
    tramp::<2>,
    tramp::<3>,
    tramp::<4>,
    tramp::<5>,
    tramp::<6>,
    tramp::<7>,
    tramp::<8>,
    tramp::<9>,
    tramp::<10>,
    tramp::<11>,
    tramp::<12>,
    tramp::<13>,
    tramp::<14>,
    tramp::<15>,
    tramp::<16>,
    tramp::<17>,
    tramp::<18>,
    tramp::<19>,
    tramp::<20>,
    tramp::<21>,
    tramp::<22>,
    tramp::<23>,
    tramp::<24>,
    tramp::<25>,
    tramp::<26>,
    tramp::<27>,
    tramp::<28>,
    tramp::<29>,
    tramp::<30>,
    tramp::<31>,
];

/// An allocated trampoline slot; the slot is freed on drop.
pub struct CondSlot {
    idx: usize,
}

impl CondSlot {
    /// A fn pointer that calls the registered closure (false once freed).
    pub fn condition(&self) -> Condition {
        TABLE[self.idx]
    }
}

impl Drop for CondSlot {
    fn drop(&mut self) {
        SLOTS.with(|s| s.borrow_mut()[self.idx] = None);
    }
}

/// Register `f`; `None` when all slots are in use.
pub fn alloc(f: CondFn) -> Option<CondSlot> {
    SLOTS.with(|s| {
        let mut s = s.borrow_mut();
        let idx = s.iter().position(Option::is_none)?;
        s[idx] = Some(f);
        Some(CondSlot { idx })
    })
}

/// Number of slots in use.
pub fn slots_in_use() -> usize {
    SLOTS.with(|s| s.borrow().iter().filter(|x| x.is_some()).count())
}

/// Makes the view available to [`coordinate_of`] while alive.
pub struct ViewScope;

/// Set the current view for JS conditions when `enabled` (clones the view).
pub fn scope(enabled: bool, view: &View, size: Size) -> Option<ViewScope> {
    enabled.then(|| {
        VIEW.with(|v| *v.borrow_mut() = Some((view.clone(), size)));
        ViewScope
    })
}

impl Drop for ViewScope {
    fn drop(&mut self) {
        VIEW.with(|v| *v.borrow_mut() = None);
    }
}

/// Map coordinate of a css pixel in the view of the event being handled.
pub fn coordinate_of(pixel: Coordinate) -> Option<Coordinate> {
    VIEW.with(|v| {
        v.borrow()
            .as_ref()
            .map(|(v, s)| v.pixel_to_coordinate(pixel[0], pixel[1], s[0], s[1]))
    })
}

/// Plain description of an event for JS conditions.
#[derive(Clone, Debug, PartialEq)]
pub struct EventInfo {
    /// `pointerdown`, `pointermove`, `pointerup` (also a click), `wheel`,
    /// `keydown` or `dblclick`.
    pub type_name: &'static str,
    pub pixel: Option<Coordinate>,
    pub mods: Modifiers,
    pub button: i32,
    pub key: Option<String>,
}

pub fn describe(e: &InputEvent) -> EventInfo {
    let (type_name, pixel, button, key) = match e {
        InputEvent::PointerDown(p) => ("pointerdown", Some(p.pos), p.button, None),
        InputEvent::PointerMove(p) => ("pointermove", Some(p.pos), p.button, None),
        InputEvent::PointerUp(p) => ("pointerup", Some(p.pos), p.button, None),
        InputEvent::Wheel(w) => ("wheel", Some(w.pos), 0, None),
        InputEvent::KeyDown(k) => ("keydown", None, 0, Some(k.key.clone())),
        InputEvent::DblClick(d) => ("dblclick", Some(d.pos), 0, None),
    };
    EventInfo {
        type_name,
        pixel,
        mods: e.mods(),
        button,
        key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(mods: Modifiers) -> InputEvent {
        InputEvent::PointerUp(PointerEvent::mouse(1, [3.0, 4.0], 0.0).with_mods(mods))
    }

    #[test]
    fn named_conditions() {
        let shift = ev(Modifiers::SHIFT);
        let none = ev(Modifiers::NONE);
        assert!(named_condition("shiftKeyOnly").unwrap()(&shift));
        assert!(!named_condition("shiftKeyOnly").unwrap()(&none));
        assert!(named_condition("noModifierKeys").unwrap()(&none));
        assert!(named_condition("always").unwrap()(&shift));
        assert!(!named_condition("never").unwrap()(&shift));
        assert!(named_condition("click").unwrap()(&none));
        assert!(named_condition("doubleClick").is_none());
        assert!(named_condition("bogus").is_none());
    }

    #[test]
    fn select_modes() {
        assert_eq!(select_condition("click").unwrap().0, SelectMode::Click);
        assert_eq!(
            select_condition("pointerMove").unwrap().0,
            SelectMode::PointerMove
        );
        assert_eq!(
            select_condition("altKeyOnly").unwrap().0,
            SelectMode::AltClick
        );
        let (m, c) = select_condition("shiftKeyOnly").unwrap();
        assert_eq!(m, SelectMode::SingleClick);
        assert!(c.is_some());
        assert!(select_condition("doubleClick").is_none());
    }

    #[test]
    fn js_slots_call_and_free() {
        let base = slots_in_use();
        let slot = alloc(Rc::new(|e: &InputEvent| e.mods().shift)).unwrap();
        let c = slot.condition();
        assert!(c(&ev(Modifiers::SHIFT)));
        assert!(!c(&ev(Modifiers::NONE)));
        assert_eq!(slots_in_use(), base + 1);
        drop(slot);
        assert_eq!(slots_in_use(), base);
        // a freed trampoline is false
        assert!(!c(&ev(Modifiers::SHIFT)));
    }

    #[test]
    fn js_slots_exhaust() {
        let base = slots_in_use();
        let mut v = Vec::new();
        while let Some(s) = alloc(Rc::new(|_: &InputEvent| true)) {
            v.push(s);
        }
        assert_eq!(v.len(), MAX_JS_CONDITIONS - base);
        assert!(alloc(Rc::new(|_: &InputEvent| true)).is_none());
        v.pop();
        assert!(alloc(Rc::new(|_: &InputEvent| true)).is_some());
    }

    #[test]
    fn describe_and_coordinate_scope() {
        let d = describe(&ev(Modifiers::ALT_SHIFT));
        assert_eq!(d.type_name, "pointerup");
        assert_eq!(d.pixel, Some([3.0, 4.0]));
        assert!(d.mods.alt && d.mods.shift);
        let k = describe(&InputEvent::KeyDown(KeyEvent::new("Escape")));
        assert_eq!(k.key.as_deref(), Some("Escape"));
        assert!(coordinate_of([50.0, 50.0]).is_none());
        let v = View::new([10.0, 20.0], 1.0);
        {
            let _g = scope(true, &v, [100.0, 100.0]);
            assert_eq!(coordinate_of([50.0, 50.0]), Some([10.0, 20.0]));
        }
        assert!(coordinate_of([50.0, 50.0]).is_none());
        assert!(scope(false, &v, [1.0, 1.0]).is_none());
    }
}
