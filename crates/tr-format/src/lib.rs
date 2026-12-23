//! Release 329 save codecs. All filesystem access belongs to the caller.

#[macro_use]
mod binary;
pub mod player;
pub mod world;

pub use binary::Metadata;
