//! Decoding and cache metadata for user-supplied content.
//!
//! The caller supplies bytes. Filesystem traversal and cache writes belong to
//! `tr-prepare`. No content is embedded. These modules reserve the decoder boundaries.

pub mod localization;
pub mod manifest;
pub mod xnb;
pub mod xwb;
