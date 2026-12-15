//! Persistent workspace data: assets, profiles and trash.
//!
//! The on-disk format is versioned and written atomically. Loading a file from a
//! newer schema is refused rather than guessed at; loading an older one goes
//! through [`crate::storage::migration`].
//!
//! The repository API is the intended boundary for the application layer, but
//! `App` still drives the older `Store` until Sprint 04 converts it; the
//! allowance below covers the parts no caller uses yet.
#![allow(dead_code)]

pub mod migration;
pub mod repository;
pub mod workspace;

pub use workspace::Workspace;
