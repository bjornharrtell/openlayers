//! Web glue: map target, pointer/wheel events, tile fetching, frame loop.
//! `logic` is pure and builds natively; `web` is wasm32 only.
#[cfg(target_arch = "wasm32")]
mod browser_style;
pub mod condition;
pub mod edit;
pub mod flat_expr;
pub mod flat_style;
pub mod formats;
pub mod geom_parts;
pub mod geomjson;
pub mod image_layers;
pub mod layer_limits;
pub mod load_events;
pub mod logic;
pub mod style_calc;
pub mod style_spec;
pub mod tile_layers;
pub mod tile_presets;
pub mod tilejson;
pub mod userproj;
pub mod vector;
pub mod vector_tiles;
#[cfg(target_arch = "wasm32")]
mod web;
pub mod wms;
#[cfg(target_arch = "wasm32")]
pub use browser_style::{CanvasImages, CanvasText};
#[cfg(target_arch = "wasm32")]
pub use web::*;
