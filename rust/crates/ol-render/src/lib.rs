//! Rendering: CPU rasterizer (`raster`), triangulation (`tri`), and on
//! wasm32 the WebGPU renderer (`gpu`). The native build only has the
//! pure-CPU parts because wgpu's WebGPU backend exists only on wasm32.
pub mod clip;
pub mod images;
pub mod label;
pub mod lineoffset;
pub mod overlay;
pub mod raster;
pub mod shapes;
pub mod style;
pub mod tiles;
pub mod tri;

#[cfg(target_arch = "wasm32")]
mod gpu;
pub use clip::LayerClip;
#[cfg(target_arch = "wasm32")]
pub use gpu::Renderer;
pub use images::ImageLayerSpec;
pub use raster::Style;
pub use style::{
    CircleStyle, FeatureStyle, Fill, IconStyle, ImageStyle, RegularShape, RenderFeature, TextStyle,
    VectorLayerData,
};
pub use tiles::{TileKey, TileLayerSpec, LEGACY_LAYER};
pub use tiny_skia::{LineCap, LineJoin};
