//! Platform-independent core. No web dependencies.
pub mod extent;
pub mod math;
pub mod easing;
pub mod coordinate;
pub mod color;
pub mod tilegrid;
pub mod view;

pub type Coordinate = [f64; 2];
pub type Size = [f64; 2];
