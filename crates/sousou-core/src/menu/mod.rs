//! Menu contract domain: MenuDoc + storage row types + presentation primitives.
pub mod contract;
pub mod resolve;
pub mod rule;
pub mod store;
pub mod style;

pub use resolve::*;
pub use rule::*;
pub use store::*;
pub use style::*;
