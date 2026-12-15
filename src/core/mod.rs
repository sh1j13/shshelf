//! Domain core: the unified asset model shared by all five asset types.
//!
//! This layer does not depend on the UI, and owns no I/O beyond reading an
//! asset's shebang when converting from a scanned entry.
//!
//! The model is complete but not yet the shape the UI consumes: Sprint 02 adds
//! it alongside `model::Entry`, and Sprint 04–07 migrate callers over. Until
//! then most of its API is exercised only by tests, hence the module-level
//! `dead_code` allowance — remove it once the UI renders assets directly.
#![allow(dead_code)]

pub mod asset;
pub mod convert;
