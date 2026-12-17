//! Domain core: the unified asset model shared by all five asset types.
//!
//! This layer does not depend on the UI, and owns no I/O beyond reading an
//! asset's shebang when converting from a scanned entry.
//!
//! The model is complete but not yet the shape the UI renders: Sprint 02 added
//! it alongside `model::Entry`, and Sprint 04 moved App's *persistence* onto
//! `Asset`/`WorkspaceData`. The UI still renders `Entry`, so the rest of the API
//! is exercised only by tests, hence the module-level `dead_code` allowance —
//! remove it once the UI renders assets directly (Sprint 05–07).
#![allow(dead_code)]

pub mod asset;
pub mod convert;
pub mod health;
pub mod keyring;
pub mod query;
pub mod secret;
