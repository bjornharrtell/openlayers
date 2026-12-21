//! Platform-independent core. No web dependencies.
pub mod array;
pub mod collection;
pub mod color;
pub mod constraints;
pub mod coordinate;
pub mod easing;
pub mod events;
pub mod extent;
pub mod interaction;
pub mod math;
pub mod object;
pub mod sphere;
pub mod tilegrid;
pub mod tilequeue;
pub mod transform;
pub mod view;

pub type Coordinate = [f64; 2];
pub type Size = [f64; 2];
