//! Rendering policy independent of the WebGPU device, window and simulation.
//! Compile a graph on a size or feature change, then reuse the schedule and
//! transient slots across frames. A rendered view has its own quality budget.

#![warn(missing_docs)]

pub mod cluster;
pub mod graph;
pub mod math;
pub mod probes;
pub mod quality;
pub mod temporal;
pub mod visibility;

pub use math::Vec3;
