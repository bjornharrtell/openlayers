//! Platform-independent core. No web dependencies.
pub mod array;
pub mod constraints;
pub mod events;
pub mod object;
pub mod collection;
pub mod extent;
pub mod math;
pub mod easing;
pub mod coordinate;
pub mod color;
pub mod tilegrid;
pub mod tilequeue;
pub mod view;

pub type Coordinate = [f64; 2];
pub type Size = [f64; 2];
