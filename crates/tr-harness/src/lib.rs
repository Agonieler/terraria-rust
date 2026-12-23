//! Differential checks against a local TerrariaServer 1.4.6.2 and golden fixtures.
//! This library will compare observable outputs from the format, simulation, and
//! protocol crates. Keep process management and fixture paths in the CLI.

pub mod format;
pub mod protocol;
pub mod sim;
