//! Map controls and overlays as DOM widgets. `scale` and `logic` are pure
//! and build natively; the DOM widgets are wasm32 only (empty on native).
//! See PORT_STATUS.md.
pub mod autopan;
#[cfg(target_arch = "wasm32")]
mod controls;
#[cfg(target_arch = "wasm32")]
mod dom;
#[cfg(target_arch = "wasm32")]
mod host;
pub mod logic;
#[cfg(target_arch = "wasm32")]
mod overlay;
pub mod scale;
#[cfg(target_arch = "wasm32")]
pub use controls::*;
#[cfg(target_arch = "wasm32")]
pub use host::{control_host, control_target, set_control_target, Control, MapHost};
#[cfg(target_arch = "wasm32")]
pub use overlay::{AutoPan, Overlay};
