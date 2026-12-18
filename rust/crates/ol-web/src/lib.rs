//! Web glue: map target, pointer/wheel events, tile fetching, frame loop.
//! `logic` is pure and builds natively; `web` is wasm32 only.
pub mod logic;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use web::*;
