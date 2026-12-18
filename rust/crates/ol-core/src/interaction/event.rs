//! Abstract input events and event conditions (port of `ol/events/condition.js`).
//!
//! Positions are css pixels relative to the viewport, times are milliseconds.

use crate::Coordinate;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub alt: bool,
    pub shift: bool,
    pub ctrl: bool,
    pub meta: bool,
}

impl Modifiers {
    pub const NONE: Modifiers = Modifiers {
        alt: false,
        shift: false,
        ctrl: false,
        meta: false,
    };
    pub const SHIFT: Modifiers = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };
    pub const ALT_SHIFT: Modifiers = Modifiers {
        alt: true,
        shift: true,
        ..Modifiers::NONE
    };
}

/// A pointer (mouse, finger, pen) event.
#[derive(Clone, Copy, Debug)]
pub struct PointerEvent {
    pub id: i64,
    pub pos: Coordinate,
    pub time: f64,
    /// Button that changed (0 = main).
    pub button: i32,
    pub is_primary: bool,
    pub is_mouse: bool,
    pub mods: Modifiers,
}

impl PointerEvent {
    /// A primary-button mouse event.
    pub fn mouse(id: i64, pos: Coordinate, time: f64) -> Self {
        Self {
            id,
            pos,
            time,
            button: 0,
            is_primary: true,
            is_mouse: true,
            mods: Modifiers::NONE,
        }
    }

    /// A touch event; `primary` marks the first finger.
    pub fn touch(id: i64, pos: Coordinate, time: f64, primary: bool) -> Self {
        Self {
            is_mouse: false,
            is_primary: primary,
            ..Self::mouse(id, pos, time)
        }
    }

    pub fn with_mods(mut self, mods: Modifiers) -> Self {
        self.mods = mods;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelMode {
    Pixel,
    Line,
    Page,
}

#[derive(Clone, Copy, Debug)]
pub struct WheelEvent {
    pub pos: Coordinate,
    pub time: f64,
    pub delta_x: f64,
    pub delta_y: f64,
    pub mode: WheelMode,
    pub mods: Modifiers,
}

#[derive(Clone, Debug)]
pub struct KeyEvent {
    /// `KeyboardEvent.key`, e.g. `"ArrowUp"`, `"+"`.
    pub key: String,
    pub mods: Modifiers,
    /// Whether the event target is an editable element (input, textarea...).
    pub target_editable: bool,
}

impl KeyEvent {
    pub fn new(key: &str) -> Self {
        Self {
            key: key.to_string(),
            mods: Modifiers::NONE,
            target_editable: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DblClickEvent {
    pub pos: Coordinate,
    pub time: f64,
    pub mods: Modifiers,
}

#[derive(Clone, Debug)]
pub enum InputEvent {
    PointerDown(PointerEvent),
    PointerMove(PointerEvent),
    /// Pointer up or cancel.
    PointerUp(PointerEvent),
    Wheel(WheelEvent),
    KeyDown(KeyEvent),
    DblClick(DblClickEvent),
}

impl InputEvent {
    pub fn mods(&self) -> Modifiers {
        match self {
            InputEvent::PointerDown(e) | InputEvent::PointerMove(e) | InputEvent::PointerUp(e) => {
                e.mods
            }
            InputEvent::Wheel(e) => e.mods,
            InputEvent::KeyDown(e) => e.mods,
            InputEvent::DblClick(e) => e.mods,
        }
    }

    pub fn pointer(&self) -> Option<&PointerEvent> {
        match self {
            InputEvent::PointerDown(e) | InputEvent::PointerMove(e) | InputEvent::PointerUp(e) => {
                Some(e)
            }
            _ => None,
        }
    }
}

/// A tracked, currently pressed pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    pub id: i64,
    pub pos: Coordinate,
}

/// Mean position of the pointers.
pub fn centroid(pointers: &[Pointer]) -> Coordinate {
    let n = pointers.len().max(1) as f64;
    let (x, y) = pointers
        .iter()
        .fold((0.0, 0.0), |a, p| (a.0 + p.pos[0], a.1 + p.pos[1]));
    [x / n, y / n]
}

/// Event filter.
pub type Condition = fn(&InputEvent) -> bool;

pub fn always(_: &InputEvent) -> bool {
    true
}

pub fn no_modifier_keys(e: &InputEvent) -> bool {
    let m = e.mods();
    !m.alt && !m.meta && !m.ctrl && !m.shift
}

pub fn alt_shift_keys_only(e: &InputEvent) -> bool {
    let m = e.mods();
    m.alt && !(m.meta || m.ctrl) && m.shift
}

pub fn shift_key_only(e: &InputEvent) -> bool {
    let m = e.mods();
    !m.alt && !(m.meta || m.ctrl) && m.shift
}

/// Main button of a pointer event.
pub fn mouse_action_button(e: &InputEvent) -> bool {
    e.pointer().is_some_and(|p| p.button == 0)
}

pub fn primary_action(e: &InputEvent) -> bool {
    e.pointer().is_some_and(|p| p.is_primary && p.button == 0)
}

pub fn mouse_only(e: &InputEvent) -> bool {
    e.pointer().is_some_and(|p| p.is_mouse)
}

/// True if the event target is not editable (always true for non-key events).
pub fn target_not_editable(e: &InputEvent) -> bool {
    match e {
        InputEvent::KeyDown(k) => !k.target_editable,
        _ => true,
    }
}

/// Ctrl or Meta (the platform is not known here).
pub fn platform_modifier_key(e: &InputEvent) -> bool {
    let m = e.mods();
    m.ctrl || m.meta
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions() {
        let p = PointerEvent::mouse(1, [0.0, 0.0], 0.0);
        let down = InputEvent::PointerDown(p);
        assert!(no_modifier_keys(&down) && primary_action(&down) && mouse_only(&down));
        let shift = InputEvent::PointerDown(p.with_mods(Modifiers::SHIFT));
        assert!(shift_key_only(&shift) && !no_modifier_keys(&shift));
        assert!(!alt_shift_keys_only(&shift));
        let alt_shift = InputEvent::PointerDown(p.with_mods(Modifiers::ALT_SHIFT));
        assert!(alt_shift_keys_only(&alt_shift) && !shift_key_only(&alt_shift));
        let touch = InputEvent::PointerDown(PointerEvent::touch(2, [0.0, 0.0], 0.0, false));
        assert!(!primary_action(&touch) && !mouse_only(&touch));
    }

    #[test]
    fn centroid_of_pointers() {
        let c = centroid(&[
            Pointer {
                id: 1,
                pos: [0.0, 10.0],
            },
            Pointer {
                id: 2,
                pos: [10.0, 20.0],
            },
        ]);
        assert_eq!(c, [5.0, 15.0]);
    }
}
