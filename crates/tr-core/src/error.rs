//! Errors shared across adapters, independent of I/O and allocation.

use core::{error::Error, fmt};

use crate::CUR_RELEASE;

/// A numeric value outside a known ID domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdError {
    /// Name of the requested ID type.
    pub kind: &'static str,
    /// Rejected input.
    pub value: u16,
    /// First accepted value.
    pub min: u16,
    /// Last accepted value.
    pub max: u16,
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} is outside {}..={}",
            self.kind, self.value, self.min, self.max
        )
    }
}

impl Error for IdError {}

/// The release read from a source requiring a different format version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnsupportedRelease(pub i32);

impl fmt::Display for UnsupportedRelease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unsupported release {}, expected {CUR_RELEASE}", self.0)
    }
}

impl Error for UnsupportedRelease {}
