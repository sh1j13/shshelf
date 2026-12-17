//! Domain managers for the five core asset types.
//!
//! All five share [`crate::storage::repository::WorkspaceData`] for persistence
//! and [`crate::safety::Guard`] for filesystem writes, while each submodule
//! enforces its own data boundary (managed vs. indexed) and type-specific
//! operations.

pub mod aliases;
pub mod commands;
pub mod compose;
pub mod environment;
pub mod scripts;
