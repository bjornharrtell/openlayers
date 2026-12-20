//! Web glue: map target, pointer/wheel events, tile fetching, frame loop.
//! `logic` is pure and builds natively; `web` is wasm32 only.
#[cfg(target_arch = "wasm32")]
mod browser_style;
pub mod condition;
pub mod edit;
pub mod formats;
pub mod geomjson;
pub mod logic;
pub mod style_spec;
pub mod tile_layers;
pub mod tile_presets;
pub mod userproj;
pub mod vector;
pub mod vector_tiles;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use browser_style::{CanvasImages, CanvasText};
#[cfg(target_arch = "wasm32")]
pub use web::*;
