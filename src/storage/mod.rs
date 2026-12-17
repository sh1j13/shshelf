//! Persistent workspace data: assets, profiles and trash.
//!
//! The on-disk format is versioned and written atomically. Loading a file from a
//! newer schema is refused rather than guessed at; loading an older one goes
//! through [`crate::storage::migration`].
//!
//! The repository API is the persistence boundary for the application layer.
//! Sprint 04 switched `App` from the legacy `store::Store` to `JsonRepository`;
//! the allowance below covers the parts managers and the UI don't drive yet.
#![allow(dead_code)]

pub mod backup;
pub mod index;
pub mod migration;
pub mod repository;
pub mod workspace;

pub use workspace::Workspace;
