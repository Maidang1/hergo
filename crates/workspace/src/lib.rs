//! Pure workspace, split tree, persisted state, projection and input state machine.

pub mod doc;
pub mod geometry;
pub mod identity;
pub mod layout;
pub mod machine;
pub mod merge;
pub mod prefix;
pub mod projection;
pub mod snapshot;
pub mod status;
pub mod terminal;
pub mod toasts;
pub mod tree;

pub use projection::live_space_cwd;
