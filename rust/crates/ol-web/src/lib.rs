//! Web glue: map target, pointer/wheel events, tile fetching, frame loop.
//! `logic` is pure and builds natively; `web` is wasm32 only.
pub mod condition;
pub mod edit;
pub mod geomjson;
pub mod logic;
pub mod style_spec;
pub mod tile_layers;
pub mod tile_presets;
pub mod userproj;
pub mod vector;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use web::*;
