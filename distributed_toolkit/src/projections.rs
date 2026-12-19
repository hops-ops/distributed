//! Domain-event projections into toolkit read models.
//!
//! Feature modules own the descriptors. This module re-exports them so
//! existing imports keep working.

pub use crate::access::projections::*;
pub use crate::automation::projections::*;
pub use crate::commerce::projections::*;
pub use crate::community::projections::*;
pub use crate::engagement::projections::*;
pub use crate::learning::projections::*;
pub use crate::messaging::projections::*;
