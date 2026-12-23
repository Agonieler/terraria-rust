//! Shared values for the 1.4.6.2 compatibility target.
//!
//! IDs describe validated catalog entries. Codecs own byte order, sentinels,
//! and the preservation of unknown values.
#![no_std]
#![deny(missing_docs)]

pub mod color;
pub mod constants;
pub mod error;
pub mod ids;
pub mod math;

pub use color::Color;
pub use constants::*;
pub use error::{IdError, UnsupportedRelease};
pub use ids::*;
pub use math::{IVec2, Rect, Vec2};
